use super::*;
use audio_capture::{monitor_all, DeviceKind as Kind};

fn input_for(device: &Device) -> Option<Input> {
    let device_id = Some(device.id.clone());
    let first = device.channels.first()?.index.clone();
    let last = device.channels.last()?.index.clone();
    let channels = Some([first, last]);
    Some(match device.kind {
        DeviceKind::Line => Input::Line {
            device_id,
            channels,
        },
        DeviceKind::Loopback => Input::Loopback {
            device_id,
            channels,
        },
    })
}

impl Stage {
    pub fn monitor(self: &Arc<Self>) {
        let stage = self.clone();
        #[cfg(feature = "isolated-desktop")]
        if super::fixture::enabled() {
            return super::fixture::meters(stage);
        }
        let epoch = self.inner.lock().unwrap().epoch;
        std::thread::spawn(move || loop {
            if stage.inner.lock().unwrap().epoch != epoch {
                return;
            }
            let mut opened = std::time::Instant::now();
            let mut scan = opened;
            let mut probes = monitor_all().unwrap_or_default();
            let mut devices = Vec::new();
            let mut rows = Vec::new();
            for (index, p) in probes.iter().enumerate() {
                for first in (0..p.device.channels.max(1)).step_by(2) {
                    let end = first.saturating_add(2).min(p.device.channels);
                    rows.push((index, first as usize..end as usize));
                    devices.push(Device {
                        id: p.device.id.clone(),
                        label: if p.device.channels > 2 {
                            format!("{}　{}–{}", p.device.name, first + 1, end)
                        } else {
                            p.device.name.clone()
                        },
                        kind: if matches!(p.device.kind, Kind::Loopback) {
                            DeviceKind::Loopback
                        } else {
                            DeviceKind::Line
                        },
                        is_default: p.device.is_default,
                        channels: (first..end)
                            .map(|n| DeviceChannelsItem {
                                index: n.into(),
                                label: format!("{}", n + 1),
                            })
                            .collect(),
                    });
                }
            }
            {
                let mut s = stage.inner.lock().unwrap();
                if s.epoch != epoch {
                    return;
                }
                s.view.setup.devices = devices;
                s.view.setup.signal_ms = 0;
                s.view.setup.measuring_ms = None;
                s.view.setup.meters.clear();
            }

            let mut noise = Vec::new();
            loop {
                std::thread::sleep(Duration::from_millis(50));
                if scan.elapsed() >= Duration::from_secs(2) {
                    let devices = audio_capture::list_devices();
                    if devices.iter().map(|d| (&d.id, d.channels)).ne(probes
                        .iter()
                        .filter(|p| p.device.channels > 0)
                        .map(|p| (&p.device.id, p.device.channels)))
                    {
                        break;
                    }
                    if opened.elapsed() >= Duration::from_secs(8) {
                        for probe in &mut probes {
                            probe.retry();
                        }
                        opened = std::time::Instant::now();
                    }
                    scan = std::time::Instant::now();
                }
                let mut s = stage.inner.lock().unwrap();
                if s.epoch != epoch || !matches!(s.view.screen, "setup-sound" | "setup-nosound") {
                    return;
                }
                let now = stage.clock.now_ms();
                let readings = probes.iter().map(|p| p.read().ok()).collect::<Vec<_>>();
                let meters: Vec<f32> = rows
                    .iter()
                    .map(|(index, range)| {
                        readings[*index]
                            .as_ref()
                            .and_then(|m| m.get(range.clone()))
                            .and_then(|pair| pair.iter().map(|x| x.rms_dbfs).reduce(f32::max))
                            .map(|db| if probes[*index].fresh() { db } else { -120. })
                            .unwrap_or(-150.)
                    })
                    .collect();
                s.observe(now, meters, |k| probes[rows[k].0].fresh(), &mut noise);
            }
        });
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    CheckUpdate,
    DownloadUpdate,
    CancelUpdate,
    Find,
    Pair(String),
    Registered(String),
    MigrateBridge(String),
    Areas,
    Lamps,
    Area(usize),
    Dark,
    RetryLamp,
    Omit(String),
    Place { id: String, x: f32 },
    Done,
    AllowStrobe(bool),
    Restore,
    Close,
    Sound,
    Bright,
    Select(usize),
    Noise,
    AcceptInput,
    Cap(u8),
    Low(bool),
    Ahead(u64),
    Confirm,
    Black,
    End,
    Start,
    Records,
    Diagnostics,
    ArchiveRestore { reset_lights: bool },
    RepairRegistry { confirmed: bool },
    EnableShortcut,
}
#[tauri::command]
pub fn stage_view(stage: tauri::State<'_, Arc<Stage>>) -> AppView {
    stage.view()
}
#[tauri::command]
pub async fn stage_action(
    stage: tauri::State<'_, Arc<Stage>>,
    app: tauri::AppHandle,
    store: tauri::State<'_, Mutex<crate::settings::Store>>,
    action: Action,
) -> Result<AppView, ()> {
    match action {
        Action::CheckUpdate => stage.check_update(app),
        Action::DownloadUpdate => stage.download_update(),
        Action::CancelUpdate => stage.inner.lock().unwrap().cancel_update(),
        Action::Close => {
            use tauri::Manager;
            app.get_webview_window("main")
                .ok_or(())?
                .close()
                .map_err(|_| ())?;
        }
        Action::EnableShortcut => {
            if cfg!(feature = "isolated-desktop") || stage.view().screen != "setup-bright" {
                return Err(());
            }
            let mut store = store.lock().unwrap();
            let state = store.state();
            let mut keyboard = state.settings.keyboard;
            if !keyboard
                .iter()
                .any(|b| b.scope == KeyboardBindingScope::Global)
            {
                keyboard.push(KeyboardBinding {
                    scope: KeyboardBindingScope::Global,
                    chord: "Ctrl+Shift+B".into(),
                    action: ShortcutAction::Action(ShortcutActionAction::Blackout),
                });
                store.save_keyboard(&keyboard).map_err(|_| ())?;
            }
            crate::platform::update_hotkey(&app, &keyboard);
        }
        _ => return operate(&stage, action).await,
    }
    Ok(stage.view())
}

pub(crate) async fn operate(stage: &Arc<Stage>, action: Action) -> Result<AppView, ()> {
    match action {
        Action::Restore => stage.retry_restore().await?,
        Action::ArchiveRestore { reset_lights } => stage.archive_restore(reset_lights)?,
        Action::RepairRegistry { confirmed } => {
            stage.reset_registration(confirmed, Recovery::Registry)?;
            stage.continue_setup();
        }
        Action::Diagnostics => stage.save_diagnostics()?,
        Action::Find | Action::Lamps | Action::Done | Action::Sound | Action::Bright => {
            stage.stop().await;
            if stage.active() || matches!(stage.view().screen, "error" | "ending" | "endfail") {
                return Err(());
            }
            match action {
                Action::Find => stage.find(),
                Action::Lamps => stage.areas(true),
                Action::Sound => {
                    {
                        let mut s = stage.inner.lock().unwrap();
                        s.page("setup-sound");
                        s.view.setup.signal_ms = 0;
                        s.view.setup.measuring_ms = None;
                        s.view.play = None;
                    }
                    stage.monitor()
                }
                Action::Bright => {
                    if !stage.preview(false) {
                        return Err(());
                    }
                }
                _ => stage.continue_setup(),
            }
        }
        Action::Pair(ip) => stage.pair(ip)?,
        Action::Registered(id) => stage.registered(id)?,
        Action::MigrateBridge(fingerprint) => stage.migrate_bridge(fingerprint).await?,
        Action::Areas
            if matches!(
                stage.view().screen,
                "setup-noarea" | "setup-pressed" | "setup-areas"
            ) =>
        {
            stage.areas(false)
        }
        Action::Area(i) => stage.choose_area(i, true)?,
        Action::Dark | Action::RetryLamp | Action::Omit(_) | Action::Place { .. } => {
            let finished = {
                let mut s = stage.inner.lock().unwrap();
                let id = s.view.setup.identifying.clone().ok_or(())?;
                if !s.preview || s.active.is_none() {
                    return Err(());
                }
                match action {
                    Action::Dark if s.view.screen == "setup-lamps" => {
                        s.frame.cancel();
                        s.page("setup-dark");
                        s.emitting = None;
                        false
                    }
                    Action::RetryLamp if s.view.screen == "setup-dark" => {
                        s.page("setup-lamps");
                        s.emitting = None;
                        false
                    }
                    Action::Omit(lamp)
                        if lamp == id
                            && s.view.screen == "setup-dark"
                            && s.prefs.setup.omitted.len() + 1 < s.view.setup.lamps.len() =>
                    {
                        s.prefs.setup.omitted.push(id);
                        s.next_lamp()
                    }
                    Action::Place { id: lamp, x }
                        if id == lamp
                            && (-1.0..=1.).contains(&x)
                            && !s.prefs.blackout
                            && s.view.screen == "setup-lamps"
                            && s.emitting.as_ref() == Some(&id)
                            && s.view.play.as_ref().is_some_and(|v| v.streaming) =>
                    {
                        s.prefs.setup.positions.insert(id, x);
                        s.next_lamp()
                    }
                    _ => return Err(()),
                }
            };
            let _ = stage.persist();
            if finished {
                stage.stop().await;
                if stage.view().restored {
                    stage.continue_setup();
                }
            }
        }
        Action::AllowStrobe(allowed) => {
            {
                let mut s = stage.inner.lock().unwrap();
                if s.view.screen != "setup-done" || s.prefs.low {
                    return Err(());
                }
                s.prefs.setup.strobe_allowed = allowed;
            }
            stage.persist()?;
        }
        Action::End => stage.stop().await,
        Action::Black => {
            if stage.begin_black(false) {
                let stage = stage.clone();
                // The frame is cancelled already. Keep disk waits off the IPC executor.
                let _ = tokio::task::spawn_blocking(move || stage.persist()).await;
            }
        }
        Action::Records => {
            let dir = stage.dir.join("performances");
            std::fs::create_dir_all(&dir).map_err(|_| ())?;
            #[cfg(windows)]
            std::process::Command::new("explorer.exe")
                .arg(dir)
                .spawn()
                .map_err(|_| ())?;
        }
        Action::Start => {
            if !matches!(stage.view().screen, "ended" | "setup-done") || !stage.start() {
                return Err(());
            }
        }
        _ => {
            let save = {
                let mut s = stage.inner.lock().unwrap();
                if s.invalid {
                    return Err(());
                }
                let sound = matches!(s.view.screen, "setup-sound" | "setup-nosound");
                let bright = s.view.screen == "setup-bright";
                let mut save = false;
                match action {
                    Action::Select(i) if sound => {
                        let device = s.view.setup.devices.get(i).ok_or(())?;
                        let label = device.label.clone();
                        s.prefs.input = input_for(device).ok_or(())?;
                        s.prefs.setup.input_label = label;
                        s.prefs.setup.audio = false;
                        s.prefs.setup.native = true;
                        s.prefs.noise_floor_db = None;
                        s.view.setup.signal_ms = 0;
                        s.view.setup.measuring_ms = None;
                    }
                    Action::Noise
                        if sound
                            && s.view.setup.measuring_ms.is_none()
                            && s.view
                                .setup
                                .devices
                                .iter()
                                .any(|d| input_for(d).as_ref() == Some(&s.prefs.input)) =>
                    {
                        s.view.setup.measuring_ms = Some(0)
                    }
                    Action::AcceptInput
                        if sound
                            && stage.clock.now_ms().saturating_sub(s.last_meter) <= 250
                            && s.view.setup.signal_ms >= 3000
                            && s.view.setup.measuring_ms.is_none() =>
                    {
                        s.prefs.setup.audio = true;
                        s.prefs.setup.native = true;
                        #[cfg(feature = "isolated-desktop")]
                        if super::fixture::enabled() {
                            s.prefs.input = Input::Synthetic {
                                fixture: "click".into(),
                            };
                        }
                        save = true;
                    }
                    Action::Cap(v) if bright && (10..=100).contains(&v) => s.prefs.cap = v,
                    Action::Low(v) if bright => {
                        s.prefs.low = v;
                        if v {
                            s.prefs.setup.strobe_allowed = false;
                        }
                    }
                    Action::Ahead(v) if v <= 500 => {
                        s.prefs.ahead_ms = v;
                        save = true
                    }
                    Action::Confirm
                        if bright
                            && s.prefs.ready()
                            && s.shown_cap == Some(s.prefs.cap)
                            && !s.prefs.blackout
                            && s.view.play.as_ref().is_some_and(|v| v.streaming) =>
                    {
                        s.prefs.confirmed = true;
                        save = true;
                    }
                    _ => return Err(()),
                }
                save
            };
            if save {
                let _ = stage.persist();
                if matches!(action, Action::Confirm) {
                    stage.stop().await;
                }
                if matches!(action, Action::AcceptInput)
                    || (matches!(action, Action::Confirm) && stage.view().restored)
                {
                    stage.continue_setup();
                }
            }
        }
    }
    Ok(stage.view())
}

#[test]
fn selected_meter_is_the_captured_channel_pair() {
    for indices in [vec![0u16], vec![0, 1], vec![4, 5]] {
        let d = Device {
            id: "test".into(),
            label: String::new(),
            kind: DeviceKind::Line,
            is_default: false,
            channels: indices
                .iter()
                .map(|&index| DeviceChannelsItem {
                    index: index.into(),
                    label: String::new(),
                })
                .collect(),
        };
        assert_eq!(
            crate::adapters::input_selection(input_for(&d).unwrap()),
            core_types::InputSelection::Line {
                device_id: Some("test".into()),
                channels: Some([indices[0], *indices.last().unwrap()])
            }
        );
    }
}

impl State {
    pub(super) fn observe(
        &mut self,
        now: u64,
        meters: Vec<f32>,
        fresh: impl FnOnce(usize) -> bool,
        noise: &mut Vec<f32>,
    ) {
        let selected = self
            .view
            .setup
            .devices
            .iter()
            .position(|d| input_for(d).as_ref() == Some(&self.prefs.input));
        let mut db = selected
            .and_then(|k| meters.get(k))
            .copied()
            .unwrap_or(-150.);
        let fresh = selected.is_some_and(fresh) && now.saturating_sub(self.last_meter) <= 250;
        if !fresh {
            db = -120.;
        }
        let dt = now.saturating_sub(self.last_meter).min(100);
        self.last_meter = now;
        self.view.screen = if meters.iter().any(|db| *db > -60.) {
            "setup-sound"
        } else {
            "setup-nosound"
        };

        let setup = &mut self.view.setup;
        setup.meters = meters;
        setup.signal_ms = if db > -60. { setup.signal_ms + dt } else { 0 };
        if let Some(t) = setup.measuring_ms {
            if t == 0 {
                noise.clear();
            }
            if db < -120. || !fresh {
                setup.measuring_ms = None;
                noise.clear();
            } else {
                noise.push(db);
                setup.measuring_ms = Some(t + dt);
                if t + dt >= 5000 {
                    noise.sort_by(f32::total_cmp);
                    setup.measuring_ms = None;
                    self.prefs.noise_floor_db = Some(noise[noise.len() / 2]);
                    noise.clear();
                }
            }
        } else {
            noise.clear()
        }
    }

