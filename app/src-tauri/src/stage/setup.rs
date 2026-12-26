use super::*;
use audio_capture::{monitor_all, DeviceKind as Kind};

impl Stage {
    pub fn monitor(self: &Arc<Self>) {
        let stage = self.clone();
        #[cfg(feature = "isolated-desktop")]
        if super::fixture::enabled() {
            return super::fixture::meters(stage);
        }
        std::thread::spawn(move || {
            let probes = monitor_all().unwrap_or_default();
            let devices = probes
                .iter()
                .map(|p| Device {
                    id: p.device.id.clone(),
                    label: p.device.name.clone(),
                    kind: if matches!(p.device.kind, Kind::Loopback) {
                        DeviceKind::Loopback
                    } else {
                        DeviceKind::Line
                    },
                    is_default: p.device.is_default,
                    channels: (0..p.device.channels)
                        .map(|n| DeviceChannelsItem {
                            index: n.into(),
                            label: format!("{}", n + 1),
                        })
                        .collect(),
                })
                .collect();
            stage.inner.lock().unwrap().view.setup.devices = devices;
            let mut last = stage.clock.now_ms();
            let mut noise = Vec::new();
            loop {
                std::thread::sleep(Duration::from_millis(50));
                let mut s = stage.inner.lock().unwrap();
                if !matches!(s.view.screen, "setup-sound" | "setup-nosound") {
                    break;
                }
                let now = stage.clock.now_ms();
                let meters: Vec<f32> = probes
                    .iter()
                    .map(|p| {
                        p.read()
                            .map(|m| m.iter().map(|x| x.rms_dbfs).fold(-120., f32::max))
                            .unwrap_or(-150.)
                    })
                    .collect();
                let selected = match &s.prefs.input {
                    Input::Loopback { device_id, .. } | Input::Line { device_id, .. } => probes
                        .iter()
                        .position(|p| Some(&p.device.id) == device_id.as_ref()),
                    _ => None,
                };
                let db = selected
                    .and_then(|k| meters.get(k))
                    .copied()
                    .unwrap_or(-150.);
                s.view.screen = if meters.iter().any(|db| *db > -60.) {
                    "setup-sound"
                } else {
                    "setup-nosound"
                };
                let dt = now.saturating_sub(last).min(100);
                last = now;
                let setup = &mut s.view.setup;
                setup.meters = meters;
                setup.signal_ms = if db > -60. { setup.signal_ms + dt } else { 0 };
                if let Some(t) = setup.measuring_ms {
                    if db < -120. {
                        setup.measuring_ms = None;
                        noise.clear();
                    } else {
                        noise.push(db);
                        setup.measuring_ms = Some(t + dt);
                        if t + dt >= 5000 {
                            noise.sort_by(f32::total_cmp);
                            setup.measuring_ms = None;
                            s.prefs.noise_floor_db = Some(noise[noise.len() / 2]);
                            noise.clear();
                        }
                    }
                } else {
                    noise.clear()
                }
            }
        });
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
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
    Legacy,
    Records,
}
#[tauri::command]
pub fn stage_view(stage: tauri::State<'_, Arc<Stage>>) -> AppView {
    stage.view()
}
#[tauri::command]
pub async fn stage_action(
    stage: tauri::State<'_, Arc<Stage>>,
    action: Action,
) -> Result<AppView, ()> {
    match action {
        Action::End => stage.stop().await,
        Action::Bright => {
            {
                let mut s = stage.inner.lock().unwrap();
                if s.active.is_some() || s.invalid || s.view.screen != "ended" {
                    return Err(());
                }
                s.prefs.confirmed = false;
            }
            if !stage.start() {
                return Err(());
            }
        }
        Action::Black => stage.black(false),
        Action::Records => {
            let dir = stage.dir.join("performances");
            std::fs::create_dir_all(&dir).map_err(|_| ())?;
            #[cfg(windows)]
            std::process::Command::new("explorer.exe")
                .arg(dir)
                .spawn()
                .map_err(|_| ())?;
        }
        Action::Legacy | Action::Sound => {
            stage.stop().await;
            let sound = matches!(action, Action::Sound);
            if !sound && stage.view().blackout {
                let _ = stage.session.blackout(BlackoutArgs {
                    enabled: true,
                    session_id: None,
                });
            }
            {
                let mut s = stage.inner.lock().unwrap();
                s.view.screen = if sound { "setup-sound" } else { "legacy" };
                s.view.setup.signal_ms = 0;
                s.view.play = None;
            }
            if sound {
                stage.monitor()
            }
        }
        Action::Start => {
            if stage.view().screen != "ended" || !stage.start() {
                return Err(());
            }
        }
        _ => {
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
                    let device_id = Some(device.id.clone());
                    s.prefs.input = match device.kind {
                        DeviceKind::Line => Input::Line {
                            device_id,
                            channels: None,
                        },
                        DeviceKind::Loopback => Input::Loopback {
                            device_id,
                            channels: None,
                        },
                    };
                    s.prefs.noise_floor_db = None;
                    s.view.setup.signal_ms = 0;
                    s.view.setup.measuring_ms = None;
                }
                Action::Noise if sound && s.view.setup.measuring_ms.is_none() => {
                    s.view.setup.measuring_ms = Some(0)
                }
                Action::AcceptInput
                    if sound
                        && s.view.setup.signal_ms >= 3000
                        && s.view.setup.measuring_ms.is_none() =>
                {
                    s.prefs.confirmed = false;
                    save = true;
                }
                Action::Cap(v) if bright && (10..=100).contains(&v) => s.prefs.cap = v,
                Action::Low(v) if bright => s.prefs.low = v,
                Action::Ahead(v) if v <= 500 => {
                    s.prefs.ahead_ms = v;
                    save = true
                }
                Action::Confirm
                    if bright
                        && !s.prefs.blackout
                        && s.view.play.as_ref().is_some_and(|v| v.streaming) =>
                {
                    s.prefs.confirmed = true;
                    save = true;
                }
                _ => return Err(()),
            }
            if save {
                drop(s);
                if stage.persist().is_err() {
                    stage.inner.lock().unwrap().prefs.confirmed = false;
                    return Err(());
                }
                let mut s = stage.inner.lock().unwrap();
                if matches!(action, Action::Confirm) && s.view.screen == "setup-bright" {
                    s.view.screen = "play";
                }
                if matches!(action, Action::AcceptInput) {
                    s.view.screen = if s.prefs.ready() {
                        "setup-bright"
                    } else {
                        "legacy"
                    };
                    let start = s.prefs.ready();
                    drop(s);
                    if start {
                        stage.start();
                    }
                }
            }
        }
    }
    Ok(stage.view())
}
