use super::{dim, ema, mix, smooth, Heard};
use Kind::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    Idle,
    #[default]
    Quiet,
    Break,
    Build,
    Groove,
    Drive,
    Peak,
}
#[derive(Default)]
pub struct Events {
    pub drop: f64,
    pub back: bool,
    pub track: bool,
    pub changed: bool,
}
type Sample = [f64; 6];
fn quant(rows: &[Sample], idx: usize, p: f64) -> f64 {
    let mut a: Vec<_> = rows.iter().map(|x| x[idx]).collect();
    let i = (p * (a.len() - 1) as f64) as usize;
    *a.select_nth_unstable_by(i, f64::total_cmp).1
}
#[derive(Clone, Default)]
pub struct Section {
    hist: Vec<Sample>,
    next: f64,
    lo: f64,
    hi: f64,
    pub low_hi: f64,
    pub e: f64,
    fast: f64,
    avg3: f64,
    avg1: f64,
    pub heat: f64,
    rel_hi: f64,
    in_rel: f64,
    surge: f64,
    surge_base: f64,
    last_surge: f64,
    last_back: f64,
    avg12: Option<f64>,
    pub low: f64,
    low_slow: f64,
    mid: f64,
    h_fast: f64,
    h_slow: f64,
    bass: bool,
    out: f64,
    off_for: f64,
    in_for: f64,
    out_low: f64,
    mid_out: [f64; 2],
    pub tension: f64,
    build: f64,
    pub kind: Kind,
    since: f64,
    peak_until: f64,
    last_drop: f64,
    tones: Option<([f64; 3], [f64; 3])>,
    far: f64,
    last_track: f64,
    quiet_for: f64,
    pub flat_for: f64,
    pub mood: [f64; 2],
    strong: bool,
    lull: f64,
    moved: Option<(f64, f64, f64, f64)>,
    thin: bool,
    thin_for: f64,
    pub env: f64,
    pub top: Option<f64>,
    pub base: Option<f64>,
    pub still_for: f64,
    pub dim: f64,
}
impl Section {
    pub fn new() -> Self {
        Self {
            lo: -34.,
            hi: -14.,
            low_hi: -16.,
            e: 0.3,
            fast: -40.,
            avg3: -40.,
            avg1: -40.,
            heat: 0.5,
            rel_hi: -3.,
            last_surge: -99.,
            last_back: -99.,
            low: -60.,
            low_slow: -60.,
            mid: -60.,
            h_fast: -50.,
            h_slow: -50.,
            bass: true,
            peak_until: -1.,
            last_drop: -99.,
            mood: [0.5, 0.3],
            env: -40.,
            dim: 1.,
            ..Default::default()
        }
    }
    fn rank(&self, m: f64) -> f64 {
        self.hist
            .iter()
            .map(|x| (0.5 + (m - x[2]) / 6.).clamp(0., 1.))
            .sum::<f64>()
            / self.hist.len() as f64
    }
    // These windows move only when the 0.5 s history is sampled or rebased.
    fn update_surge_base(&mut self) {
        let h = &self.hist;
        let n = h.len();
        if n > 60 {
            self.surge_base =
                quant(&h[n - 28..n - 8], 0, 0.5).max(quant(&h[n - 10..n - 3], 0, 0.5));
        }
    }
    fn shift(&mut self, dl: f64, db: f64, upto: usize) {
        let h = &mut self.hist;
        for x in &mut h[..upto] {
            x[0] += dl;
            x[2] += dl;
            x[5] += dl;
            x[1] += db
        }
        if self.top.is_some() {
            self.top = Some(quant(h, 5, 0.9));
        }
        self.hi = quant(h, 0, 0.95);
        self.lo = quant(h, 0, 0.08).min(self.hi - 9.);
        self.low_hi = quant(
            if db < 0. {
                &h[h.len().saturating_sub(80)..]
            } else {
                h
            },
            1,
            0.85,
        );
        self.update_surge_base();
        if !self.bass {
            self.bass = true;
            self.out = 0.;
            self.off_for = 0.;
            self.in_for = 0.
        }
    }
    fn learn(&mut self, t: f64, loud: f64, low: f64, mid: f64, high: f64) {
        self.next = t + 0.5;
        let m = self.avg12.unwrap_or(loud);
        let h = &mut self.hist;
        if h.len() == 1200 {
            h.remove(0);
        }
        h.push([loud, low, m, mid, high, self.env]);
        if h.len() > 40 && h.len().is_multiple_of(4) {
            let hi = quant(h, 0, 0.95);
            self.hi = ema(self.hi, hi, 2., 12.);
            self.lo = ema(self.lo, quant(h, 0, 0.08).min(hi - 9.), 2., 12.);
            self.low_hi = ema(self.low_hi, quant(h, 1, 0.85), 2., 8.);
            let top = quant(h, 5, 0.9);
            self.top = Some(ema(self.top.unwrap_or(top), top, 2., 12.));
            let mut rel: Vec<_> = h.iter().map(|x| x[1] - x[0]).collect();
            let idx = (0.85 * (rel.len() - 1) as f64) as usize;
            self.rel_hi = *rel.select_nth_unstable_by(idx, f64::total_cmp).1;
        }
        self.heat = if h.len() < 60 {
            0.5
        } else {
            self.rank(self.avg3)
        };
        self.strong = self.heat > if self.strong { 0.45 } else { 0.58 };
        self.update_surge_base();
    }
    fn adapt(&mut self, t: f64, dt: f64) {
        let full = self.low_slow - self.avg3 > self.rel_hi - 5.;
        self.lull = if full && (matches!(self.kind, Quiet | Break) || self.heat < 0.22) {
            self.lull + dt
        } else {
            (self.lull - 3. * dt).max(0.)
        };
        let len = self.hist.len();
        if self.lull > 25. && len > 90 {
            let (old, now) = self.hist.split_at(len - 50);
            let dl = quant(now, 0, 0.5) - quant(old, 0, 0.5);
            let db = (quant(now, 1, 0.85) - self.low_hi).min(0.);
            self.lull = 0.;
            let [a, b, c] = [1, 3, 4].map(|i| quant(now, i, 0.5) - quant(old, i, 0.5));
            if dl < -3. && (db - dl).abs() < 6. && a.max(b).max(c) - a.min(b).min(c) < super::EVENLY
            {
                self.shift(dl, db, len - 50);
                self.moved = Some((dl, db, t - 25., 0.));
            }
        }
        if !self.bass
            && self.out > 90.
            && self.e > 0.35
            && self.build < 0.1
            && !self.thin
            && len > 0
        {
            self.thin = true;
            let recent = len.saturating_sub(80);
            let db = (quant(&self.hist[recent..], 1, 0.85) - self.low_hi).min(0.);
            // JS slice(0, len-80) counts a negative end from the back.
            let upto = if len < 80 {
                (2 * len).saturating_sub(80)
            } else {
                recent
            };
            self.shift(0., db, upto);
        }
        if let Some((dl, db, at, n)) = self.moved {
            let n = if self.avg3 > self.hi - 0.5 * dl {
                n + dt
            } else {
                0.
            };
            self.moved = if n > 2. {
                self.shift(
                    -dl,
                    -db,
                    if t - at > 90. {
                        len
                    } else {
                        len.saturating_sub(((t - at) * 2.) as usize)
                    },
                );
                None
            } else {
                Some((dl, db, at, n))
            }
        }
    }
    // The reference follows only passages that carry bass, so a long break never becomes normal.
    fn dynamics(&mut self, t: f64, dt: f64) {
        use dim::*;
        let bassy = smooth((self.low_slow - self.avg3 - self.rel_hi + 9.) / 4.);
        let deep = self.top.is_some_and(|top| top - self.env >= STILL);
        self.still_for = if bassy > 0.5 && deep {
            self.still_for + dt
        } else {
            (self.still_for - if deep { 0.5 } else { 2. } * dt).max(0.)
        };
        // Bass that stays this quiet for long means the volume was turned down.
        if bassy > 0.5 && (!deep || self.still_for > STAY) {
            let base = self.base.unwrap_or(self.env);
            let tau = if self.env > base { UP } else { FOLLOW };
            self.base = Some(ema(base, self.env, dt, tau));
        }
        self.dim = self.top.map_or(1., |top| {
            let peak = if t < self.peak_until {
                PEAK * mix(0.3, 1., bassy)
            } else {
                0.
            };
            let normal = top.min(self.base.unwrap_or(0.) + NEAR);
            let under = (normal - self.env - FROM - peak).max(0.);
            let hold = HOLD * bassy * (1. - smooth((top - self.env - REACH) / 6.));
            LEAST.max(10_f64.powf(-under / PER)).max(hold)
        });
    }
    fn bass_event(&mut self, ev: &mut Events, t: f64, dt: f64, low: f64, high: f64) {
        if self.bass {
            self.off_for = if self.low_slow < self.low_hi - 11.
                && (self.hist.len() < 60 || self.low_slow - self.avg3 < self.rel_hi - 5.)
            {
                self.off_for + dt
            } else {
                0.
            };
            if self.off_for > 1.1 {
                self.bass = false;
                self.out = 1.1;
                self.out_low = self.low_slow;
                self.mid_out = [self.mid, self.h_fast]
            }
        } else {
            self.out += dt;
            self.out_low = ema(self.out_low, low.min(self.low_hi - 6.), dt, 1.5);
            self.mid_out = [
                ema(self.mid_out[0], self.mid, dt, 8.),
                ema(self.mid_out[1], self.h_fast, dt, 8.),
            ];
            self.in_for = if self.low > self.low_hi - 6. {
                self.in_for + dt
            } else {
                0.
            };
            self.in_rel = if self.hist.len() > 60 && self.low_slow - self.avg3 > self.rel_hi - 4. {
                self.in_rel + dt
            } else {
                0.
            };
            if self.in_rel > 4. {
                self.bass = true;
                self.off_for = 0.;
                self.out = 0.;
                self.in_rel = 0.;
                self.in_for = 0.;
            }
            if self.in_for > 0.06 {
                self.bass = true;
                self.off_for = 0.;
                if self.out > 3.5 {
                    ev.drop = mix(0.35, 1., smooth((self.out - 3.) / 11.))
                        * smooth((self.low - self.out_low - 8.) / 10.)
                        * mix(0.75, 1., smooth((self.fast - self.avg3) / 4.))
                        * smooth((self.fast - (self.hi - 9.)) / 6.);
                    let wide = smooth(
                        ((self.mid - self.mid_out[0]).max(high - self.mid_out[1]) - 1.) / 2.5,
                    )
                    .max(smooth((self.build - 0.3) / 0.3));
                    if wide < 0.5 && ev.drop > 0.45 {
                        ev.back = true;
                        ev.drop = 0.4
                    }
                }
                if ev.drop > 0. {
                    self.last_back = t;
                }
                self.out = 0.
            }
        }
        if self.thin && self.bass && self.low > self.low_hi + 8. {
            self.thin_for += dt;
            if self.thin_for > 0.06 {
                self.low_hi = self.low - 1.;
                self.thin = false;
                self.thin_for = 0.;
                ev.drop = 0.7
            }
        }
        let rising = smooth((self.h_fast - self.h_slow - 1.) / 4.);
        self.build = (self.build - dt / 8.).max(if self.bass { 0. } else { rising });
        self.tension = ema(
            self.tension,
            if self.bass {
                0.
            } else {
                0.25 * smooth((self.out - 3.) / 9.) + 0.75 * rising
            },
            dt,
            if self.bass { 0.3 } else { 1.5 },
        );
    }
    // A sustained step up can open a peak even when bass never dropped out.
    fn detect_surge(&mut self, ev: &mut Events, t: f64, dt: f64) {
        let up = self.avg1 - self.surge_base;
        if !self.bass || self.hist.len() <= 60 || up <= 3. {
            self.surge = 0.;
            return;
        }
        let rank = self.rank(self.avg1);
        self.surge = if rank > 0.6 || up > 6. {
            self.surge + dt
        } else {
            0.
        };
        if self.surge > 0.5 {
            if t - self.last_drop > 90.
                && t - self.last_back > 10.
                && rank > 0.85
                && self.hist.len() > 180
            {
                ev.drop = 0.7
            } else if t - self.last_surge.max(self.last_drop) > 20. {
                self.last_surge = t;
                ev.back = true;
            }
        }
    }
    pub fn step(&mut self, f: &Heard, t: f64, dt: f64, closed: bool, woke: bool) -> Events {
        let mut ev = Events::default();
        if !f.signal {
            if closed && self.kind != Idle {
                ev.changed = true;
                self.kind = Idle;
                self.since = t;
                self.peak_until = -1.;
            }
            return ev;
        }
        let [low, mid, high, loud] = [f.low, f.mid, f.high, f.loud].map(f64::from);
        if woke {
            self.bass = true;
            self.out = 0.;
            self.off_for = 0.;
            self.in_for = 0.;
            self.quiet_for = 0.;
            self.surge = 0.;
            self.e = 0.4;
            self.low = low;
            self.low_slow = low;
            self.avg1 = loud;
            self.avg3 = loud;
            self.fast = loud;
            self.avg12 = Some(loud);
            self.env = loud;
            self.last_back = t;
            self.kind = Groove;
            self.since = t;
            ev.changed = true;
        }
        self.env = loud.max(self.env - dim::DOWN * dt);
        if t >= self.next {
            self.learn(t, loud, low, mid, high)
        }
        self.adapt(t, dt);
        let n = ((loud - self.lo) / (self.hi - self.lo)).clamp(0., 1.);
        self.e = ema(self.e, n, dt, if n > self.e { 0.9 } else { 2.2 });
        self.fast = loud.max(self.fast - 26. * dt);
        self.avg3 = ema(self.avg3, loud, dt, 3.);
        self.avg1 = ema(self.avg1, loud, dt, 1.);
        self.avg12 = Some(ema(self.avg12.unwrap_or(loud), loud, dt, 8.));
        self.low = low.max(self.low - 26. * dt);
        self.low_slow = ema(self.low_slow, self.low, dt, 0.5);
        self.mid = mid.max(self.mid - 26. * dt);
        self.h_fast = ema(self.h_fast, high, dt, 1.);
        self.h_slow = ema(self.h_slow, high, dt, 7.);
        self.dynamics(t, dt);
        self.bass_event(&mut ev, t, dt, low, high);
        let v = [low - loud, mid - loud, high - loud];
        let (short, long) = self.tones.get_or_insert((v, v));
        if self.bass {
            {
                for j in 0..3 {
                    short[j] = ema(short[j], v[j], dt, 8.);
                    long[j] = ema(long[j], v[j], dt, 70.)
                }
            }
            let d = (0..3).map(|i| (short[i] - long[i]).powi(2)).sum::<f64>();
            self.far = if d > 25. { self.far + dt } else { 0. };
        }
        if self.far > 8. && t - self.last_track > 180. {
            ev.track = true;
            self.last_track = t;
            *long = *short;
            self.far = 0.
        }
        self.mood = [((long[2] - long[0] + 26.) / 24.).clamp(0., 1.), self.e];
        if self.out > 2.5 || self.quiet_for > 3. {
            self.peak_until = -1.;
        }
        self.detect_surge(&mut ev, t, dt);
        if t - self.last_drop < 45. {
            ev.drop *= 0.5
        } else if ev.drop > 0.45 {
            self.last_drop = t
        }
        if ev.drop > 0.45 {
            self.peak_until = t + mix(24., 48., ev.drop);
            self.quiet_for = 0.;
        }
        self.quiet_for = if self.e < 0.22 {
            self.quiet_for + dt
        } else {
            0.
        };
        let want = if t < self.peak_until {
            Peak
        } else if !self.bass && self.tension > 0.5 {
            Build
        } else if !self.bass && self.out > 2.5 {
            Break
        } else if self.quiet_for > 3. {
            Quiet
        } else if self.strong {
            Drive
        } else {
            Groove
        };
        let wait = match want {
            Idle => 1.,
            Drive => 12.,
            Groove if self.kind == Drive => 12.,
            _ => 4.,
        };
        if want != self.kind && (want == Peak || t - self.since > wait) {
            ev.changed = true;
            self.kind = want;
            self.since = t
        }
        self.flat_for = if matches!(self.kind, Groove | Drive) {
            self.flat_for + dt
        } else {
            0.
        };
        ev
    }
}
