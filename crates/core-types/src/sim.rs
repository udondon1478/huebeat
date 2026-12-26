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

fn error(message: &str) -> PortError {
    PortError {
        kind: crate::PortErrorKind::InputLost,
        message: message.into(),
        retryable: false,
    }
}
