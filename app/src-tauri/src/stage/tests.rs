use super::*;
use core_types::sim::ManualClock;
use std::sync::atomic::{AtomicU64, Ordering};

fn location() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "stage-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}
#[test]
fn registration_selection_and_safety_migrate_once() {
    let dir = location();
    let mut old = crate::settings::defaults().settings;
    old.input = Input::Line {
        device_id: Some("fixture".into()),
        channels: Some([0.into(), 1.into()]),
    };
    old.target = Some(Target::Hue {
        bridge_id: "test".into(),
        area_id: "area".into(),
    });
    old.output.brightness_limit = crate::session::number(0.3);
    old.output.low_stimulation = true;
    let mut p = Preferences::load(&dir, &old).unwrap();
    assert!(p.ready() && !p.confirmed && p.low);
    assert_eq!(p.input, old.input);
    assert_eq!(p.target, old.target);
    assert_eq!((p.cap, p.ahead_ms), (100, 40));
    p.cap = 84;
    p.ahead_ms = 70;
    p.confirmed = true;
    p.low = false;
    p.blackout = true;
    p.noise_floor_db = Some(-54.);
    p.save(&dir).unwrap();
    let restored = Preferences::load(&dir, &old).unwrap();
    assert!(restored.confirmed && restored.blackout && !restored.low);
    assert_eq!(
        (restored.cap, restored.ahead_ms, restored.noise_floor_db),
        (84, 70, Some(-54.))
    );
    old.target = None;
    let changed = Preferences::load(&dir, &old).unwrap();
    assert!(!changed.ready() && !changed.confirmed && changed.blackout);
    std::fs::remove_file(dir.join("performance.json")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
#[test]
fn forced_blackout_cannot_release_even_after_debounce() {
    let dir = location();
    let old = crate::settings::defaults().settings;
    let clock = Arc::new(ManualClock::default());
    let service = Arc::new(Service::new(dir.clone(), clock.clone()));
    let make = || {
        Stage::new(
            clock.clone(),
            service.clone(),
            dir.clone(),
            PathBuf::new(),
            Session::new(clock.clone(), |_| {}),
            &old,
        )
    };
    let stage = make();
    stage.black(true);
    clock.advance(2000);
    stage.black(true);
    stage.black(false);
    assert!(stage.view().blackout && make().view().blackout);
    clock.advance(399);
    stage.black(false);
    assert!(stage.view().blackout);
    clock.advance(1);
    stage.black(false);
    assert!(!make().view().blackout);
    std::fs::remove_file(dir.join("performance.json")).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
#[test]
fn recovery_warning_priority_and_timing() {
    assert_eq!(
        (0..8)
            .map(|n| lifecycle::delay(n).as_secs())
            .collect::<Vec<_>>(),
        [1, 2, 4, 8, 15, 15, 15, 15]
    );
    let mut t = Trouble {
        waiting: Some(300),
        ..Default::default()
    };
    assert_eq!(t.choose(30299, false), None);
    assert_eq!(t.choose(30300, false), Some("音が小さすぎます"));
    t.excluded = 1;
    t.shortcut = true;
    assert!(t.choose(30300, false).unwrap().contains("消灯キー"));
    assert_eq!(t.choose(30300, true), Some("消灯中"));
    t.bridge = Some("照明に届きません");
    assert_eq!(t.choose(30300, true), t.bridge);
    t.bridge = None;
    t.shortcut = false;
    t.waiting = None;
    assert!(t.choose(30300, false).unwrap().contains("外して"));
    t.excluded = 0;
    assert!(t.choose(30300, false).is_none());
}
