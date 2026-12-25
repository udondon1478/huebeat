use super::*;
use core_types::sim::ManualClock;
use std::sync::Arc;

async fn wait_state(session: &Session, goal: SessionState) -> Snapshot {
    time::timeout(Duration::from_secs(3), async {
        loop {
            let snapshot = session.snapshot();
            if snapshot.state == goal {
                return snapshot;
            }
            time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap()
}

fn start_args() -> StartArgs {
    StartArgs {
        input: Input::Synthetic {
            fixture: "click".into(),
        },
        target: Target::Sim,
    }
}

#[tokio::test]
async fn stale_candidate_is_discarded_but_black_is_sent() {
    struct Delay {
        clock: Arc<ManualClock>,
        tx: tokio::sync::mpsc::UnboundedSender<(bool, bool)>,
        black: bool,
    }
    impl FrameGovernor for Delay {
        fn apply(
            &mut self,
            now: u64,
            policy: &core_types::SafetyPolicy,
            mode: FrameMode,
            frame: LightFrame,
        ) -> core_types::GovernedFrame {
            self.black = mode == FrameMode::ForcedBlack;
            self.clock.advance(200);
            effects::OutputGovernor::default().apply(now, policy, mode, frame)
        }
        fn finish_submission(&mut self, sent: bool) {
            self.tx.send((self.black, sent)).unwrap();
        }
        fn reset(&mut self) {}
    }
    let clock = Arc::new(ManualClock::default());
    let delayed = clock.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut adapters = SessionAdapters::simulation();
    adapters.open = Box::new(move |clock, _, _, _| {
        let mut ports = SessionPorts::simulation(clock);
        ports.governor = Box::new(Delay {
            clock: delayed.clone(),
            tx: tx.clone(),
            black: false,
        });
        Ok(ports)
    });
    let session = Session::with_adapters(clock, |_| {}, adapters, None);
    session.start(start_args()).unwrap();
    let running = wait_state(&session, SessionState::Running).await;
    time::timeout(Duration::from_secs(2), async {
        let mut drops = 0;
        while let Some((black, sent)) = rx.recv().await {
            if !black {
                assert!(!sent, "submitted a stale light frame");
                drops += 1;
                if drops == 6 {
                    break;
                }
            }
        }
        assert!(session
            .snapshot()
            .faults
            .iter()
            .any(|f| f.message == SLOW_RENDER));
        session
            .blackout(BlackoutArgs {
                enabled: true,
                session_id: running.session_id,
            })
            .unwrap();
        while let Some((black, sent)) = rx.recv().await {
            if black && sent {
                return;
            }
        }
        panic!("missing blackout");
    })
    .await
    .unwrap();
    assert!(!session
        .snapshot()
        .faults
        .iter()
        .any(|f| f.message == SLOW_RENDER));
    session.stop().await;
}

#[tokio::test]
async fn grid_ticks_between_audio_blocks_but_does_not_replay_stale_beats() {
    struct Pending;
    impl AudioSource for Pending {
        fn open(&mut self, _: &InputSelection, _: &Operation) -> Result<(), PortError> {
            Ok(())
        }
        fn read(&mut self, _: u64) -> Result<AudioRead, PortError> {
            Ok(AudioRead::Pending)
        }
        fn close(&mut self) -> Result<(), PortError> {
            Ok(())
        }
    }
    let mut adapters = SessionAdapters::simulation();
    adapters.open = Box::new(|clock, _, _, analyzer| {
        let mut ports = SessionPorts::simulation(clock);
        ports.input = Box::new(Pending);
        ports.beat = Box::new(crate::adapters::audio::beat_clock(analyzer));
        ports
            .beat
            .control(core_types::BeatControl::Override(Some(120.0)), 0)
            .unwrap();
        Ok(ports)
    });
    let clock = Arc::new(ManualClock::default());
    let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
    let session = Session::with_adapters(
        clock.clone(),
        move |event| {
            if let Event::FrameTiming { now, rendered, .. } = event {
                let _ = send.send((now, rendered));
            }
        },
        adapters,
        None,
    );
    session.start(start_args()).unwrap();
    wait_state(&session, SessionState::Running).await;
    for (now, expected) in [
        (500, Some(500)),
        (520, None),
        (900, None),
        (1150, None),
        (1500, Some(1500)),
    ] {
        clock.advance(now - clock.now_ms());
        let beat = time::timeout(Duration::from_secs(2), async {
            loop {
                let (at, beat) = receive.recv().await.unwrap();
                if at == now {
                    break beat;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(beat, expected, "at {now} ms");
    }
    session.stop().await;
}

#[tokio::test]
async fn unselected_line_input_never_constructs_ports() {
    let mut adapters = SessionAdapters::simulation();
    adapters.open = Box::new(|_, _, _, _| panic!("unselected input must not open a device"));
    let session = Session::with_adapters(Arc::new(ManualClock::default()), |_| {}, adapters, None);
    let input = crate::settings::defaults().settings.input;
    assert_eq!(
        input,
        Input::Line {
            device_id: None,
            channels: None
        }
    );
    assert_eq!(
        session
            .start(StartArgs {
                input,
                target: Target::Sim
            })
            .unwrap_err()
            .source,
        FaultSource::Input
    );
    assert_eq!(session.snapshot().state, SessionState::Idle);
}

#[tokio::test]
async fn stop_during_start_and_reject_stale_release() {
    let session = Session::new(Arc::new(ManualClock::default()), |_| {});
    let old = session.start(start_args()).unwrap();
    assert_eq!(old.state, SessionState::Starting);
    assert_eq!(
        session.start(start_args()).unwrap_err().code,
        FaultCode::Busy
    );
    assert_eq!(session.stop().await.state, SessionState::Idle);
    let current = session.start(start_args()).unwrap();
    assert_ne!(old.session_id, current.session_id);
    assert!(
        session
            .blackout(BlackoutArgs {
                enabled: true,
                session_id: old.session_id.clone()
            })
            .unwrap()
            .blackout
    );
    assert_eq!(
        session
            .blackout(BlackoutArgs {
                enabled: false,
                session_id: old.session_id
            })
            .unwrap_err()
            .code,
        FaultCode::StaleSession
    );
    assert!(session.stop().await.blackout);
    assert!(
        !session
            .blackout(BlackoutArgs {
                enabled: false,
                session_id: None
            })
            .unwrap()
            .blackout
    );
}

#[tokio::test]
async fn repeated_start_stop_and_stale_worker_completion() {
    let session = Session::new(Arc::new(ManualClock::default()), |_| {});
    assert_eq!(session.stop().await.state, SessionState::Idle);
    let old = session.start(start_args()).unwrap().session_id.unwrap();
    session.stop().await;
    for _ in 0..4 {
        let current = session.start(start_args()).unwrap();
        session.finish(
            &old,
            Ok(Completed {
                result: Ok(()),
                failures: vec![],
                lamps: vec![],
            }),
        );
        assert_eq!(session.snapshot().session_id, current.session_id);
        let (first, second) = tokio::join!(session.stop(), session.stop());
        assert_eq!(first.state, SessionState::Idle);
        assert_eq!(second.state, SessionState::Idle);
    }
}

#[tokio::test]
async fn stop_invalidates_a_start_waiting_outside_the_session_and_preserves_master() {
    let session = Session::new(Arc::new(ManualClock::default()), |_| {});
    let waiting = session.stop_generation();
    session.stop().await;
    assert!(session.start_if_current(start_args(), waiting).is_err());
    let active = session.start(start_args()).unwrap().session_id.unwrap();
    wait_state(&session, SessionState::Running).await;
    session
        .live(LiveArgs {
            session_id: active,
            action: LiveAction::Master {
                value: number(0.42),
            },
        })
        .unwrap();
    assert_eq!(session.stop().await.master, number(0.42));
    assert_eq!(session.start(start_args()).unwrap().master, number(0.42));
    session.stop().await;
}

#[tokio::test]
async fn blackout_and_stop_do_not_wait_for_blocked_audio_reopen() {
    use std::sync::atomic::{AtomicBool, Ordering};

    struct BlockingInput {
        opened: bool,
        reopening: Arc<AtomicBool>,
        release: Arc<AtomicBool>,
    }
    impl AudioSource for BlockingInput {
        fn open(&mut self, _: &InputSelection, _: &Operation) -> Result<(), PortError> {
            if self.opened {
                self.reopening.store(true, Ordering::Release);
                let end = std::time::Instant::now() + Duration::from_secs(3);
                while !self.release.load(Ordering::Acquire) && std::time::Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            self.opened = true;
            Ok(())
        }
        fn read(&mut self, now: u64) -> Result<AudioRead, PortError> {
            Ok(AudioRead::Lost {
                at_ms: now,
                reason: "fixture unplugged".into(),
            })
        }
        fn close(&mut self) -> Result<(), PortError> {
            Ok(())
        }
    }
    let reopening = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let fixture_reopening = reopening.clone();
    let fixture_release = release.clone();
    let mut adapters = SessionAdapters::simulation();
    adapters.open = Box::new(move |clock, _, _, _| {
        let mut ports = SessionPorts::simulation(clock);
        ports.input = Box::new(BlockingInput {
            opened: false,
            reopening: fixture_reopening.clone(),
            release: fixture_release.clone(),
        });
        Ok(ports)
    });
    let session = Session::with_adapters(
        Arc::new(crate::adapters::sim::AppClock::default()),
        |_| {},
        adapters,
        None,
    );
    session.start(start_args()).unwrap();
    wait_state(&session, SessionState::Degraded).await;
    time::timeout(Duration::from_secs(2), async {
        while !reopening.load(Ordering::Acquire) {
            time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let blackout = session
        .blackout(BlackoutArgs {
            enabled: true,
            session_id: None,
        })
        .unwrap();
    assert!(blackout.blackout);
    let result = time::timeout(Duration::from_millis(400), session.stop()).await;
    release.store(true, Ordering::Release);
    assert_eq!(result.unwrap().state, SessionState::Idle);
}

struct DelayedPrepare {
    entered: Arc<tokio::sync::Notify>,
    proceed: Arc<tokio::sync::Notify>,
}

impl LightSink for DelayedPrepare {
    fn prepare<'a>(
        &'a mut self,
        _: &'a OutputTarget,
        operation: &'a Operation,
    ) -> core_types::PortFuture<'a, Vec<OutputLamp>> {
        Box::pin(async move {
            self.entered.notify_one();
            self.proceed.notified().await;
            assert!(operation.cancellation.is_cancelled());
            Err(PortError {
                kind: core_types::PortErrorKind::Stream,
                message: "cancelled fixture".into(),
                retryable: false,
            })
        })
    }
    fn submit<'a>(
        &'a mut self,
        _: &'a LightFrame,
        _: &'a Operation,
    ) -> core_types::PortFuture<'a, core_types::Submission> {
        panic!("cancelled preparation must not send frames")
    }
    fn health<'a>(
        &'a mut self,
        _: &'a Operation,
    ) -> core_types::PortFuture<'a, core_types::SinkHealth> {
        panic!("cancelled preparation must not poll a running sink")
    }
    fn stop_restore<'a>(
        &'a mut self,
        operation: &'a Operation,
    ) -> core_types::PortFuture<'a, Vec<core_types::RestoreFailure>> {
        assert!(!operation.cancellation.is_cancelled());
        Box::pin(async { Ok(Vec::new()) })
    }
}

#[tokio::test]
async fn stop_during_adapter_prepare_remains_effective_if_ipc_is_cancelled() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let proceed = Arc::new(tokio::sync::Notify::new());
    let mut adapters = SessionAdapters::simulation();
    let (fixture_entered, fixture_proceed) = (entered.clone(), proceed.clone());
    adapters.open = Box::new(move |clock, _, _, _| {
        let mut ports = SessionPorts::simulation(clock);
        ports.sink = Box::new(DelayedPrepare {
            entered: fixture_entered.clone(),
            proceed: fixture_proceed.clone(),
        });
        Ok(ports)
    });
    let session = Session::with_adapters(Arc::new(ManualClock::default()), |_| {}, adapters, None);
    session.start(start_args()).unwrap();
    time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    let stopped = session.clone();
    let command = tokio::spawn(async move { stopped.stop().await });
    let stopping = wait_state(&session, SessionState::Stopping).await;
    assert!(!stopping.armed);
    assert_eq!(
        session.start(start_args()).unwrap_err().code,
        FaultCode::Busy
    );
    command.abort();
    proceed.notify_one();
    assert!(!wait_state(&session, SessionState::Idle).await.armed);
}

#[tokio::test]
async fn scene_change_and_rearm_cannot_clear_blackout() {
    let session = Session::new(Arc::new(ManualClock::default()), |_| {});
    let mut settings = crate::settings::defaults();
    settings.settings.show.scenes.push(
        serde_json::from_value(serde_json::json!({
            "id": "fixture", "name": "Fixture", "effect": "wash", "palette_id": "fixture",
            "strength": 1, "period_beats": 4, "group": {"kind": "all"}, "crossfade_ms": 0,
            "builtin": false, "brightness_min": 0, "brightness_max": 0.3, "fade_ms": 200,
            "chase_ms": 0, "probability": 1, "bands": []
        }))
        .unwrap(),
    );
    session.apply_settings(&settings);
    let id = session.start(start_args()).unwrap().session_id.unwrap();
    wait_state(&session, SessionState::Running).await;
    session
        .blackout(BlackoutArgs {
            enabled: true,
            session_id: Some("old".into()),
        })
        .unwrap();
    let changed = session
        .live(LiveArgs {
            session_id: id.clone(),
            action: LiveAction::Cue {
                scene_id: "fixture".into(),
                when: CueWhen::Now,
            },
        })
        .unwrap();
    assert!(changed.blackout);
    assert_eq!(changed.active_scene_id.as_deref(), Some("fixture"));
    assert!(session
        .live(LiveArgs {
            session_id: id,
            action: LiveAction::Rearm
        })
        .is_err());
    assert!(session.stop().await.blackout);
}

#[tokio::test]
async fn test_latches_blackout_and_finishes_without_audio() {
    let clock = Arc::new(ManualClock::default());
    let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
    let session = Session::new(clock.clone(), move |event| {
        if let Event::Telemetry(event) = event {
            let _ = send.send(event);
        }
    });
    session
        .blackout(BlackoutArgs {
            enabled: true,
            session_id: None,
        })
        .unwrap();
    let start = session
        .test_pattern(TestPatternArgs {
            target: Target::Sim,
            pattern: TestPattern::Identify {
                lamp_id: "sim-1".into(),
            },
            duration_ms: 1_000.into(),
        })
        .unwrap();
    assert_eq!(start.state, SessionState::Starting);
    let running = wait_state(&session, SessionState::Running).await;
    assert!(!running.armed);
    assert_eq!(running.input_state, AudioState::Off);
    let telemetry = time::timeout(Duration::from_secs(2), receive.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(telemetry.lamps[0].delivery, Delivery::Simulated);
    assert_eq!(
        telemetry.lamps[0].channels[0].rgb,
        [0.into(), 0.into(), 0.into()]
    );
    clock.advance(1_000);
    assert!(wait_state(&session, SessionState::Idle).await.blackout);
}

#[tokio::test]
async fn recovery_boundaries_with_manual_clock() {
    for (elapsed, blackout, resumes, expected) in [
        (29_999, false, false, SessionState::Running),
        (30_000, false, false, SessionState::Running),
        (30_001, false, false, SessionState::Degraded),
        (10, true, false, SessionState::Degraded),
        (2_200, false, true, SessionState::Running),
        (31_000, false, true, SessionState::Degraded),
    ] {
        let clock = Arc::new(ManualClock::default());
        let session = Session::new(clock.clone(), |_| {});
        let mut state = session.state.lock().unwrap();
        state.snapshot.session_id = Some("current".into());
        state.snapshot.state = SessionState::Running;
        state.snapshot.armed = true;
        session.observe(&mut state, AudioState::Silent, OutputState::Ready, None);
        assert_eq!(state.snapshot.state, SessionState::Running);
        assert!(state.snapshot.armed);
        if resumes {
            clock.advance(elapsed);
            session.observe(&mut state, AudioState::Signal, OutputState::Ready, Some(0));
        } else {
            session.observe(&mut state, AudioState::Lost, OutputState::Lost, None);
            clock.advance(elapsed);
        }
        assert_eq!(state.snapshot.state, SessionState::Degraded);
        assert!(!state.snapshot.armed);
        drop(state);
        assert_eq!(
            session
                .snapshot()
                .recovery
                .as_ref()
                .and_then(|value| value.deadline_ms.as_u64()),
            if elapsed <= 30_000 {
                Some(30_000)
            } else {
                None
            }
        );
        if blackout {
            session
                .blackout(BlackoutArgs {
                    enabled: true,
                    session_id: Some("old".into()),
                })
                .unwrap();
            assert!(session.snapshot().recovery.is_none());
        }
        let mut state = session.state.lock().unwrap();
        session.observe(&mut state, AudioState::Signal, OutputState::Ready, None);
        assert_eq!(state.snapshot.state, expected);
        assert!(state.snapshot.recovery.is_none());
        assert_eq!(state.snapshot.armed, expected == SessionState::Running);
        if state.snapshot.armed {
            assert_eq!(state.fade_from_ms, elapsed);
        }
        drop(state);
        if expected == SessionState::Degraded {
            session
                .blackout(BlackoutArgs {
                    enabled: false,
                    session_id: Some("current".into()),
                })
                .unwrap();
            assert!(!session.snapshot().armed);
            assert!(
                session
                    .live(LiveArgs {
                        session_id: "current".into(),
                        action: LiveAction::Rearm
                    })
                    .unwrap()
                    .armed
            );
        }
    }
}

#[tokio::test]
async fn preparation_failure_allows_start_after_correction() {
    let session = Session::new(Arc::new(ManualClock::default()), |_| {});
    assert_eq!(
        session
            .test_pattern(TestPatternArgs {
                target: Target::Sim,
                pattern: TestPattern::Identify {
                    lamp_id: "missing".into()
                },
                duration_ms: 1_000.into()
            })
            .unwrap()
            .state,
        SessionState::Starting
    );
    let faulted = wait_state(&session, SessionState::Faulted).await;
    assert!(!faulted.armed);
    assert!(faulted.restore.is_none());
    assert_eq!(
        session.start(start_args()).unwrap().state,
        SessionState::Starting
    );
    assert_eq!(session.stop().await.state, SessionState::Idle);
}

struct Unrestored(core_types::SinkHealth);

impl LightSink for Unrestored {
    fn prepare<'a>(
        &'a mut self,
        _: &'a OutputTarget,
        _: &'a Operation,
    ) -> core_types::PortFuture<'a, Vec<OutputLamp>> {
        Box::pin(async {
            Ok(vec![OutputLamp {
                id: "fixture".into(),
                name: "Fixture".into(),
                archetype: None,
                channels: vec![0],
                position: None,
            }])
        })
    }
    fn submit<'a>(
        &'a mut self,
        _: &'a LightFrame,
        _: &'a Operation,
    ) -> core_types::PortFuture<'a, core_types::Submission> {
        Box::pin(async { Ok(unknown_delivery()) })
    }
    fn health<'a>(
        &'a mut self,
        _: &'a Operation,
    ) -> core_types::PortFuture<'a, core_types::SinkHealth> {
        Box::pin(async { Ok(self.0) })
    }
    fn stop_restore<'a>(
        &'a mut self,
        operation: &'a Operation,
    ) -> core_types::PortFuture<'a, Vec<core_types::RestoreFailure>> {
        assert!(!operation.cancellation.is_cancelled());
        Box::pin(async {
            Ok(vec![core_types::RestoreFailure {
                lamp_id: "fixture".into(),
                error: PortError {
                    kind: core_types::PortErrorKind::Stream,
                    message: "loopback fixture".into(),
                    retryable: true,
                },
            }])
        })
    }
}

