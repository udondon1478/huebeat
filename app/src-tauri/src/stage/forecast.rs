//! A deterministic second conductor consumes the exact same steps, including
//! attempts skipped by transport. No state snapshot or forecast on the sender.
use super::*;
use conductor::{Conductor, Hand, Light};
use core_types::{Heard, LampPlace};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{sync_channel, SyncSender},
};

#[derive(Clone, Serialize)]
pub struct Forecast {
    pub at_ms: u64,
    pub frames: Vec<Light>,
}

pub struct Step {
    pub heard: Heard,
    pub output: u64,
    pub at: u64,
    pub low: bool,
    pub actions: Vec<Hand>,
    pub master: f64,
    pub cap: f64,
    pub black: bool,
}

impl Step {
    fn replay(&self, c: &mut Conductor) -> Light {
        c.set_low_stimulation(self.low);
        for &action in &self.actions {
            c.hand(action)
        }
        c.step(&self.heard, self.output)
    }

    fn predict(&self, c: &Conductor) -> Forecast {
        // One sample every 80 ms, with headroom for scrolling between updates.
        if c.view().src != conductor::Source::Grid {
            return Forecast {
                at_ms: self.at + 20,
                frames: vec![],
            };
        }
        let frames = c
            .ahead(&self.heard, 10.4)
            .into_iter()
            .step_by(4)
            .map(|mut light| {
                for x in light.iter_mut().flatten() {
                    *x = (*x * self.master).clamp(0., 1.) * self.cap;
                }
                light
            })
            .collect();
        Forecast {
            at_ms: self.at + 20,
            frames,
        }
    }
}

#[derive(Default)]
pub struct Mailbox {
    requested: AtomicBool,
    latest: Mutex<Option<Forecast>>,
}
impl Mailbox {
    pub fn request(&self, now: u64, since: u64) -> Option<Forecast> {
        self.requested.store(true, Ordering::Relaxed);
        self.latest
            .lock()
            .ok()?
            .as_ref()
            .filter(|f| f.at_ms >= since && now.saturating_sub(f.at_ms) <= 600)
            .cloned()
    }
}

pub struct Mirror(Option<SyncSender<Step>>);
impl Mirror {
    pub fn start(
        places: Vec<LampPlace>,
        seed: u64,
        noise: Option<f32>,
        clock: Arc<dyn Clock>,
        mail: Arc<Mailbox>,
    ) -> Self {
        let (tx, rx) = sync_channel::<Step>(64);
        let worker = std::thread::Builder::new()
            .name("score-preview".into())
            .spawn(move || {
                let mut c = Conductor::new(&places, seed, noise);
                let mut next = 0;
                for frame in rx {
                    frame.replay(&mut c);
                    if frame.black
                        || frame.at < next
                        || clock.now_ms().saturating_sub(frame.at) > 100
                        || !mail.requested.swap(false, Ordering::Relaxed)
                    {
                        continue;
                    }
                    next = frame.at + 334;
                    let forecast = frame.predict(&c);
                    let fresh = clock.now_ms().saturating_sub(frame.at) <= 250;
                    *mail.latest.lock().unwrap() = fresh.then_some(forecast);
                }
            });
        Self(worker.ok().map(|_| tx))
    }
    pub fn submit(&mut self, frame: Step) {
        if let Some(tx) = &self.0 {
            // A missing step invalidates RNG/state alignment for this performance.
            if tx.try_send(frame).is_err() {
                self.0 = None
            }
        }
    }
}

#[test]
fn identical_delivered_frames_with_and_without_forecast() {
    use core_types::LampKind;
    let lamps: Vec<_> = [0., -0.8, 0.2, 0.8]
        .into_iter()
        .enumerate()
        .map(|(i, x)| LampPlace {
            lamp: i.to_string(),
            kind: if i == 0 {
                LampKind::Ribbon
            } else {
                LampKind::Bulb
            },
            x,
        })
        .collect();
    let make = || Conductor::new(&lamps, 12345, None);
    let (mut plain, mut live, mut mirror) = (make(), make(), make());
    let (mut a, mut b) = (guard::Guard::new(4), guard::Guard::new(4));
    for i in 0..30000 {
        let at = i * 20;
        let mut heard = conductor::audition_heard(at);
        if (900..1100).contains(&i) {
            heard = sound::quiet(at)
        }
        let actions = match i {
            0 => vec![Hand::Style(super::resume::initial_style())],
            3000 => vec![Hand::Cue(Cue::Sound)],
            3500 => vec![Hand::Cue(Cue::Beat)],
            400 | 2400 | 6800 => vec![Hand::Next],
            1350 => vec![Hand::Look(conductor::LookId::Call)],
            1600 => vec![Hand::Palette(conductor::PaletteId::Ice)],
            2200 => vec![Hand::Auto],
            _ => vec![],
        };
        let policy = guard::Policy {
            cap: 0.8,
            master: 0.65,
            blackout: (500..560).contains(&i),
            ..Default::default()
        };
        let frame = Step {
            heard,
            at,
            output: at + 40,
            low: false,
            actions,
            master: policy.master,
            cap: policy.cap,
            black: policy.blackout,
        };
        let normal = frame.replay(&mut plain);
        let current = frame.replay(&mut live);
        assert_eq!(frame.replay(&mut mirror), current);
        if i % 17 == 0 && !frame.black {
            let forecast = frame.predict(&mirror);
            assert_eq!(
                forecast.frames.len(),
                if mirror.view().src == conductor::Source::Grid {
                    130
                } else {
                    0
                }
            );
            if i == 340 {
                // Compare to an independent full-resolution preview before
                // checking expiry and invalidation by a newer control.
                let raw = plain.ahead(&heard, 10.4);
                for (sample, expected) in forecast.frames.iter().zip(raw.iter().step_by(4)) {
                    for (value, source) in sample.iter().flatten().zip(expected.iter().flatten()) {
                        assert_eq!(*value, (*source * 0.65).clamp(0., 1.) * 0.8);
                    }
                }
                let cache = Mailbox::default();
                *cache.latest.lock().unwrap() = Some(forecast.clone());
                assert!(cache.request(at + 620, at).is_some());
                assert!(cache.request(at + 621, at).is_none());
                assert!(cache.request(at + 100, at + 30).is_none());
            }
            assert!(forecast
                .frames
                .iter()
                .flatten()
                .flatten()
                .all(|x| (0.0..=0.8).contains(x)));
        }
        assert_eq!(plain.view(), mirror.view());
        assert_eq!(normal, current);
        let x = a.shape(at, normal, &policy);
        let y = b.shape(at, current, &policy);
        assert_eq!(x.out(), y.out(), "frame {i}");
        a.sent(x, at);
        b.sent(y, at);
    }
}
