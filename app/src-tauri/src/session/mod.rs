//! Stage 0 session orchestration over the in-memory adapters.

use core_types::sim::{ClickGrid, ClickSource};

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use core_types::{
    linear_to_srgb8, AudioRead, AudioSource, BeatClock, Cancellation, Clock, FrameGovernor,
    FrameMode, InputSelection, LightChannel, LightFrame, LightSink, Operation, OutputLamp,
    OutputTarget, PortError, SafetyPolicy,
};
use serde_json::Number;
use tokio::{sync::watch, task::JoinHandle, time};

use crate::{
    adapters::sim::{SimGovernor, SimSink},
    ipc::{types::*, Constant},
};

const PREPARE_DELAY: Duration = Duration::from_millis(700);
const TICK: Duration = Duration::from_millis(40);

pub enum Event {
    State(Snapshot),
    Telemetry(Telemetry),
}

struct Active {
    id: Id,
    stop: watch::Sender<bool>,
    task: JoinHandle<Result<(), PortError>>,
}

struct State {
    snapshot: Snapshot,
    active: Option<Active>,
    next_id: u64,
    telemetry_seq: u64,
    fade_from_ms: u64,
}

#[derive(Clone)]
pub struct Session {
    state: Arc<Mutex<State>>,
    stop_gate: Arc<tokio::sync::Mutex<()>>,
    clock: Arc<dyn Clock>,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
}