    pub(super) fn next_lamp(&mut self) -> bool {
        self.frame.cancel();
        self.emitting = None;
        self.view.setup.identifying = self
            .view
            .setup
            .lamps
            .iter()
            .find(|l| {
                !self.prefs.setup.positions.contains_key(&l.id)
                    && !self.prefs.setup.omitted.contains(&l.id)
            })
            .map(|l| l.id.clone());
        let done = self.view.setup.identifying.is_none() && !self.prefs.setup.positions.is_empty();
        if done {
            if let Some(c) = &self.active {
                c.cancel();
            }
        }
        self.prefs.setup.lamps = done;
        self.view.screen = if done { "ending" } else { "setup-lamps" };
        done
    }
}

impl Stage {
    pub(crate) async fn retry_restore(&self) -> Result<(), ()> {
        {
            let mut s = self.inner.lock().unwrap();
            if s.active.is_some() || s.view.screen != "endfail" {
                return Err(());
            }
            s.page("ending");
        }
        let mut reason = "接続と電源を確かめて、もう一度戻してください";
        if let Ok(Some(old)) = self.hue.pending() {
            if let Err(error) = self
                .hue
                .retry(&old, &self.op(&Cancellation::default(), 10000))
                .await
            {
                reason = lifecycle::restore_reason(error.kind);
            }
        }
        let pending = self.hue.pending();
        let mut s = self.inner.lock().unwrap();
        s.view.restored = matches!(pending, Ok(None));
        s.trouble.bridge = (!s.view.restored).then_some(if self.hue.registry_unreadable() {
            "登録を読めません。保存先を確認してください"
        } else {
            reason
        });
        s.view.failed_lamps = pending.ok().flatten().map_or_else(Vec::new, |r| r.pending);
        s.view.pending = s.view.failed_lamps.len();
        s.view.screen = if s.view.restored { "ended" } else { "endfail" };
        Ok(())
    }
}

pub(super) enum Recovery {
    Registry,
    Restore,
}

impl Stage {
    pub(crate) fn archive_restore(self: &Arc<Self>, reset_lights: bool) -> Result<(), ()> {
        self.reset_registration(reset_lights, Recovery::Restore)?;
        self.continue_setup();
        Ok(())
    }

