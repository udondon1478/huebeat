use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn toml_setup_with_valid_or_revoked_key() {
    for revoked in [false, true] {
        let f = Fixture::new().await;
        let mut config = crate::config::AppConfig::default();
        config.bridge = Some(hue_client::PairedBridge {
            ip: f.endpoint.ip().to_string(),
            app_key: if revoked { "revoked-key" } else { APP_KEY }.into(),
            client_key: CLIENT_KEY.into(),
        });
        fs::write(
            crate::config::config_path(&f.dir),
            toml::to_string(&config).unwrap(),
        )
        .unwrap();
        let stage = crate::stage::Stage::new(
            f.clock.clone(),
            f.service.clone(),
            f.dir.clone(),
            PathBuf::new(),
            &crate::settings::defaults().settings,
        );
        timeout(Duration::from_secs(5), stage.exercise_toml_setup(revoked))
            .await
            .unwrap();
        let selected = stage.view().setup.selected_bridge.unwrap();
        if !revoked {
            assert_eq!(selected.id, format!("hue-{BRIDGE_ID}"));
        }
        assert_eq!(f.service.list().unwrap()[0].bridge.id, selected.id);
        assert_eq!(
            f.service.check(&selected.id).await.unwrap().health,
            BridgeHealth::Reachable
        );
        assert!(f.service.registry_path().exists());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installed_registration_survives_stage_five_upgrade() {
    let f = Fixture::new().await;
    let id = f.register_legacy().await;
    let mut old = crate::settings::defaults().settings;
    old.target = Some(Target::Hue {
        bridge_id: id.clone(),
        area_id: AREA.into(),
    });
    let path = f.dir.join("performance.json");
    let before = json!({"input":Input::Synthetic{fixture:"pulse".into()},"target":old.target,
        "cap":67,"low":false,"ahead_ms":60,"noise_floor_db":null,"confirmed":true,"blackout":false});
    fs::write(&path, serde_json::to_vec(&before).unwrap()).unwrap();
    let registry = f.dir.join("bridges-v1.json");
    let saved = fs::read(&registry).unwrap();
    let mut service = Service::new(f.dir.clone(), f.clock.clone());
    service.fixture_keys = f.service.fixture_keys.clone();
    service.dtls_port = f.service.dtls_port;
    let stage = crate::stage::Stage::new(
        f.clock.clone(),
        Arc::new(service),
        f.dir.clone(),
        PathBuf::new(),
        &old,
    );
    let v = stage.view();
    assert_eq!(v.screen, "resume");
    assert_eq!(v.setup.complete, [true; 4]);
    assert_eq!(v.setup.selected_bridge.unwrap().id, id);
    assert_eq!(v.setup.target, old.target);
    assert_eq!(v.setup.cap, 67);
    assert_eq!(
        v.setup.input,
        Some(Input::Synthetic {
            fixture: "pulse".into()
        })
    );
    assert!(stage.start());
    f.frame_after(0, Some(false)).await;
    stage.stop().await;
    assert!(stage.view().restored);
    assert_eq!(saved, fs::read(registry).unwrap());
    assert_eq!(
        serde_json::to_vec(&before).unwrap(),
        fs::read(&path).unwrap()
    );
    fs::remove_file(path).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_in_flight_start_and_repeat_without_stale_release() {
    let f = Fixture::new().await;
    f.clip.initial_start_delay_ms.store(350, Ordering::Relaxed);
    let stage = f.performance().await;
    wait(|| (f.clip.starts.load(Ordering::Relaxed) == 1).then_some(())).await;
    assert!(f.service.pending().unwrap().is_some());
    assert!(!stage.start());
    let old = stage.clone();
    let stop = tokio::spawn(async move { old.stop().await });
    wait(|| (stage.view().screen == "ending" || !stage.active()).then_some(())).await;
    stop.abort();
    wait(|| (!stage.active()).then_some(())).await;
    for _ in 0..2 {
        let since = f.clock.now_ms() + 1;
        assert!(stage.start());
        assert!(!stage.start());
        f.frame_after(since, Some(false)).await;
        stage.stop().await;
        assert!(stage.view().restored);
        assert!(f.clip.owner.lock().unwrap().is_none());
    }
    assert_eq!(f.clip.restored.lock().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconnect_never_stops_another_owner_and_can_be_cancelled() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    let before = f.service.read_journal().unwrap().unwrap().pending;
    *f.clip.owner.lock().unwrap() = Some("other".into());
    f.clip.drop_dtls.store(true, Ordering::Relaxed);
    wait(|| stage.view().trouble.filter(|v| v.contains("ほかのアプリ"))).await;
    stage.stop().await;
    assert_eq!(f.clip.starts.load(Ordering::Relaxed), 1);
    assert_eq!(f.clip.stops.load(Ordering::Relaxed), 0);
    assert_eq!(f.clip.owner.lock().unwrap().as_deref(), Some("other"));
    assert!(f.clip.restored.lock().unwrap().is_empty());
    assert_eq!(f.service.read_journal().unwrap().unwrap().pending, before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blackout_survives_short_silence_and_resume() {
    let f = Fixture::new().await;
    let stage = f.with_signal("short_pause").await;
    wait(|| stage.view().play.filter(|p| p.signal)).await;
    wait(|| stage.view().play.filter(|p| !p.signal)).await;
    stage.black(true);
    assert!(dark(&f.frame_after(f.clock.now_ms() + 1, None).await.1));
    wait(|| stage.view().play.filter(|p| p.signal)).await;
    assert!(stage.view().blackout);
    assert!(dark(&f.frame_after(f.clock.now_ms() + 1, None).await.1));
    stage.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_after_crash_and_input_reopen() {
    let f = Fixture::new().await;
    let stage = f.with_signal("unplug").await;
    f.frame_after(0, Some(false)).await;
    wait(|| stage.view().play.filter(|p| p.signal)).await;
    println!("input signal");
    wait(|| stage.view().trouble.filter(|s| s.contains("外れています"))).await;
    println!("input lost");
    wait(|| stage.view().play.filter(|p| p.signal)).await;
    println!("input recovered");
    stage.black(true);
    let target = stage.view().setup.target;
    let before = f.service.read_journal().unwrap().unwrap();
    assert_eq!(before.pending.len(), 3);
    stage.crash();
    wait(|| f.service.lease_lock().ok()).await;
    println!("crash released lock");
    assert_eq!(f.clip.stops.load(Ordering::Relaxed), 0);
    assert_eq!(
        f.service.read_journal().unwrap().unwrap().pending,
        before.pending
    );
    let mut old = crate::settings::defaults().settings;
    old.target = target;
    let next = crate::stage::Stage::new(
        f.clock.clone(),
        f.service.clone(),
        f.dir.clone(),
        PathBuf::new(),
        &old,
    );
    assert!(next.view().blackout);
    assert!(next.start());
    wait(|| next.view().play.filter(|p| p.streaming)).await;
    assert!(dark(&f.frame_after(f.clock.now_ms() + 1, None).await.1));
    assert_eq!(f.clip.restored.lock().unwrap().len(), 3);
    next.stop().await;
    assert!(next.view().restored);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "five minutes of silence"]
async fn silent_then_signal() {
    let f = Fixture::new().await;
    let stage = f.with_signal("silence").await;
    let (first, _) = f.frame_after(0, Some(false)).await;
    assert!(first < 10000);
    sleep(Duration::from_secs(299)).await;
    assert_eq!(stage.view().play.unwrap().flow, "待つ");
    let active = wait(|| {
        stage
            .view()
            .play
            .filter(|p| p.signal && !matches!(p.flow, "待つ" | "しずか"))
    })
    .await;
    println!("first={first} active={} flow={}", active.at_ms, active.flow);
    assert!(active.at_ms - first <= 304000);
    stage.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real time low signal"]
async fn weak_signal() {
    let f = Fixture::new().await;
    let stage = f.with_signal("weak").await;
    f.frame_after(0, Some(false)).await;
    wait(|| stage.view().play.filter(|p| p.signal && p.flow == "待つ")).await;
    let waiting = f.clock.now_ms();
    sleep(Duration::from_secs(29)).await;
    println!(
        "before 30s: {:?} {:?}",
        stage.view().trouble,
        stage.view().play.map(|v| (v.signal, v.flow))
    );
    assert_ne!(stage.view().trouble, Some("音が小さすぎます"));
    let start = f.clock.now_ms();
    wait(|| stage.view().trouble.filter(|s| *s == "音が小さすぎます")).await;
    println!(
        "weak signal warning after {} ms",
        f.clock.now_ms() - waiting
    );
    assert!(f.clock.now_ms() - waiting >= 29950);
    assert!(f.clock.now_ms() - start < 6000);
    stage.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn corrupt_journal_never_starts() {
    let f = Fixture::new().await;
    let mut old = crate::settings::defaults().settings;
    old.target = Some(Target::Hue {
        bridge_id: f.register_legacy().await,
        area_id: AREA.into(),
    });
    old.input = Input::Synthetic {
        fixture: "click".into(),
    };
    fs::write(f.service.journal_path(), b"{").unwrap();
    let stage = crate::stage::Stage::new(
        f.clock.clone(),
        f.service.clone(),
        f.dir.clone(),
        PathBuf::new(),
        &old,
    );
    assert!(!stage.start());
    assert!(stage.view().trouble.unwrap().contains("復元記録"));
    assert_eq!(f.clip.starts.load(Ordering::Relaxed), 0);
    assert_eq!(fs::read(f.service.journal_path()).unwrap(), b"{");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_restore_exclude_rejoin_and_preserve_blackout() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    let (_, full) = f.frame_after(0, Some(false)).await;
    assert_eq!(full.len(), 52 + 7 * 3);
    f.clip.refuse_first.store(true, Ordering::Relaxed);
    let at = f.clock.now_ms();
    stage.stop().await;
    assert_eq!(stage.view().pending, 1);
    assert_eq!(
        f.service.read_journal().unwrap().unwrap().pending,
        [LAMPS[0]]
    );
    let old = fs::read(f.service.journal_path()).unwrap();
    let prior: Value = serde_json::from_slice(&old).unwrap();
    let black: Vec<_> = f
        .frames
        .lock()
        .unwrap()
        .iter()
        .filter(|(t, p)| *t >= at && dark(p))
        .map(|f| f.0)
        .collect();
    assert!(black.len() >= 3);
    let sends: Vec<_> = f.service.black_sends.lock().unwrap().iter().copied()
        .filter(|t| *t >= at).collect();
    assert!(sends.len() >= 3 && sends.windows(2).all(|w| w[1] - w[0] >= 18));
    assert!(stage.start());
    let (_, packet) = f.frame_after(f.clock.now_ms(), Some(false)).await;
    assert_eq!(packet.len(), 52 + 7 * 2);
    assert!(packet[52..].chunks_exact(7).all(|c| c[0] != 4));
    let next: Value = serde_json::from_slice(&fs::read(f.service.journal_path()).unwrap()).unwrap();
    assert_eq!(next["lease"]["pending"][0], prior["lease"]["pending"][0]);
    assert_eq!(next["lease"]["pending"].as_array().unwrap().len(), 3);
    assert!(stage.view().trouble.unwrap().contains("外して"));
    stage.black(true);
    stage.black(true);
    let pressed = f.clock.now_ms();
    let (sent, packet) = f.frame_after(pressed + 1, None).await;
    assert!(dark(&packet));
    println!("force black {} ms", sent - pressed);
    f.clip.drop_dtls.store(true, Ordering::Relaxed);
    wait(|| stage.view().play.filter(|p| !p.streaming)).await;
    wait(|| stage.view().play.filter(|p| p.streaming)).await;
    assert!(dark(&f.frame_after(f.clock.now_ms(), None).await.1));
    assert!(stage.view().blackout);
    f.clip.refuse_first.store(false, Ordering::Relaxed);
    stage.stop().await;
    assert_eq!(f.clip.restored.lock().unwrap().len(), 3);
    assert!(f.service.pending().unwrap().is_none());
    assert!(stage.start());
    let (_, packet) = f.frame_after(f.clock.now_ms() + 1, None).await;
    assert_eq!(packet.len(), full.len());
    assert!(dark(&packet));
    stage.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_during_prepare_and_release_blocks_start() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    stage.stop().await;
    assert!(!stage.active());
    f.clip.request_delay_ms.store(80, Ordering::Relaxed);
    assert!(stage.start());
    f.frame_after(f.clock.now_ms(), Some(false)).await;
    let end = stage.clone();
    let stop = tokio::spawn(async move { end.stop().await });
    wait(|| (stage.view().screen == "ending").then_some(())).await;
    assert!(!stage.start());
    stop.await.unwrap();
    assert!(stage.view().restored);
    assert_eq!(f.clip.restored.lock().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn occupied_then_free_and_reconnect_fade() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    stage.stop().await;
    *f.clip.owner.lock().unwrap() = Some("other".into());
    let previous = f.clip.starts.load(Ordering::Relaxed);
    assert!(stage.start());
    wait(|| stage.view().trouble.filter(|s| s.contains("ほかのアプリ"))).await;
    assert_eq!(f.clip.starts.load(Ordering::Relaxed), previous);
    assert_eq!(f.clip.owner.lock().unwrap().as_deref(), Some("other"));
    *f.clip.owner.lock().unwrap() = None;
    f.frame_after(f.clock.now_ms(), Some(false)).await;
    let journal = f.service.read_journal().unwrap().unwrap();
    f.clip.drop_dtls.store(true, Ordering::Relaxed);
    wait(|| stage.view().play.filter(|p| !p.streaming)).await;
    let resumed = wait(|| stage.view().play.filter(|p| p.streaming)).await;
    assert!(resumed.master < 0.05);
    sleep(Duration::from_millis(1500)).await;
    let mid = stage.view().play.unwrap();
    assert!((0.45..0.60).contains(&mid.master));
    sleep(Duration::from_millis(1600)).await;
    assert_eq!(stage.view().play.unwrap().master, 1.);
    assert_eq!(
        journal.pending,
        f.service.read_journal().unwrap().unwrap().pending
    );
    stage.stop().await;
    assert!(stage.view().restored);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real time bridge outages"]
async fn bridge_outages() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    for duration in [10, 180, 1800] {
        f.clip.offline.store(true, Ordering::Relaxed);
        f.clip.drop_dtls.store(true, Ordering::Relaxed);
        wait(|| stage.view().play.filter(|p| !p.streaming)).await;
        sleep(Duration::from_secs(duration)).await;
        assert!(!stage.view().play.unwrap().streaming);
        let since = f.clock.now_ms();
        if duration == 10 {
            f.clip.area_missing.store(true, Ordering::Relaxed);
        }
        f.clip.offline.store(false, Ordering::Relaxed);
        if duration == 10 {
            wait(|| {
                stage
                    .view()
                    .trouble
                    .filter(|s| s.contains("エリアが見つかりません"))
            })
            .await;
            sleep(Duration::from_secs(4)).await;
            assert!(stage.active() && !stage.view().play.unwrap().streaming);
            assert!(f.frames.lock().unwrap().iter().all(|(at, _)| *at < since));
            f.clip.area_missing.store(false, Ordering::Relaxed);
        }
        let resumed = timeout(Duration::from_secs(30), async {
            loop {
                if let Some(play) = stage.view().play.filter(|p| p.streaming) {
                    break play;
                }
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        println!(
            "offline={duration}s recovery={}ms master={}",
            resumed.at_ms - since,
            resumed.master
        );
        assert!(resumed.master < 0.05);
        sleep(Duration::from_millis(3200)).await;
        assert_eq!(stage.view().play.unwrap().master, 1.);
    }
    stage.stop().await;
    assert!(stage.view().restored);
}

async fn review_input(name: &str, seconds: u64) {
    let f = Fixture::new().await;
    let stage = f.with_signal(name).await;
    f.frame_after(0, Some(false)).await;
    let mut lost = false;
    let mut resumed = false;
    let mut stalled = false;
    for i in 0..seconds {
        sleep(Duration::from_secs(1)).await;
        let view = stage.view();
        lost |= view.trouble.is_some_and(|s| s.contains("外れ"));
        let active = view.play.is_some_and(|p| p.signal && p.flow != "待つ");
        resumed |= lost && active;
        stalled |= i >= 12 && !active;
        if i % 3 == 2 || i + 1 == seconds {
            let v = stage.view();
            let p = v.play.unwrap();
            println!(
                "{name} t={} signal={} flow={} trouble={:?}",
                i + 1,
                p.signal,
                p.flow,
                v.trouble
            );
        }
    }
    timeout(Duration::from_secs(10), stage.stop())
        .await
        .unwrap();
    if matches!(name, "panic" | "hang" | "pending") {
        assert!(lost && resumed, "lost={lost} resumed={resumed}");
    } else {
        assert!(!stalled);
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_slow() {
    review_input("slow", 60).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_hang() {
    review_input("hang", 45).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_pending() {
    review_input("pending", 12).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_panic() {
    review_input("panic", 20).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_control() {
    review_input("pulse", 60).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_area_blip() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    f.clip.area_missing.store(true, Ordering::Relaxed);
    f.clip.drop_dtls.store(true, Ordering::Relaxed);
    sleep(Duration::from_secs(4)).await;
    assert!(stage.active() && !stage.view().play.unwrap().streaming);
    f.clip.area_missing.store(false, Ordering::Relaxed);
    for i in 0..6 {
        sleep(Duration::from_secs(4)).await;
        let v = stage.view();
        println!(
            "blip after={} active={} screen={} pending={} trouble={:?}",
            (i + 1) * 4,
            stage.active(),
            v.screen,
            v.pending,
            v.trouble
        );
        if v.play.is_some_and(|p| p.streaming) {
            break;
        }
    }
    assert!(stage.active() && stage.view().play.unwrap().streaming);
    stage.stop().await;
    assert!(stage.view().restored);
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_dead_task() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    stage.crash_worker();
    sleep(Duration::from_millis(500)).await;
    let r = timeout(Duration::from_secs(20), stage.stop()).await;
    let v = stage.view();
    assert!(r.is_ok() && !stage.active() && v.restored);
    assert!(v.trouble.unwrap().contains("中断"));
    assert!(stage.start());
    stage.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forced_blackout_latches_during_identification_brightness_and_play() {
    for identify in [Some(true), Some(false), None] {
        let f = Fixture::new().await;
        let stage = f.performance().await;
        f.frame_after(0, Some(false)).await;
        if let Some(id) = identify {
            stage.stop().await;
            assert!(stage.fixture_preview(id));
            wait(|| stage.view().setup.lit.then_some(())).await;
        }
        stage.black(true);
        stage.black(true);
        let since = f.clock.now_ms() + 1;
        f.frame_after(since, Some(true)).await;
        sleep(Duration::from_millis(450)).await;
        assert!(stage.view().blackout);
        assert!(f
            .frames
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, _)| *t >= since)
            .all(|(_, p)| dark(p)));
        stage.stop().await;
        assert!(stage.view().restored);
        assert_eq!(stage.view().preview, identify.is_some());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_saved_lamps_play_and_missing_positions_are_reported() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    stage.stop().await;
    stage.fixture_positions(&LAMPS[..2]);
    assert!(stage.start());
    let p = wait(|| stage.view().play.filter(|p| p.streaming)).await;
    assert_eq!(p.sent.len(), 2);
    assert_eq!(stage.view().unplaced, 1);
    assert!(stage.view().trouble.unwrap().contains("配置"));
    stage.stop().await;
    stage.fixture_positions(&["another"]);
    assert!(stage.start());
    wait(|| (!stage.active()).then_some(())).await;
    let v = stage.view();
    assert!(v.restored && v.play.is_none());
    assert_eq!(v.unplaced, 3);
    assert!(v.trouble.unwrap().contains("配置"));
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_black_during_fade_and_restore() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    f.clip.drop_dtls.store(true, Ordering::Relaxed);
    wait(|| stage.view().play.filter(|p| !p.streaming)).await;
    wait(|| stage.view().play.filter(|p| p.streaming)).await;
    sleep(Duration::from_millis(1000)).await;
    let at = f.clock.now_ms();
    stage.black(true);
    sleep(Duration::from_millis(2500)).await;
    let (n, lit): (usize, Vec<u64>) = {
        let q = f.frames.lock().unwrap();
        (
            q.iter().filter(|x| x.0 >= at).count(),
            q.iter()
                .filter(|x| x.0 >= at && !dark(&x.1))
                .map(|x| x.0 - at)
                .collect(),
        )
    };
    println!("fade black frames={n} lit_after={lit:?}");
    assert!(n > 0 && lit.is_empty());
    f.clip.request_delay_ms.store(80, Ordering::Relaxed);
    let end = stage.clone();
    let stop = tokio::spawn(async move { end.stop().await });
    wait(|| (stage.view().screen == "ending").then_some(())).await;
    stage.black(true);
    stop.await.unwrap();
    println!(
        "restore black={} restored_lamps={}",
        stage.view().blackout,
        f.clip.restored.lock().unwrap().len()
    );
    assert!(stage.view().blackout && stage.view().restored);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_verify_before_resuming() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    f.clip.different_cert.store(true, Ordering::Relaxed);
    f.clip.drop_dtls.store(true, Ordering::Relaxed);
    wait(|| stage.view().play.filter(|p| !p.streaming)).await;
    let requests = f.clip.authenticated.load(Ordering::Relaxed);
    let count = f.frames.lock().unwrap().len();
    wait(|| stage.view().trouble.filter(|s| s.contains("証明書"))).await;
    assert_eq!(f.clip.authenticated.load(Ordering::Relaxed), requests);
    f.clip.different_lamps.store(true, Ordering::Relaxed);
    f.clip.different_cert.store(false, Ordering::Relaxed);
    wait(|| stage.view().trouble.filter(|s| s.contains("灯の構成"))).await;
    assert_eq!(f.frames.lock().unwrap().len(), count);
    assert_eq!(f.clip.starts.load(Ordering::Relaxed), 1);
    f.clip.different_lamps.store(false, Ordering::Relaxed);
    f.frame_after(f.clock.now_ms() + 1, Some(false)).await;
    assert!(stage.view().play.unwrap().streaming);
    stage.stop().await;
    assert!(stage.view().restored);
}

#[tokio::test]
async fn initial_server_error_restores_after_continuous_inactivity() {
    let fixture = Fixture::new().await;
    fixture.clip.next_start_status.store(502, Ordering::Relaxed);
    let stage = fixture.performance().await;
    wait(|| (fixture.clip.restored.lock().unwrap().len() == 3).then_some(())).await;
    stage.stop().await;
    assert!(stage.view().restored);
    assert!(fixture.service.pending().unwrap().is_none());
    assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), 0);
    assert_eq!(fixture.clip.stops.load(Ordering::Relaxed), 0);
    assert_eq!(fixture.clip.restored.lock().unwrap().len(), 3);
    assert!(stage.start());
    fixture.frame_after(0, Some(false)).await;
    stage.stop().await;
}

#[tokio::test]
async fn late_initial_start_is_stopped_before_restoration() {
    let fixture = Fixture::new().await;
    fixture
        .clip
        .initial_start_delay_ms
        .store(2_600, Ordering::Relaxed);
    let stage = fixture.performance().await;
    wait(|| (fixture.clip.restored.lock().unwrap().len() == 3).then_some(())).await;
    stage.stop().await;
    assert!(stage.view().restored);
    assert!(fixture.service.pending().unwrap().is_none());
    assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.clip.stops.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.clip.restored.lock().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn boundary_late_submission_drops_colour_but_passes_black() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    for black in [false, true] {
        if black {
            stage.black(true);
            f.frame_after(f.clock.now_ms() + 1, Some(true)).await;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        *stage.delay_candidate.lock().unwrap() = Some(tx);
        let result = timeout(Duration::from_secs(2), rx).await.unwrap();
        if black {
            assert!(result.unwrap());
        } else {
            assert!(result.is_err(), "late colour reached submit_at");
        }
    }
    stage.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn boundary_retry_blocks_start_even_without_active_performance() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    f.clip.refuse_first.store(true, Ordering::Relaxed);
    stage.stop().await;
    assert_eq!(stage.view().screen, "endfail");
    f.clip.refuse_first.store(false, Ordering::Relaxed);
    f.clip.request_delay_ms.store(120, Ordering::Relaxed);
    let requests = f.clip.requests.load(Ordering::Relaxed);
    let copy = stage.clone();
    let retry = tokio::spawn(async move { copy.retry_restore().await });
    wait(|| (f.clip.requests.load(Ordering::Relaxed) > requests).then_some(())).await;
    assert_eq!(stage.view().screen, "ending");
    assert!(!stage.active());
    assert!(!stage.start(), "started during restoration");
    retry.await.unwrap().unwrap();
    assert!(stage.view().restored);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archive_failed_restore_then_set_up_and_play() {
    use crate::stage::setup::{operate, Action};
    for reason in ["revoked", "removed", "corrupt"] {
        println!("archive and prepare: {reason}");
        let f = Fixture::new().await;
        let stage = f.performance().await;
        f.frame_after(0, Some(false)).await;
        let id = f.service.list().unwrap()[0].bridge.id.clone();
        f.clip.removed_first.store(reason == "removed", Ordering::Relaxed);
        f.clip.refuse_first.store(reason == "revoked", Ordering::Relaxed);
        stage.stop().await;
        let stage = if reason == "corrupt" {
            fs::write(f.service.journal_path(), b"{broken").unwrap();
            let mut old = crate::settings::defaults().settings;
            old.target = Some(Target::Hue { bridge_id: id.clone(), area_id: AREA.into() });
            old.input = Input::Synthetic { fixture: "pulse".into() };
            let stage = crate::stage::Stage::new(
                f.clock.clone(), f.service.clone(), f.dir.clone(), PathBuf::new(), &old,
            );
            assert_eq!(stage.view().screen, "error");
            stage
        } else {
            f.clip.refuse_first.store(false, Ordering::Relaxed);
            f.clip.reject_old_key.store(reason == "revoked", Ordering::Relaxed);
            assert_eq!(stage.view().screen, "endfail");
            operate(&stage, Action::Restore).await.unwrap();
            if reason == "revoked" {
                assert!(stage.view().trouble.unwrap().contains("登録"));
            }
            assert_eq!(stage.view().screen, "endfail");
            stage
        };
        let original = fs::read(f.service.journal_path()).unwrap();
        let samples = f.clip.snapshots.load(Ordering::Relaxed);
        assert!(stage.archive_restore(false).is_err());
        let prefs = f.dir.join("performance.json");
        let before = fs::read(&prefs).ok();
        let lease = f.service.lease_lock().unwrap();
        assert!(stage.archive_restore(true).is_err());
        assert!(matches!(stage.view().screen, "endfail" | "error"));
        assert_eq!(fs::read(f.service.journal_path()).unwrap(), original);
        assert_eq!(fs::read(prefs).ok(), before);
        drop(lease);
        operate(&stage, Action::ArchiveRestore { reset_lights: true }).await.unwrap();
        wait(|| (!stage.view().setup.searching).then_some(())).await;
        assert_eq!(stage.view().screen, "setup-find");
        assert!(!stage.start());
        assert!(!f.service.journal_path().exists());
        assert_eq!(f.clip.snapshots.load(Ordering::Relaxed), samples);
        let archive = fs::read_dir(&f.dir).unwrap().flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with("hue-restore-archived-"))
            .unwrap().path();
        if reason == "revoked" {
            operate(&stage, Action::Pair(f.endpoint.ip().to_string())).await.unwrap();
            wait(|| (stage.view().screen == "setup-pressed").then_some(())).await;
            operate(&stage, Action::Areas).await.unwrap();
        } else {
            operate(&stage, Action::Registered(id)).await.unwrap();
        }
        let n = if reason == "removed" { 2 } else { 3 };
        for i in 0..n {
            let lamp = wait(|| {
                let v = stage.view();
                (v.screen == "setup-lamps" && v.setup.lit).then_some(v.setup.identifying).flatten()
            }).await;
            operate(&stage, Action::Place { id: lamp, x: i as f32 - 1. }).await.unwrap();
        }
        wait(|| (stage.view().screen == "setup-bright" && stage.view().setup.lit).then_some(())).await;
        operate(&stage, Action::Confirm).await.unwrap();
        assert_eq!(stage.view().screen, "setup-done");
        let at = f.clock.now_ms();
        operate(&stage, Action::Start).await.unwrap();
        let (_, frame) = f.frame_after(at + 1, Some(false)).await;
        assert_eq!(frame.len(), 52 + 7 * n);
        stage.stop().await;
        assert!(stage.view().restored);
        assert_eq!(fs::read(&archive).unwrap(), original);
        fs::remove_file(archive).unwrap();
        operate(&stage, Action::Diagnostics).await.unwrap();
        let log = fs::read_to_string(f.dir.join("performances/diagnostics.txt")).unwrap();
        assert!(log.contains("http="));
        for value in [APP_KEY, CLIENT_KEY, "replacement-fixture-key", "Fixture room", "Shelf", "127.0.0.1"] {
            assert!(!log.contains(value));
        }
    }
}

fn restart_fixture(f: &Fixture) -> Arc<crate::stage::Stage> {
    let mut service = Service::new(f.dir.clone(), f.clock.clone());
    service.fixture_keys = f.service.fixture_keys.clone();
    service.dtls_port = f.service.dtls_port;
    service.fixture_endpoint = f.service.fixture_endpoint;
    service.fixture_discovery = Some(vec![]);
    let mut old = crate::settings::defaults().settings;
    old.target = Some(Target::Hue {
        bridge_id: f.service.list().unwrap()[0].bridge.id.clone(),
        area_id: AREA.into(),
    });
    crate::stage::Stage::new(
        f.clock.clone(),
        Arc::new(service),
        f.dir.clone(),
        PathBuf::new(),
        &old,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_restart_recovers_after_short_outage() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    f.clip.refuse_restore.store(true, Ordering::Relaxed);
    stage.stop().await;
    assert_eq!(stage.view().screen, "endfail");
    drop(stage);
    f.clip.refuse_restore.store(false, Ordering::Relaxed);
    f.clip.offline.store(true, Ordering::Relaxed);
    let stage = restart_fixture(&f);
    assert!(stage.start());
    sleep(Duration::from_secs(6)).await;
    assert!(stage.active());
    assert!(f.service.pending().unwrap().is_some());
    f.clip.offline.store(false, Ordering::Relaxed);
    timeout(Duration::from_secs(10), async {
        while stage.view().screen != "play" {
            sleep(Duration::from_millis(50)).await;
        }
    }).await.unwrap();
    stage.stop().await;
    assert!(f.service.pending().unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_restart_with_bad_registration_archives_both_only_after_confirmation() {
    let f = Fixture::new().await;
    let stage = f.performance().await;
    f.frame_after(0, Some(false)).await;
    f.clip.refuse_restore.store(true, Ordering::Relaxed);
    stage.stop().await;
    drop(stage);
    let journal = f.service.journal_path();
    let original = fs::read(&journal).unwrap();
    let registry = f.service.registry_path();
    fs::write(&registry, b"{broken").unwrap();
    let stage = restart_fixture(&f);
    stage.retry_restore().await.unwrap();
    assert!(stage.view().trouble.unwrap().contains("登録を読めません"));
    assert!(stage.archive_restore(false).is_err());
    assert_eq!(fs::read(&journal).unwrap(), original);
    assert_eq!(fs::read(&registry).unwrap(), b"{broken");
    stage.archive_restore(true).unwrap();
    assert_eq!(stage.view().screen, "setup-find");
    assert!(!journal.exists() && !registry.exists());
    for bytes in [original, b"{broken".to_vec()] {
        let backup = fs::read_dir(&f.dir).unwrap().flatten()
            .find(|file| fs::read(file.path()).is_ok_and(|data| data == bytes))
            .unwrap();
        fs::remove_file(backup.path()).unwrap();
    }
    assert!(!restart_fixture(&f).start());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recording_and_view_stalls_do_not_pause_frames() {
    let mut maxima = Vec::new();
    for mode in ["normal", "csv", "view"] {
        let f = Fixture::new().await;
        let stage = f.performance().await;
        f.frame_after(0, Some(false)).await;
        if mode == "csv" {
            stage.pause_csv.store(true, Ordering::Relaxed);
        }
        sleep(Duration::from_millis(1000)).await;
        if mode == "view" {
            let reader = stage.clone();
            tokio::task::spawn_blocking(move || reader.pause_view()).await.unwrap();
        } else {
            sleep(Duration::from_millis(1500)).await;
        }
        sleep(Duration::from_millis(600)).await;
        assert!(!stage.pause_csv.load(Ordering::Relaxed));
        stage.stop().await;
        let csv = fs::read_dir(f.dir.join("performances")).unwrap()
            .flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "csv")).unwrap();
        let data = fs::read_to_string(csv).unwrap();
        let mut lines = data.lines();
        assert_eq!(lines.next().unwrap(), "ms,flow,look,palette,beat,held,send_ms,reconnect,black,flashes,master,cue,src,why,low,mid,high,loud,conf,hit_low,hit_mid,hit_high,style,duck");
        let sent: Vec<u64> = lines.map(|line| {
            assert_eq!(line.split(',').count(), 24);
            line.split_once(',').unwrap().0.parse().unwrap()
        }).collect();
        let received: Vec<_> = f.frames.lock().unwrap().iter().map(|(at, _)| *at).collect();
        let stats = |times: &[u64]| {
            let mut gaps: Vec<_> = times.windows(2).map(|w| w[1] - w[0]).collect();
            (summarize(&mut gaps), *gaps.last().unwrap())
        };
        let (tx, rx) = (stats(&sent), stats(&received));
        println!("{mode}: csv={} frames={} send={tx:?} receive={rx:?}", sent.len(), received.len());
        assert_eq!(sent.len(), received.len());
        stage.save_diagnostics().unwrap();
        let log = fs::read_to_string(f.dir.join("performances/diagnostics.txt")).unwrap();
        assert!(log.lines().any(|line| line == "csv_dropped_rows=0"));
        maxima.push(tx.1.max(rx.1));
    }
    assert!(maxima.iter().all(|&gap| gap < 250), "{maxima:?}");
}