#[tokio::test]
async fn restore_retry_and_dismiss_block_other_starts_and_survive_reload() {
    let directory = std::env::temp_dir().join(format!("huebeat-c1-restore-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let journal = directory.join("restore.json");
    let adapters = || SessionAdapters {
        open: Box::new(|clock, _, _, _| {
            let mut ports = SessionPorts::simulation(clock);
            ports.sink = Box::new(Unrestored(core_types::SinkHealth::Ready));
            Ok(ports)
        }),
        retry_restore: Box::new(|_, _| Box::pin(async { Ok(vec![]) })),
        reconnect: None,
        dismiss_restore: None,
        pending_restore: None,
    };
    for action in [RestoreArgsAction::Retry, RestoreArgsAction::Dismiss] {
        let session = Session::with_adapters(
            Arc::new(ManualClock::default()),
            |_| {},
            adapters(),
            Some(journal.clone()),
        );
        assert_eq!(session.snapshot().state, SessionState::Idle);
        session
            .start(StartArgs {
                target: Target::Hue {
                    bridge_id: "fixture".into(),
                    area_id: "fixture".into(),
                },
                ..start_args()
            })
            .unwrap();
        wait_state(&session, SessionState::Running).await;
        let stopped = session.stop().await;
        assert_eq!(stopped.state, SessionState::Faulted);
        assert_eq!(stopped.output_state, OutputState::RestorePending);
        assert!(session.start(start_args()).is_err());
        assert!(session
            .test_pattern(TestPatternArgs {
                target: Target::Sim,
                pattern: TestPattern::Rainbow,
                duration_ms: 1_000.into()
            })
            .is_err());
        let reopened = Session::with_adapters(
            Arc::new(ManualClock::default()),
            |_| {},
            adapters(),
            Some(journal.clone()),
        );
        assert_eq!(reopened.snapshot().restore, stopped.restore);
        reopened
            .blackout(BlackoutArgs {
                enabled: true,
                session_id: None,
            })
            .unwrap();
        let cleared = reopened
            .restore(RestoreArgs {
                restore_id: stopped.restore.unwrap().id,
                action,
            })
            .await
            .unwrap();
        assert_eq!(cleared.state, SessionState::Idle);
        assert!(cleared.blackout);
    }
    std::fs::remove_file(journal).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[tokio::test]
async fn occupied_or_changed_target_stays_dark_until_explicit_rearm() {
    use std::sync::atomic::{AtomicU8, Ordering};
    for (rejection, code) in [(0, FaultCode::AreaBusy), (1, FaultCode::TrustChanged)] {
        let clock = Arc::new(ManualClock::default());
        let status = Arc::new(AtomicU8::new(rejection));
        let current = status.clone();
        let adapters = SessionAdapters {
            open: Box::new(|clock, _, _, _| {
                let mut ports = SessionPorts::simulation(clock);
                ports.sink = Box::new(Unrestored(core_types::SinkHealth::Lost));
                Ok(ports)
            }),
            retry_restore: Box::new(|_, _| Box::pin(async { Ok(Vec::new()) })),
            dismiss_restore: None,
            pending_restore: None,
            reconnect: Some(Box::new(move |_, target, _| {
                assert_eq!(
                    target,
                    &OutputTarget::Hue {
                        bridge_id: "fixture".into(),
                        area_id: "original".into()
                    }
                );
                let outcome = match current.load(Ordering::Relaxed) {
                    0 => ReconnectStatus::Occupied,
                    1 => ReconnectStatus::TargetChanged,
                    _ => ReconnectStatus::SameTarget,
                };
                Box::pin(async move { Ok(outcome) })
            })),
        };
        let session = Session::with_adapters(clock.clone(), |_| {}, adapters, None);
        let id = session
            .start(StartArgs {
                target: Target::Hue {
                    bridge_id: "fixture".into(),
                    area_id: "original".into(),
                },
                ..start_args()
            })
            .unwrap()
            .session_id
            .unwrap();
        let degraded = wait_state(&session, SessionState::Degraded).await;
        assert!(!degraded.armed);
        assert!(degraded.faults.iter().any(|fault| fault.code == code));
        status.store(2, Ordering::Relaxed);
        clock.advance(1_000);
        time::timeout(Duration::from_secs(2), async {
            while session.snapshot().output_state != OutputState::Ready {
                time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
        assert!(!session.snapshot().armed);
        assert!(
            session
                .live(LiveArgs {
                    session_id: id,
                    action: LiveAction::Rearm
                })
                .unwrap()
                .armed
        );
        session.stop().await;
    }
}
