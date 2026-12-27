use super::*;
use core_types::sim::ManualClock;
use std::sync::atomic::{AtomicU64, Ordering};

impl Stage {
    pub(crate) async fn exercise_toml_setup(self: &Arc<Self>, revoked: bool) {
        self.find();
        while self.view().setup.searching {
            time::sleep(Duration::from_millis(10)).await;
        }
        let b = self.view().setup.bridges[0].bridge.clone();
        self.registered(b.id.clone()).unwrap();
        while self.view().setup.searching {
            time::sleep(Duration::from_millis(10)).await;
        }
        let trust = self.view().setup.trust.unwrap();
        assert!(self.migrate_bridge("wrong".into()).await.is_err());
        assert!(self.view().setup.selected_bridge.is_none());
        self.registered(b.id.clone()).unwrap();
        while self.view().setup.searching {
            time::sleep(Duration::from_millis(10)).await;
        }
        self.migrate_bridge(trust.fingerprint_sha256).await.unwrap();
        if revoked {
            assert!(self.view().setup.selected_bridge.is_none());
            self.pair(b.ip).unwrap();
            while self.view().screen == "setup-press" {
                time::sleep(Duration::from_millis(10)).await;
            }
        }
        if revoked {
            assert_eq!(self.view().setup.selected_bridge.unwrap().id, b.id);
        }
    }
}

fn location() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "stage-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}
#[test]
fn legacy_performance_defaults_to_beat_and_persists_sound() {
    let dir = location();
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("performance.json");
    let old = crate::settings::defaults().settings;
    std::fs::write(
        &path,
        br#"{
            "input": {"kind":"line","device_id":null,"channels":null},
            "target":null,"cap":84,"low":true,"ahead_ms":70,
            "noise_floor_db":-54,"confirmed":false,"blackout":true
        }"#,
    )
    .unwrap();
    let mut prefs = Preferences::load(&dir, &old).unwrap();
    assert_eq!(prefs.cue, Cue::Beat);
    assert!(prefs.low && prefs.blackout);
    assert_eq!((prefs.cap, prefs.ahead_ms), (84, 70));
    prefs.cue = Cue::Sound;
    prefs.save(&dir).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["cue"], "sound");
    assert_eq!(Preferences::load(&dir, &old).unwrap().cue, Cue::Sound);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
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
    old.output.brightness_limit = crate::adapters::number(0.3);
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