impl Session {
    pub fn new(clock: Arc<dyn Clock>, emit: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                snapshot: idle(false),
                active: None,
                next_id: 0,
                telemetry_seq: 0,
                fade_from_ms: 0,
            })),
            stop_gate: Default::default(),
            clock,
            emit: Arc::new(emit),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = self.state.lock().unwrap().snapshot.clone();
        snapshot.t_ms = self.clock.now_ms().into();
        snapshot
    }

    pub fn start(&self, args: StartArgs) -> Result<Snapshot, Fault> {
        if args.target != Target::Sim {
            return Err(fault(
                FaultCode::BridgeUnavailable,
                FaultSource::Hue,
                "Hue output is unavailable in the mock session",
            ));
        }
        if !matches!(args.input, Input::Synthetic { ref fixture } if fixture == "click") {
            return Err(fault(
                FaultCode::InvalidArgument,
                FaultSource::Input,
                "Select synthetic click input",
            ));
        }

        let mut state = self.state.lock().unwrap();
        if !matches!(
            state.snapshot.state,
            SessionState::Idle | SessionState::Faulted
        ) {
            return Err(fault(
                FaultCode::Busy,
                FaultSource::Session,
                "A session is already active",
            ));
        }
        state.next_id += 1;
        let id = format!("session-{}", state.next_id);
        let snapshot = &mut state.snapshot;
        snapshot.session_id = Some(id.clone());
        snapshot.state = SessionState::Starting;
        snapshot.mode = Some(SessionMode::Show);
        snapshot.target = Some(Target::Sim);
        snapshot.input_state = AudioState::Opening;
        snapshot.output_state = OutputState::Connecting;
        snapshot.faults.clear();

        let (stop, stopped) = watch::channel(false);
        state.active = Some(Active {
            id: id.clone(),
            stop,
            task: tokio::spawn(self.clone().run(id, stopped)),
        });
        Ok(self.publish(&mut state))
    }

    pub async fn stop(&self) -> Snapshot {
        let requested_id = self.snapshot().session_id;
        let _stop = self.stop_gate.lock().await;
        let active = {
            let mut state = self.state.lock().unwrap();
            if requested_id.is_none() || requested_id != state.snapshot.session_id {
                return state.snapshot.clone();
            }
            let Some(active) = state.active.take() else {
                return state.snapshot.clone();
            };
            state.snapshot.state = SessionState::Stopping;
            state.snapshot.armed = false;
            state.snapshot.hold = None;
            self.publish(&mut state);
            active.stop.send_replace(true);
            active
        };

        let cleanup = active.task.await;
        let mut state = self.state.lock().unwrap();
        debug_assert_eq!(state.snapshot.session_id.as_ref(), Some(&active.id));
        let seq = state.snapshot.seq.clone();
        state.snapshot = idle(state.snapshot.blackout);
        state.snapshot.seq = seq;
        if !matches!(cleanup, Ok(Ok(()))) {
            state.snapshot.state = SessionState::Faulted;
            state.snapshot.faults.push(fault(
                FaultCode::StreamFailed,
                FaultSource::Session,
                "Simulator cleanup failed",
            ));
        }
        self.publish(&mut state)
    }

    pub fn blackout(&self, args: BlackoutArgs) -> Result<Snapshot, Fault> {
        let mut state = self.state.lock().unwrap();
        if !args.enabled && args.session_id != state.snapshot.session_id {
            return Err(stale());
        }
        if state.snapshot.blackout == args.enabled {
            return Ok(state.snapshot.clone());
        }
        state.snapshot.blackout = args.enabled;
        if args.enabled {
            state.snapshot.hold = None;
        } else {
            state.fade_from_ms = self.clock.now_ms();
        }
        Ok(self.publish(&mut state))
    }

    pub fn live(&self, args: LiveArgs) -> Result<Snapshot, Fault> {
        let mut state = self.state.lock().unwrap();
        if state.snapshot.session_id.as_ref() != Some(&args.session_id) {
            return Err(stale());
        }
        if state.snapshot.state != SessionState::Running {
            return Err(fault(
                FaultCode::Busy,
                FaultSource::Session,
                "The session is not ready",
            ));
        }
        match args.action {
            LiveAction::Master { value }
                if value.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)) =>
            {
                state.snapshot.master = value;
            }
            LiveAction::Master { .. } => {
                return Err(fault(
                    FaultCode::InvalidArgument,
                    FaultSource::Session,
                    "Master must be between 0 and 1",
                ))
            }
            LiveAction::Rearm if !state.snapshot.blackout => {
                state.snapshot.armed = true;
                state.fade_from_ms = self.clock.now_ms();
            }
            _ => {
                return Err(fault(
                    FaultCode::Unsupported,
                    FaultSource::Session,
                    "Action unavailable in the mock session",
                ))
            }
        }
        Ok(self.publish(&mut state))
    }

    fn publish(&self, state: &mut State) -> Snapshot {
        state.snapshot.seq = (state.snapshot.seq.as_u64().unwrap() + 1).into();
        state.snapshot.t_ms = self.clock.now_ms().into();
        let snapshot = state.snapshot.clone();
        (self.emit)(Event::State(snapshot.clone()));
        snapshot
    }

    async fn run(self, id: Id, mut stopped: watch::Receiver<bool>) -> Result<(), PortError> {
        let mut sink = SimSink::new(self.clock.clone());
        let mut input = ClickSource::default();
        let result = self.stream(&id, &mut stopped, &mut input, &mut sink).await;
        let cleanup = sink.stop_restore(&self.operation()).await;
        let closed = input.close();
        let result = result.and(cleanup.map(|_| ())).and(closed);
        if let Err(error) = &result {
            let mut state = self.state.lock().unwrap();
            if state.snapshot.state != SessionState::Stopping
                && state.snapshot.session_id.as_ref() == Some(&id)
            {
                state.snapshot.state = SessionState::Faulted;
                state.snapshot.armed = false;
                state.snapshot.output_state = OutputState::Off;
                state.snapshot.input_state = AudioState::Off;
                state.snapshot.session_id = None;
                state.snapshot.mode = None;
                state.snapshot.target = None;
                state.snapshot.faults.push(fault(
                    FaultCode::StreamFailed,
                    FaultSource::Session,
                    &error.message,
                ));
                self.publish(&mut state);
            }
        }
        result
    }

    async fn stream(
        &self,
        id: &Id,
        stopped: &mut watch::Receiver<bool>,
        input: &mut ClickSource,
        sink: &mut SimSink,
    ) -> Result<(), PortError> {
        tokio::select! {
            biased;
            _ = stopped.changed() => return Ok(()),
            _ = time::sleep(PREPARE_DELAY) => {}
        }
        let operation = self.operation();
        input.open(
            &InputSelection::Synthetic {
                fixture: "click".into(),
            },
            &operation,
        )?;
        let lamps = sink.prepare(&OutputTarget::Sim, &operation).await?;
        {
            let mut state = self.state.lock().unwrap();
            if state.snapshot.state != SessionState::Starting
                || state.snapshot.session_id.as_ref() != Some(id)
            {
                return Ok(());
            }
            state.fade_from_ms = self.clock.now_ms();
            state.snapshot.state = SessionState::Running;
            state.snapshot.input_state = AudioState::Signal;
            state.snapshot.output_state = OutputState::Ready;
            state.snapshot.armed = !state.snapshot.blackout;
            state.snapshot.area = Some(sim_area(lamps));
            state.snapshot.active_scene_id = Some("sim".into());
            self.publish(&mut state);
        }

        let mut beat = ClickGrid::default();
        let mut governor = SimGovernor;
        loop {
            tokio::select! {
                biased;
                _ = stopped.changed() => return Ok(()),
                _ = time::sleep(TICK) => {}
            }
            let now = self.clock.now_ms();
            let mut peak = 0.0_f32;
            let mut squares = 0.0_f32;
            let mut samples = 0;
            for _ in 0..8 {
                let block = input.read(now)?;
                if block == AudioRead::Pending {
                    break;
                }
                if let AudioRead::Block(block) = &block {
                    for &sample in &block.interleaved {
                        peak = peak.max(sample.abs());
                        squares += sample * sample;
                    }
                    samples += block.interleaved.len();
                }
                beat.feed(block, now);
            }
            let grid = wire_grid(beat.snapshot(now));
            let (frame, mode) = {
                let state = self.state.lock().unwrap();
                if state.snapshot.state != SessionState::Running {
                    return Ok(());
                }
                let mode = if state.snapshot.blackout || !state.snapshot.armed {
                    FrameMode::ForcedBlack
                } else {
                    FrameMode::Standard
                };
                let fade = (now.saturating_sub(state.fade_from_ms) as f32 / 1_000.0).min(1.0);
                let phase = grid.phase.as_ref().and_then(Number::as_f64).unwrap_or(1.0) as f32;
                let level = (0.2 + 0.8 * (1.0 - phase).powi(3))
                    * fade
                    * state.snapshot.master.as_f64().unwrap() as f32;
                let frame = LightFrame {
                    channels: vec![LightChannel {
                        lamp_id: "sim-1".into(),
                        channel_id: 0,
                        rgb: [0.08 * level, 0.4 * level, level],
                    }],
                };
                (frame, mode)
            };
            let governed = governor.apply(now, &SafetyPolicy::default(), mode, frame);
            let delivery = sink.submit(&governed.frame, &self.operation()).await?;
            let mut state = self.state.lock().unwrap();
            if state.snapshot.state != SessionState::Running
                || state.snapshot.session_id.as_ref() != Some(id)
            {
                return Ok(());
            }
            state.telemetry_seq += 1;
            state.snapshot.grid = grid.clone();
            let channels = governed
                .frame
                .channels
                .iter()
                .map(|channel| {
                    let rgb = linear_to_srgb8(channel.rgb);
                    LampFrameChannelsItem {
                        channel_id: channel.channel_id.into(),
                        rgb: [rgb.r.into(), rgb.g.into(), rgb.b.into()],
                    }
                })
                .collect();
            (self.emit)(Event::Telemetry(Telemetry {
                version: Constant,
                seq: state.telemetry_seq.into(),
                t_ms: now.into(),
                session_id: Some(id.clone()),
                monitor_id: None,
                grid,
                meter: Meter {
                    input_state: AudioState::Signal,
                    rms_dbfs: dbfs((squares / samples.max(1) as f32).sqrt()),
                    peak_dbfs: dbfs(peak),
                    clipping: peak >= 1.0,
                    energy: [number(peak), 0.into(), 0.into(), 0.into()],
                    audio_drops: 0.into(),
                },
                lamps: vec![LampFrame {
                    lamp_id: "sim-1".into(),
                    channels,
                    delivery: match delivery.delivery {
                        core_types::Delivery::NotSent => Delivery::NotSent,
                        core_types::Delivery::Simulated => Delivery::Simulated,
                        core_types::Delivery::SentUnconfirmed => Delivery::SentUnconfirmed,
                        core_types::Delivery::Unknown => Delivery::Unknown,
                    },
                    last_sent_at_ms: delivery.last_sent_at_ms.map(Number::from),
                }],
                frame_drops: 0.into(),
                scheduler_late_ms: 0.into(),
                limited: governed.general_limited || governed.red_limited,
                section: TelemetrySection::Unknown,
                section_confidence: 0.into(),
            }));
        }
    }

    fn operation(&self) -> Operation {
        Operation {
            deadline_ms: self.clock.now_ms() + 2_000,
            cancellation: Cancellation::default(),
        }
    }
}

