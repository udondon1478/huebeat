//! Deterministic PCM for the loopback bridge tests. No desktop endpoints.
use core_types::{sim::ClickSource, AudioRead, AudioSource, InputSelection, Operation, PortError};
#[derive(Default)]
pub struct Signal {
    source: ClickSource,
    epoch: Option<u64>,
    fixture: String,
    disconnected: bool,
    retry: bool,
}
impl Signal {
    pub fn new(retry: bool) -> Self {
        Self {
            retry,
            ..Self::default()
        }
    }
}
impl AudioSource for Signal {
    fn open(&mut self, input: &InputSelection, op: &Operation) -> Result<(), PortError> {
        let InputSelection::Synthetic { fixture } = input else {
            panic!("changed input")
        };
        assert!(self.fixture.is_empty() || &self.fixture == fixture || self.fixture == "pause");
        self.fixture = fixture.clone();
        #[cfg(feature = "isolated-desktop")]
        if std::env::var_os("HUEBEAT_TEST_PAUSE").is_some() {
            self.fixture = "pause".into();
        }
        self.source.open(
            &InputSelection::Synthetic {
                fixture: "click".into(),
            },
            op,
        )
    }
    fn read(&mut self, now: u64) -> Result<AudioRead, PortError> {
        let elapsed = now - *self.epoch.get_or_insert(now);
        if self.fixture == "pending" && !self.retry && elapsed > 3000 {
            return Ok(AudioRead::Pending);
        }
        if self.fixture == "hang" && !self.retry && elapsed > 3000 {
            std::thread::sleep(std::time::Duration::from_secs(600));
        }
        if self.fixture == "panic" && !self.retry && elapsed > 3000 {
            panic!("fixture capture thread");
        }
        // Device crystal 1% slow relative to the PC. Timestamps are correct,
        // as with WASAPI: only the number of samples per second differs.
        let real = now;
        let now = if self.fixture == "slow" {
            self.epoch.unwrap() + elapsed * 99 / 100
        } else if self.fixture == "slow100" {
            self.epoch.unwrap() + elapsed * 9999 / 10000
        } else {
            now
        };
        if self.fixture == "unplug" && elapsed > 700 && !self.disconnected
            || self.fixture == "pause" && (10000..13000).contains(&elapsed)
        {
            self.disconnected = true;
            return Ok(AudioRead::Lost {
                at_ms: now,
                reason: "fixture".into(),
            });
        }
        let mut read = self.source.read(now)?;
        if let AudioRead::Block(b) = &mut read {
            if matches!(self.fixture.as_str(), "slow" | "slow100") {
                b.captured_at_ms = real;
            }
            if self.fixture == "silence" && elapsed < 300000
                || self.fixture == "short_pause" && (1500..3000).contains(&elapsed)
                || self.fixture == "pause" && (3000..7000).contains(&elapsed)
            {
                return Ok(AudioRead::Silent {
                    since_ms: self.epoch.unwrap(),
                    next_sample: b.first_sample + 960,
                });
            }
            for (i, x) in b.interleaved.iter_mut().enumerate() {
                let t = (b.first_sample + i as u64) as f64 / 48000.;
                let envelope =
                    0.03 + 0.22 * (-(t % 0.5) * 14.).exp() + 0.04 * (1. + (t * 0.36).sin());
                let gain = [0.24, 0.5, 0.8, 1.25, 0.34, 1.45][(t / 24.) as usize % 6];
                *x = if self.fixture == "weak" {
                    0.005 * (t * 691.).sin() as f32
                } else {
                    gain * ((*x * 0.4)
                        + (envelope
                            * ((t * 345.).sin()
                                + 0.4 * (t * 1355.).sin()
                                + 0.06 * (t * 13195.).sin())) as f32)
                };
            }
        }
        Ok(read)
    }
    fn close(&mut self) -> Result<(), PortError> {
        self.source.close()
    }
}
