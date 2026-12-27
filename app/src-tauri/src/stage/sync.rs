//! Map the listener's sample clock to the monotonic capture clock. Leave
//! inference in sample time so model windows stay exactly contiguous.
use core_types::Heard;

#[derive(Default)]
pub(super) struct SampleClock {
    first: u64,
    offset: f64,
    previous: f64,
}
impl SampleClock {
    pub fn reset(&mut self, at: u64) {
        *self = Self {
            first: at,
            ..Default::default()
        };
    }
    pub fn observe(&mut self, frames: u64, rate: u32, captured: u64) -> bool {
        let elapsed = frames as f64 * 1000. / rate as f64;
        let residual = captured as f64 - self.first as f64 - elapsed - self.offset;
        if residual.abs() > 100. {
            return false;
        }
        // Smooth callback jitter over one second. Slew by at most 2%,
        // even after a delayed packet. No accumulated rounding error.
        let dt = (elapsed - self.previous).clamp(0., 20.);
        self.previous = elapsed;
        self.offset += (residual * dt / 1000.).clamp(-dt * 0.02, dt * 0.02);
        true
    }
    pub fn adjust(&self, mut h: Heard) -> Heard {
        let delta = self.offset.round() as i64;
        h.at_ms = h.at_ms.saturating_add_signed(delta);
        if let Some(grid) = &mut h.grid {
            grid.anchor_ms += delta as f64;
        }
        for hit in h.hits.iter_mut().flatten() {
            hit.at_ms += delta as f64;
        }
        h
    }
}
#[test]
fn adjusts_hits_and_grid_by_the_same_rounded_offset() {
    use core_types::{BeatGrid, Hit};
    let mut h = conductor::audition_heard(1000);
    h.grid = Some(BeatGrid {
        period_ms: 500.,
        anchor_ms: 990.,
        downbeat: None,
        confidence: 1.,
    });
    h.hits = [Some(981.5), None, Some(999.)].map(|time| {
        time.map(|at_ms| Hit {
            at_ms,
            strength: 0.75,
        })
    });
    for (offset, delta) in [(-2.7, -3.), (4.2, 4.)] {
        let clock = SampleClock {
            offset,
            ..Default::default()
        };
        let adjusted = clock.adjust(h);
        assert_eq!(adjusted.at_ms as f64, 1000. + delta);
        assert_eq!(adjusted.grid.unwrap().anchor_ms, 990. + delta);
        assert_eq!(
            adjusted.hits,
            h.hits.map(|hit| hit.map(|hit| Hit {
                at_ms: hit.at_ms + delta,
                ..hit
            }))
        );
    }
}
#[test]
fn two_hours_of_drift_and_callback_jitter() {
    use core_types::BeatGrid;
    for ppm in [-100i64, -20, 20, 100] {
        let mut clock = SampleClock::default();
        let mut last = 0;
        let mut worst = 0;
        let mut conductor = conductor::Conductor::new(
            &[core_types::LampPlace {
                lamp: "fixture".into(),
                kind: core_types::LampKind::Bulb,
                x: 0.,
            }],
            123,
            None,
        );
        let mut k = None;
        // 10 ms callbacks, 20 ms Heard. Vary arrival latency and periodically
        // batch several packets into a single delayed callback.
        for i in 0..720000u64 {
            let nominal = i * 10;
            let real = (nominal as i64 * (1_000_000 - ppm) / 1_000_000) as u64;
            let callback = real + ((i * 17) % 7) + if i % 1703 < 5 && i > 0 { 55 } else { 0 };
            assert!(clock.observe(i * 480, 48000, callback));
            if i % 2 == 0 {
                continue;
            }
            let at = nominal + 10;
            let mut h = conductor::audition_heard(at);
            // This clock runs at 120 BPM. The audition's 126 BPM onsets
            // would deliberately knock the tracker off this grid.
            h.hits = [
                (at >= 500).then_some(core_types::Hit {
                    at_ms: (at / 500 * 500) as f64,
                    strength: 1.,
                }),
                None,
                None,
            ];
            h.signal = true;
            h.grid = Some(BeatGrid {
                period_ms: 500.,
                anchor_ms: (at / 500 * 500) as f64,
                downbeat: None,
                confidence: 1.,
            });
            let corrected = clock.adjust(h);
            worst = worst.max(corrected.at_ms.abs_diff(real + 10));
            assert!(corrected.signal && callback.saturating_sub(corrected.at_ms) < 150);
            assert!((19..=21).contains(&(corrected.at_ms - last)));
            assert_eq!(
                corrected.at_ms as f64 - corrected.grid.unwrap().anchor_ms,
                (at % 500) as f64
            );
            conductor.set_low_stimulation(false);
            conductor.step(&corrected, real + 10 + 40);
            let v = conductor.view();
            if at > 10000 {
                assert_ne!(v.kind, conductor::Kind::Idle);
            }
            if let Some(prev) = k {
                assert!(
                    (0.0..0.1).contains(&(v.k - prev)),
                    "{at} {prev} {} {:?}",
                    v.k,
                    v.src
                );
            }
            k = Some(v.k);
            last = corrected.at_ms;
        }
        println!("ppm={ppm} worst_ms={worst}");
        assert!(worst <= 20);
        assert!(!clock.observe(720000 * 480, 48000, last + 150));
    }
}