fn sim_area(lamps: Vec<OutputLamp>) -> Area {
    Area {
        id: "sim".into(),
        name: "Simulation".into(),
        availability: AreaAvailability::Available,
        lamps: lamps
            .into_iter()
            .map(|lamp| Lamp {
                id: lamp.id,
                name: lamp.name,
                channels: lamp.channels.into_iter().map(Number::from).collect(),
                position: lamp.position.map(|position| position.map(number)),
                bridge_position: None,
                role: None,
            })
            .collect(),
    }
}

fn idle(blackout: bool) -> Snapshot {
    Snapshot {
        version: Constant,
        seq: 0.into(),
        t_ms: 0.into(),
        session_id: None,
        state: SessionState::Idle,
        mode: None,
        target: None,
        input_state: AudioState::Off,
        output_state: OutputState::Off,
        armed: false,
        blackout,
        freeze: false,
        hold: None,
        master: 1.into(),
        grid: wire_grid(ClickGrid::default().snapshot(0)),
        faults: Vec::new(),
        area: None,
        settings_revision: 0.into(),
        restore: None,
        active_scene_id: None,
        pending_cue: None,
        transition_until_ms: None,
        color: ColorChoice::Scene,
        genre_id: None,
        palette_id: None,
    }
}

fn wire_grid(grid: core_types::Grid) -> Grid {
    Grid {
        source: match grid.source {
            core_types::GridSource::Audio => GridSource::Audio,
            core_types::GridSource::Manual => GridSource::Manual,
            core_types::GridSource::External => GridSource::External,
        },
        sync: match grid.sync {
            core_types::GridSync::Locked => GridSync::Locked,
            core_types::GridSync::Holding => GridSync::Holding,
            core_types::GridSync::Free => GridSync::Free,
        },
        bpm: grid.bpm.map(number),
        confidence: number(grid.confidence),
        next_beat_ms: grid.next_beat_ms.map(Number::from),
        next_bar_ms: grid.next_bar_ms.map(Number::from),
        beat_in_bar: grid.beat_in_bar.map(Number::from),
        phase: grid.phase.map(number),
        beats_per_bar: Constant,
    }
}

fn number(value: f32) -> Number {
    Number::from_f64(f64::from(value)).expect("finite simulated value")
}

fn dbfs(amplitude: f32) -> Option<Number> {
    (amplitude > 0.0).then(|| number(20.0 * amplitude.log10()))
}

pub fn fault(code: FaultCode, source: FaultSource, message: &str) -> Fault {
    Fault {
        code,
        source,
        retryable: false,
        message: message.into(),
        lamp_ids: Vec::new(),
    }
}

fn stale() -> Fault {
    fault(
        FaultCode::StaleSession,
        FaultSource::Session,
        "The session ID has changed",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::sim::ManualClock;
    use std::sync::Arc;

    fn start_args() -> StartArgs {
        StartArgs {
            input: Input::Synthetic {
                fixture: "click".into(),
            },
            target: Target::Sim,
        }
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
}
