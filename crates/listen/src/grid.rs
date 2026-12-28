//! Beat and bar tracking. Keep the arithmetic in sync with prototype/grid.js.
use core_types::BeatGrid;
use std::collections::VecDeque;
pub type Output = [[f32; 300]; 2];
const FR: f64 = 20.;
const KEEP: u64 = 1000;
const TAU: f64 = 5.;
const JOIN: f64 = 0.5;
const CLEAR: f64 = 0.85;

fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}
fn nearby(b: &[f64], i: usize) -> f64 {
    b[i - 1].max(b[i]).max(*b.get(i + 1).unwrap_or(&0.))
}
#[derive(Clone, Copy)]
struct Grid {
    p: f64,
    a: f64,
    e: f64,
}
#[derive(Clone, Copy)]
struct Current {
    p: f64,
    at: f64,
    age: f64,
    odd: f64,
}
#[derive(Clone, Copy)]
struct Cut {
    at: u64,
    hush: u32,
    before: Option<Current>,
}
#[derive(Default)]
pub struct Tracker {
    windows: VecDeque<(u64, Output)>,
    cur: Option<Current>,
    rival: Option<(f64, f64)>,
    votes: [f64; 8],
    half: Option<usize>,
    low: u32,
    lag: f64,
    off: u64,
    from: Option<u64>,
    cut: Option<Cut>,
    past: Option<(u64, u64)>,
    seen: Option<u64>,
}
struct Window {
    n: usize,
    lo: usize,
    b: Vec<f64>,
    d: Vec<f64>,
    near: Vec<f64>,
    wt: Vec<f64>,
    peaks: Vec<(f64, f64, f64)>,
    mass: f64,
    firm: f64,
}
impl Window {
    fn stitch(start: u64, end: u64, windows: &VecDeque<(u64, Output)>) -> Self {
        let n = (end - start) as usize;
        let mut b = vec![0.; n];
        let mut d = vec![0.; n];
        let mut w = vec![0.; n];
        for &(e, ref y) in windows {
            let first = e - 300;
            for j in start.saturating_sub(first) as usize..300 {
                let i = (first + j as u64 - start) as usize;
                let k = ((j + 1).min(314 - j).min(50) as f64 / 50.).powi(2) + 0.001;
                b[i] += f64::from(y[0][j]) * k;
                d[i] += f64::from(y[1][j]) * k;
                w[i] += k;
            }
        }
        for i in 0..n {
            if w[i] > 0. {
                b[i] = 1. / (1. + (-b[i] / w[i]).exp());
                d[i] = 1. / (1. + (-d[i] / w[i]).exp());
            }
        }
        let lo = n.saturating_sub(12 * 50).max(1);
        let mut near = vec![0.; n];
        for (i, x) in near.iter_mut().enumerate().skip(lo) {
            *x = nearby(&b, i);
        }
        Self {
            n,
            lo,
            b,
            d,
            near,
            wt: vec![0.; n],
            peaks: vec![],
            mass: 0.,
            firm: 0.,
        }
    }
    fn weigh(&mut self, tau: f64) {
        self.peaks.clear();
        self.mass = 0.;
        let mut sq = 0.;
        let b = &self.b;
        for i in self.lo..self.n {
            self.wt[i] = ((i as f64 - self.n as f64) / 50. / tau).exp();
        }
        for i in self.lo..self.n - 1 {
            if b[i] > 0.1
                && b[i] >= b[i - 1]
                && b[i] > b[i + 1]
                && (i < 2 || b[i] >= b[i - 2])
                && b[i] >= *b.get(i + 2).unwrap_or(&0.)
            {
                let q = b[i - 1] - 2. * b[i] + b[i + 1];
                let t = i as f64
                    + if q < 0. {
                        0.5 * (b[i - 1] - b[i + 1]) / q
                    } else {
                        0.
                    };
                self.peaks.push((t, b[i] * self.wt[i], b[i]));
                self.mass += b[i] * self.wt[i];
                sq += b[i] * b[i] * self.wt[i];
            }
        }
        self.firm = sq / self.mass.max(1e-9);
    }
    fn score(&self, p: f64, a: f64) -> f64 {
        let (mut s, mut w) = (0., 0.);
        let last = (self.n - 1) as f64;
        let mut x = last - (((last - a) % p + p) % p);
        while x >= self.lo as f64 {
            let i = round(x) as usize;
            s += self.near[i] * self.wt[i];
            w += self.wt[i];
            x -= p;
        }
        if w > 0. && s > 0. {
            2. / (w / s + self.mass / s)
        } else {
            0.
        }
    }
    fn search(&self) -> Grid {
        let mut p = 270. / FR;
        let mut best = Grid { p, a: 0., e: -1. };
        while p <= 550. / FR {
            for offset in 0..p.ceil() as usize {
                let a = (self.n - 1 - offset) as f64;
                let e = self.score(p, a);
                if e > best.e {
                    best = Grid { p, a, e };
                }
            }
            p *= 1. + 0.002;
        }
        best
    }
    fn best(&self) -> Option<Grid> {
        (self.peaks.len() > 3).then(|| self.refine(self.search(), None))
    }
    fn miss(&self, g: Grid) -> f64 {
        let (mut off, mut all) = (0., 0_f64);
        for &(t, _, k) in &self.peaks {
            if t > self.n as f64 - 3. * 50. {
                let z = (t - g.a) / g.p;
                all += k;
                if (z - round(z)).abs() * g.p > 3. {
                    off += k;
                }
            }
        }
        off / all.max(2.)
    }
    fn refine(&self, g: Grid, old: Option<(f64, f64)>) -> Grid {
        let Grid { mut p, mut a, .. } = g;
        for tol in [2.6, 2.] {
            let (mut n, mut sx, mut sy, mut xx, mut xy) = (0., 0., 0., 0., 0.);
            let prior = old
                .into_iter()
                .flat_map(|(p, a)| (0..12).map(move |i| (a - i as f64 * p, 0.1)));
            for (t, k) in self.peaks.iter().map(|&(t, k, _)| (t, k)).chain(prior) {
                let i = round((t - a) / p);
                if (t - a - i * p).abs() < tol {
                    n += k;
                    sx += k * i;
                    sy += k * t;
                    xx += k * i * i;
                    xy += k * i * t;
                }
            }
            let q = xx * n - sx * sx;
            if n < 1.5 || q < 1e-6 {
                return g;
            }
            let p2 = (xy * n - sx * sy) / q;
            if (p2 / p - 1.).abs() > 0.015 {
                return g;
            }
            p = p2;
            a = (sy - p * sx) / n;
        }
        a += round((self.n as f64 - 1. - a) / p) * p;
        Grid {
            p,
            a,
            e: self.score(p, a),
        }
    }
}
fn odd(r: f64, z: f64) -> f64 {
    if (r - 1.).abs() < 0.02 {
        return if ((z - round(z)).abs() - 0.5).abs() < 0.15 {
            0.2
        } else {
            1.
        };
    }
    if [3. / 4., 2. / 3., 4. / 3., 3. / 2., 4. / 5., 5. / 4.]
        .iter()
        .any(|x| (r / x - 1.).abs() < 0.02)
    {
        0.3
    } else {
        1.
    }
}
impl Tracker {
    fn forget(&mut self, at: u64, start: u64, w: &mut Window) {
        self.from = Some(at);
        self.cur = None;
        self.rival = None;
        self.past = None;
        w.lo = w.lo.max(at.saturating_sub(start) as usize);
        w.weigh(TAU);
    }
    fn judge(&mut self, cut: Cut, start: u64, end: u64, w: &mut Window) {
        if let Some(before) = cut.before {
            if end - cut.at > 300 {
                self.cut = None;
                return;
            }
            if end - cut.at < 100 {
                return;
            }
            let mut all = 0.;
            let mut off = 0.;
            for &(t, _, k) in &w.peaks {
                if t > cut.at as f64 - start as f64 + 5. {
                    let z = (t + start as f64 - before.at) / before.p;
                    all += k;
                    if (z - round(z)).abs() * before.p > 2. {
                        off += k;
                    }
                }
            }
            if all < 2. {
                return;
            }
            if off <= 0.45 * all {
                self.cut = None;
                self.past = Some((cut.at, end + 750));
                return;
            }
        }
        self.cut = None;
        self.forget(cut.at, start, w);
    }
    /// End is the exclusive frame index at 50 Hz.
    /// Gap is the frame where sound resumed and the preceding silent length.
    pub fn update(&mut self, end: u64, out: Output, gap: Option<(u64, u32)>) -> Option<BeatGrid> {
        assert!(end >= 300);
        if self
            .windows
            .back()
            .is_some_and(|&(e, _)| end <= e || end - e > 300)
        {
            *self = Self::default();
        }
        let dt = self
            .windows
            .back()
            .map_or(1., |&(e, _)| (end - e) as f64 / 50.);
        while self.windows.front().is_some_and(|&(e, _)| end - e >= KEEP) {
            self.windows.pop_front();
        }
        self.windows.push_back((end, out));
        if let Some((at, hush)) =
            gap.filter(|&(at, hush)| hush > 15 && self.seen.is_none_or(|seen| at > seen))
        {
            self.seen = Some(at);
            self.cut = Some(Cut {
                at,
                hush,
                before: self.cur,
            });
        }
        let start = end.saturating_sub(KEEP);
        let mut w = Window::stitch(start, end, &self.windows);
        if let Some(from) = self.from {
            w.lo = w.lo.max(from.saturating_sub(start) as usize);
        }
        w.weigh(TAU);
        if let Some(cut) = self.cut {
            self.judge(cut, start, end, &mut w);
        } else if let Some((at, until)) = self.past {
            if end > until {
                self.past = None;
            } else if self.off >= 2 {
                self.forget(at, start, &mut w);
            }
        }
        let start = start as f64;
        let mut best = w.best();
        let mut unusual = false;
        if let Some(cur) = self.cur {
            let a = cur.at - start;
            let back = a + round((w.n as f64 - 1. - a) / cur.p) * cur.p;
            let mut q = Grid {
                p: cur.p,
                a: back,
                e: 0.,
            };
            for f in [-0.004, 0., 0.004] {
                for o in -2..=2 {
                    let p = cur.p * (1. + f);
                    let a = back + o as f64;
                    let e = w.score(p, a);
                    if e > q.e {
                        q = Grid { p, a, e };
                    }
                }
            }
            q = w.refine(q, Some((cur.p, back)));
            if w.miss(q) > 0.35 {
                w.weigh(2.5);
                if let Some(fast) = w.best().filter(|g| g.e > CLEAR) {
                    best = Some(fast);
                    q.e = w.score(q.p, q.a);
                } else {
                    w.weigh(TAU);
                }
            }
            let mut gain = 0.;
            if let Some(b) = best {
                let z = (b.a - q.a) / q.p;
                let same = (b.p / q.p - 1.).abs() < 0.02 && (z - round(z)).abs() < 0.15;
                if !same && b.e > JOIN {
                    let factor = odd(b.p / q.p, z);
                    gain = (b.e - q.e - 0.06).max(0.)
                        * ((b.e - JOIN) / (CLEAR - JOIN)).clamp(0.2, 1.)
                        * factor;
                    unusual = gain > 0. && factor < 1.;
                }
            }
            if let Some(b) = best.filter(|_| gain > 0.) {
                let prior = self
                    .rival
                    .filter(|(p, _)| (b.p / p - 1.).abs() < 0.02)
                    .map_or(0., |(_, sum)| sum);
                self.rival = Some((b.p, prior + gain));
                self.lag = b.e - q.e;
            } else {
                self.rival = None;
                self.lag = 0.;
            }
            self.low = if q.e < 0.2 { self.low + 1 } else { 0 };
            if !self.rival.is_some_and(|(_, sum)| sum >= 0.35) && self.low <= 2 {
                self.turn(round((q.a + start - cur.at) / cur.p) as i32);
                let mut remaining = if q.e < CLEAR { cur.odd } else { 0. };
                if gain <= 0. {
                    remaining = (remaining - dt).max(0.);
                }
                return Some(self.output(&w, q, start, cur.age + dt, remaining, dt));
            }
        }
        // A replacement clears bar history, but only a discontinuity clears off.
        self.cur = None;
        self.votes.fill(0.);
        self.half = None;
        self.rival = None;
        self.low = 0;
        self.lag = 0.;
        let g = best.filter(|b| b.e >= JOIN)?;
        Some(self.output(&w, g, start, 0., if unusual { 5. } else { 0. }, dt))
    }
    fn turn(&mut self, k: i32) {
        self.votes.rotate_left(k.rem_euclid(8) as usize);
        self.half = self.half.map(|h| (h as i32 - k).rem_euclid(2) as usize);
    }
    fn output(&mut self, w: &Window, g: Grid, start: f64, age: f64, odd: f64, dt: f64) -> BeatGrid {
        let at = g.a + start;
        self.cur = Some(Current {
            p: g.p,
            at,
            age,
            odd,
        });
        let mut s = [0.; 2];
        let mut wt = [0_f64; 2];
        let mut v = [0.; 8];
        let mut i = 0_i32;
        let mut x = g.a;
        while x >= w.lo as f64 {
            let j = round(x) as usize;
            let m = i.rem_euclid(2) as usize;
            if j < w.n {
                s[m] += w.near[j] * w.wt[j];
                wt[m] += w.wt[j];
                if age == 0. || x > w.n as f64 - 1. - 50. * dt {
                    v[i.rem_euclid(8) as usize] += nearby(&w.d, j);
                }
            }
            x -= g.p;
            i -= 1;
        }
        let m = [s[0] / wt[0].max(1e-9), s[1] / wt[1].max(1e-9)];
        let strong = usize::from(m[0] < m[1]);
        let r = m[1 - strong] / m[strong].max(1e-9);
        if self.half.is_none() {
            if r < 0.35 && g.p * 2. * FR < 838. {
                self.half = Some(strong);
            }
        } else if r > 0.6 {
            self.half = None;
        }
        for (vote, new) in self.votes.iter_mut().zip(v) {
            *vote = *vote * (-dt / 15.).exp() + new;
        }
        let mut c = [0.; 4];
        if let Some(h) = self.half {
            for (i, x) in c.iter_mut().enumerate() {
                *x = self.votes[(h + 2 * i) % 8];
            }
        } else {
            for (i, x) in self.votes.iter().enumerate() {
                c[i % 4] += x;
            }
        }
        let sum = c.iter().sum::<f64>();
        let mut order = [0, 1, 2, 3];
        order.sort_by(|&a, &b| c[b].total_cmp(&c[a]));
        let top = c[order[0]];
        let ok = sum > 0.8 && top > 0.5 * sum && top > 1.35 * c[order[1]];
        BeatGrid {
            period_ms: g.p * FR * if self.half.is_some() { 2. } else { 1. },
            anchor_ms: (at + self.half.unwrap_or(0) as f64 * g.p) * FR,
            downbeat: ok.then_some(((4 - order[0]) % 4) as u8),
            confidence: self.sure(w, g, age, odd),
        }
    }
    fn sure(&mut self, w: &Window, g: Grid, age: f64, odd: f64) -> f32 {
        self.off = if w.miss(g) > 0.55 { self.off + 1 } else { 0 };
        let end = self.windows.back().unwrap().0;
        let cap = if self.off >= 2
            || self.cut.is_some_and(|c| c.hush > 20)
            || self.from.is_some_and(|from| end - from < 200)
        {
            0.3
        } else {
            1.
        };
        let z = ((w.firm - 0.5) / (0.6 - 0.5)).clamp(0., 1.);
        let score = g.e - 0.1 + (0.1 + 0.25) * (age / 10.).min(1.)
            - self.lag.max(0.)
            - if odd > 0. { 0.3 } else { 0. };
        (z * score.clamp(0., 1.)).min(cap) as f32
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounding_ties_and_sparse_evidence() {
        assert_eq!(round(-1.5), -1.);
        let mut w = Window::stitch(0, 1000, &VecDeque::new());
        w.b.fill(0.5);
        let g = w.search();
        assert_eq!((g.p, g.a), (13.5, 999.));
        w.peaks.push((990., 1., 0.8));
        assert_eq!(w.miss(g), 0.4);
    }
    #[test]
    fn overlap_uses_double_precision_and_crops_near() {
        let windows = VecDeque::from([
            (998, [[1e8; 300]; 2]),
            (999, [[1.; 300]; 2]),
            (1000, [[-1e8; 300]; 2]),
        ]);
        let w = Window::stitch(0, 1000, &windows);
        assert!(w.near[..400].iter().all(|&x| x == 0.));
        assert!((w.near[800] - 1. / (1. + (-1_f64 / 3.).exp())).abs() < 1e-8);
    }
    #[test]
    fn discontinuities_reset_even_without_a_grid() {
        for (end, off) in [(650, 3), (651, 0), (350, 0), (300, 0)] {
            let mut t = Tracker::default();
            t.update(350, [[-8.; 300]; 2], None);
            t.off = 3;
            assert!(t.update(end, [[-8.; 300]; 2], None).is_none());
            assert_eq!(t.off, off);
        }
    }
}
