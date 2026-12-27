use super::{ema, gate::*, smooth};
use core_types::Heard;
use std::collections::VecDeque;

#[derive(Clone)]
pub(super) struct Gate {
    floor: f64,
    pub open: bool,
    pub ever: bool,
    pub calm: f64,
    pub air: f64,
    music: Option<f64>,
    hist: VecDeque<[f64; 3]>,
    loud_for: f64,
    pub shut: f64,
    pub woke: bool,
    pub faint: bool,
}
impl Gate {
    pub fn new(noise_floor: Option<f64>) -> Self {
        Self {
            floor: noise_floor.map_or(-60., |v| (v + 6.).max(-60.)),
            open: false,
            ever: false,
            calm: 9.,
            air: 1.,
            music: None,
            hist: VecDeque::with_capacity(30),
            loud_for: 0.,
            shut: 0.,
            woke: false,
            faint: false,
        }
    }
    pub fn step(&mut self, f: &Heard, dt: f64, fresh: bool) -> bool {
        let loud = f.loud as f64;
        if self.hist.len() == 30 {
            self.hist.pop_front();
        }
        self.hist.push_back([loud, f.mid as f64, f.high as f64]);
        let range = |i: usize| {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for x in &self.hist {
                lo = lo.min(x[i]);
                hi = hi.max(x[i]);
            }
            hi - lo
        };
        let low = self.music.map_or(-45., |v| v - UNDER);
        let steady = self.hist.len() == 30
            && loud < low
            && range(0) < STEADY
            && range(1) < 4.
            && range(2) < 4.;
        let none = !f.signal || loud < self.floor;
        self.faint = none || steady;
        self.calm = if self.faint {
            (self.calm + dt).max(if steady && !none { 0.6 } else { 0. })
        } else {
            0.
        };
        self.loud_for = if self.faint { 0. } else { self.loud_for + dt };
        self.woke = false;
        if self.open {
            if self.calm > HOLD + FADE {
                self.open = false;
                self.shut = 0.;
            }
        } else {
            self.shut += dt;
            let delay = if loud > low + if self.ever { 0. } else { 10. } || (fresh && loud > low) {
                0.
            } else if loud > low {
                0.3
            } else if self.ever {
                1.
            } else {
                3.
            };
            if self.loud_for > delay {
                self.open = true;
                self.ever = true;
                self.woke = true;
            }
        }
        if !self.faint && self.open {
            let prev = self.music.unwrap_or(loud);
            self.music = Some(ema(prev, loud, dt, if loud > prev { 5. } else { 120. }));
        }
        self.air = if self.open {
            1. - smooth((self.calm - HOLD) / FADE)
        } else if self.ever {
            0.
        } else {
            1.
        };
        !self.faint && self.open
    }
}
#[test]
fn gate_contract() {
    for (floor, data) in [
        (None, include_str!("../../../design/v2/contract/gate.csv")),
        (
            Some(-45.),
            include_str!("../../../design/v2/contract/gate-noise.csv"),
        ),
    ] {
        let mut gate = Gate::new(floor);
        for line in data.lines().skip(1) {
            let v: Vec<f64> = line.split(',').map(|s| s.parse().unwrap()).collect();
            let f = Heard {
                at_ms: v[0] as u64,
                low: v[1] as f32,
                mid: v[2] as f32,
                high: v[3] as f32,
                loud: v[4] as f32,
                signal: v[5] != 0.,
                hits: [None; 3],
                grid: None,
            };
            assert_eq!(
                (gate.step(&f, 0.02, v[6] != 0.), gate.open),
                (v[7] != 0., v[8] != 0.),
                "{line}"
            );
            assert!((gate.air - v[9]).abs() <= 0.00001, "{line}");
        }
    }
}
#[test]
fn measured_floor_and_wake() {
    let mut gate = Gate::new(Some(-45.));
    let mut f = super::audition_heard(0);
    f.signal = true;
    f.loud = -40.;
    assert!(!gate.step(&f, 0.02, true));
    f.loud = -38.;
    assert!(gate.step(&f, 0.02, true) && gate.woke);
    f.signal = false;
    for _ in 0..90 {
        gate.step(&f, 0.02, false);
    }
    assert!(!gate.open);
    f.signal = true;
    assert!(gate.step(&f, 0.02, false) && gate.woke);
}
