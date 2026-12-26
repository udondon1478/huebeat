use super::*;
use core_types::{OutputRecovery, PortErrorKind};
pub fn delay(n: u32) -> Duration {
    Duration::from_secs(1u64.checked_shl(n.min(4)).unwrap().min(15))
}
impl Stage {
    pub fn start(self: &Arc<Self>) -> bool {
        let mut s = self.inner.lock().unwrap();
        if s.invalid
            || s.active.is_some()
            || !s.prefs.ready()
            || !self.session.reserve_performance()
        {
            return false;
        }
        let c = Cancellation::default();
        s.active = Some(c.clone());
        s.view.restored = false;
        s.view.blackout_at_start = s.prefs.blackout;
        s.view.failed_lamps.clear();
        s.trouble.waiting = None;
        s.trouble.excluded = 0;
        s.trouble.bridge = None;
        s.view.play = None;
        s.view.screen = if s.prefs.confirmed {
            "play"
        } else {
            "setup-bright"
        };
        let stage = self.clone();
        let p = s.prefs.clone();
        let _task = tauri::async_runtime::spawn(async move {
            stage.perform(p, c).await;
            let pending = stage.hue.pending();
            stage.session.release_performance(pending.clone());
            let mut s = stage.inner.lock().unwrap();
            s.view.restored = matches!(pending, Ok(None));
            s.view.screen = "ended";
            s.view.failed_lamps = pending.ok().flatten().map_or_else(Vec::new, |r| r.pending);
            s.view.pending = s.view.failed_lamps.len();
            s.trouble.lost = false;
            s.trouble.model = false;
            s.trouble.waiting = None;
            s.trouble.excluded = 0;
            s.trouble.bridge =
                (!s.view.restored).then_some("戻せなかった灯があります。次回も復元を試みます");
            s.active = None;
        });
        #[cfg(test)]
        {
            s.task = Some(_task);
        }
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
            let mut sink =
                HueSink::new(self.hue.clone(), bridge_id.clone(), area_id.clone()).performance();
            let result = sink.prepare(&target, &self.op(&c, 10000)).await;
            let started = result.is_ok();
            match result {
                Ok(mut lamps) => {
                    lamps.sort_by(|a, b| a.id.cmp(&b.id));
                    {
                        let mut s = self.inner.lock().unwrap();
                        s.trouble.bridge = None;
                        s.trouble.excluded = sink.excluded;
                        s.view.setup.lamps =
                            crate::session::wire_area(&target, lamps.clone()).lamps;
                    }
                    self.play(&mut sink, &target, &lamps, &c, p.input.clone())
                        .await;
                }
                Err(e) => {
                    self.inner.lock().unwrap().trouble.bridge = Some(match e.kind {
                        PortErrorKind::AreaBusy => "ほかのアプリが配信中です。空くのを待っています",
                        PortErrorKind::AreaMissing => {
                            "エリアがありません。準備で選び直してください"
                        }
                        PortErrorKind::TrustChanged => {
                            "証明書が変わりました。準備で確認してください"
                        }
                        PortErrorKind::Authentication => "登録を確認してください",
                        _ => "照明に届きません。つなぎ直しています",
                    });
                }
            }
            if started || c.is_cancelled() {
                self.inner.lock().unwrap().view.screen = "ending";
            }
            let _ = sink
                .stop_restore(&self.op(&Cancellation::default(), 10000))
                .await;
            drop(sink);
            if started {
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
        let mut busy = false;
        while !c.is_cancelled() {
            {
                let mut s = self.inner.lock().unwrap();
                s.trouble.bridge = Some(if busy {
                    "ほかのアプリが配信中です。空くのを待っています"
                } else {
                    "照明に届きません。つなぎ直しています"
                });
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
            busy = false;
            match sink.recover(target, &self.op(c, 10000)).await {
                Ok(OutputRecovery::SameTarget) => {
                    self.inner.lock().unwrap().trouble.bridge = None;
                    return true;
                }
                Ok(OutputRecovery::TargetChanged) => return false,
                Ok(OutputRecovery::Occupied) => {
                    busy = true;
                }
                _ => {}
            }
        }
        false
    }
}
