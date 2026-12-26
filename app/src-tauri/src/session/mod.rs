//! Session ownership, safety controls, and orchestration over the runtime ports.

use core_types::sim::{ClickGrid, ClickSource};

pub(crate) mod input;
mod restore;
pub(crate) mod trial;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use core_types::{
    linear_to_srgb8, AudioRead, AudioSource, BeatClock, BeatUpdate, Cancellation, Clock,
    FrameGovernor, FrameMode, InputSelection, LightChannel, LightFrame, LightSink, Operation,
    OutputLamp, OutputTarget, PortError,
};
use genre::GenreClassifier;
use serde_json::Number;
use tokio::{sync::watch, time};

use crate::{
    adapters::sim::{SimGovernor, SimSink},
    ipc::{types::*, Constant},
};

const PREPARE_DELAY: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 700 });
const TICK: Duration = Duration::from_millis(20);
const SLOW_RENDER: &str = "描画が遅れ、照明に送信できていません。ほかの重い処理を止めてください。";

pub struct SessionPorts {
    pub input: Box<dyn AudioSource>,
    pub beat: Box<dyn BeatClock>,
    pub sink: Box<dyn LightSink>,
    pub governor: Box<dyn FrameGovernor>,
    pub renderer: Box<dyn ShowRenderer>,
}

pub trait ShowRenderer: Send {
    fn render(
        &mut self,
        _now_ms: u64,
        snapshot: &Snapshot,
        show: &ShowSettings,
        lamps: &[OutputLamp],
        beat: &BeatUpdate,
        policy: &core_types::SafetyPolicy,
    ) -> LightFrame;
    fn transition_until_ms(&self) -> Option<u64> {
        None
    }
}

struct SimRenderer;

impl ShowRenderer for SimRenderer {
    fn render(
        &mut self,
        _now_ms: u64,
        snapshot: &Snapshot,
        show: &ShowSettings,
        lamps: &[OutputLamp],
        beat: &BeatUpdate,
        _policy: &core_types::SafetyPolicy,
    ) -> LightFrame {
        let phase = beat.grid.phase.unwrap_or(1.0);
        let level = 0.2 + 0.8 * (1.0 - phase).powi(3);
        let palette_id = match &snapshot.color {
            ColorChoice::Scene => show
                .scenes
                .iter()
                .find(|scene| Some(&scene.id) == snapshot.active_scene_id.as_ref())
                .map(|scene| &scene.palette_id),
            ColorChoice::Fixed { palette_id } => Some(palette_id),
            ColorChoice::Genre => None,
        };
        let rgb = palette_id
            .and_then(|id| show.palettes.iter().find(|palette| &palette.id == id))
            .map_or([0.08, 0.4, 1.0], |palette| {
                palette.colors[0].clone().map(|value| {
                    let srgb = value.as_f64().unwrap() as f32 / 255.0;
                    if srgb <= 0.04045 {
                        srgb / 12.92
                    } else {
                        ((srgb + 0.055) / 1.055).powf(2.4)
                    }
                })
            });
        lamp_frame(lamps, rgb.map(|value| value * level), None)
    }
}

impl SessionPorts {
    pub fn simulation(clock: Arc<dyn Clock>) -> Self {
        Self {
            input: Box::<ClickSource>::default(),
            beat: Box::<ClickGrid>::default(),
            sink: Box::new(SimSink::new(clock)),
            governor: Box::new(SimGovernor),
            renderer: Box::new(SimRenderer),
        }
    }
}

type OpenPorts = dyn Fn(
        Arc<dyn Clock>,
        Option<&InputSelection>,
        &OutputTarget,
        &AnalyzerSettings,
    ) -> Result<SessionPorts, Fault>
    + Send
    + Sync;
type RetryRestore = dyn for<'a> Fn(
        &'a Restore,
        &'a Operation,
    ) -> core_types::PortFuture<'a, Vec<core_types::RestoreFailure>>
    + Send
    + Sync;
type Reconnect = dyn for<'a> Fn(
        &'a mut dyn LightSink,
        &'a OutputTarget,
        &'a Operation,
    ) -> core_types::PortFuture<'a, ReconnectStatus>
    + Send
    + Sync;

pub use core_types::OutputRecovery as ReconnectStatus;

pub struct SessionAdapters {
    /// Selects ports locally. Network and device operations run during preparation.
    pub open: Box<OpenPorts>,
    pub retry_restore: Box<RetryRestore>,
    pub dismiss_restore: Option<Box<dyn Fn(&Restore) -> Result<(), Fault> + Send + Sync>>,
    pub pending_restore: Option<Box<dyn Fn() -> Result<Option<Restore>, Fault> + Send + Sync>>,
    pub reconnect: Option<Box<Reconnect>>,
}

impl SessionAdapters {
    #[cfg(test)]
    pub fn simulation() -> Self {
        Self {
            open: Box::new(|clock, input, target, _| {
                if *target != OutputTarget::Sim {
                    return Err(fault(
                        FaultCode::BridgeUnavailable,
                        FaultSource::Hue,
                        "Hue output is unavailable until its adapter is connected",
                    ));
                }
                if input.is_some_and(|input| !matches!(input, InputSelection::Synthetic { fixture } if fixture == "click")) {
                    return Err(fault(FaultCode::InvalidArgument, FaultSource::Input, "Select synthetic click input"));
                }
                Ok(SessionPorts::simulation(clock))
            }),
            retry_restore: Box::new(|_, _| {
                Box::pin(async {
                    Err(PortError {
                        kind: core_types::PortErrorKind::RestorePending,
                        message: "The Hue restoration adapter is unavailable".into(),
                        retryable: true,
                    })
                })
            }),
            reconnect: None,
            dismiss_restore: None,
            pending_restore: None,
        }
    }
}

struct Run {
    id: Id,
    stopped: watch::Receiver<bool>,
    cancellation: Cancellation,
    duration_ms: Option<u64>,
    selection: Option<InputSelection>,
    target: OutputTarget,
    ports: SessionPorts,
    update: Arc<tokio::sync::Notify>,
}

struct Completed {
    result: Result<(), PortError>,
    failures: Vec<core_types::RestoreFailure>,
    lamps: Vec<OutputLamp>,
}

fn output_target(target: &Target) -> OutputTarget {
    match target {
        Target::Sim => OutputTarget::Sim,
        Target::Hue { bridge_id, area_id } => OutputTarget::Hue {
            bridge_id: bridge_id.clone(),
            area_id: area_id.clone(),
        },
    }
}

pub fn input_selection(input: Input) -> InputSelection {
    let pair = |channels: ChannelPair| channels.map(|channel| channel.as_f64().unwrap() as u16);
    match input {
        Input::Synthetic { fixture } => InputSelection::Synthetic { fixture },
        Input::Loopback {
            device_id,
            channels,
        } => InputSelection::Loopback {
            device_id,
            channels: channels.map(pair),
        },
        Input::Line {
            device_id,
            channels,
        } => InputSelection::Line {
            device_id,
            channels: channels.map(pair),
        },
    }
}

pub enum Event {
    State(Snapshot),
    Telemetry(Telemetry),
    Analysis(AnalysisDetail),
    #[cfg(test)]
    FrameTiming {
        now: u64,
        late: u64,
        click: Option<u64>,
        detected: Option<u64>,
        rendered: Option<u64>,
        levels: [f32; 2],
        limited: bool,
        sample_ms: Option<u64>,
        sent_ms: u64,
    },
}

struct Active {
    stop: watch::Sender<bool>,
    cancellation: Cancellation,
    done: watch::Receiver<bool>,
    update: Arc<tokio::sync::Notify>,
    #[cfg(test)]
    abort: tokio::task::AbortHandle,
}

struct State {
    trial: Option<trial::Trial>,
    snapshot: Snapshot,
    active: Option<Active>,
    next_id: u64,
    stop_generation: u64,
    telemetry_seq: u64,
    last_telemetry_ms: Option<u64>,
    fade_from_ms: u64,
    degraded_since: Option<u64>,
    auto_rearm: bool,
    output: OutputSettings,
    desired_target: Option<Target>,
    desired_target_at_start: Option<Target>,
    layout: LayoutSettings,
    show: ShowSettings,
    next_cue: u64,
    analyzer: AnalyzerSettings,
    beat_commands: Vec<core_types::BeatControl>,
    analysis_enabled: bool,
    analysis_seq: u64,
    last_analysis_ms: Option<u64>,
    osc_target: Option<String>,
    genre_override: Option<Id>,
    detected_genre: Option<Id>,
    genre_scores: Vec<AnalysisDetailGenreScoresItem>,
    base_area: Option<Area>,
    restore_busy: bool,
    performance: bool,
    journal_fault: bool,
    in_flight_frame: Cancellation,
    used_holds: HashSet<Id>,
    hold_deadline: u64,
}

