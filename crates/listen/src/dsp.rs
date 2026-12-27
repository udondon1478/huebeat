use rustfft::{num_complex::Complex32 as C, Fft, FftPlanner};
use std::{f32::consts::PI, sync::Arc};

pub(crate) struct Resampler {
    filters: Vec<Vec<f32>>,
    history: Vec<f32>,
    hop: usize,
}
impl Resampler {
    pub fn new(rate: usize) -> Self {
        let hop = rate / 50;
        let cutoff = 2. * 10600. / rate as f32;
        let filters = (0..441)
            .map(|i| {
                let frac = (i * hop % 441) as f32 / 441.;
                let mut h: Vec<f32> = (0..96)
                    .map(|j| {
                        let x = j as f32 - 48. - frac;
                        let p = x * PI;
                        let sinc = if x == 0. {
                            cutoff
                        } else {
                            (p * cutoff).sin() / p
                        };
                        sinc * (0.5 + 0.5 * (p / 48.).cos())
                    })
                    .collect();
                let sum: f32 = h.iter().sum();
                h.iter_mut().for_each(|v| *v /= sum);
                h
            })
            .collect();
        Self {
            filters,
            history: vec![0.; 96 + hop],
            hop,
        }
    }
    pub fn convert(&mut self, mono: &[f32]) -> [f32; 441] {
        self.history.copy_within(self.hop.., 0);
        self.history[96..].copy_from_slice(mono);
        std::array::from_fn(|i| {
            self.filters[i]
                .iter()
                .zip(&self.history[i * self.hop / 441..])
                .map(|(w, v)| w * v)
                .sum()
        })
    }
}
struct Spectrum {
    fft: Arc<dyn Fft<f32>>,
    buf: Vec<C>,
    scratch: Vec<C>,
    window: Vec<f32>,
}
impl Spectrum {
    fn new(n: usize, periodic: bool) -> Self {
        let fft = FftPlanner::new().plan_fft_forward(n);
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (2. * PI * i as f32 / (n - usize::from(!periodic)) as f32).cos())
            .collect();
        Self {
            scratch: vec![C::default(); fft.get_inplace_scratch_len()],
            fft,
            buf: vec![C::default(); n],
            window,
        }
    }
    fn run(&mut self, x: &[f32]) -> &[C] {
        for ((v, w), a) in self.buf.iter_mut().zip(&self.window).zip(x) {
            *v = C::new(w * a, 0.);
        }
        self.fft
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        &self.buf
    }
    fn bands(&mut self, x: &[f32], rate: usize) -> [f32; 5] {
        let n = self.buf.len();
        let spec = self.run(x);
        let db = |lo: usize, hi: usize| {
            let k = |hz: usize| (hz * n).div_ceil(rate).min(n / 2 + 1);
            let p: f32 = spec[k(lo)..k(hi)].iter().map(C::norm_sqr).sum();
            10. * (8. * p / ((n - 1) as f32).powi(2) + 1e-10).log10()
        };
        [
            db(30, 120),
            db(120, 2500),
            db(2500, 10000),
            db(30, 11000),
            db(120, 400),
        ]
    }
}
pub(crate) struct Levels {
    spec: Spectrum,
    history: Vec<f32>,
    rate: usize,
}
impl Levels {
    pub fn new(rate: usize) -> Self {
        let n = match rate {
            44100 => 3840,
            48000 => 4096,
            96000 => 8192,
            _ => rate * 86 / 1000,
        };
        Self {
            spec: Spectrum::new(n, false),
            history: vec![0.; n],
            rate,
        }
    }
    pub fn push(&mut self, x: &[f32]) -> [f32; 5] {
        shift(&mut self.history, x);
        self.spec.bands(&self.history, self.rate)
    }
}
fn shift(h: &mut [f32], x: &[f32]) {
    let n = h.len() - x.len();
    h.copy_within(x.len().., 0);
    h[n..].copy_from_slice(x)
}
pub struct Frontend {
    mel: Spectrum,
    on: Spectrum,
    history: [f32; 1394],
    filters: Vec<Vec<(usize, f32)>>,
    prev: Option<[f32; 3]>,
}
#[derive(Clone, Copy)]
pub struct Frame {
    pub mel: [f32; 128],
    pub rise: [f32; 3],
}
impl Default for Frontend {
    fn default() -> Self {
        let log = 6.4_f64.ln() / 27.;
        let hz = |i: usize| {
            let m = 0.45 + (15. + 11_f64.ln() / log - 0.45) * i as f64 / 129.;
            if m < 15. {
                m * 200. / 3.
            } else {
                1000. * ((m - 15.) * log).exp()
            }
        };
        let filters = (0..128)
            .map(|i| {
                let (a, b, c) = (hz(i), hz(i + 1), hz(i + 2));
                (0..513)
                    .filter_map(|j| {
                        let f = j as f64 * 22050. / 1024.;
                        let w = ((f - a) / (b - a)).min((c - f) / (c - b));
                        (w > 0.).then_some((j, w as f32))
                    })
                    .collect()
            })
            .collect();
        Self {
            mel: Spectrum::new(1024, true),
            on: Spectrum::new(960, false),
            history: [0.; 1394],
            filters,
            prev: None,
        }
    }
}
impl Frontend {
    /// One hop lookahead. Frame zero is returned on the second call.
    pub fn push(&mut self, x: &[f32; 441]) -> Frame {
        shift(&mut self.history, x);
        let spec = self.mel.run(&self.history);
        let mag: [f32; 513] = std::array::from_fn(|j| spec[j].norm() / 32.);
        let mel = std::array::from_fn(|i| {
            (1000.
                * self.filters[i]
                    .iter()
                    .map(|&(j, w)| mag[j] * w)
                    .sum::<f32>())
            .ln_1p()
        });
        let b = self.on.bands(&self.history[0..960], 22050);
        let cur = [b[0], b[4], {
            let p: f32 = self.on.buf[18..109].iter().map(C::norm_sqr).sum();
            10. * (8. * p / 959_f32.powi(2) + 1e-9).log10()
        }];
        let prev = self.prev.replace(cur).unwrap_or(cur);
        Frame {
            mel,
            rise: std::array::from_fn(|i| (cur[i] - prev[i]).clamp(0., 12.)),
        }
    }
}
