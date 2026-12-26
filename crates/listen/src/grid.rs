use core_types::BeatGrid;
use std::collections::VecDeque;

pub type Output = [[f32; 300]; 2];

pub fn peaks(x: &[f32], start: f64) -> Vec<f64> {
    let mut out = vec![];
    for (i, &b) in x.iter().enumerate() {
        if b <= 0.
            || x[i.saturating_sub(3)..(i + 4).min(x.len())]
                .iter()
                .any(|&v| v > b)
        {
            continue;
        }
        let t = start + i as f64 * 20.;
        if out.last().is_some_and(|&p| t - p < 40.) {
            continue;
        }
        let mut offset = 0.;
        if i > 0 && i + 1 < x.len() {
            let (a, c) = (x[i - 1], x[i + 1]);
            let q = a - 2. * b + c;
            if q < 0. {
                offset = 10. * ((a - c) / q) as f64;
            }
        }
        out.push(t + offset)
    }
    out
}
fn median(x: &[f64]) -> f64 {
    let mut x = x.to_vec();
    x.sort_by(f64::total_cmp);
    (x[x.len() / 2] + x[(x.len() - 1) / 2]) * 0.5
}
fn fit(b: &[f64], now: f64, mut p: f64) -> Option<BeatGrid> {
    let mut a = *b.last()?;
    for width in [4., 8., 999.] {
        let (mut n, mut sx, mut sy, mut xx, mut xy) = (0., 0., 0., 0., 0.);
        for &t in b {
            let i = ((t - a) / p).round();
            if i > -width && (t - a - i * p).abs() < 45. {
                n += 1.;
                sx += i;
                sy += t;
                xx += i * i;
                xy += i * t;
            }
        }
        if n < 4. {
            return None;
        }
        p = (xy * n - sx * sy) / (xx * n - sx * sx);
        a = (sy - p * sx) / n;
        if !p.is_finite() || p <= 200. {
            return None;
        }
    }
    let (mut slots, mut hits, mut recent, mut last) = (0., 0., 0., f64::NAN);
    for &t in b {
        let i = ((t - a) / p).round();
        if (t - a - i * p).abs() < 45. {
            hits += 1.;
            if i != last {
                slots += 1.;
                last = i
            }
            if t > now - 4000. {
                recent += 1.
            }
        }
    }
    let coverage = slots / (((now - b[0]) / p).floor() + 1.);
    let confidence = coverage.min(1.) * hits / b.len() as f64 * (recent * p / 3400.).min(1.);
    Some(BeatGrid {
        period_ms: p,
        anchor_ms: a,
        downbeat: None,
        confidence: confidence as f32,
    })
}
fn lattice(b: &[f64], d: &[f64], now: f64) -> Option<BeatGrid> {
    let b = &b[b.partition_point(|t| *t <= now - 10000.)..];
    if b.len() < 6 {
        return None;
    }
    let iv: Vec<_> = b.windows(2).map(|w| w[1] - w[0]).collect();
    let mut grid = [median(&iv), median(&iv[iv.len().saturating_sub(6)..])]
        .into_iter()
        .filter_map(|p| fit(b, now, p))
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence))?;
    let mut votes = [0; 4];
    for &t in d {
        let i = ((t - grid.anchor_ms) / grid.period_ms).round();
        if (t - grid.anchor_ms - i * grid.period_ms).abs() < 60. {
            votes[(-i as i32).rem_euclid(4) as usize] += 1;
        }
    }
    grid.downbeat = votes
        .iter()
        .position(|&v| v >= 2 && v * 10 >= 7 * d.len())
        .map(|i| i as u8);
    Some(grid)
}

#[derive(Default)]
pub struct Tracker {
    windows: VecDeque<(u64, Output)>,
    prev: Option<BeatGrid>,
    streak: u8,
}
impl Tracker {
    /// end is in 20 ms frames since stream start. Rise ends at the same frame.
    pub fn update(&mut self, end: u64, out: Output, rise: &[[f32; 3]]) -> Option<BeatGrid> {
        assert!(end >= 300 && rise.len() >= 300);
        if self
            .windows
            .back()
            .is_some_and(|(e, _)| end <= *e || end - *e > 100)
        {
            *self = Self::default()
        }
        while self.windows.front().is_some_and(|(e, _)| end - *e >= 1000) {
            self.windows.pop_front();
        }
        self.windows.push_back((end, out));
        let start = end.saturating_sub(1000);
        let n = (end - start) as usize;
        let mut b = vec![0.; n];
        let mut d = vec![0.; n];
        let mut weight = vec![0.; n];
        for (e, y) in &self.windows {
            let first = e - 300;
            for j in start.saturating_sub(first) as usize..300 {
                let i = (first + j as u64 - start) as usize;
                let w = (((j + 1).min(314 - j).min(50) as f32) / 50.).powi(2) + 0.001;
                b[i] += y[0][j] * w;
                d[i] += y[1][j] * w;
                weight[i] += w;
            }
        }
        for i in 0..n {
            if weight[i] > 0. {
                b[i] /= weight[i];
                d[i] /= weight[i]
            } else {
                b[i] = -9.;
                d[i] = -9.
            }
        }
        let now = end as f64 * 20.;
        let skip = n.saturating_sub(600);
        let beats = peaks(&b[skip..], now - (n - skip) as f64 * 20.);
        let downs = peaks(&d, start as f64 * 20.);
        let prev = self.prev.take();
        let mut g = lattice(&beats, &downs, now)?;
        let p = g.period_ms;
        let next = g.anchor_ms + ((now - g.anchor_ms) / p).ceil() * p;
        self.streak = if prev.is_some_and(|old| {
            let z = (next - old.anchor_ms) / old.period_ms;
            (z - z.round()).abs() * old.period_ms < 35. && (p / old.period_ms - 1.).abs() < 0.02
        }) {
            self.streak.saturating_add(1)
        } else {
            0
        };
        self.prev = Some(g);
        if self.streak < 2 || !supported(now, &g, &b, rise) {
            g.confidence = g.confidence.min(0.5)
        }
        Some(g)
    }
}
fn supported(now: f64, g: &BeatGrid, b: &[f32], rise: &[[f32; 3]]) -> bool {
    let p = g.period_ms;
    let start = (now - 8000.).max(0.);
    let mut t = g.anchor_ms - ((g.anchor_ms - start) / p).floor() * p;
    let (mut act, mut sum, mut count) = (0., [0.; 3], 0.);
    while t < now - 50. {
        let i = ((b.len() as f64 + (t - now) / 20.).round() as usize).clamp(1, b.len() - 2);
        act += b[i - 1].max(b[i]).max(b[i + 1]);
        count += 1.;
        for q in [0., 0.2, 0.3, 0.4, 0.6, 0.7, 0.8] {
            let j = ((rise.len() as f64 + (t + p * q - now) / 20.).round() as usize)
                .clamp(2, rise.len() - 3);
            for k in 0..3 {
                let hit = rise[j - 2..=j + 2].iter().map(|v| v[k]).fold(0., f32::max);
                sum[k] += if q == 0. { hit } else { -hit / 6. };
            }
        }
        t += p;
    }
    act > 3. * count && sum.iter().any(|&s| s > 0.)
}