#[derive(Clone)]
pub struct Session {
    state: Arc<Mutex<State>>,
    clock: Arc<dyn Clock>,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
    adapters: Arc<SessionAdapters>,
    journal: Option<PathBuf>,
    settings_gate: Arc<Mutex<()>>,
}

impl Session {
    #[cfg(test)]
    pub fn new(clock: Arc<dyn Clock>, emit: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self::with_adapters(clock, emit, SessionAdapters::simulation(), None)
    }

    pub fn with_adapters(
        clock: Arc<dyn Clock>,
        emit: impl Fn(Event) + Send + Sync + 'static,
        adapters: SessionAdapters,
        journal: Option<PathBuf>,
    ) -> Self {
        let mut snapshot = idle(false);
        let settings = crate::settings::defaults().settings;
        let journal_fault = restore::load(journal.as_deref(), &mut snapshot);
        Self {
            adapters: Arc::new(adapters),
            settings_gate: Arc::new(Mutex::new(())),
            journal,
            state: Arc::new(Mutex::new(State {
                trial: None,
                snapshot,
                active: None,
                next_id: 0,
                stop_generation: 0,
                telemetry_seq: 0,
                last_telemetry_ms: None,
                fade_from_ms: 0,
                degraded_since: None,
                auto_rearm: false,
                output: settings.output,
                desired_target: None,
                desired_target_at_start: None,
                layout: LayoutSettings { lamps: Vec::new() },
                show: settings.show,
                next_cue: 0,
                analyzer: settings.analyzer,
                beat_commands: Vec::new(),
                analysis_enabled: false,
                analysis_seq: 0,
                last_analysis_ms: None,
                osc_target: None,
                genre_override: None,
                detected_genre: None,
                genre_scores: Vec::new(),
                base_area: None,
                restore_busy: false,
                performance: false,
                journal_fault,
                in_flight_frame: Cancellation::default(),
                used_holds: HashSet::new(),
                hold_deadline: 0,
            })),
            clock,
            emit: Arc::new(emit),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let state = self.state.lock().unwrap();
        let mut snapshot = state.snapshot.clone();
        let now = self.clock.now_ms();
        snapshot.t_ms = now.into();
        snapshot.recovery = recovery(&state, now);
        snapshot
    }

    pub fn stop_generation(&self) -> u64 {
        self.state.lock().unwrap().stop_generation
    }

    #[cfg(test)]
    pub fn start(&self, args: StartArgs) -> Result<Snapshot, Fault> {
        self.start_if_current(args, self.stop_generation())
    }

    pub fn start_if_current(&self, args: StartArgs, generation: u64) -> Result<Snapshot, Fault> {
        if matches!(
            &args.input,
            Input::Line {
                device_id: None,
                ..
            } | Input::Line { channels: None, .. }
        ) {
            return Err(fault(
                FaultCode::InvalidArgument,
                FaultSource::Input,
                "Select a device and channel pair for line input",
            ));
        }
        self.begin(
            args.target,
            SessionMode::Show,
            Some(args.input),
            None,
            generation,
        )
    }

    pub fn test_pattern(&self, args: TestPatternArgs) -> Result<Snapshot, Fault> {
        self.begin(
            args.target,
            SessionMode::Test {
                pattern: args.pattern,
            },
            None,
            args.duration_ms.as_f64().map(|ms| ms as u64),
            self.stop_generation(),
        )
    }

    pub(crate) fn reserve_performance(&self) -> bool {
        let mut s = self.state.lock().unwrap();
        if s.active.is_some() || s.restore_busy || s.performance || s.journal_fault {
            return false;
        }
        s.performance = true;
        true
    }
    pub(crate) fn release_performance(&self, pending: Result<Option<Restore>, Fault>) {
        let mut s = self.state.lock().unwrap();
        match pending {
            Ok(None) => {
                s.snapshot.restore = None;
                s.snapshot.state = SessionState::Idle;
                s.snapshot.output_state = OutputState::Off;
                s.snapshot
                    .faults
                    .retain(|f| f.code != FaultCode::RestorePending);
            }
            Ok(Some(job)) => restore::mark_pending(&mut s.snapshot, Some(job)),
            Err(_) => {
                s.journal_fault = true;
                restore::mark_pending(&mut s.snapshot, None);
            }
        }
        s.performance = false;
        self.publish(&mut s);
    }
    fn begin(
        &self,
        target: Target,
        mode: SessionMode,
        input: Option<Input>,
        duration_ms: Option<u64>,
        stop_generation: u64,
    ) -> Result<Snapshot, Fault> {
        let _settings = self.settings_gate.lock().unwrap();
        let mut state = self.state.lock().unwrap();
        if state.performance || state.stop_generation != stop_generation {
            return Err(fault(
                FaultCode::Busy,
                FaultSource::Session,
                "Start was cancelled by STOP",
            ));
        }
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
        if state.snapshot.restore.is_some() || state.journal_fault {
            return Err(restore::pending_fault());
        }
        let selection = input.map(input_selection);
        let output_target = output_target(&target);
        let ports = (self.adapters.open)(
            self.clock.clone(),
            selection.as_ref(),
            &output_target,
            &state.analyzer,
        )?;
        state.next_id += 1;
        state.last_telemetry_ms = None;
        state.last_analysis_ms = None;
        let id = format!("session-{}", state.next_id);
        state.degraded_since = None;
        state.auto_rearm = false;
        state.used_holds.clear();
        state.beat_commands.clear();
        state.genre_override = None;
        state.detected_genre = None;
        state.genre_scores.clear();
        state.desired_target_at_start = state.desired_target.clone();
        state.trial = (mode == SessionMode::Trial)
            .then(|| trial::Trial::new(self.clock.now_ms(), state.snapshot.master.clone()));
        let snapshot = &mut state.snapshot;
        if mode == SessionMode::Trial {
            snapshot.master = number(1.0);
        }
        snapshot.session_id = Some(id.clone());
        snapshot.state = SessionState::Starting;
        snapshot.mode = Some(mode);
        snapshot.target = Some(target);
        snapshot.input_state = if selection.is_some() {
            AudioState::Opening
        } else {
            AudioState::Off
        };
        snapshot.output_state = OutputState::Connecting;
        snapshot
            .faults
            .retain(|fault| matches!(fault.source, FaultSource::Settings | FaultSource::Control));

        let (stop, stopped) = watch::channel(false);
        let (completed, done) = watch::channel(false);
        let cancellation = Cancellation::default();
        let update = Arc::new(tokio::sync::Notify::new());
        let worker = tokio::spawn(self.clone().run(Run {
            id: id.clone(),
            stopped,
            cancellation: cancellation.clone(),
            duration_ms,
            selection,
            target: output_target,
            ports,
            update: update.clone(),
        }));
        state.active = Some(Active {
            stop,
            cancellation,
            done,
            update,
            #[cfg(test)]
            abort: worker.abort_handle(),
        });
        let session = self.clone();
        tokio::spawn(async move {
            session.finish(&id, worker.await);
            completed.send_replace(true);
        });
        Ok(self.publish(&mut state))
    }

    #[cfg(test)]
    pub(crate) fn abort_worker_for_fixture(&self) {
        if let Some(active) = &self.state.lock().unwrap().active {
            active.abort.abort();
        }
    }

    pub async fn stop(&self) -> Snapshot {
        let mut done = {
            let mut state = self.state.lock().unwrap();
            state.stop_generation += 1;
            let Some(active) = state.active.as_ref() else {
                return state.snapshot.clone();
            };
            let done = active.done.clone();
            if state.snapshot.state != SessionState::Stopping {
                active.cancellation.cancel();
                active.stop.send_replace(true);
                state.in_flight_frame.cancel();
                state.snapshot.state = SessionState::Stopping;
                state.snapshot.armed = false;
                state.snapshot.hold = None;
                self.publish(&mut state);
            }
            done
        };
        let _ = done.wait_for(|value| *value).await;
        self.snapshot()
    }

    fn finish(&self, id: &Id, cleanup: Result<Completed, tokio::task::JoinError>) {
        let durable = cleanup
            .is_err()
            .then(|| self.adapters.pending_restore.as_ref().map(|load| load()))
            .flatten();
        let mut state = self.state.lock().unwrap();
        if state.snapshot.session_id.as_ref() != Some(id) {
            return;
        }
        state.active = None;
        state.base_area = None;
        let target = state.snapshot.target.clone();
        let control_faults: Vec<_> = state
            .snapshot
            .faults
            .iter()
            .filter(|fault| matches!(fault.source, FaultSource::Settings | FaultSource::Control))
            .cloned()
            .collect();
        let seq = state.snapshot.seq.clone();
        let settings_revision = state.snapshot.settings_revision.clone();
        let master = state
            .trial
            .as_ref()
            .map_or_else(|| state.snapshot.master.clone(), |t| t.master.clone());
        state.snapshot = idle(state.snapshot.blackout);
        state.snapshot.master = master;
        state.snapshot.seq = seq;
        state.snapshot.settings_revision = settings_revision;
        state.snapshot.faults = control_faults;
        match durable {
            Some(Ok(Some(pending))) => restore::mark_pending(&mut state.snapshot, Some(pending)),
            Some(Err(error)) => {
                state.journal_fault = true;
                restore::mark_pending(&mut state.snapshot, None);
                state.snapshot.faults.push(error);
            }
            _ => {}
        }
        if let (Some(Target::Hue { bridge_id, area_id }), Ok(completed)) = (&target, &cleanup) {
            if !completed.failures.is_empty() {
                let pending = Restore {
                    id: id.clone(),
                    target: RestoreTarget {
                        kind: RestoreTargetKind::Hue,
                        bridge_id: bridge_id.clone(),
                        area_id: area_id.clone(),
                    },
                    pending: restore::items(&completed.failures, &completed.lamps),
                };
                if restore::store(self.journal.as_deref(), Some(&pending)).is_err() {
                    state.snapshot.faults.push(restore::journal_fault());
                }
                restore::mark_pending(&mut state.snapshot, Some(pending));
            }
        }
        if !matches!(cleanup, Ok(Completed { result: Ok(()), .. })) {
            state.snapshot.state = SessionState::Faulted;
            let problem = match cleanup {
                Ok(Completed {
                    result: Err(error), ..
                }) => session_fault(error),
                _ => fault(
                    FaultCode::StreamFailed,
                    FaultSource::Session,
                    "The session worker failed",
                ),
            };
            state.snapshot.faults.push(problem);
        }
        self.publish(&mut state);
    }

    pub async fn restore(&self, args: RestoreArgs) -> Result<Snapshot, Fault> {
        let pending = {
            let mut state = self.state.lock().unwrap();
            let Some(pending) = state
                .snapshot
                .restore
                .clone()
                .filter(|restore| restore.id == args.restore_id)
            else {
                return Err(fault(
                    FaultCode::InvalidArgument,
                    FaultSource::Session,
                    "The restoration ID has changed",
                ));
            };
            if state.restore_busy || state.performance {
                return Err(fault(
                    FaultCode::Busy,
                    FaultSource::Session,
                    "A restoration is in progress",
                ));
            }
            state.restore_busy = true;
            pending
        };
        let session = self.clone();
        tokio::spawn(async move { session.complete_restore(pending, args.action).await })
            .await
            .map_err(|_| restore::pending_fault())?
    }

    async fn complete_restore(
        &self,
        mut pending: Restore,
        action: RestoreArgsAction,
    ) -> Result<Snapshot, Fault> {
        let result = match action {
            RestoreArgsAction::Dismiss => {
                if let Some(dismiss) = &self.adapters.dismiss_restore {
                    if let Err(error) = dismiss(&pending) {
                        self.state.lock().unwrap().restore_busy = false;
                        return Err(error);
                    }
                }
                Ok(Vec::new())
            }
            RestoreArgsAction::Retry => {
                (self.adapters.retry_restore)(&pending, &self.operation_for(8_000)).await
            }
        };
        let mut state = self.state.lock().unwrap();
        state.restore_busy = false;
        let failures = result.map_err(|_| restore::pending_fault())?;
        if failures.is_empty() {
            restore::store(self.journal.as_deref(), None).map_err(|_| restore::journal_fault())?;
            state.snapshot.restore = None;
            state.snapshot.state = SessionState::Idle;
            state.snapshot.output_state = OutputState::Off;
            state
                .snapshot
                .faults
                .retain(|fault| fault.code != FaultCode::RestorePending);
        } else {
            let mut items = restore::items(&failures, &[]);
            for item in &mut items {
                if let Some(old) = pending
                    .pending
                    .iter()
                    .find(|old| old.lamp_id == item.lamp_id)
                {
                    item.name.clone_from(&old.name);
                }
            }
            pending.pending = items;
            restore::store(self.journal.as_deref(), Some(&pending))
                .map_err(|_| restore::journal_fault())?;
            state.snapshot.restore = Some(pending);
        }
        Ok(self.publish(&mut state))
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
        if let Some(t) = &mut state.trial {
            t.last_input = self.clock.now_ms();
        }
        if args.enabled {
            state.snapshot.hold = None;
            state.auto_rearm = false;
            state.in_flight_frame.cancel();
            if let Some(active) = &state.active {
                active.update.notify_one();
            }
        } else {
            state.fade_from_ms = self.clock.now_ms();
        }
        Ok(self.publish(&mut state))
    }

    pub fn live(&self, args: LiveArgs) -> Result<Snapshot, Fault> {
        let mut state = self.state.lock().unwrap();
        if state.snapshot.mode == Some(SessionMode::Trial) && args.action != LiveAction::Rearm {
            return Err(stale());
        }
        if state.snapshot.session_id.as_ref() != Some(&args.session_id) {
            return Err(stale());
        }
        if state.snapshot.state == SessionState::Degraded
            && args.action == LiveAction::Rearm
            && can_rearm(&state.snapshot)
        {
            self.arm(&mut state);
            return Ok(self.publish(&mut state));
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
            LiveAction::Rearm if can_rearm(&state.snapshot) => self.arm(&mut state),
            LiveAction::Freeze { enabled } => state.snapshot.freeze = enabled,
            LiveAction::Tap => queue_beat(&mut state, core_types::BeatControl::Tap)?,
            LiveAction::MarkDownbeat => {
                queue_beat(&mut state, core_types::BeatControl::MarkDownbeat)?
            }
            LiveAction::TempoOverride { bpm } => queue_beat(
                &mut state,
                core_types::BeatControl::Override(bpm.as_ref().map(float)),
            )?,
            LiveAction::TempoScale { ratio } => queue_beat(
                &mut state,
                core_types::BeatControl::Scale(float(&ratio.into())),
            )?,
            LiveAction::Nudge { delta_ms } => queue_beat(
                &mut state,
                core_types::BeatControl::Nudge(float(&delta_ms) as i32),
            )?,
            LiveAction::LatencyOffset { offset_ms } => queue_beat(
                &mut state,
                core_types::BeatControl::LatencyOffset(float(&offset_ms) as i32),
            )?,
            LiveAction::PaletteOverride { genre_id } => {
                if genre_id.as_ref().is_some_and(|id| {
                    !core_types::Genre::ALL
                        .iter()
                        .any(|genre| genre.as_str() == id)
                }) {
                    return Err(fault(
                        FaultCode::InvalidArgument,
                        FaultSource::Scene,
                        "Genre does not exist",
                    ));
                }
                state.genre_override = genre_id;
                state.snapshot.genre_id = state
                    .genre_override
                    .clone()
                    .or_else(|| state.detected_genre.clone());
            }
            LiveAction::Cue { scene_id, when }
                if state.snapshot.mode == Some(SessionMode::Show) =>
            {
                self.cue(&mut state, scene_id, when)?;
            }
            LiveAction::CancelCue => state.snapshot.pending_cue = None,
            LiveAction::FireNext => {
                if let Some(cue) = state.snapshot.pending_cue.take() {
                    state.snapshot.active_scene_id = Some(cue.scene_id);
                }
            }
            LiveAction::Color { choice } if state.snapshot.mode == Some(SessionMode::Show) => {
                if matches!(&choice, ColorChoice::Fixed { palette_id } if !state.show.palettes.iter().any(|palette| &palette.id == palette_id))
                {
                    return Err(fault(
                        FaultCode::InvalidArgument,
                        FaultSource::Scene,
                        "The palette does not exist",
                    ));
                }
                state.snapshot.color = choice;
            }
            LiveAction::Hold {
                effect: HoldKind::White,
                hold_id,
                phase,
            } => self.white(&mut state, hold_id, phase)?,
            LiveAction::Hold {
                effect: HoldKind::Strobe,
                ..
            } => {
                return Err(fault(
                    FaultCode::Unsupported,
                    FaultSource::Session,
                    "Strobe is reserved for a later release",
                ))
            }
            LiveAction::Rearm | LiveAction::Cue { .. } | LiveAction::Color { .. } => {
                return Err(fault(
                    FaultCode::Busy,
                    FaultSource::Session,
                    "The current session state prevents this action",
                ));
            }
        }
        Ok(self.publish(&mut state))
    }

    fn white(
        &self,
        state: &mut State,
        hold_id: Id,
        phase: LiveActionHoldPhase,
    ) -> Result<(), Fault> {
        let now = self.clock.now_ms();
        let matches = state.snapshot.hold.as_ref().is_some_and(|hold| {
            hold.hold_id == hold_id && hold.expires_at_ms.as_u64().unwrap() > now
        });
        match phase {
            LiveActionHoldPhase::End => {
                if matches {
                    state.snapshot.hold = None;
                }
            }
            LiveActionHoldPhase::Start if !state.snapshot.blackout && state.snapshot.armed => {
                if state.used_holds.insert(hold_id.clone()) {
                    let ttl = state.output.white_max_hold_ms.as_f64().unwrap() as u64;
                    state.hold_deadline = now.saturating_add(ttl);
                    state.snapshot.hold = Some(Hold {
                        kind: HoldKind::White,
                        hold_id,
                        expires_at_ms: state.hold_deadline.min(now.saturating_add(750)).into(),
                    });
                } else if !matches {
                    return Err(fault(
                        FaultCode::Busy,
                        FaultSource::Session,
                        "The white hold ID expired",
                    ));
                }
            }
            LiveActionHoldPhase::Refresh if matches => {
                state.snapshot.hold.as_mut().unwrap().expires_at_ms =
                    state.hold_deadline.min(now.saturating_add(750)).into();
            }
            _ => {
                return Err(fault(
                    FaultCode::Busy,
                    FaultSource::Session,
                    "White is unavailable or the hold expired",
                ))
            }
        }
        Ok(())
    }

    fn cue(&self, state: &mut State, scene_id: Id, when: CueWhen) -> Result<(), Fault> {
        if !state.show.scenes.iter().any(|scene| scene.id == scene_id) {
            return Err(fault(
                FaultCode::InvalidArgument,
                FaultSource::Scene,
                "The scene does not exist",
            ));
        }
        if when == CueWhen::Now {
            state.snapshot.pending_cue = None;
            state.snapshot.active_scene_id = Some(scene_id);
        } else {
            state.next_cue += 1;
            let due_ms = match when {
                CueWhen::Beat => &state.snapshot.grid.next_beat_ms,
                _ => &state.snapshot.grid.next_bar_ms,
            };
            state.snapshot.pending_cue = Some(Cue {
                id: format!("cue-{}", state.next_cue),
                scene_id,
                when,
                due_ms: due_ms.clone(),
            });
        }
        Ok(())
    }

    pub fn apply_settings(&self, settings: &SettingsState) {
        let mut state = self.state.lock().unwrap();
        state.output = settings.settings.output.clone();
        state.analyzer = settings.settings.analyzer.clone();
        state.osc_target = settings.settings.osc.target.clone();
        if state.desired_target != settings.settings.target {
            state.auto_rearm = false;
            state.desired_target = settings.settings.target.clone();
        }
        state.layout = settings.settings.layout.clone();
        state.show = settings.settings.show.clone();
        if let (Some(target), Some(mut area)) = (&state.snapshot.target, state.base_area.clone()) {
            apply_layout(&mut area, target, &state.layout);
            state.snapshot.area = Some(area);
        }
        state.snapshot.settings_revision = settings.revision.clone();
        self.publish(&mut state);
    }

    pub fn update_settings(
        &self,
        store: &mut crate::settings::Store,
        args: UpdateSettingsArgs,
    ) -> Result<SettingsState, Fault> {
        let _settings = self.settings_gate.lock().unwrap();
        if self.state.lock().unwrap().active.is_some() {
            let current = store.state().settings;
            let patch = &args.patch;
            if patch
                .input
                .as_ref()
                .is_some_and(|value| value != &current.input)
                || patch
                    .target
                    .as_ref()
                    .is_some_and(|value| value != &current.target)
                || patch
                    .analyzer
                    .as_ref()
                    .is_some_and(|value| value != &current.analyzer)
                || patch
                    .output
                    .as_ref()
                    .is_some_and(|value| value != &current.output)
            {
                return Err(fault(
                    FaultCode::Busy,
                    FaultSource::Settings,
                    "Stop output before changing the input, target or safety settings",
                ));
            }
        }
        let result = store.update(args);
        self.apply_settings(&store.state());
        result
    }

    pub fn repair_files(
        &self,
        reset_journal: bool,
        repair: impl FnOnce() -> Result<(), Fault>,
    ) -> Result<bool, Fault> {
        let _settings = self.settings_gate.lock().unwrap();
        {
            let state = self.state.lock().unwrap();
            if state.active.is_some() || state.restore_busy || state.performance {
                return Err(fault(
                    FaultCode::Busy,
                    FaultSource::Settings,
                    "Stop output before repairing local files",
                ));
            }
        }
        repair()?;
        if reset_journal {
            let mut state = self.state.lock().unwrap();
            if state.journal_fault && state.snapshot.restore.is_none() {
                state.journal_fault = false;
                state.snapshot.state = SessionState::Idle;
                state.snapshot.output_state = OutputState::Off;
                state.snapshot.faults.retain(|fault| {
                    fault.code != FaultCode::RestorePending && fault.code != FaultCode::SaveFailed
                });
                self.publish(&mut state);
            }
        }
        Ok(true)
    }

    pub fn release_hold(&self) {
        let mut state = self.state.lock().unwrap();
        if state.snapshot.hold.take().is_some() {
            state.in_flight_frame.cancel();
            if let Some(active) = &state.active {
                active.update.notify_one();
            }
            self.publish(&mut state);
        }
    }

    pub fn set_analysis_subscription(&self, enabled: bool) {
        self.state.lock().unwrap().analysis_enabled = enabled;
    }

    pub fn load_restoration(&self, restored: Result<Option<Restore>, Fault>) {
        let mut state = self.state.lock().unwrap();
        match restored {
            Ok(Some(restore)) => restore::mark_pending(&mut state.snapshot, Some(restore)),
            Ok(None) => return,
            Err(error) => {
                state.journal_fault = true;
                restore::mark_pending(&mut state.snapshot, None);
                state.snapshot.faults.push(error);
            }
        }
        self.publish(&mut state);
    }

    pub fn publish_monitor(
        &self,
        mut telemetry: Telemetry,
        frame: Option<&core_types::AnalysisFrame>,
    ) {
        let mut state = self.state.lock().unwrap();
        if state.active.is_some() {
            return;
        }
        self.publish_analysis(&mut state, &telemetry, frame);
        self.publish_telemetry(&mut state, &mut telemetry);
    }

    fn publish_telemetry(&self, state: &mut State, telemetry: &mut Telemetry) {
        if !publication_due(
            &mut state.last_telemetry_ms,
            telemetry.t_ms.as_u64().unwrap(),
            40,
        ) {
            return;
        }
        state.telemetry_seq += 1;
        telemetry.seq = state.telemetry_seq.into();
        (self.emit)(Event::Telemetry(telemetry.clone()));
    }

    fn publish_analysis(
        &self,
        state: &mut State,
        telemetry: &Telemetry,
        frame: Option<&core_types::AnalysisFrame>,
    ) {
        let Some(frame) = frame.filter(|_| state.analysis_enabled) else {
            return;
        };
        if !publication_due(
            &mut state.last_analysis_ms,
            telemetry.t_ms.as_u64().unwrap(),
            67,
        ) {
            return;
        }
        state.analysis_seq += 1;
        (self.emit)(Event::Analysis(AnalysisDetail {
            version: Constant,
            seq: state.analysis_seq.into(),
            t_ms: telemetry.t_ms.clone(),
            session_id: telemetry.session_id.clone(),
            monitor_id: telemetry.monitor_id.clone(),
            spectrum: frame.spectrum.iter().copied().map(number).collect(),
            band_flux: frame.band_flux.map(number),
            band_threshold: frame.band_threshold.map(number),
            band_flux_max: frame.band_flux_max.map(number),
            band_flux_mean: frame.band_flux_mean.map(number),
            band_flux_std: frame.band_flux_std.map(number),
            genre_scores: if telemetry.monitor_id.is_none() {
                state.genre_scores.clone()
            } else {
                Vec::new()
            },
        }));
    }

    pub fn report_fault(&self, fault: Fault) {
        let mut state = self.state.lock().unwrap();
        state
            .snapshot
            .faults
            .retain(|existing| existing.code != fault.code);
        state.snapshot.faults.push(fault);
        self.publish(&mut state);
    }

    pub fn clear_fault(&self, code: FaultCode) {
        let mut state = self.state.lock().unwrap();
        if state.snapshot.faults.iter().any(|fault| fault.code == code) {
            state.snapshot.faults.retain(|fault| fault.code != code);
            self.publish(&mut state);
        }
    }

    fn arm(&self, state: &mut State) {
        state.snapshot.state = SessionState::Running;
        state.snapshot.armed = true;
        state.fade_from_ms = self.clock.now_ms();
        state.degraded_since = None;
        state.auto_rearm = false;
    }

    fn observe(
        &self,
        state: &mut State,
        input: AudioState,
        output: OutputState,
        resumed_at: Option<u64>,
    ) {
        let previous = state.snapshot.clone();
        let now = self.clock.now_ms();
        set_runtime_fault(
            &mut state.snapshot,
            input == AudioState::Lost,
            FaultCode::InputLost,
            FaultSource::Input,
            "Audio input is unavailable",
        );
        set_runtime_fault(
            &mut state.snapshot,
            output == OutputState::Lost,
            FaultCode::StreamFailed,
            FaultSource::Hue,
            "Output is unavailable",
        );
        state.snapshot.input_state = input;
        state.snapshot.output_state = output;
        let lost = state.snapshot.input_state == AudioState::Lost
            || state.snapshot.output_state != OutputState::Ready;
        if lost || resumed_at.is_some() {
            if state.snapshot.state == SessionState::Running {
                state.degraded_since = Some(resumed_at.unwrap_or(now));
                state.auto_rearm = !state.snapshot.blackout
                    && state.desired_target == state.desired_target_at_start;
            }
            state.snapshot.state = SessionState::Degraded;
            state.snapshot.armed = false;
            state.snapshot.hold = None;
            state.snapshot.freeze = false;
        } else if state.snapshot.state == SessionState::Degraded {
            if recovery(state, now).is_some() && can_rearm(&state.snapshot) {
                self.arm(state);
            } else {
                state.auto_rearm = false;
            }
        }
        state.snapshot.recovery = recovery(state, now);
        if previous != state.snapshot {
            self.publish(state);
        }
    }

    fn publish(&self, state: &mut State) -> Snapshot {
        state.snapshot.seq = (state.snapshot.seq.as_u64().unwrap() + 1).into();
        let now = self.clock.now_ms();
        state.snapshot.t_ms = now.into();
        state.snapshot.recovery = recovery(state, now);
        let snapshot = state.snapshot.clone();
        tracing::debug!(session_id = snapshot.session_id.as_deref(), state = ?snapshot.state, armed = snapshot.armed, blackout = snapshot.blackout, "Session state updated");
        (self.emit)(Event::State(snapshot.clone()));
        snapshot
    }

    async fn run(self, mut run: Run) -> Completed {
        let mut lamps = Vec::new();
        let result = self.stream(&mut run, &mut lamps).await;
        if !lamps.is_empty() {
            let black = lamp_frame(&lamps, [0.0; 3], None);
            let policy = crate::settings::safety_policy(&self.state.lock().unwrap().output);
            for _ in 0..3 {
                time::sleep(TICK).await;
                let now = self.clock.now_ms();
                let frame =
                    run.ports
                        .governor
                        .apply(now, &policy, FrameMode::ForcedBlack, black.clone());
                let sent = run
                    .ports
                    .sink
                    .submit_at(&frame.frame, now, true, &self.operation())
                    .await
                    .is_ok_and(|result| was_sent(&result));
                run.ports.governor.finish_submission(sent);
            }
        }
        let cleanup = run
            .ports
            .sink
            .stop_restore(&self.operation_for(8_000))
            .await;
        let failures = match cleanup {
            Ok(failures) => failures,
            Err(error) => {
                let mut ids: Vec<_> = lamps.iter().map(|lamp| lamp.id.clone()).collect();
                if ids.is_empty() {
                    ids.push("area".into());
                }
                ids.into_iter()
                    .map(|lamp_id| core_types::RestoreFailure {
                        lamp_id,
                        error: error.clone(),
                    })
                    .collect()
            }
        };
        Completed {
            result: if run.cancellation.is_cancelled() {
                Ok(())
            } else {
                result
            },
            failures,
            lamps,
        }
    }

    async fn stream(&self, run: &mut Run, lamps: &mut Vec<OutputLamp>) -> Result<(), PortError> {
        let Run {
            id,
            stopped,
            cancellation,
            duration_ms,
            selection,
            target,
            ports,
            update,
        } = run;
        let duration_ms = *duration_ms;
        tokio::select! {
            biased;
            _ = stopped.changed() => return Ok(()),
            _ = time::sleep(PREPARE_DELAY) => {}
        }
        let mut operation = self.operation();
        operation.cancellation = cancellation.clone();
        let mut capture = if let Some(selection) = selection {
            let source = std::mem::replace(&mut ports.input, Box::<ClickSource>::default());
            let (capture, opened) =
                input::Capture::launch(source, selection.clone(), self.clock.clone());
            tokio::select! {
                biased;
                _ = stopped.changed() => return Ok(()),
                result = opened => result.map_err(|_| input::Capture::unavailable())??,
            }
            Some(capture)
        } else {
            None
        };
        operation.deadline_ms = self.clock.now_ms().saturating_add(8_000);
        *lamps = ports.sink.prepare(target, &operation).await?;
        let started_ms = self.clock.now_ms();
        {
            let mut state = self.state.lock().unwrap();
            if state.snapshot.state != SessionState::Starting
                || state.snapshot.session_id.as_ref() != Some(id)
            {
                return Ok(());
            }
            if let Some(SessionMode::Test {
                pattern: TestPattern::Identify { lamp_id },
            }) = &state.snapshot.mode
            {
                if !lamps.iter().any(|lamp| &lamp.id == lamp_id) {
                    return Err(PortError {
                        kind: core_types::PortErrorKind::AreaMissing,
                        message: "Test lamp is missing".into(),
                        retryable: false,
                    });
                }
            }
            state.fade_from_ms = started_ms;
            state.snapshot.state = SessionState::Running;
            if let Some(t) = &mut state.trial {
                t.begin(started_ms);
            }
            if selection.is_some() {
                state.snapshot.input_state = AudioState::Signal;
            }
            state.snapshot.output_state = OutputState::Ready;
            state.snapshot.armed = !state.snapshot.blackout;
            let mut area = wire_area(target, lamps.clone());
            state.base_area = Some(area.clone());
            apply_layout(
                &mut area,
                state.snapshot.target.as_ref().unwrap(),
                &state.layout,
            );
            state.snapshot.area = Some(area);
            if selection.is_some() {
                state.snapshot.active_scene_id = Some(state.show.initial_scene_id.clone());
                state.snapshot.color = state.show.initial_color.clone();
            }
            self.publish(&mut state);
        }

        let mut audition = trial::AuditionRenderer::default();
        let mut last_tick = self.clock.now_ms();
        let (_, mut resume_generation) = crate::platform::suspend_state();
        let mut last_frame = None;
        let mut silence_since: Option<u64> = None;
        let mut submit_failed = false;
        let mut frame_drops = 0_u64;
        let mut consecutive_stale = 0_u64;
        let mut pacing_skips = 0_u64;
        let mut pending_beats = Vec::new();
        let mut pending_downbeats = Vec::new();
        let mut pending_band_hits = Vec::new();
        let mut audio_drops = 0_u64;
        let mut next_output_retry = 0_u64;
        let mut osc = crate::adapters::osc::Output::default();
        let mut features = crate::adapters::features::FeatureAggregator::new();
        let mut classifier = genre::RuleBasedClassifier::default();
        let mut last_analysis = None;
        let mut next_classification = 0;
        let mut tick = time::interval_at(time::Instant::now() + TICK, TICK);
        tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = stopped.changed() => return Ok(()),
                _ = update.notified() => {},
                _ = tick.tick() => {}
            }
            let now = self.clock.now_ms();
            if duration_ms.is_some_and(|duration| now.saturating_sub(started_ms) >= duration) {
                return Ok(());
            }
            let elapsed = now.saturating_sub(last_tick);
            let late = elapsed.saturating_sub(TICK.as_millis() as u64);
            let (suspended, generation) = crate::platform::suspend_state();
            let resumed_at =
                (elapsed >= 2_000 || resume_generation != generation).then_some(last_tick);
            resume_generation = generation;
            last_tick = now;
            let (mut audio, beat_commands, osc_target) = {
                let mut state = self.state.lock().unwrap();
                if state.trial.as_ref().is_some_and(|t| t.expired(now)) {
                    return Ok(());
                }
                (
                    state.snapshot.input_state.clone(),
                    std::mem::take(&mut state.beat_commands),
                    if state.trial.is_some() {
                        None
                    } else {
                        state.osc_target.clone()
                    },
                )
            };
            for command in beat_commands {
                if ports.beat.control(command, now).is_err() {
                    self.report_fault(fault(
                        FaultCode::InvalidArgument,
                        FaultSource::Input,
                        "Beat control was rejected",
                    ));
                }
            }
            let mut peak = 0.0_f32;
            let mut squares = 0.0_f32;
            let mut samples = 0;
            #[cfg(test)]
            let mut sample_at_ms = None;
            #[cfg(test)]
            let mut click = None;
            let mut beat = BeatUpdate {
                grid: ports.beat.snapshot(now),
                beats: Vec::new(),
                downbeats: Vec::new(),
                band_hits: Vec::new(),
            };
            for index in 0..if capture.is_some() { 8 } else { 0 } {
                let block = capture.as_mut().unwrap().read(now);
                match &block {
                    AudioRead::Block(_) => {
                        audio = AudioState::Signal;
                        silence_since = None;
                    }
                    AudioRead::Silent { since_ms, .. } => {
                        audio = AudioState::Silent;
                        silence_since = Some(*since_ms);
                    }
                    AudioRead::Lost { .. } => audio = AudioState::Lost,
                    AudioRead::Pending => {}
                }
                // A locked grid can have a cue due between two capture callbacks.
                // Poll it once even on an empty queue, without inventing samples.
                let pending = block == AudioRead::Pending;
                if pending && index > 0 {
                    break;
                }
                let lost = matches!(block, AudioRead::Lost { .. });
                if let AudioRead::Block(block) = &block {
                    for &sample in &block.interleaved {
                        peak = peak.max(sample.abs());
                        squares += sample * sample;
                    }
                    samples += block.interleaved.len();
                    #[cfg(test)]
                    {
                        sample_at_ms = Some(block.captured_at_ms);
                        if block.interleaved.first().is_some_and(|v| *v > 0.5) {
                            click = sample_at_ms;
                        }
                    }
                    audio_drops = block.dropped_blocks;
                }
                let mut update = ports.beat.feed(block, now);
                beat.beats.append(&mut update.beats);
                beat.downbeats.append(&mut update.downbeats);
                beat.band_hits.append(&mut update.band_hits);
                if lost || pending {
                    break;
                }
            }
            beat.grid = ports.beat.snapshot(now);
            let grid = wire_grid(beat.grid.clone());
            let mut classification = None;
            if let Some(frame) = ports.beat.analysis_frame() {
                if audio == AudioState::Signal && last_analysis != Some(frame.timestamp_ms) {
                    last_analysis = Some(frame.timestamp_ms);
                    features.push_frame(frame.clone());
                    for hit in &beat.band_hits {
                        features.push_beat(hit.clone());
                    }
                    if now >= next_classification {
                        next_classification = now.saturating_add(1_000);
                        features.set_tempo(beat.grid.bpm.map(|bpm| core_types::TempoEstimate {
                            bpm,
                            confidence: beat.grid.confidence,
                            source: core_types::TempoSource::Detector,
                        }));
                        if let Some(features) = features.features() {
                            classifier.update(&features);
                            classification = Some((
                                classifier.current().as_str().to_owned(),
                                classifier.ranked(4),
                            ));
                        }
                    }
                }
            }
            let mut operation = self.operation();
            operation.cancellation = cancellation.clone();
            let health = ports.sink.health(&operation).await;
            let mut ready = matches!(health, Ok(core_types::SinkHealth::Ready));
            let mut recovery_fault = None;
            if !ready && !suspended && now >= next_output_retry {
                if let Some(reconnect) = &self.adapters.reconnect {
                    {
                        let mut state = self.state.lock().unwrap();
                        if state.snapshot.state == SessionState::Stopping {
                            return Ok(());
                        }
                        self.observe(&mut state, audio.clone(), OutputState::Lost, resumed_at);
                    }
                    next_output_retry = now.saturating_add(1_000);
                    let recovery_operation = Operation {
                        deadline_ms: now.saturating_add(8_000),
                        cancellation: cancellation.clone(),
                    };
                    match reconnect(ports.sink.as_mut(), target, &recovery_operation).await {
                        Ok(ReconnectStatus::SameTarget) => {
                            ready = true;
                            submit_failed = false;
                        }
                        Ok(ReconnectStatus::TargetChanged) => {
                            recovery_fault = Some(FaultCode::TrustChanged)
                        }
                        Ok(ReconnectStatus::Occupied) => recovery_fault = Some(FaultCode::AreaBusy),
                        Ok(ReconnectStatus::Waiting) | Err(_) => {}
                    }
                }
            }
            let (snapshot, show, fade, silence, mode, policy, frame_cancel) = {
                let mut state = self.state.lock().unwrap();
                if !matches!(
                    state.snapshot.state,
                    SessionState::Running | SessionState::Degraded
                ) {
                    return Ok(());
                }
                self.observe(
                    &mut state,
                    audio,
                    if ready && !submit_failed && !suspended {
                        OutputState::Ready
                    } else {
                        OutputState::Lost
                    },
                    resumed_at,
                );
                if let Some((genre, scores)) = classification {
                    state.detected_genre = Some(genre);
                    let selected = state
                        .genre_override
                        .clone()
                        .or_else(|| state.detected_genre.clone());
                    state.genre_scores = scores
                        .into_iter()
                        .map(|(genre, score)| AnalysisDetailGenreScoresItem {
                            id: genre.as_str().to_owned(),
                            score: number(score),
                        })
                        .collect();
                    if state.snapshot.genre_id != selected {
                        state.snapshot.genre_id = selected;
                        self.publish(&mut state);
                    }
                }
                if let Some(code) = recovery_fault {
                    state.auto_rearm = false;
                    set_runtime_fault(
                        &mut state.snapshot,
                        true,
                        code,
                        FaultSource::Hue,
                        "The original lighting target could not be reclaimed",
                    );
                    self.publish(&mut state);
                } else if ready {
                    state.snapshot.faults.retain(|fault| {
                        !matches!(fault.code, FaultCode::TrustChanged | FaultCode::AreaBusy)
                    });
                }
                if state
                    .snapshot
                    .hold
                    .as_ref()
                    .is_some_and(|hold| hold.expires_at_ms.as_u64().unwrap() <= now)
                {
                    state.snapshot.hold = None;
                    self.publish(&mut state);
                }
                let mode = if state.snapshot.blackout || !state.snapshot.armed {
                    FrameMode::ForcedBlack
                } else {
                    FrameMode::Standard
                };
                let fade_ms = state.output.recovery_fade_ms.as_f64().unwrap().max(1_000.0);
                audition.plan = state.trial.as_mut().map(|t| t.current(now));
                let policy = audition.plan.map_or_else(
                    || crate::settings::safety_policy(&state.output),
                    |p| p.policy(),
                );
                if let Some(scene) = state
                    .snapshot
                    .active_scene_id
                    .as_deref()
                    .and_then(crate::adapters::show::preset)
                {
                    let palette = crate::adapters::show::palette_id(
                        &state.show,
                        scene,
                        &state.snapshot.color,
                        state.snapshot.genre_id.as_deref(),
                    )
                    .map(str::to_owned);
                    if state.snapshot.palette_id != palette {
                        state.snapshot.palette_id = palette;
                        self.publish(&mut state);
                    }
                }
                let fade =
                    (now.saturating_sub(state.fade_from_ms) as f32 / fade_ms as f32).min(1.0);
                let silence = silence_since.map_or(1.0, |since| {
                    1.0 - (now.saturating_sub(since) as f32 / 1_000.0).min(1.0)
                });
                if let Some(mut cue) = state.snapshot.pending_cue.take() {
                    if cue.due_ms.is_none() {
                        cue.due_ms = match cue.when {
                            CueWhen::Beat => grid.next_beat_ms.clone(),
                            _ => grid.next_bar_ms.clone(),
                        };
                    }
                    if cue
                        .due_ms
                        .as_ref()
                        .and_then(Number::as_u64)
                        .is_some_and(|due| now >= due)
                    {
                        state.snapshot.active_scene_id = Some(cue.scene_id);
                        self.publish(&mut state);
                    } else {
                        state.snapshot.pending_cue = Some(cue);
                    }
                }
                state.in_flight_frame = Cancellation::default();
                (
                    state.snapshot.clone(),
                    state.show.clone(),
                    fade,
                    silence,
                    mode,
                    policy,
                    state.in_flight_frame.clone(),
                )
            };
            let render_at = self.clock.now_ms();
            #[cfg(test)]
            let detected = beat.beats.first().copied();
            let forced_black = mode == FrameMode::ForcedBlack;
            if ready && !forced_black && !ports.sink.can_submit(render_at) {
                pacing_skips += 1;
                pending_beats.append(&mut beat.beats);
                pending_downbeats.append(&mut beat.downbeats);
                pending_band_hits.append(&mut beat.band_hits);
                continue;
            }
            pending_beats.append(&mut beat.beats);
            pending_downbeats.append(&mut beat.downbeats);
            pending_band_hits.append(&mut beat.band_hits);
            beat.beats = std::mem::take(&mut pending_beats);
            beat.downbeats = std::mem::take(&mut pending_downbeats);
            beat.band_hits = std::mem::take(&mut pending_band_hits);
            let mut frame = if forced_black {
                lamp_frame(lamps, [0.0; 3], None)
            } else {
                match &snapshot.mode {
                    Some(SessionMode::Trial) => {
                        audition.render(now, &snapshot, &show, lamps, &beat, &policy)
                    }
                    Some(SessionMode::Test {
                        pattern: TestPattern::Identify { lamp_id },
                    }) => lamp_frame(lamps, [0.7; 3], Some(lamp_id)),
                    Some(SessionMode::Test {
                        pattern: TestPattern::Rainbow,
                    }) => {
                        let theta = now.saturating_sub(started_ms) as f32 * 0.002;
                        lamp_frame(
                            lamps,
                            [0.0, 2.094, 4.189].map(|phase| (1.0 + (theta + phase).cos()) * 0.5),
                            None,
                        )
                    }
                    _ => {
                        let mut positioned = lamps.clone();
                        if let Some(area) = &snapshot.area {
                            for item in &mut positioned {
                                if let Some(lamp) =
                                    area.lamps.iter().find(|lamp| lamp.id == item.id)
                                {
                                    item.position = lamp
                                        .position
                                        .as_ref()
                                        .map(|position| position.each_ref().map(float));
                                }
                            }
                        }
                        let frame = ports.renderer.render(
                            now,
                            &snapshot,
                            &show,
                            &positioned,
                            &beat,
                            &policy,
                        );
                        let transition = ports.renderer.transition_until_ms().map(Number::from);
                        let mut state = self.state.lock().unwrap();
                        if !frame_cancel.is_cancelled()
                            && transition != state.snapshot.transition_until_ms
                        {
                            state.snapshot.transition_until_ms = transition;
                            self.publish(&mut state);
                        }
                        frame
                    }
                }
            };
            if snapshot.freeze {
                if let Some(frozen) = &last_frame {
                    frame = LightFrame::clone(frozen);
                }
            }
            let freeze_candidate = (!snapshot.freeze && !forced_black).then(|| frame.clone());
            if snapshot.hold.is_some() {
                for channel in &mut frame.channels {
                    channel.rgb = [1.0; 3];
                }
            }
            let scale = fade * snapshot.master.as_f64().unwrap() as f32 * silence;
            for channel in &mut frame.channels {
                channel.rgb = channel.rgb.map(|value| value * scale);
            }
            #[cfg(test)]
            let level = |f: &LightFrame| {
                f.channels
                    .first()
                    .map_or(0.0, |c| c.rgb.into_iter().fold(0.0, f32::max))
            };
            #[cfg(test)]
            let raw = level(&frame);
            let mut governed = ports
                .governor
                .apply(self.clock.now_ms(), &policy, mode, frame);
            if mode == FrameMode::ForcedBlack {
                governed.frame = governed.frame.black();
            }
            operation = self.operation();
            operation.cancellation = frame_cancel;
            let delivery = if ready
                && !operation.cancellation.is_cancelled()
                && !crate::platform::suspend_state().0
            {
                let sent_at = self.clock.now_ms();
                if !forced_black && sent_at.saturating_sub(render_at) > TICK.as_millis() as u64 {
                    ports.governor.finish_submission(false);
                    frame_drops += 1;
                    consecutive_stale += 1;
                    if consecutive_stale == 5 {
                        let mut state = self.state.lock().unwrap();
                        state.snapshot.faults.push(fault(
                            FaultCode::SceneFailed,
                            FaultSource::Session,
                            SLOW_RENDER,
                        ));
                        self.publish(&mut state);
                    }
                    continue;
                }
                match ports
                    .sink
                    .submit_at(&governed.frame, sent_at, forced_black, &operation)
                    .await
                {
                    Ok(delivery) => {
                        submit_failed = false;
                        delivery
                    }
                    Err(_) => {
                        submit_failed = !operation.cancellation.is_cancelled();
                        if submit_failed {
                            frame_drops += 1;
                        }
                        unknown_delivery()
                    }
                }
            } else {
                unknown_delivery()
            };
            ports.governor.finish_submission(was_sent(&delivery));
            if was_sent(&delivery) {
                if let Some(plan) = audition.plan.filter(|_| !forced_black) {
                    if let Some(trial) = &mut self.state.lock().unwrap().trial {
                        trial.record(plan, governed.general_limited || governed.red_limited);
                    }
                }
                if consecutive_stale >= 5 {
                    let mut state = self.state.lock().unwrap();
                    state.snapshot.faults.retain(|f| f.message != SLOW_RENDER);
                    self.publish(&mut state);
                }
                consecutive_stale = 0;
                if freeze_candidate.is_some() {
                    last_frame = freeze_candidate;
                }
                tick.reset_at(time::Instant::now() + TICK);
            } else if delivery.delivery == core_types::Delivery::NotSent {
                pacing_skips += 1;
            }
            #[cfg(test)]
            if matches!(
                delivery.delivery,
                core_types::Delivery::SentUnconfirmed | core_types::Delivery::Simulated
            ) {
                (self.emit)(Event::FrameTiming {
                    now,
                    late,
                    click,
                    detected,
                    rendered: beat.beats.first().copied(),
                    levels: [raw, level(&governed.frame)],
                    limited: governed.general_limited || governed.red_limited,
                    sample_ms: sample_at_ms,
                    sent_ms: self.clock.now_ms(),
                });
            }
            let mut state = self.state.lock().unwrap();
            if operation.cancellation.is_cancelled() {
                drop(state);
                if selection.is_some() {
                    osc.update(
                        osc_target.as_deref(),
                        now,
                        &beat,
                        ports.beat.analysis_frame(),
                        None,
                        None,
                    );
                }
                continue;
            }
            if !matches!(
                state.snapshot.state,
                SessionState::Running | SessionState::Degraded
            ) || state.snapshot.session_id.as_ref() != Some(id)
            {
                return Ok(());
            }
            state.snapshot.grid = grid.clone();
            let wire_lamps = lamps
                .iter()
                .map(|lamp| LampFrame {
                    lamp_id: lamp.id.clone(),
                    channels: governed
                        .frame
                        .channels
                        .iter()
                        .filter(|channel| channel.lamp_id == lamp.id)
                        .map(|channel| {
                            let rgb = linear_to_srgb8(channel.rgb);
                            LampFrameChannelsItem {
                                channel_id: channel.channel_id.into(),
                                rgb: [rgb.r.into(), rgb.g.into(), rgb.b.into()],
                            }
                        })
                        .collect(),
                    delivery: match delivery.delivery {
                        core_types::Delivery::NotSent => Delivery::NotSent,
                        core_types::Delivery::Simulated => Delivery::Simulated,
                        core_types::Delivery::SentUnconfirmed => Delivery::SentUnconfirmed,
                        core_types::Delivery::Unknown => Delivery::Unknown,
                    },
                    last_sent_at_ms: delivery.last_sent_at_ms.map(Number::from),
                })
                .collect();
            let mut telemetry = Telemetry {
                version: Constant,
                seq: state.telemetry_seq.into(),
                t_ms: now.into(),
                session_id: Some(id.clone()),
                monitor_id: None,
                grid,
                meter: Meter {
                    input_state: state.snapshot.input_state.clone(),
                    rms_dbfs: dbfs((squares / samples.max(1) as f32).sqrt()),
                    peak_dbfs: dbfs(peak),
                    clipping: peak >= 1.0,
                    energy: ports
                        .beat
                        .analysis_frame()
                        .map_or([number(peak), 0.into(), 0.into(), 0.into()], |frame| {
                            frame.band_energy.map(number)
                        }),
                    audio_drops: audio_drops.into(),
                },
                lamps: wire_lamps,
                frame_drops: frame_drops.into(),
                pacing_skips: pacing_skips.into(),
                scheduler_late_ms: late.into(),
                limited: governed.general_limited || governed.red_limited,
                section: TelemetrySection::Unknown,
                section_confidence: 0.into(),
            };
            self.publish_analysis(&mut state, &telemetry, ports.beat.analysis_frame());
            let genre = state.snapshot.genre_id.clone();
            let palette = if osc_target.is_some() {
                state.snapshot.palette_id.clone().and_then(|id| {
                    let selected = ColorChoice::Fixed {
                        palette_id: id.clone(),
                    };
                    crate::adapters::show::color_for(
                        &state.show,
                        effects::Scene::Calm,
                        &selected,
                        None,
                    )
                    .map(|palette| (id, palette))
                })
            } else {
                None
            };
            self.publish_telemetry(&mut state, &mut telemetry);
            drop(state);
            if selection.is_some() {
                osc.update(
                    osc_target.as_deref(),
                    now,
                    &beat,
                    ports.beat.analysis_frame(),
                    genre.as_deref(),
                    palette
                        .as_ref()
                        .map(|(id, palette)| (id.as_str(), palette.clone())),
                );
            }
        }
    }

    fn operation(&self) -> Operation {
        self.operation_for(2_000)
    }

    fn operation_for(&self, timeout_ms: u64) -> Operation {
        Operation {
            deadline_ms: self.clock.now_ms().saturating_add(timeout_ms),
            cancellation: Cancellation::default(),
        }
    }
}

