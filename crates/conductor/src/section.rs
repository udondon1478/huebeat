use super::{arrive, dim, ema, mix, smooth, Heard};
use std::collections::VecDeque;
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
    /// A strong arrival: strike now, decide later whether it is a peak.
    pub hit: bool,
    pub big: bool,
    pub drop: bool,
    pub track: bool,
    pub changed: bool,
}
// loud, low, avg12, mid, high, env, power (0.5 s), low envelope, time, mid and high against the power
type Sample = [f64; 11];
fn db(power: f64) -> f64 {
    10. * (power + 1e-10).log10()
}
fn power(db: f64) -> f64 {
    10_f64.powf(db / 10.)
}
#[derive(Clone, Default)]
pub struct Trial {
    at: f64,
    /// Still listening. A finished trial stays as the memory of the last arrival.
    pub on: bool,
    /// May look like a peak.
    pub lit: bool,
    /// Has struck.
    hit: bool,
    // May strike again soon after the previous one.
    again: bool,
    // The previous light would carry over, once the sound holds.
    kept: bool,
    // How many arrivals in a row led nowhere. Then sustained sound is needed before a strike.
    doubt: u32,
    // Sum of power and frames since the arrival.
    heard: [f64; 2],
    // Opened loud, but what followed was not.
    weak: bool,
    // How close the sound is to the strongest passages.
    near: f64,
    big: bool,
    wait: f64,
    hole: f64,
    pre: f64,
    crest: f64,
    // Sums of loud, mid and high power.
    sum: [f64; 3],
    n: f64,
}
/// What the last trial saw. Only the contract test reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Verdict {
    pub at: f64,
    pub hole: f64,
    pub lev: f64,
    pub rise: f64,
    pub same: f64,
    pub rest: f64,
    pub going: f64,
    pub age: f64,
    pub since: f64,
}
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
    pub hi: f64,
    pub low_hi: f64,
    pub e: f64,
    fast: f64,
    pub avg3: f64,
    pub heat: f64,
    rel_hi: f64,
    in_rel: f64,
    avg12: Option<f64>,
    pub low: f64,
    low_slow: f64,
    h_fast: f64,
    h_slow: f64,
    bass: bool,
    out: f64,
    off_for: f64,
    in_for: f64,
    pub tension: f64,
    build: f64,
    pub kind: Kind,
    since: f64,
    peak_until: f64,
    pub last_drop: f64,
    last_lev: f64,
    low_env: f64,
    // Smoothed loud, mid and high power.
    pow: [f64; 3],
    // Time, low and loud of the last 6 s.
    recent: VecDeque<[f64; 3]>,
    pub hole: f64,
    pub(super) back: f64,
    mute: f64,
    song_at: f64,
    pub last_lit: f64,
    last_hit: f64,
    pub trial: Option<Trial>,
    /// How much of the peak look applies now, 0 to 1.
    pub power: f64,
    top_at: f64,
    cut_at: f64,
    pub verdict: Option<Verdict>,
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
            heat: 0.5,
            rel_hi: -3.,
            low: -60.,
            low_slow: -60.,
            h_fast: -50.,
            h_slow: -50.,
            bass: true,
            peak_until: -1.,
            last_drop: -99.,
            low_env: -60.,
            pow: [1e-4, 1e-6, 1e-6],
            last_lit: -99.,
            last_hit: -99.,
            top_at: -99.,
            cut_at: -99.,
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
    fn shift(&mut self, dl: f64, db: f64, upto: usize) {
        let h = &mut self.hist;
        for x in &mut h[..upto] {
            x[0] += dl;
            x[2] += dl;
            x[5] += dl;
            x[6] += dl;
            x[1] += db;
            x[7] += db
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
        let [p, pm, ph] = self.pow;
        h.push([
            loud,
            low,
            m,
            mid,
            high,
            self.env,
            db(p),
            self.low_env,
            t,
            db(pm / p),
            db(ph / p),
        ]);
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
    fn dynamics(&mut self, dt: f64) {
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
            let peak = PEAK * mix(0.3, 1., bassy) * self.power;
            let normal = top.min(self.base.unwrap_or(0.) + NEAR);
            let under = (normal - self.env - FROM - peak).max(0.);
            let hold = HOLD * bassy * (1. - smooth((top - self.env - REACH) / 6.));
            LEAST.max(10_f64.powf(-under / PER)).max(hold)
        });
    }
    fn bass_event(&mut self, dt: f64) {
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
                self.out = 1.1
            }
        } else {
            self.out += dt;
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
                self.out = 0.
            }
        }
        if self.thin && self.bass && self.low > self.low_hi + 8. {
            self.thin_for += dt;
            if self.thin_for > 0.06 {
                self.low_hi = self.low - 1.;
                self.thin = false;
                self.thin_for = 0.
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
    fn stop_trial(&mut self) {
        if let Some(trial) = &mut self.trial {
            trial.on = false;
        }
    }
    // A strong arrival lights at once. Its first seconds then tell whether it is a peak.
    fn arrive(&mut self, ev: &mut Events, f: [f64; 4], t: f64, dt: f64) {
        use arrive::*;
        let [low, mid, high, loud] = f;
        self.mute = 0.;
        let settled = self.recent.partition_point(|x| x[0] < t - LATE);
        let (mut top_low, mut top_loud) = (-100_f64, -100_f64);
        for [_, a, b] in self.recent.range(..settled) {
            top_low = top_low.max(*a);
            top_loud = top_loud.max(*b);
        }
        // Bass and loudness may cross in different frames. The arrival is measured over JOIN,
        // and its own onset, newer than LATE, is never part of what it is compared with.
        let (mut new_low, mut new_loud) = (low, loud);
        for [at, a, b] in &self.recent {
            if *at > t - JOIN {
                new_low = new_low.max(*a);
                new_loud = new_loud.max(*b);
            }
        }
        let known = self.hist.len() > 40;
        let normal = top_low.max(if known { self.low_hi } else { -100. });
        let full = settled > 0 && t - self.recent[0][0] > 1.;
        let mean = |past: &VecDeque<[f64; 3]>| {
            past.range(..settled).map(|x| power(x[2])).sum::<f64>() / settled as f64
        };
        let back = self.hole >= HOLE && low > normal - DEEP + 5.;
        let step = new_low > top_low + LOW && new_loud > top_loud + LOUD;
        // A weak arrival, or a single hit that led nowhere, must not hold up the real one.
        let last = self.trial.as_ref();
        let spent = last.is_some_and(|x| !x.lit || x.weak || x.near < 0.5);
        let close = last.is_some_and(|x| t - x.at < APART);
        let running = last.is_some_and(|x| x.on);
        let gap = if spent && running { HOLE } else { GAP };
        let big = step || self.hole >= gap;
        // A lit arrival still under judgement never starts over.
        let soon = big && (spent || !running);
        let apart = if soon { ANEW } else { APART };
        if full && (back || step) && t - self.last_hit > apart {
            let kept = close && last.is_some_and(|x| x.lit);
            let doubt = last
                .filter(|x| spent && (x.hit || x.doubt > 0) && t - x.at < VAIN)
                .map_or(0, |x| x.doubt + 1);
            let quiet = self.avg3 < self.hi - SOFT && t >= self.peak_until;
            let long = !spent && self.hole >= VOID;
            self.last_hit = t;
            self.trial = Some(Trial {
                at: t,
                on: true,
                lit: kept && doubt < 2,
                kept,
                again: spent && close && last.is_some_and(|x| x.hit && !x.again),
                doubt,
                big,
                wait: if (spent || !kept) && (quiet || long) {
                    APART
                } else {
                    CALM
                },
                hole: self.hole,
                pre: db(mean(&self.recent)),
                crest: self.crest(t)[0],
                ..Default::default()
            });
        }
        // Strike only once the sound comes near the strongest passages.
        if let Some(trial) = self.trial.as_mut().filter(|x| x.on) {
            let near = smooth((loud - self.hi - FAINT[0]) / (FAINT[1] - FAINT[0]));
            trial.near = near.max(trial.near - dt / SINK);
            trial.heard[0] += power(loud);
            trial.heard[1] += 1.;
            let mean = db(trial.heard[0] / trial.heard[1]) - trial.crest;
            let age = t - trial.at;
            let more = usize::from(trial.doubt > 1);
            let sure = trial.doubt == 0
                || age > SURE[0] && mean > -HELD[more]
                || more == 1 && age > SURE[1] && mean > -HELD[2];
            trial.lit |= trial.kept && sure && near >= 0.5;
            // Short fills inside a strong passage are still judged, but they do not strike again.
            let since = t - self.last_lit;
            let wait = if trial.again { ANEW } else { trial.wait };
            let ready = since > FILL || trial.big && since > wait;
            if !trial.hit && sure && near >= 0.5 && age < PROMPT[more] && ready {
                trial.lit = true;
                trial.hit = true;
                self.last_lit = t;
                ev.hit = true;
                ev.big = trial.big;
            }
        }
        self.recent.push_back([t, low, loud]);
        while self.recent[0][0] < t - SPAN {
            self.recent.pop_front();
        }
        // The first frames of a return must not erase how long the bass was gone.
        if low < normal - DEEP {
            self.hole = if self.back > 0.05 { 0. } else { self.hole } + dt;
            self.back = 0.;
        } else {
            self.back += dt;
            if self.back > 0.15 {
                self.hole = 0.;
            }
        }
        let Some(trial) = self.trial.as_mut().filter(|x| x.on) else {
            return;
        };
        // Only the opening was loud: come down without waiting for the verdict.
        if t - trial.at > EARLY && db(trial.sum[0] / trial.n.max(1.)) < trial.crest - SHORT {
            trial.weak |= trial.lit;
        }
        if t - trial.at > 0.5 {
            for (sum, x) in trial.sum.iter_mut().zip([loud, mid, high]) {
                *sum += power(x);
            }
            trial.n += 1.;
        }
        if t - trial.at >= TRIAL {
            trial.on = false;
            let trial = trial.clone();
            self.judge(ev, &trial, t);
        }
    }
    /// The strongest passages of this song before `at`: loudness and bass.
    fn crest(&self, at: f64) -> [f64; 2] {
        let old = &self.hist[..self.hist.partition_point(|x| x[8] < at)];
        let recent = &old[old.len().saturating_sub(480)..];
        // After a silent gap, compare with this song only.
        let own = &recent[recent.partition_point(|x| x[8] <= self.song_at)..];
        let now = if own.len() > 60 { own } else { recent };
        if now.is_empty() {
            return [-100.; 2];
        }
        [6, 7].map(|i| quant(now, i, 0.9))
    }
    fn judge(&mut self, ev: &mut Events, trial: &Trial, t: f64) {
        use arrive::*;
        let Trial {
            at,
            hole,
            pre,
            sum,
            n,
            ..
        } = *trial;
        let lev = db(sum[0] / n.max(1.));
        let rise = lev - pre;
        let tone = [1, 2].map(|i| db(sum[i] / sum[0]));
        let old = &self.hist[..self.hist.partition_point(|x| x[8] < at)];
        if old.is_empty() {
            return;
        }
        let [crest, low] = self.crest(at);
        let strong = |x: &Sample| x[6] > lev - BY && x[7] > low - THIN;
        let seconds = |from: f64, hit: &dyn Fn(&Sample) -> bool| {
            old.iter().filter(|x| x[8] > from && hit(x)).count() as f64 / 2.
        };
        let same = seconds(self.song_at, &|x| {
            strong(x) && (x[9] - tone[0]).hypot(x[10] - tone[1]) < TONE
        });
        let rest = seconds(at - BACK, &|x| !strong(x));
        let going = seconds(at - LOOK, &strong);
        let since = at - self.last_drop;
        let age = at - self.song_at;
        let near = lev > crest - NEAR;
        let first = going < GOING && (hole >= GAP && rise > -0.5 || hole >= HOLE && rise > RISE);
        let again = same >= SAME && rest >= REST;
        self.verdict = Some(Verdict {
            at,
            hole,
            lev: lev - crest,
            rise,
            same,
            rest,
            going,
            age,
            since,
        });
        // The bass was cut during a peak and came back.
        let resume =
            self.cut_at > self.song_at && at - self.cut_at < RESUME && lev > self.last_lev - BY;
        let peak = resume || near && age > AGE && (first || again);
        if !(peak && self.bass && self.hole < HOLE) {
            return;
        }
        if t < self.peak_until {
            if t - self.top_at > RENEW || lev > self.last_lev + OVER {
                self.peak_until = t + STAY;
                self.top_at = t;
            }
            self.last_lev = self.last_lev.max(lev);
        } else if resume
            || since > AGAIN
            || lev > self.last_lev + if since > SOON { UNDER } else { OVER }
        {
            ev.drop = true;
            self.last_lev = lev;
        }
    }
    pub fn step(&mut self, f: &Heard, t: f64, dt: f64, closed: bool, woke: bool) -> Events {
        let mut ev = Events::default();
        if !f.signal {
            self.hole += dt;
            self.back = 0.;
            self.mute = if f.loud < -60. { self.mute + dt } else { 0. };
            // Complete silence means another song follows, unless a build led into it.
            if self.mute > arrive::MUTE {
                self.stop_trial();
                if self.tension < arrive::TENSE {
                    self.song_at = t;
                }
            }
            if closed && self.kind != Idle {
                ev.changed = true;
                self.kind = Idle;
                self.since = t;
                self.peak_until = -1.;
                self.stop_trial();
                self.power = 0.;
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
            self.e = 0.4;
            self.low = low;
            self.low_slow = low;
            self.avg3 = loud;
            self.fast = loud;
            self.avg12 = Some(loud);
            self.env = loud;
            self.low_env = low;
            self.pow[0] = power(loud);
            self.recent.clear();
            self.hole = 0.;
            self.song_at = t;
            self.last_hit = t;
            self.last_lit = t;
            self.stop_trial();
            self.kind = Groove;
            self.since = t;
            ev.changed = true;
        }
        self.env = loud.max(self.env - dim::DOWN * dt);
        self.low_env = low.max(self.low_env - dim::DOWN * dt);
        for (p, (x, tau)) in self
            .pow
            .iter_mut()
            .zip([(loud, 0.5), (mid, 1.), (high, 1.)])
        {
            *p = ema(*p, power(x), dt, tau);
        }
        if t >= self.next {
            self.learn(t, loud, low, mid, high)
        }
        self.adapt(t, dt);
        let n = ((loud - self.lo) / (self.hi - self.lo)).clamp(0., 1.);
        self.e = ema(self.e, n, dt, if n > self.e { 0.9 } else { 2.2 });
        self.fast = loud.max(self.fast - 26. * dt);
        self.avg3 = ema(self.avg3, loud, dt, 3.);
        self.avg12 = Some(ema(self.avg12.unwrap_or(loud), loud, dt, 8.));
        self.low = low.max(self.low - 26. * dt);
        self.low_slow = ema(self.low_slow, self.low, dt, 0.5);
        self.h_fast = ema(self.h_fast, high, dt, 1.);
        self.h_slow = ema(self.h_slow, high, dt, 7.);
        self.dynamics(dt);
        self.bass_event(dt);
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
            if t < self.peak_until {
                self.cut_at = t;
            }
            self.peak_until = -1.;
        }
        self.arrive(&mut ev, [low, mid, high, loud], t, dt);
        if ev.drop {
            self.last_drop = t;
            self.peak_until = t + arrive::STAY;
            self.top_at = t;
            self.quiet_for = 0.;
        }
        // The peak look stays full for a while, then eases down to the strong one.
        let trial = self.trial.as_ref().filter(|x| x.on && x.lit && !x.weak);
        let lit = trial.is_some_and(|x| x.near >= 0.5);
        let waiting = trial.map_or(0., |x| smooth(x.near / 0.6));
        let kept = if t < self.peak_until {
            1. - smooth((t - self.top_at - arrive::FULL) / (arrive::STAY - arrive::FULL))
        } else {
            0.
        };
        self.power = waiting.max(kept);
        self.quiet_for = if self.e < 0.22 {
            self.quiet_for + dt
        } else {
            0.
        };
        let want = if t < self.peak_until {
            Peak
        } else if lit {
            Drive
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
        if want != self.kind && (want == Peak || lit || t - self.since > wait) {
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
