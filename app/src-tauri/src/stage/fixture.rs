//! Test-only desktop source. Never fall back to live endpoints.
use super::*;
pub fn enabled() -> bool {
    std::env::var_os("HUEBEAT_STAGE_FIXTURE").is_some()
}
pub async fn connect(service: &Service) -> Result<PublicSettings, Fault> {
    if std::env::var_os("HUEBEAT_EMPTY_SETUP").is_some() {
        return Ok(crate::settings::defaults().settings);
    }
    let trust = service
        .probe(&std::net::Ipv4Addr::LOCALHOST.to_string())
        .await?;
    let pair = || service.pair(&trust.probe_id, &trust.fingerprint_sha256, None);
    let bridge = match pair().await {
        Err(e) if e.code == FaultCode::LinkButton => pair().await?,
        other => other?,
    };
    let area = service
        .areas(&bridge.id)
        .await?
        .into_iter()
        .find(|a| !a.lamps.is_empty())
        .expect("loopback area");
    let mut old = crate::settings::defaults().settings;
    old.target = Some(Target::Hue {
        bridge_id: bridge.id,
        area_id: area.id,
    });
    old.input = Input::Synthetic {
        fixture: "click".into(),
    };
    if std::env::var_os("HUEBEAT_TEST_KEY_OFF").is_none() {
        old.keyboard.push(KeyboardBinding {
            action: ShortcutAction::Action(ShortcutActionAction::Blackout),
            scope: KeyboardBindingScope::Global,
            chord: "Ctrl+Shift+B".into(),
        });
    }
    Ok(old)
}
pub fn meters(stage: Arc<Stage>) {
    std::thread::spawn(move || {
        let start = stage.clock.now_ms();
        let mut noise = Vec::new();
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let mut s = stage.inner.lock().unwrap();
            if !matches!(s.view.screen, "setup-sound" | "setup-nosound") {
                return;
            }
            let t = stage.clock.now_ms() - start;
            let signal = t > 3000;
            s.view.screen = if signal {
                "setup-sound"
            } else {
                "setup-nosound"
            };
            s.view.setup.devices = (0..4)
                .map(|i| Device {
                    id: format!("test{i}"),
                    label: format!("入力 {}", i + 1),
                    channels: vec![DeviceChannelsItem {
                        index: 0.into(),
                        label: "1".into(),
                    }],
                    kind: DeviceKind::Line,
                    is_default: false,
                })
                .collect();
            let samples = (0..960)
                .map(|i| {
                    if signal {
                        ((i as f32) * 0.03).sin() * 0.15
                    } else {
                        0.
                    }
                })
                .collect::<Vec<_>>();
            let db = 10.
                * (samples.iter().map(|x| x * x).sum::<f32>() / 960.)
                    .max(1e-12)
                    .log10();
            let signal = if s.view.setup.measuring_ms.is_some() {
                -85.
            } else {
                db
            };
            s.observe(
                stage.clock.now_ms(),
                vec![signal, -120., -120., -120.],
                |_| true,
                &mut noise,
            );
        }
    });
}
