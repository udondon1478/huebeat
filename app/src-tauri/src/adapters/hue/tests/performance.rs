use super::*;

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
        f.session(),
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
        f.session(),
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
    assert!(black.len() >= 3 && black.windows(2).all(|w| w[1] - w[0] >= 18));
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
        f.clip.offline.store(false, Ordering::Relaxed);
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
