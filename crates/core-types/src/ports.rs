//! Runtime contracts shared by the audio, effects, session and output crates.
use std::{
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use crate::{BandBeatEvent, Color, LegacyLightFrame};

pub type MonotonicMs = u64;
pub type LinearRgb = [f32; 3];

/// Audio snapshot for the performance thread, updated every 20 ms.
/// Low, mid, high and overall loudness are in dBFS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    /// Time of the represented audio on the session's monotonic clock, in ms.
    pub at_ms: MonotonicMs,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    pub loud: f32,
    pub signal: bool,
    /// None when the beat is unknown.
    pub grid: Option<BeatGrid>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatGrid {
    /// Milliseconds per beat.
    pub period_ms: f64,
    /// Beat time on the Heard clock, refreshed each estimate to stay within 2 s of use.
    pub anchor_ms: f64,
    /// Anchor's beat index in the bar (0..=3), or None if unknown.
    pub downbeat: Option<u8>,
    /// Estimate confidence in 0..=1.
    pub confidence: f32,
}

pub trait BeatSource: Send {
    /// Mono audio at 22,050 Hz, timestamped at its first sample in ms on the Heard clock.
    fn push(&mut self, mono_22050: &[f32], first_sample_ms: f64);
    /// Latest estimate, or None when the beat is unknown.
    fn latest(&self) -> Option<BeatGrid>;
}

/// Physical lamp identifier shared with LightChannel::lamp_id.
pub type LampId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LampKind {
    Ribbon,
    Bulb,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LampPlace {
    pub lamp: LampId,
    pub kind: LampKind,
    /// Horizontal position from left (-1) to right (+1).
    pub x: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LightFrame {
    pub channels: Vec<LightChannel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LightChannel {
    pub lamp_id: String,
    pub channel_id: u8,
    pub rgb: LinearRgb,
}

impl LightFrame {
    pub fn black(&self) -> Self {
        let mut black = self.clone();
        for channel in &mut black.channels {
            channel.rgb = [0.0; 3];
        }
        black
    }
}

pub fn linear_to_srgb8(rgb: LinearRgb) -> Color {
    let encode = |linear: f32| {
        let linear = linear.clamp(0.0, 1.0);
        let srgb = if linear <= 0.0031308 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u8
    };
    Color::new(encode(rgb[0]), encode(rgb[1]), encode(rgb[2]))
}

pub fn legacy_preview(frame: &LightFrame) -> LegacyLightFrame {
    LegacyLightFrame {
        channels: frame
            .channels
            .iter()
            .map(|channel| (channel.channel_id, linear_to_srgb8(channel.rgb)))
            .collect(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputSelection {
    Synthetic {
        fixture: String,
    },
    Loopback {
        device_id: Option<String>,
        channels: Option<[u16; 2]>,
    },
    Line {
        device_id: Option<String>,
        channels: Option<[u16; 2]>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioBlock {
    pub captured_at_ms: MonotonicMs,
    pub first_sample: u64,
    pub sample_rate: u32,
    pub channels: u16,
    pub interleaved: Vec<f32>,
    pub dropped_blocks: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioRead {
    Block(AudioBlock),
    Pending,
    Silent {
        since_ms: MonotonicMs,
        next_sample: u64,
    },
    Lost {
        at_ms: MonotonicMs,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortError {
    pub kind: PortErrorKind,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortErrorKind {
    Stream,
    InputLost,
    AreaBusy,
    AreaMissing,
    Authentication,
    TrustRequired,
    TrustChanged,
    BridgeUnavailable,
    RestorePending,
}

impl std::fmt::Display for PortError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for PortError {}

pub trait AudioSource: Send {
    fn open(&mut self, input: &InputSelection, operation: &Operation) -> Result<(), PortError>;
    /// Poll one block without waiting. Silent and lost are distinct input conditions.
    fn read(&mut self, now_ms: MonotonicMs) -> Result<AudioRead, PortError>;
    fn close(&mut self) -> Result<(), PortError>;
    fn selected_device_id(&self) -> Option<String> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridSource {
    Audio,
    Manual,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridSync {
    Locked,
    Holding,
    Free,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub source: GridSource,
    pub sync: GridSync,
    pub bpm: Option<f32>,
    pub confidence: f32,
    pub next_beat_ms: Option<MonotonicMs>,
    pub next_bar_ms: Option<MonotonicMs>,
    /// One-based beat within a known four-beat bar.
    pub beat_in_bar: Option<u8>,
    pub phase: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BeatControl {
    Tap,
    MarkDownbeat,
    Override(Option<f32>),
    Scale(f32),
    Nudge(i32),
    LatencyOffset(i32),
    Reset,
}

pub struct BeatUpdate {
    pub grid: Grid,
    pub beats: Vec<MonotonicMs>,
    pub downbeats: Vec<MonotonicMs>,
    pub band_hits: Vec<BandBeatEvent>,
}

pub trait BeatClock: Send {
    fn feed(&mut self, input: AudioRead, now_ms: MonotonicMs) -> BeatUpdate;
    fn control(&mut self, command: BeatControl, now_ms: MonotonicMs) -> Result<(), PortError>;
    fn snapshot(&self, now_ms: MonotonicMs) -> Grid;
    fn analysis_frame(&self) -> Option<&crate::AnalysisFrame> {
        None
    }
}

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> MonotonicMs;
}

#[derive(Debug, Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

pub struct Operation {
    pub deadline_ms: MonotonicMs,
    pub cancellation: Cancellation,
}

impl Operation {
    pub fn is_finished(&self, now_ms: MonotonicMs) -> bool {
        self.cancellation.is_cancelled() || now_ms >= self.deadline_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputTarget {
    Sim,
    Hue { bridge_id: String, area_id: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputLamp {
    pub id: String,
    pub name: String,
    pub archetype: Option<String>,
    pub channels: Vec<u8>,
    pub position: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    NotSent,
    Simulated,
    SentUnconfirmed,
    Unknown,
}

pub struct Submission {
    pub delivery: Delivery,
    pub last_sent_at_ms: Option<MonotonicMs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkHealth {
    Ready,
    Lost,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputRecovery {
    Waiting,
    SameTarget,
    TargetChanged,
    Occupied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreFailure {
    pub lamp_id: String,
    pub error: PortError,
}

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, PortError>> + Send + 'a>>;

pub trait LightSink: Send {
    fn can_submit(&self, _now_ms: MonotonicMs) -> bool {
        true
    }

    fn submit_at<'a>(
        &'a mut self,
        frame: &'a LightFrame,
        _now_ms: MonotonicMs,
        _forced_black: bool,
        operation: &'a Operation,
    ) -> PortFuture<'a, Submission> {
        self.submit(frame, operation)
    }

    fn recover<'a>(
        &'a mut self,
        _target: &'a OutputTarget,
        _operation: &'a Operation,
    ) -> PortFuture<'a, OutputRecovery> {
        Box::pin(async { Ok(OutputRecovery::Waiting) })
    }
    fn prepare<'a>(
        &'a mut self,
        target: &'a OutputTarget,
        operation: &'a Operation,
    ) -> PortFuture<'a, Vec<OutputLamp>>;
    fn submit<'a>(
        &'a mut self,
        frame: &'a LightFrame,
        operation: &'a Operation,
    ) -> PortFuture<'a, Submission>;
    fn health<'a>(&'a mut self, operation: &'a Operation) -> PortFuture<'a, SinkHealth>;
    /// Cleanup uses a fresh operation budget, even when prepare was cancelled.
    fn stop_restore<'a>(
        &'a mut self,
        operation: &'a Operation,
    ) -> PortFuture<'a, Vec<RestoreFailure>>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct SafetyPolicy {
    pub brightness_limit: f32,
    pub low_stimulation: bool,
    pub general_flashes_per_second: u8,
    pub red_flashes_per_second: u8,
    pub allow_strobe: bool,
    pub strobe_flashes_per_second: u8,
    pub strobe_max_hold_ms: u64,
}

impl Default for SafetyPolicy {
    fn default() -> Self {
        Self {
            brightness_limit: 0.30,
            low_stimulation: false,
            general_flashes_per_second: 3,
            red_flashes_per_second: 3,
            allow_strobe: false,
            strobe_flashes_per_second: 4,
            strobe_max_hold_ms: 5_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameMode {
    Standard,
    StrobeHeld,
    ForcedBlack,
}

pub struct GovernedFrame {
    pub frame: LightFrame,
    pub general_limited: bool,
    pub red_limited: bool,
}

pub trait FrameGovernor: Send {
    /// Forced black bypasses suppression and still records the transition.
    fn apply(
        &mut self,
        now_ms: MonotonicMs,
        policy: &SafetyPolicy,
        mode: FrameMode,
        frame: LightFrame,
    ) -> GovernedFrame;
    fn finish_submission(&mut self, _sent: bool) {}
    fn reset(&mut self);
}
