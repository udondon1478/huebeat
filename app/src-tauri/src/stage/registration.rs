use super::*;
use view::BridgeProblem as Problem;

#[test]
fn registration_failures_are_distinct() {
    let classify = |code, message: &str| {
        problem(Fault {
            code,
            message: message.into(),
            source: FaultSource::Hue,
            retryable: true,
            lamp_ids: vec![],
        })
    };
    use FaultCode::*;
    assert!(matches!(
        classify(LinkButton, "101"),
        Problem::ButtonNotPressed
    ));
    assert!(matches!(
        classify(BridgeUnavailable, "HTTP 404"),
        Problem::Unsupported(404)
    ));
    assert!(matches!(
        classify(Authentication, "HTTP 403"),
        Problem::KeyRejected
    ));
    assert!(matches!(
        classify(BridgeUnavailable, "時間切れ"),
        Problem::Timeout
    ));
    assert!(matches!(
        classify(BridgeUnavailable, "通信断"),
        Problem::Unreachable
    ));
}

fn problem(e: Fault) -> Problem {
    match e.code {
        FaultCode::LinkButton => Problem::ButtonNotPressed,
        FaultCode::Authentication => Problem::KeyRejected,
        FaultCode::TrustChanged | FaultCode::TrustRequired => Problem::CertificateChanged,
        FaultCode::AreaMissing => Problem::LampUnmapped,
        FaultCode::AreaBusy => Problem::AreaBusy,
        FaultCode::SaveFailed | FaultCode::SettingsCorrupt => Problem::SaveFailed,
        FaultCode::RestorePending => Problem::StreamFailed("復元".into()),
        _ if e.message.contains("時間切れ") => Problem::Timeout,
        _ => {
            if let Some((_, code)) = e.message.split_once("HTTP ") {
                if let Some(n) = code.get(..3).and_then(|v| v.parse().ok()) {
                    return if matches!(n, 401 | 403) {
                        Problem::KeyRejected
                    } else {
                        Problem::Unsupported(n)
                    };
                }
            }
            if e.message.contains("識別子") {
                Problem::Identity
            } else {
                Problem::Unreachable
            }
        }
    }
}
impl State {
    pub(super) fn page(&mut self, screen: &'static str) -> u64 {
        self.cancel_update();
        self.epoch += 1;
        self.view.screen = screen;
        self.view.setup.problem = None;
        self.view.setup.trust = None;
        self.view.setup.searching = false;
        self.trouble.bridge = None;
        self.trouble.lost = false;
        self.epoch
    }
}
impl Stage {
    pub fn continue_setup(self: &Arc<Self>) {
        let page = {
            let mut s = self.inner.lock().unwrap();
            let page = s.prefs.next();
            s.page(page);
            page
        };
        match page {
            "setup-sound" => self.monitor(),
            "setup-find" => self.find(),
            "setup-noarea" => self.areas(false),
            "setup-bright" => {
                self.preview(false);
            }
            _ => {}
        }
    }
    pub(super) fn find(self: &Arc<Self>) {
        let epoch = {
            let mut s = self.inner.lock().unwrap();
            s.page("setup-find");
            s.view.setup.searching = true;
            s.view.setup.discoveries.clear();
            s.view.setup.bridges = match self.hue.list() {
                Ok(bridges) => bridges,
                Err(_) => {
                    s.view.setup.searching = false;
                    s.trouble.bridge = Some("登録を読めません。保存先を確認してください");
                    return;
                }
            };
            s.epoch
        };
        let stage = self.clone();
        tauri::async_runtime::spawn(async move {
            let result = stage.hue.discover().await;
            let mut s = stage.inner.lock().unwrap();
            if s.epoch != epoch {
                return;
            }
            s.view.setup.searching = false;
            match result {
                Ok(list) => s.view.setup.discoveries = list,
                Err(e) => s.view.setup.problem = Some(problem(e)),
            }
        });
    }
    fn fail(&self, epoch: u64, p: Problem) {
        let mut s = self.inner.lock().unwrap();
        if s.epoch == epoch {
            if s.view.screen == "setup-press" {
                s.page("setup-find");
            }
            s.view.setup.searching = false;
            s.view.setup.problem = Some(p);
        }
    }
    pub(super) fn pair(self: &Arc<Self>, ip: String) -> Result<(), ()> {
        let (epoch, replace) = {
            let mut s = self.inner.lock().unwrap();
            if !matches!(s.view.screen, "setup-find" | "setup-timeout")
                || !s.view.setup.discoveries.iter().any(|d| d.ip == ip)
            {
                return Err(());
            }
            s.page("setup-press");
            s.view.setup.pairing_seconds = 180;
            s.view.setup.paired = false;
            // The user chose the discovered "register again" row. The
            // service still verifies the probe, ID and physical button.
            let replace = s
                .view
                .setup
                .bridges
                .iter()
                .find(|b| b.health == BridgeHealth::Legacy && b.bridge.ip == ip)
                .map(|b| b.bridge.id.clone());
            (s.epoch, replace)
        };
        let stage = self.clone();
        tauri::async_runtime::spawn(async move {
            let start = time::Instant::now();
            let mut approved = None;
            let mut tick = time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                {
                    let mut s = stage.inner.lock().unwrap();
                    if s.epoch != epoch {
                        return;
                    }
                    let left = 180u64.saturating_sub(start.elapsed().as_secs());
                    s.view.setup.pairing_seconds = left as u16;
                    if left == 0 {
                        s.page("setup-timeout");
                        return;
                    }
                }
                if approved.is_none() {
                    match stage.hue.probe(&ip).await {
                        Ok(trust) => approved = Some(trust),
                        Err(e) if transient(&e) => continue,
                        Err(e) => return stage.fail(epoch, problem(e)),
                    }
                }
                let trust = approved.as_ref().unwrap();
                match stage
                    .hue
                    .pair(
                        &trust.probe_id,
                        &trust.fingerprint_sha256,
                        replace.as_deref(),
                    )
                    .await
                {
                    Ok(b) => {
                        {
                            let mut s = stage.inner.lock().unwrap();
                            if s.epoch != epoch {
                                return;
                            }
                            select_bridge(&mut s, b);
                            s.page("setup-pressed");
                        }
                        let _ = stage.persist();
                        time::sleep(Duration::from_secs(3)).await;
                        if stage.inner.lock().unwrap().epoch == epoch + 1 {
                            stage.areas(false);
                        }
                        return;
                    }
                    Err(e) if e.code == FaultCode::LinkButton => {}
                    Err(e) if transient(&e) => {}
                    Err(e) => return stage.fail(epoch, problem(e)),
                }
            }
        });
        Ok(())
    }
    pub(super) fn registered(self: &Arc<Self>, id: String) -> Result<(), ()> {
        {
            let mut s = self.inner.lock().unwrap();
            if s.view.screen != "setup-find" {
                return Err(());
            }
            let saved = s
                .view
                .setup
                .bridges
                .iter()
                .find(|v| v.bridge.id == id)
                .ok_or(())?;
            let b = saved.bridge.clone();
            if saved.health == BridgeHealth::Legacy {
                let epoch = s.page("setup-find");
                s.view.setup.searching = true;
                let stage = self.clone();
                tauri::async_runtime::spawn(async move {
                    let result = stage.hue.probe(&b.ip).await;
                    let mut s = stage.inner.lock().unwrap();
                    if s.epoch == epoch {
                        s.view.setup.searching = false;
                        match result {
                            Ok(trust) => s.view.setup.trust = Some(trust),
                            Err(e) => s.view.setup.problem = Some(problem(e)),
                        }
                    }
                });
                return Ok(());
            }
            select_bridge(&mut s, b);
        }
        let _ = self.persist();
        self.areas(false);
        Ok(())
    }
    pub(super) async fn migrate_bridge(self: &Arc<Self>, fingerprint: String) -> Result<(), ()> {
        let (id, trust, epoch) = {
            let mut s = self.inner.lock().unwrap();
            let trust = s.view.setup.trust.take().ok_or(())?;
            if s.view.screen != "setup-find" || trust.fingerprint_sha256 != fingerprint {
                return Err(());
            }
            let id = s
                .view
                .setup
                .bridges
                .iter()
                .find(|b| b.health == BridgeHealth::Legacy && b.bridge.ip == trust.ip)
                .ok_or(())?
                .bridge
                .id
                .clone();
            s.view.setup.searching = true;
            (id, trust, s.epoch)
        };
        let result = self.hue.confirm(&id, &trust.probe_id, &fingerprint).await;
        {
            let mut s = self.inner.lock().unwrap();
            if s.epoch != epoch {
                return Err(());
            }
            s.view.setup.searching = false;
            match result {
                Ok(b) => select_bridge(&mut s, b),
                Err(e) => {
                    s.view.setup.problem = Some(problem(e));
                    return Ok(());
                }
            }
        }
        self.persist().map_err(|_| ())?;
        self.areas(false);
        Ok(())
    }
    pub(super) fn areas(self: &Arc<Self>, redo: bool) {
        let (epoch, id) = {
            let mut s = self.inner.lock().unwrap();
            let Some(id) = s.prefs.setup.bridge.clone() else {
                return;
            };
            s.page("setup-noarea");
            s.view.setup.areas.clear();
            s.view.setup.searching = true;
            (s.epoch, id)
        };
        let stage = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let result = async {
                    let checked = stage.hue.check(&id).await.map_err(problem)?;
                    match checked.health {
                        BridgeHealth::Reachable => {}
                        BridgeHealth::TrustChanged => return Err(Problem::CertificateChanged),
                        _ => return Err(Problem::Unreachable),
                    }
                    stage.hue.areas(&id).await.map_err(problem)
                }
                .await;
                {
                    let mut s = stage.inner.lock().unwrap();
                    if s.epoch != epoch {
                        return;
                    }
                    let areas = match result {
                        Ok(v) => v,
                        Err(p) => {
                            s.view.setup.problem = Some(p);
                            s.view.setup.searching = false;
                            return;
                        }
                    };
                    let first_read = !s.prefs.setup.checked;
                    s.prefs.setup.checked = true;
                    s.view.setup.searching = false;
                    s.view.setup.areas = areas;
                    if !s.view.setup.areas.is_empty() {
                        s.view.setup.problem = None;
                        let saved = match &s.prefs.target {
                            Some(Target::Hue { area_id, .. }) => Some(area_id),
                            _ => None,
                        };
                        let index = saved
                            .and_then(|id| s.view.setup.areas.iter().position(|a| a.id == *id));
                        let missing = saved.is_some() && index.is_none();
                        if missing {
                            s.view.setup.problem = Some(Problem::AreaGone);
                        }
                        let auto =
                            !redo && !missing && (index.is_some() || s.view.setup.areas.len() == 1);
                        s.view.screen = "setup-areas";
                        drop(s);
                        if auto {
                            let _ = stage.choose_area(index.unwrap_or(0), false);
                        }
                        return;
                    }
                    let changed = first_read || s.prefs.setup.lamps;
                    s.prefs.setup.lamps = false;
                    s.view.setup.problem = Some(Problem::NoArea);
                    drop(s);
                    if changed {
                        let _ = stage.persist();
                    }
                }
                time::sleep(Duration::from_secs(5)).await;
                if stage.inner.lock().unwrap().epoch != epoch {
                    return;
                }
            }
        });
    }
    pub(super) fn choose_area(self: &Arc<Self>, index: usize, redo: bool) -> Result<(), ()> {
        let next = {
            let mut s = self.inner.lock().unwrap();
            if s.view.screen != "setup-areas" || s.active.is_some() {
                return Err(());
            }
            let a = s.view.setup.areas.get(index).ok_or(())?.clone();
            if a.availability == AreaAvailability::Busy {
                s.view.setup.problem = Some(Problem::AreaBusy);
                return Ok(());
            }
            let target = Some(Target::Hue {
                bridge_id: s.prefs.setup.bridge.clone().ok_or(())?,
                area_id: a.id,
            });
            if target != s.prefs.target {
                s.prefs.confirmed = false;
            }
            if target != s.prefs.target || redo {
                s.prefs.setup.positions.clear();
                s.prefs.setup.omitted.clear();
                s.prefs.setup.lamps = false;
            }
            s.prefs.setup.native = true;
            s.prefs.target = target;
            s.view.setup.lamps = a.lamps;
            let next = s.prefs.next();
            s.page(next);
            next
        };
        let _ = self.persist();
        if next == "setup-noarea" {
            self.preview(true);
        } else {
            self.continue_setup();
        }
        Ok(())
    }
}
fn transient(e: &Fault) -> bool {
    e.code == FaultCode::BridgeUnavailable
        && matches!(problem(e.clone()), Problem::Timeout | Problem::Unreachable)
}

fn select_bridge(s: &mut State, b: Bridge) {
    if s.prefs.setup.bridge.as_ref() != Some(&b.id) {
        s.prefs.confirmed = false;
        s.prefs.target = None;
        s.prefs.setup.lamps = false;
        s.prefs.setup.positions.clear();
        s.prefs.setup.omitted.clear();
    }
    s.prefs.setup.native = true;
    s.prefs.setup.checked = false;
    s.prefs.setup.bridge = Some(b.id.clone());
    s.view.setup.selected_bridge = Some(b);
    s.view.setup.paired = true;
}
