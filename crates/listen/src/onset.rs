//! Three-band onset detector. Each 20 ms frame contains four 5 ms steps.
use core_types::Hit;
use std::f64::consts::PI;

struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x: f64,
    y: f64,
}
fn biquad(hp: bool, hz: f64, rate: f64) -> Biquad {
    let w = 2. * PI * hz / rate;
    let (c, al) = (w.cos(), w.sin() / (2. * std::f64::consts::FRAC_1_SQRT_2));
    let a0 = 1. + al;
    let b = if hp {
        [(1. + c) / 2., -(1. + c), (1. + c) / 2.]
    } else {
        [(1. - c) / 2., 1. - c, (1. - c) / 2.]
    };
    Biquad {
        b0: b[0] / a0,
        b1: b[1] / a0,
        b2: b[2] / a0,
        a1: -2. * c / a0,
        a2: (1. - al) / a0,
        x: 0.,
        y: 0.,
    }
}
struct Spec {
    // (high-pass, cutoff in Hz)
    chain: &'static [(bool, f64)],
    win: usize,
    rise: f64,
    back: usize,
    under: f64,
    delay: f64,
}
const BANDS: [Spec; 3] = [
    Spec {
        chain: &[(true, 30.), (false, 130.), (false, 130.)],
        win: 4,
        rise: 4.5,
        back: 14,
        under: 10.,
        delay: 10.,
    },
    Spec {
        chain: &[(true, 400.), (true, 400.), (false, 3000.)],
        win: 2,
        rise: 6.,
        back: 12,
        under: 15.,
        delay: 5.,
    },
    Spec {
        chain: &[(true, 5000.), (true, 5000.)],
        win: 2,
        rise: 7.,
        back: 10,
        under: 14.,
        delay: 4.,
    },
];

struct Band {
    s: &'static Spec,
    f: Vec<Biquad>,
    e: [f64; 4],
    l: [f64; 15],
    top: f64,
    wait: u32,
    armed: bool,
    hit: Option<Hit>,
}
pub(crate) struct Onset {
    at: f64,
    n: usize,
    b: Vec<Band>,
}
impl Onset {
    pub(crate) fn new(rate: usize, first_ms: u64) -> Self {
        Self {
            at: first_ms as f64,
            n: 0,
            b: BANDS
                .iter()
                .map(|s| Band {
                    s,
                    f: s.chain
                        .iter()
                        .map(|&(h, z)| biquad(h, z, rate as f64))
                        .collect(),
                    e: [0.; 4],
                    l: [-100.; 15],
                    top: -100.,
                    wait: 0,
                    armed: true,
                    hit: None,
                })
                .collect(),
        }
    }
    pub(crate) fn push(&mut self, mono: &[f32]) -> [Option<Hit>; 3] {
        let start = self.at;
        self.at += 20.;
        for b in &mut self.b {
            let s = b.s;
            let mut fresh = None;
            let mut strength = 0f64;
            let len = s.back + 1;
            for q in 0..4 {
                let i0 = q * mono.len() / 4;
                let i1 = (q + 1) * mono.len() / 4;
                let mut sum = 0.;
                for &m in &mono[i0..i1] {
                    let mut v = m as f64;
                    for f in &mut b.f {
                        let y = f.b0 * v + f.x;
                        f.x = f.b1 * v - f.a1 * y + f.y;
                        f.y = f.b2 * v - f.a2 * y;
                        v = y
                    }
                    sum += v * v
                }
                let k = self.n + q;
                b.e[k % s.win] = sum / (i1 - i0) as f64;
                let m: f64 = b.e[..s.win].iter().sum();
                let l = 10. * (m / s.win as f64 * 2. + 1e-10).log10();
                // Search only windows that do not overlap the current one.
                let mut low = 1e9f64;
                for j in s.win - 1..s.back {
                    low = low.min(b.l[(k + len - 1 - j) % len])
                }
                b.l[k % len] = l;
                let rise = l - low;
                b.top = l.max(b.top - 1.5 * 0.005).max(-70.);
                b.wait = b.wait.saturating_sub(1);
                if rise < s.rise * 0.5 {
                    b.armed = true
                }
                if b.armed && b.wait == 0 && rise > s.rise && l > -58. && l > b.top - s.under {
                    b.armed = false;
                    b.wait = 18;
                    fresh = Some(start + 5. * (q + 1) as f64 - s.delay)
                }
                if fresh.is_some() {
                    strength = strength
                        .max(((l - b.top + 14.) / 14.).clamp(0., 1.) * (rise / 12.).clamp(0.3, 1.));
                }
            }
            if let Some(at_ms) = fresh {
                b.hit = Some(Hit {
                    at_ms,
                    strength: strength as f32,
                });
            }
        }
        self.n += 4;
        [self.b[0].hit, self.b[1].hit, self.b[2].hit]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn samples() -> Vec<f32> {
        include_bytes!("../../../design/v2/contract/onset.pcm")
            .chunks_exact(2)
            .map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32768.)
            .collect()
    }
    #[test]
    fn onset_contract() {
        let mut expected = include_str!("../../../design/v2/contract/expected-onset.csv")
            .lines()
            .skip(1);
        let mut o = Onset::new(48000, 0);
        let mut last = [None; 3];
        let mut worst = 0f64;
        for (i, c) in samples().chunks(960).enumerate() {
            let hits = o.push(c);
            for (band, h) in hits.into_iter().enumerate() {
                if last[band] == h {
                    continue;
                }
                let h = h.unwrap();
                let row = expected
                    .next()
                    .unwrap()
                    .split(',')
                    .map(|v| v.parse::<f64>().unwrap())
                    .collect::<Vec<_>>();
                assert_eq!(row[..3], [(i + 1) as f64 * 20., band as f64, h.at_ms]);
                worst = worst.max((row[3] - f64::from(h.strength)).abs());
            }
            last = hits;
        }
        assert!(expected.next().is_none());
        println!("max error {worst}");
        assert!(worst <= 0.0001);
    }
    #[test]
    #[ignore = "run alone in release mode"]
    fn onset_cost() {
        let pcm = samples();
        let mut o = Onset::new(48000, 0);
        let start = std::time::Instant::now();
        for _ in 0..50 {
            for c in pcm.chunks(960) {
                std::hint::black_box(o.push(c));
            }
        }
        let us = start.elapsed().as_secs_f64() * 1e6 / (50 * pcm.len() / 960) as f64;
        println!("{us:.2} us/frame");
        assert!(us < 100.);
    }
}
