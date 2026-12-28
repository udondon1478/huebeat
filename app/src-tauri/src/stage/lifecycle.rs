use super::*;
use core_types::{OutputRecovery, PortErrorKind};
const UNAVAILABLE: &str = "照明に届きません。つなぎ直しています";

pub(super) fn restore_reason(kind: PortErrorKind) -> &'static str {
    match kind {
        PortErrorKind::Authentication | PortErrorKind::TrustRequired => {
            "ブリッジの登録を確認してください"
        }
        PortErrorKind::TrustChanged => "証明書が変わりました。登録を確認してください",
        PortErrorKind::AreaBusy => "ほかのアプリの配信を止めてから、もう一度戻してください",
        PortErrorKind::AreaMissing => "エリアがありません。準備で選び直してください",
        _ => "接続と電源を確かめて、もう一度戻してください",
    }
}

pub fn delay(n: u32) -> Duration {
    Duration::from_secs(1u64.checked_shl(n.min(4)).unwrap().min(15))
}
impl Stage {
    pub fn start(self: &Arc<Self>) -> bool {
        self.begin(None)
    }
    pub(super) fn preview(self: &Arc<Self>, identify: bool) -> bool {
        self.begin(Some(identify))
    }
    fn begin(self: &Arc<Self>, preview: Option<bool>) -> bool {
        let mut s = self.inner.lock().unwrap();
        if s.delivery.installing
            || s.invalid
            || s.closing
            || s.active.is_some()
            || !s.prefs.setup.audio
            || !s.prefs.setup.checked
            || !matches!(s.prefs.target, Some(Target::Hue { .. }))
            || (preview != Some(true) && !s.prefs.ready())
            || (preview.is_none() && !s.prefs.confirmed)
            || s.view.screen == "ending"
        {
            return false;
        }
        let c = Cancellation::default();
        s.cancel_update();
        s.delivery.checked = false;
        s.view.updated = false;
        s.view.unfinished = false;
        s.active = Some(c.clone());
        s.view.ended_at = 0;
        s.view.diagnostics_saved = false;
        s.view.restored = false;
        s.view.blackout_at_start = s.prefs.blackout;
        s.view.failed_lamps.clear();
        s.trouble.waiting = None;
        s.trouble.excluded = 0;
        s.trouble.unplaced = 0;
        s.trouble.bridge = None;
        s.view.play = None;
        s.preview = preview.is_some();
        s.emitting = None;
        s.shown_cap = None;
        s.view.setup.identifying = None;
        s.page(match preview {
            Some(true) => "setup-lamps",
            Some(false) => "setup-bright",
            None => "resume",
        });
        let stage = self.clone();
        let p = s.prefs.clone();
        s.generation += 1;
        let worker = self.clone();
        let task = tauri::async_runtime::spawn(async move { worker.perform(p, c).await });
        s.task = Some(task.inner().abort_handle());
        tauri::async_runtime::spawn(async move {
            let failed = task.await.is_err();
            #[cfg(test)]
            if stage.inner.lock().unwrap().process_exit {
                return;
            }
            if failed {
                {
                    stage.inner.clear_poison();
                    let mut s = stage.inner.lock().unwrap();
                    s.view.screen = "ending";
                    if let Some(p) = &mut s.view.play {
                        p.streaming = false;
                    }
                }
                // The sink has dropped its lease lock. Recover once from
                // the durable journal, keeping unconfirmed lamps for restart.
                if let Ok(Some(old)) = stage.hue.pending() {
                    let op = stage.op(&Cancellation::default(), 5000);
                    let _ = time::timeout(Duration::from_secs(5), stage.hue.retry(&old, &op)).await;
                }
            }
            let pending = stage.hue.pending();
            let mut s = stage.inner.lock().unwrap();
            s.view.ended_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            s.view.restored = matches!(pending, Ok(None));
            s.view.screen = if s.view.restored { "ended" } else { "endfail" };
            s.view.failed_lamps = pending.ok().flatten().map_or_else(Vec::new, |r| r.pending);
            s.view.pending = s.view.failed_lamps.len();
            s.trouble.lost = false;
            s.trouble.audio_stopped = false;
            s.trouble.model = false;
            s.trouble.waiting = None;
            s.trouble.excluded = 0;
            if s.view.restored {
                s.trouble.bridge = None;
            } else if s.trouble.bridge.is_none() || s.trouble.bridge == Some(UNAVAILABLE) {
                s.trouble.bridge = Some("接続と電源を確かめて、もう一度戻してください");
            }
            if failed && s.view.restored {
                s.trouble.bridge = Some("演奏が中断されました。灯を元に戻しました");
            }
            if let Some(p) = &mut s.view.play {
                p.streaming = false;
            }
            s.task = None;
            s.active = None;
        });
        true
    }
    pub(super) fn op(&self, c: &Cancellation, ms: u64) -> Operation {
        Operation {
            deadline_ms: self.clock.now_ms() + ms,
            cancellation: c.clone(),
        }
    }
    async fn perform(&self, p: Preferences, c: Cancellation) {
        let Some(Target::Hue { bridge_id, area_id }) = p.target else {
            return;
        };
        let target = OutputTarget::Hue {
            bridge_id: bridge_id.clone(),
            area_id: area_id.clone(),
        };
        let mut retry = 0;
        while !c.is_cancelled() {
            match self.hue.pending() {
                Err(_) => {
                    self.inner.lock().unwrap().trouble.bridge =
                        Some("復元記録を読めません。準備で記録を確認してください");
                    break;
                }
                Ok(Some(old)) => {
                    let op = self.op(&c, 5000);
                    let _ = time::timeout(Duration::from_secs(5), self.hue.retry(&old, &op)).await;
                }
                _ => {}
            }
            if c.is_cancelled() {
                break;
            }
            let mut sink = HueSink::new(self.hue.clone(), bridge_id.clone(), area_id.clone());
            let result = sink.prepare(&target, &self.op(&c, 10000)).await;
            let started = result.is_ok();
            let transient = matches!(&result, Err(e) if matches!(
                e.kind, PortErrorKind::BridgeUnavailable | PortErrorKind::Stream
            ));
            match result {
                Ok(mut lamps) => {
                    let identifying = self.inner.lock().unwrap().view.screen == "setup-lamps";
                    let mut unplaced = 0;
                    if !identifying {
                        lamps.retain(|l| {
                            if p.setup.omitted.contains(&l.id) {
                                return false;
                            }
                            if !p.setup.positions.is_empty()
                                && !p.setup.positions.contains_key(&l.id)
                            {
                                unplaced += 1;
                                return false;
                            }
                            true
                        });
                    }
                    for lamp in &mut lamps {
                        if let Some(x) = p.setup.positions.get(&lamp.id) {
                            lamp.position.get_or_insert([0.; 3])[0] = *x;
                        }
                    }
                    lamps.sort_by(|a, b| a.id.cmp(&b.id));
                    {
                        let mut s = self.inner.lock().unwrap();
                        s.trouble.bridge = None;
                        s.trouble.excluded = sink.excluded;
                        s.trouble.unplaced = unplaced;
                        s.view.setup.lamps =
                            crate::adapters::wire_area(&target, lamps.clone()).lamps;
                    }
                    if identifying {
                        let mut s = self.inner.lock().unwrap();
                        s.next_lamp();
                    }
                    if !lamps.is_empty() {
                        self.play(&mut sink, &target, &lamps, &c, p.input.clone())
                            .await;
                    }
                }
                Err(e) => {
                    self.inner.lock().unwrap().trouble.bridge = Some(match e.kind {
                        PortErrorKind::TooManyLamps => {
                            "灯は10灯までです。エリアを選び直してください"
                        }
                        PortErrorKind::AreaBusy => "ほかのアプリが配信中です。空くのを待っています",
                        PortErrorKind::AreaMissing => {
                            "エリアがありません。準備で選び直してください"
                        }
                        PortErrorKind::TrustChanged => {
                            "証明書が変わりました。準備で確認してください"
                        }
                        PortErrorKind::RestorePending if sink.excluded > 0 => {
                            "すべての灯が復元待ちです"
                        }
                        PortErrorKind::RestorePending => "前のエリアに戻せていない灯があります",
                        PortErrorKind::Authentication | PortErrorKind::TrustRequired => {
                            restore_reason(e.kind)
                        }
                        _ => UNAVAILABLE,
                    });
                }
            }
            if started || c.is_cancelled() {
                self.inner.lock().unwrap().view.screen = "ending";
            }
            if let Err(error) = sink
                .stop_restore(&self.op(&Cancellation::default(), 10000))
                .await
            {
                self.inner.lock().unwrap().trouble.bridge = Some(restore_reason(error.kind));
            }
            drop(sink);
            // Give a briefly offline bridge three more attempts before showing
            // manual recovery. Permanent registration errors need user action.
            if started || (!matches!(self.hue.pending(), Ok(None)) && (retry >= 3 || !transient)) {
                break;
            }
            self.pause(&c, retry).await;
            retry += 1;
        }
    }
    async fn pause(&self, c: &Cancellation, n: u32) {
        if !c.is_cancelled() {
            tokio::select! {_=time::sleep(delay(n))=>{},_=self.wake.notified()=>{}}
        }
    }
    pub(super) async fn recover(
        &self,
        sink: &mut dyn LightSink,
        target: &OutputTarget,
        c: &Cancellation,
    ) -> bool {
        let start = self.clock.now_ms();
        let mut n = 0;
        let unavailable = "照明に届きません。つなぎ直しています";
        let mut reason = unavailable;
        while !c.is_cancelled() {
            {
                let mut s = self.inner.lock().unwrap();
                s.trouble.bridge = Some(reason);
                s.shown_cap = None;
                s.emitting = None;
                if let Some(v) = &mut s.view.play {
                    v.streaming = false;
                    v.reconnect_ms = Some(self.clock.now_ms() - start);
                }
            }
            self.pause(c, n).await;
            n += 1;
            if c.is_cancelled() {
                return false;
            }
            reason = match sink.recover(target, &self.op(c, 10000)).await {
                Ok(OutputRecovery::SameTarget) => {
                    self.inner.lock().unwrap().trouble.bridge = None;
                    return true;
                }
                Ok(OutputRecovery::TargetChanged) => {
                    "灯の構成が変わりました。元に戻るのを待っています"
                }
                Ok(OutputRecovery::Occupied) => "ほかのアプリが配信中です。空くのを待っています",
                Err(e) if e.kind == PortErrorKind::TrustChanged => {
                    "証明書が変わりました。元に戻るのを待っています"
                }
                Err(e) if e.kind == PortErrorKind::AreaMissing => {
                    "エリアが見つかりません。元に戻るのを待っています"
                }
                _ => unavailable,
            };
        }
        false
    }
}