fn lamp_frame(lamps: &[OutputLamp], rgb: [f32; 3], only: Option<&Id>) -> LightFrame {
    LightFrame {
        channels: lamps
            .iter()
            .flat_map(|lamp| {
                let color = if only.is_none_or(|id| id == &lamp.id) {
                    rgb
                } else {
                    [0.0; 3]
                };
                lamp.channels.iter().map(move |&channel_id| LightChannel {
                    lamp_id: lamp.id.clone(),
                    channel_id,
                    rgb: color,
                })
            })
            .collect(),
    }
}

fn was_sent(submission: &core_types::Submission) -> bool {
    matches!(
        submission.delivery,
        core_types::Delivery::SentUnconfirmed | core_types::Delivery::Simulated
    )
}

fn publication_due(last: &mut Option<u64>, now: u64, interval: u64) -> bool {
    if last.is_some_and(|value| now.saturating_sub(value) < interval) {
        return false;
    }
    *last = Some(now);
    true
}

fn session_fault(error: PortError) -> Fault {
    use core_types::PortErrorKind::*;
    let code = match error.kind {
        Stream => FaultCode::StreamFailed,
        InputLost => FaultCode::InputLost,
        AreaBusy => FaultCode::AreaBusy,
        AreaMissing => FaultCode::AreaMissing,
        Authentication => FaultCode::Authentication,
        TrustRequired => FaultCode::TrustRequired,
        TrustChanged => FaultCode::TrustChanged,
        BridgeUnavailable => FaultCode::BridgeUnavailable,
        RestorePending => FaultCode::RestorePending,
    };
    let source = match error.kind {
        InputLost => FaultSource::Input,
        Stream => FaultSource::Session,
        _ => FaultSource::Hue,
    };
    let message = match error.kind {
        InputLost => "The selected input could not be opened or read",
        Stream => "The lighting stream failed",
        _ => &error.message,
    };
    let mut problem = fault(code, source, message);
    problem.retryable = error.retryable;
    problem
}