#[test]
fn corrupt_preferences_and_failed_release_stay_black_until_saved() {
    let dir = location();
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("performance.json");
    std::fs::write(&file, b"{").unwrap();
    let clock = Arc::new(ManualClock::default());
    let make = || {
        Stage::new(
            clock.clone(),
            Arc::new(Service::new(dir.clone(), clock.clone())),
            dir.clone(),
            PathBuf::new(),
            &crate::settings::defaults().settings,
        )
    };
    let stage = make();
    assert_eq!(stage.view().screen, "setup-sound");
    assert!(stage.view().blackout);
    assert!(!stage.start());
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    clock.advance(500);
    stage.black(false);
    assert!(stage.view().blackout && stage.view().trouble.is_some());
    std::fs::remove_dir(&file).unwrap();
    assert!(make().view().blackout);
    clock.advance(500);
    stage.black(false);
    assert!(!stage.view().blackout && !make().view().blackout);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn installed_stage_three_registration_is_unchanged_and_skips_setup() {
    let dir = location();
    std::fs::create_dir_all(&dir).unwrap();
    let mut old = crate::settings::defaults().settings;
    old.target = Some(Target::Hue {
        bridge_id: "fixture".into(),
        area_id: "test".into(),
    });
    let input = Input::Line {
        device_id: Some("fixture".into()),
        channels: Some([2.into(), 3.into()]),
    };
    let before = serde_json::json!({"target":old.target,"input":input,"cap":76,"low":false,"ahead_ms":80,"confirmed":true,"blackout":true,"noise_floor_db":-58});
    let file = dir.join("performance.json");
    std::fs::write(&file, serde_json::to_vec(&before).unwrap()).unwrap();
    let after = Preferences::load(&dir, &old).unwrap();
    assert!(after.ready() && after.confirmed && after.blackout && !after.setup.strobe_allowed);
    assert_eq!(after.input, input);
    assert_eq!(after.target, old.target);
    assert_eq!((after.cap, after.ahead_ms), (76, 80));
    assert_eq!(
        std::fs::read(&file).unwrap(),
        serde_json::to_vec(&before).unwrap()
    );
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn a_removed_or_stale_input_must_qualify_again() {
    let dir = location();
    let clock = Arc::new(ManualClock::default());
    let mut old = crate::settings::defaults().settings;
    old.input = Input::Line {
        device_id: Some("selected".into()),
        channels: Some([0.into(), 0.into()]),
    };
    let stage = Stage::new(
        clock.clone(),
        Arc::new(Service::new(dir.clone(), clock.clone())),
        dir,
        PathBuf::new(),
        &old,
    );
    let row = |id: &str| Device {
        id: id.into(),
        label: id.into(),
        kind: DeviceKind::Line,
        is_default: false,
        channels: vec![DeviceChannelsItem {
            index: 0.into(),
            label: String::new(),
        }],
    };
    let mut s = stage.inner.lock().unwrap();
    let mut noise = Vec::new();
    s.view.setup.devices = vec![row("other"), row("selected")];
    for i in 1..=60 {
        s.observe(i * 50, vec![-20., -120.], |_| true, &mut noise);
    }
    assert_eq!(s.view.setup.signal_ms, 0);
    for i in 61..=119 {
        s.observe(i * 50, vec![-120., -20.], |_| true, &mut noise);
    }
    assert_eq!(s.view.setup.signal_ms, 2950);
    s.observe(6000, vec![-120., -20.], |_| false, &mut noise);
    assert_eq!(s.view.setup.signal_ms, 0);
    s.view.setup.devices.pop();
    s.observe(6050, vec![-20.], |_| true, &mut noise);
    assert_eq!(s.view.setup.signal_ms, 0);
    s.view.setup.devices.insert(0, row("selected"));
    for i in 122..=181 {
        s.observe(i * 50, vec![-20., -120.], |_| true, &mut noise);
    }
    assert_eq!(s.view.setup.signal_ms, 3000);
    s.view.setup.measuring_ms = Some(0);
    for i in 182..=281 {
        s.observe(i * 50, vec![-73., -20.], |_| true, &mut noise);
    }
    assert_eq!(s.prefs.noise_floor_db, Some(-73.));
    assert_eq!(s.view.setup.signal_ms, 0);
    assert!(!s.prefs.setup.audio);
}

#[test]
fn incomplete_steps_never_reserve_a_performance() {
    let dir = location();
    let clock = Arc::new(ManualClock::default());
    let stage = Stage::new(
        clock.clone(),
        Arc::new(Service::new(dir.clone(), clock.clone())),
        dir,
        PathBuf::new(),
        &crate::settings::defaults().settings,
    );
    for missing in 0..4 {
        {
            let mut s = stage.inner.lock().unwrap();
            s.prefs.input = Input::Synthetic {
                fixture: "test".into(),
            };
            s.prefs.target = Some(Target::Hue {
                bridge_id: "fixture".into(),
                area_id: "test".into(),
            });
            s.prefs.setup.audio = missing != 0;
            s.prefs.setup.checked = missing != 1;
            s.prefs.setup.lamps = missing != 2;
            s.prefs.confirmed = missing != 3;
        }
        assert!(!stage.start());
        assert!(!stage.active());
    }
    stage.inner.lock().unwrap().prefs.confirmed = true;
    assert!(!stage.begin_close());
    assert!(!stage.preview(true));
    assert!(!stage.preview(false));
    assert!(!stage.start());
}

#[test]
fn damaged_registration_returns_to_bridge_setup() {
    let dir = location();
    std::fs::create_dir_all(&dir).unwrap();
    let registry = dir.join("bridges-v1.json");
    std::fs::write(&registry, b"{broken").unwrap();
    let mut old = crate::settings::defaults().settings;
    old.target = Some(Target::Hue {
        bridge_id: "fixture".into(),
        area_id: "area".into(),
    });
    old.input = Input::Synthetic {
        fixture: "pulse".into(),
    };
    let mut p = Preferences::load(&dir, &old).unwrap();
    p.confirmed = true;
    p.save(&dir).unwrap();
    let clock = Arc::new(ManualClock::default());
    let stage = Stage::new(
        clock.clone(),
        Arc::new(Service::new(dir.clone(), clock)),
        dir.clone(),
        PathBuf::new(),
        &old,
    );
    stage.continue_setup();
    assert!(!stage.start());
    assert_eq!(stage.view().screen, "setup-find");
    assert!(stage.view().trouble.unwrap().contains("登録を読めません"));
    let path = dir.join("performance.json");
    let before = std::fs::read(&path).unwrap();
    stage.black(true);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let after = Preferences::load(&dir, &old).unwrap();
    assert!(after.confirmed && after.ready() && after.blackout);
    assert_eq!(std::fs::read(registry).unwrap(), b"{broken");
    std::fs::remove_dir_all(dir).unwrap();
}

impl Stage {
    pub fn fixture_preview(self: &Arc<Self>, identify: bool) -> bool {
        self.preview(identify)
    }

    pub fn fixture_positions(&self, ids: &[&str]) {
        let mut s = self.inner.lock().unwrap();
        s.prefs.setup.native = true;
        s.prefs.setup.positions = ids.iter().map(|id| (id.to_string(), 0.)).collect();
    }
}

impl Stage {
    pub(crate) fn pause_view(&self) {
        let _view = self.inner.lock().unwrap();
        std::thread::sleep(Duration::from_millis(1500));
    }
}