    pub(super) fn reset_registration(&self, confirmed: bool, recovery: Recovery) -> Result<(), ()> {
        let _write = self.writer.lock().unwrap();
        let mut s = self.inner.lock().unwrap();
        let eligible = match recovery {
            Recovery::Registry => {
                s.view.screen == "setup-find" && !s.invalid && self.hue.registry_unreadable()
            }
            Recovery::Restore => matches!(s.view.screen, "endfail" | "error"),
        };
        if !confirmed || s.active.is_some() || s.closing || !eligible {
            return Err(());
        }
        // Never resume automatically after the move, even if the process
        // exits between saving setup and moving the journal.
        let mut next = s.prefs.clone();
        next.setup.native = true;
        next.setup.bridge = None;
        next.setup.checked = false;
        next.setup.lamps = false;
        next.setup.strobe_allowed = false;
        next.setup.positions.clear();
        next.setup.omitted.clear();
        next.target = None;
        next.confirmed = false;
        let path = self.dir.join("performance.json");
        let mut rollback = None;
        let prepare = || {
            let before = match std::fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            next.save(&self.dir)?;
            rollback = Some(before);
            Ok(())
        };
        let result = match recovery {
            Recovery::Registry => self.hue.repair_registry(prepare),
            Recovery::Restore => self.hue.archive_restore(prepare),
        };
        if result.is_err() {
            let restored = match rollback {
                Some(Some(bytes)) => crate::settings::write_atomic(&path, &bytes),
                Some(None) => std::fs::remove_file(&path),
                None => Ok(()),
            };
            s.trouble.bridge = Some(if restored.is_err() {
                "準備の設定を元に戻せません。保存先を確認してください"
            } else if matches!(recovery, Recovery::Registry) && self.hue.registry_readable() {
                "登録を読めるようになりました。アプリを開き直してください"
            } else if self.hue.registry_unreadable() {
                "登録を退避できません。保存先を確認してください"
            } else {
                "記録を退避できません。保存先を確認してください"
            });
            return Err(());
        }
        s.trouble.bridge = None;
        s.invalid = false;
        s.prefs = next;
        s.view.pending = 0;
        s.view.failed_lamps.clear();
        s.view.play = None;
        s.view.setup = Default::default();
        s.page("setup-find");
        Ok(())
    }
}
