//! Deterministic sources and clocks for simulation and adapter tests.
use crate::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub struct ManualClock(AtomicU64);

impl ManualClock {
    pub fn advance(&self, elapsed_ms: u64) {
        self.0.fetch_add(elapsed_ms, Ordering::Relaxed);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

const SAMPLE_RATE: u32 = 48_000;
const BLOCK_SAMPLES: usize = 960;
const BEAT_MS: u64 = 500;

#[derive(Default)]
pub struct ClickSource {
    open: bool,
    start: Option<u64>,
    sample: u64,
}

impl AudioSource for ClickSource {
    fn open(&mut self, input: &InputSelection, operation: &Operation) -> Result<(), PortError> {
        if !matches!(input, InputSelection::Synthetic { fixture } if fixture == "click")
            || operation.cancellation.is_cancelled()
        {
            return Err(error("synthetic click input unavailable"));
        }
        self.sample = 0;
        self.start = None;
        self.open = true;
        Ok(())
    }

    fn read(&mut self, now_ms: u64) -> Result<AudioRead, PortError> {
        if !self.open {
            return Err(error("synthetic source is closed"));
        }
        let start = *self.start.get_or_insert(now_ms);
        let captured_at_ms = start + self.sample / 48;
        if captured_at_ms > now_ms {
            return Ok(AudioRead::Pending);
        }
        let first_sample = self.sample;
        let interleaved = (first_sample..first_sample + BLOCK_SAMPLES as u64)
            .map(|index| {
                let offset = index % (BEAT_MS * 48);
                if offset < 96 {
                    (1.0 - offset as f32 / 96.0) * 0.8
                } else {
                    0.0
                }
            })
            .collect();
        self.sample += BLOCK_SAMPLES as u64;
        Ok(AudioRead::Block(AudioBlock {
            captured_at_ms,
            first_sample,
            sample_rate: SAMPLE_RATE,
            channels: 1,
            interleaved,
            dropped_blocks: 0,
        }))
    }

    fn close(&mut self) -> Result<(), PortError> {
        self.open = false;
        self.start = None;
        Ok(())
    }
}

#[derive(Default)]
pub struct ClickGrid {
    last_beat: Option<u64>,
    beat_index: u64,
}

impl BeatClock for ClickGrid {
    fn feed(&mut self, input: AudioRead, now_ms: u64) -> BeatUpdate {
        let mut beats = Vec::new();
        let mut downbeats = Vec::new();
        let mut band_hits = Vec::new();
        if let AudioRead::Block(block) = input {
            if block.interleaved.iter().any(|sample| *sample > 0.5) {
                self.last_beat = Some(block.captured_at_ms);
                self.beat_index = block.first_sample / (BEAT_MS * 48);
                beats.push(block.captured_at_ms);
                if self.beat_index % 4 == 0 {
                    downbeats.push(block.captured_at_ms);
                }
                band_hits.push(BandBeatEvent {
                    band: Band::Low,
                    strength: 1.0,
                    timestamp_ms: block.captured_at_ms,
                });
            }
        }
        BeatUpdate {
            grid: self.snapshot(now_ms),
            beats,
            downbeats,
            band_hits,
        }
    }

    fn control(&mut self, command: BeatControl, _now_ms: u64) -> Result<(), PortError> {
        if command != BeatControl::Reset {
            return Err(error("mock clock supports reset only"));
        }
        *self = Self::default();
        Ok(())
    }

    fn snapshot(&self, now_ms: u64) -> Grid {
        Grid {
            source: GridSource::Audio,
            sync: if self.last_beat.is_some() {
                GridSync::Locked
            } else {
                GridSync::Free
            },
            bpm: self.last_beat.map(|_| 120.0),
            confidence: if self.last_beat.is_some() { 1.0 } else { 0.0 },
            next_beat_ms: self.last_beat.map(|last| last + BEAT_MS),
            next_bar_ms: self
                .last_beat
                .map(|last| last + (4 - self.beat_index % 4) * BEAT_MS),
            beat_in_bar: self.last_beat.map(|_| (self.beat_index % 4) as u8 + 1),
            phase: self
                .last_beat
                .map(|last| (now_ms.saturating_sub(last) as f32 / BEAT_MS as f32).min(1.0)),
        }
    }
}

fn error(message: &str) -> PortError {
    PortError {
        kind: crate::PortErrorKind::InputLost,
        message: message.into(),
        retryable: false,
    }
}