fn set_runtime_fault(
    snapshot: &mut Snapshot,
    active: bool,
    code: FaultCode,
    source: FaultSource,
    message: &str,
) {
    if active && !snapshot.faults.iter().any(|fault| fault.code == code) {
        let mut fault = fault(code, source, message);
        fault.retryable = true;
        snapshot.faults.push(fault);
    } else if !active {
        snapshot.faults.retain(|fault| fault.code != code);
    }
}

fn can_rearm(snapshot: &Snapshot) -> bool {
    !snapshot.blackout
        && matches!(
            snapshot.input_state,
            AudioState::Signal | AudioState::Silent | AudioState::Off
        )
        && snapshot.output_state == OutputState::Ready
}

fn recovery(state: &State, now: u64) -> Option<Recovery> {
    if state.snapshot.state != SessionState::Degraded
        || !state.auto_rearm
        || state.snapshot.blackout
    {
        return None;
    }
    let window = state
        .output
        .reconnect_window_ms
        .as_f64()
        .unwrap()
        .min(30_000.0) as u64;
    let deadline = state.degraded_since?.saturating_add(window);
    (now <= deadline).then_some(Recovery {
        deadline_ms: deadline.into(),
    })
}

fn unknown_delivery() -> core_types::Submission {
    core_types::Submission {
        delivery: core_types::Delivery::Unknown,
        last_sent_at_ms: None,
    }
}

