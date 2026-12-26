//! Fixed, deterministic audition path from prototype/conductor.js.
use core_types::{BeatGrid, Heard, LampKind, LampPlace};
use std::f64::consts::{PI, TAU};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookId {
    Drift,
    Pass,
    Rest,
    Heart,
    Tide,
    Call,
    Swap,
    Full,
    Rise,
}
use LookId::*;
pub const LOOKS: [LookId; 9] = [Drift, Pass, Rest, Heart, Tide, Call, Swap, Full, Rise];
pub enum PaletteId {
    Embers,
}
pub type Light = Vec<[f64; 3]>;

pub fn audition_heard(at_ms: u64) -> Heard {
    let b = at_ms as f64 / (60000.0 / 126.0);
    Heard {
        at_ms,
        low: if b.fract() < 0.25 { -13. } else { -20. },
        mid: -20.,
        high: -28.,
        loud: -12.,
        signal: true,
        grid: Some(BeatGrid {
            period_ms: 476.190,
            anchor_ms: (b.floor() * 60000. / 126. * 100.).round() / 100.,
            downbeat: Some((b as u64 % 4) as u8),
            confidence: 0.95,
        }),
    }
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn smooth(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
fn wave(x: f64) -> f64 {
    0.5 - 0.5 * (TAU * x).cos()
}
fn hit(k: f64, d: f64) -> f64 {
    let p = k.fract();
    if p < 0.12 {
        (p / 0.12 * PI / 2.).sin()
    } else {
        (-(p - 0.12) * d).exp() * ((1. - p) * 8.).min(1.)
    }
}
fn noise(x: f64, y: f64) -> f64 {
    0.5 + 0.25 * ((x * 1.7 + y * 2.3).sin() + (x * 0.73 - y * 3.1 + 1.9).sin())
}
fn tint((h, mut c): (f64, f64)) -> [f64; 3] {
    loop {
        let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
        let l = (0.72 + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let m = (0.72 - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let s = (0.72 - 0.0894841775 * a - 1.291485548 * b).powi(3);
        let rgb = [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
        ];
        if rgb.iter().all(|&v| v >= -0.002) || c < 0.01 {
            let max = rgb.into_iter().fold(0., f64::max);
            return rgb.map(|x| (x / max).clamp(0., 1.));
        }
        c *= 0.94;
    }
}
struct BeatClock {
    at: Option<u64>,
    k: f64,
    p: f64,
    half: f64,
}
impl BeatClock {
    fn step(&mut self, g: Option<BeatGrid>, at: u64) -> f64 {
        let dt = at
            .saturating_sub(self.at.replace(at).unwrap_or(at))
            .min(100) as f64;
        if let Some(g) = g {
            self.p = g.period_ms;
            let bpm = 60000. / self.p;
            if bpm > 143. {
                self.half = 2.
            } else if bpm < 137. {
                self.half = 1.
            }
        }
        let adv = dt / (self.p * self.half);
        let fix = g.filter(|g| g.confidence > 0.).map_or(0., |g| {
            let x = (at as f64 - g.anchor_ms) / self.p - self.k * self.half;
            ((x - (x + 0.5).floor()) / self.half * (1. - (-dt / 150.).exp()))
                .clamp(-0.6 * adv, 3. * adv)
        });
        self.k += adv + fix;
        self.k
    }
}
struct Lamp {
    strip: bool,
    none: bool,
    i: f64,
    n: f64,
    all: f64,
    total: f64,
}
fn distance(p: f64, i: f64, n: f64) -> f64 {
    let d = (p - i).abs();
    d.min(n - d)
}
impl Lamp {
    fn values(&self, look: LookId, t: f64, k: f64, swell: f64) -> [f64; 3] {
        let Self {
            strip,
            none,
            i,
            n,
            all,
            total,
        } = *self;
        match look {
            Drift => [
                0.45 + 0.55 * noise(t / 7., all * 1.3),
                noise(t / 11. + 4., all * 0.9),
                0.,
            ],
            Rest => {
                let u = smooth(1.1 - distance(t / 9. % total, all, total));
                [0.10 + 0.9 * u, 0.35 + 0.5 * u, 0.]
            }
            Tide => {
                let u = 0.35 * swell + 0.65 * wave(t / 6.5);
                if strip {
                    [0.20 + 0.75 * u, 0.15 + 0.3 * u, 0.]
                } else {
                    [
                        0.90 - 0.68 * u * (0.7 + 0.3 * (i % 2.)),
                        0.55 + 0.4 * noise(t / 9., i),
                        0.,
                    ]
                }
            }
            Pass if strip => [0.40 + 0.12 * wave(k / 8.), 0.1, 0.],
            Pass => {
                let n = n.max(2.);
                let u = k / 2.;
                let p = (u.floor() + smooth((u.fract() - 0.7) / 0.3)) % n;
                let d = distance(p, i, n);
                [0.22 + 0.78 * smooth(1. - d), 0.6 + 0.4 * (1. - d), 0.]
            }
            Swap => {
                let u = k / 8.;
                let a = wave((u.floor() + smooth((u.fract() - 0.82) / 0.18) + all % 2.) / 2.);
                [0.30 + 0.56 * a + 0.10 * hit(k / 2., 2.), a, 0.]
            }
            Heart if strip || none && i == 0. => [0.16 + 0.84 * hit(k, 3.2), 0.25, 0.],
            Heart => [0.46 + 0.15 * wave(k / 16. + i / n), 0.85, 0.],
            Call => {
                let on = (strip || none && i % 2. == 0.) == ((k / 4.).fract() < 0.5);
                [
                    0.26 + if on { 0.5 * hit(k, 2.) + 0.2 } else { 0. },
                    if strip { 0.1 } else { 0.9 },
                    0.,
                ]
            }
            Full => [
                0.28 + 0.72 * hit(k, 3.),
                if strip { 0.3 } else { 0.75 },
                if !strip && n > 1. && i == (k / 4.).floor() % n {
                    0.95
                } else {
                    0.
                },
            ],
            // The fixture keeps bass present throughout. Tension stays zero and auto accents stay off.
            Rise => [0.30 + 0.12 * noise(t / 3., all * 2.), 0.2, 0.],
        }
    }
}
pub struct Conductor {
    lamps: Vec<Lamp>,
    clock: BeatClock,
    look: LookId,
    level: f64,
    cols: [[f64; 3]; 4],
    last: Option<u64>,
    t: f64,
    low: f64,
    swell: f64,
    out: Light,
}
impl Conductor {
    pub fn new(places: &[LampPlace], _seed: u64) -> Self {
        let mut order: Vec<_> = (0..places.len()).collect();
        order.sort_by(|&a, &b| places[a].x.total_cmp(&places[b].x));
        let none = places.iter().all(|p| p.kind == LampKind::Bulb);
        let lamps = places
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let strip = p.kind == LampKind::Ribbon;
                let mut group: Vec<_> = order
                    .iter()
                    .copied()
                    .filter(|&j| places[j].kind == p.kind)
                    .collect();
                if strip {
                    group.sort_unstable()
                }
                let rank = |list: &[usize]| list.iter().position(|&j| j == idx).unwrap() as f64;
                Lamp {
                    strip,
                    none,
                    i: rank(&group),
                    n: group.len() as f64,
                    all: rank(&order),
                    total: places.len() as f64,
                }
            })
            .collect();
        Self {
            lamps,
            clock: BeatClock {
                at: None,
                k: 0.,
                p: 500.,
                half: 1.,
            },
            look: Drift,
            level: 0.,
            cols: [[0.; 3]; 4],
            last: None,
            t: 0.,
            low: -60.,
            swell: 0.,
            out: vec![[0.; 3]; places.len()],
        }
    }
    pub fn audition(&mut self, look: LookId, level: f64, palette: PaletteId) {
        self.look = look;
        self.level = level;
        self.cols = match palette {
            PaletteId::Embers => [(28., 0.24), (58., 0.19), (350., 0.20), (60., 0.12)].map(tint),
        };
    }
    pub fn step(&mut self, f: &Heard, output_at_ms: u64) -> Light {
        let dt = self.last.replace(f.at_ms).map_or(0.02, |at| {
            f.at_ms.saturating_sub(at).min(100) as f64 / 1000.
        });
        self.t += dt;
        let k = self.clock.step(f.grid, output_at_ms);
        self.low = (f.low as f64).max(self.low - 26. * dt);
        let target = ((self.low + 32.) / 16.).clamp(0., 1.);
        self.swell = mix(
            self.swell,
            target,
            1. - (-dt / if target > self.swell { 0.8 } else { 2. }).exp(),
        );
        let [ground, key, accent, white] = self.cols;
        for (lamp, out) in self.lamps.iter().zip(&mut self.out) {
            let [strength, color, a] = lamp.values(self.look, self.t, k, self.swell);
            let y = (self.level * strength).clamp(0., 1.);
            let warm = smooth((0.05 - y) / 0.05) * 0.5;
            for j in 0..3 {
                let lin = mix(
                    mix(mix(ground[j], key[j], color), accent[j], a),
                    white[j],
                    warm,
                ) * y;
                out[j] = mix(
                    out[j],
                    lin,
                    1. - (-dt / if lin > out[j] { 0.035 } else { 0.07 }).exp(),
                );
            }
        }
        self.out.clone()
    }
}