pub fn apply_layout(area: &mut Area, target: &Target, layout: &LayoutSettings) {
    let (bridge_id, area_id) = match target {
        Target::Sim => ("sim", "sim"),
        Target::Hue { bridge_id, area_id } => (bridge_id.as_str(), area_id.as_str()),
    };
    for lamp in &mut area.lamps {
        if let Some(item) = layout.lamps.iter().find(|item| {
            item.r#ref.bridge_id == bridge_id
                && item.r#ref.area_id == area_id
                && item.r#ref.lamp_id == lamp.id
        }) {
            if let Some(position) = &item.position_override {
                lamp.position = Some(position.clone());
            }
            lamp.role.clone_from(&item.role);
        }
    }
}

pub(crate) fn wire_area(target: &OutputTarget, lamps: Vec<OutputLamp>) -> Area {
    let (id, name) = match target {
        OutputTarget::Sim => ("sim".into(), "Simulation".into()),
        OutputTarget::Hue { area_id, .. } => (area_id.clone(), area_id.clone()),
    };
    Area {
        id,
        name,
        availability: AreaAvailability::Available,
        lamps: lamps
            .into_iter()
            .map(|lamp| Lamp {
                id: lamp.id,
                name: lamp.name,
                archetype: lamp.archetype,
                channels: lamp.channels.into_iter().map(Number::from).collect(),
                position: lamp.position.map(|position| position.map(number)),
                bridge_position: if matches!(target, OutputTarget::Hue { .. }) {
                    lamp.position.map(|position| position.map(number))
                } else {
                    None
                },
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
        recovery: None,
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

pub fn wire_grid(grid: core_types::Grid) -> Grid {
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

pub fn number(value: f32) -> Number {
    Number::from_f64(f64::from(value)).unwrap_or_else(|| 0.into())
}

pub fn dbfs(amplitude: f32) -> Option<Number> {
    (amplitude > 0.0).then(|| number(20.0 * amplitude.log10()))
}

pub fn float(value: &Number) -> f32 {
    value.as_f64().unwrap_or_default() as f32
}

fn queue_beat(state: &mut State, control: core_types::BeatControl) -> Result<(), Fault> {
    if state.snapshot.mode != Some(SessionMode::Show) || state.beat_commands.len() >= 32 {
        return Err(fault(
            FaultCode::Busy,
            FaultSource::Input,
            "Beat controls are unavailable",
        ));
    }
    state.beat_commands.push(control);
    Ok(())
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
mod tests;
