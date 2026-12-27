use super::{cue::*, mix, smooth, BAR};
use core_types::{BeatGrid, Cue, Heard};
use std::{collections::VecDeque, f64::consts::TAU};

#[derive(Clone, Copy)]
pub struct Options {
    pub cue: Cue,
    pub every: f64,
    pub swift: bool,
    pub still: bool,
    pub ahead: bool,
    pub quiet: bool,
    pub hush: bool,
    pub gone: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            cue: Cue::Beat,
            every: 1.,
            swift: false,
            still: false,
            ahead: false,
            quiet: false,
            hush: false,
            gone: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Free,
    Grid,
    Sound,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Free,
    Beat,
    Hold,
    Low,
    Mid,
    High,
}
fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}
fn residual(x: f64) -> f64 {
    x - round(x)
}
const NEVER: f64 = -1e9;
#[derive(Clone)]
pub struct BeatClock {
    pub k: f64,
    pub off: f64,
    pub period: f64,
    pub half: f64,
    pub at: Option<f64>,
    pub held: Option<BeatGrid>,
    seen: f64,
    recent: VecDeque<(f64, f64)>,
    fresh0: f64,
    slip: Vec<f64>,
    pub src: Source,
    pub last_cue: f64,
    last_any: f64,
    last: [f64; 3],
    top: [f64; 3],
    iv: Vec<f64>,
    prev_hit: f64,
    pace: f64,
    pub amp: f64,
    pub why: Why,
    pub last_hit: f64,
    bad_for: f64,
    other: f64,
    weak_for: f64,
    pub every: f64,
    pub span: f64,
    pub run: f64,
    lit_at: f64,
    bar_at: Option<f64>,
    pub tick: bool,
    swift: bool,
    back_at: f64,
    pub cued: bool,
    pub fresh_hits: [bool; 3],
}
impl BeatClock {
    pub fn new() -> Self {
        Self {
            k: 0.,
            off: 0.,
            period: 500.,
            half: 1.,
            at: None,
            held: None,
            seen: NEVER,
            recent: VecDeque::new(),
            fresh0: NEVER,
            slip: Vec::with_capacity(3),
            src: Source::Free,
            last_cue: NEVER,
            last_any: NEVER,
            last: [NEVER; 3],
            top: [0.5; 3],
            iv: Vec::with_capacity(8),
            prev_hit: NEVER,
            pace: 560.,
            amp: 1.,
            why: Why::Free,
            last_hit: NEVER,
            bad_for: 0.,
            other: 0.,
            weak_for: 0.,
            every: 1.,
            span: 1.,
            run: 0.,
            lit_at: NEVER,
            bar_at: None,
            tick: false,
            swift: false,
            back_at: NEVER,
            cued: false,
            fresh_hits: [false; 3],
        }
    }
    fn fresh(&mut self, f: &Heard) -> [f64; 3] {
        std::array::from_fn(|i| {
            self.fresh_hits[i] = false;
            let Some(h) = f.hits[i] else { return 0. };
            let new = h.at_ms > self.last[i] + SAME && f.at_ms as f64 - h.at_ms < 150.;
            self.fresh_hits[i] = new;
            self.last[i] = self.last[i].max(h.at_ms);
            if new {
                h.strength as f64
            } else {
                0.
            }
        })
    }
    fn fit(&self, g: BeatGrid) -> Option<f64> {
        let (mut c, mut s, mut w) = (0., 0., 0.);
        for &(t, k) in &self.recent {
            let a = TAU * (t - g.anchor_ms) / g.period_ms;
            c += k * a.cos();
            s += k * a.sin();
            w += k;
        }
        if self.recent.len() < 3 || w <= 0.8 {
            return None;
        }
        Some(if c.hypot(s) / w > FIRM && s.atan2(c).abs() / TAU > TURN {
            -1.
        } else {
            c / w
        })
    }
    fn slipped(&self, h: BeatGrid, now: f64, sure: bool) -> bool {
        let &[a, b, c] = self.slip.as_slice() else {
            return false;
        };
        let [x, y, z] = [a, b, c].map(|t| residual((t - h.anchor_ms) / h.period_ms));
        let run = (y - x > 0.03 && z - y > 0.03) || (y - x < -0.03 && z - y < -0.03);
        let (min, max) = (x.min(y).min(z), x.max(y).max(z));
        (!sure || run) && now - a < 2500. && (min > TURN || max < -TURN) && max - min < 0.22
    }
    fn follow(&mut self, f: &Heard, dt: f64, hit: [f64; 3], gone: bool) -> Option<BeatGrid> {
        let now = f.at_ms as f64;
        if gone {
            self.recent.clear();
            self.held = None;
            self.fresh0 = now;
            return None;
        }
        for (i, weight) in [1., 0.6].into_iter().enumerate() {
            if hit[i] != 0. {
                self.recent
                    .push_back((f.hits[i].unwrap().at_ms, weight * hit[i]));
            }
        }
        if hit[0] >= LOUD * self.top[0] {
            if self.slip.len() == 3 {
                self.slip.remove(0);
            }
            self.slip.push(f.hits[0].unwrap().at_ms);
        }
        while self.recent.front().is_some_and(|x| now - x.0 > 3000.) {
            self.recent.pop_front();
        }
        if let Some(g) = f.grid.filter(|g| g.period_ms > 0.) {
            let same = self.held.is_some_and(|h| {
                residual((g.anchor_ms - h.anchor_ms) / h.period_ms).abs() < NEAR
                    && (g.period_ms / h.period_ms - 1.).abs() < 0.02
            });
            let confidence = g.confidence;
            self.weak_for = if self.held.is_some() && confidence < WEAK as f32 {
                self.weak_for + dt
            } else {
                0.
            };
            self.other = if self.held.is_some() && !same && confidence >= 0.2 {
                self.other + dt
            } else {
                0.
            };
            let keep = same && confidence >= KEEP as f32;
            let take = keep
                || confidence >= EARLY as f32 && {
                    let ok = confidence >= LOCK as f32;
                    let sure = confidence >= SURE as f32;
                    let join = if sure { TRUST } else { JOIN };
                    match self.fit(g) {
                        None => ok && now - self.fresh0 > 4000.,
                        Some(n) => {
                            n >= if ok { join } else { FAST }
                                && self
                                    .held
                                    .and_then(|h| self.fit(h))
                                    .is_none_or(|o| sure || n > o + if ok { -0.1 } else { 0.2 })
                        }
                    }
                };
            if take {
                self.held = Some(g);
                self.seen = now;
                if !keep {
                    self.bad_for = 0.;
                }
            }
        }
        let h = self.held?;
        let score = self.fit(h);
        let age = (now - self.seen) / 1000.;
        let sure = f.grid.is_some_and(|g| g.confidence >= SURE as f32) && age < 0.1;
        self.bad_for = if score.is_some_and(|s| s < if sure { TRUST } else { OFF }) {
            self.bad_for + dt
        } else {
            0.
        };
        if self.slipped(h, now, sure) {
            self.bad_for = 9.;
        }
        let timeout = if score.is_none_or(|s| s < 0.1) {
            BLIND
        } else {
            HOLD
        };
        if age > timeout
            || self.bad_for > if age > 0.1 { 0.4 } else { 1. }
            || (self.other > OTHER && score.is_none_or(|s| s < 0.3))
            || self.weak_for > FAINT
        {
            self.held = None;
            self.bad_for = 0.;
            self.other = 0.;
            self.weak_for = 0.;
            self.slip.clear();
        }
        self.held
    }
    fn due(&mut self, at: f64, unit: f64, want: f64) -> bool {
        let n = BAR / self.half;
        let pos = self.bar().map(|b| (round(b) % BAR / self.half).floor());
        let bar = match pos {
            Some(p) => at - p * unit,
            None if self.swift => at - round((at - self.back_at) / unit) * unit,
            None => self.bar_at.unwrap_or(at),
        };
        let since = round((at - bar) / unit);
        let head = pos.map_or(since % BAR == 0., |p| p == 0.);
        self.bar_at = Some(if pos.is_none() && head { at } else { bar });
        let u = round((at - self.lit_at) / unit);
        let e = self.every;
        let mut lit = e <= 1.
            || u >= e + 3.
            || (u >= e.min(3.) && pos.map_or(since % e == 0., |p| p % e.min(n) == 0.));
        if self.swift {
            self.every = e.min(want);
            lit = true;
        } else if lit && want < e {
            self.every = want;
        } else if head && want > e {
            self.every = want;
            lit = u >= 1.;
        }
        lit
    }
    fn beat_length(&self, at: f64, sound: bool, median: f64) -> f64 {
        let mut unit = if !sound && at - self.seen < TEMPO {
            self.period
        } else {
            median
        };
        while unit < 430. {
            unit *= 2.;
        }
        while unit >= 860. {
            unit /= 2.;
        }
        unit
    }
    fn cue(&mut self, at: f64, amp: f64, why: Why, span: f64, run: f64) {
        self.tick = true;
        self.lit_at = at;
        self.span = span;
        self.run = run;
        self.cued = true;
        self.amp = amp;
        self.why = why;
        self.last_cue = at;
    }
    pub fn step(&mut self, f: &Heard, at: f64, o: Options) -> f64 {
        let dt = self.at.replace(at).map_or(0., |t| (at - t).clamp(0., 100.));
        let hit = self.fresh(f);
        let g = if o.ahead {
            self.held
        } else {
            self.follow(f, dt / 1000., hit, o.gone)
        };
        for (top, h) in self.top.iter_mut().zip(hit) {
            *top = (*top * (-dt / 5000.).exp()).max(0.25).max(h);
        }
        let big = |i: usize| hit[i] > 0. && hit[i] >= LOUD * self.top[i];
        let (low, mid, high) = (big(0), big(1), big(2));
        if low || mid {
            self.last_hit = at;
        }
        if hit[0] != 0. || hit[1] != 0. {
            self.last_any = at;
        }
        if low {
            let t = f.hits[0].unwrap().at_ms;
            let d = t - self.prev_hit;
            self.prev_hit = t;
            if d > 200. && d < 2000. {
                if self.iv.len() == 8 {
                    self.iv.remove(0);
                }
                self.iv.push(d);
            }
        }
        self.cued = false;
        self.tick = false;
        if o.swift {
            self.back_at = at;
        }
        self.swift = (self.swift || o.swift) && !o.still;
        let from = self.k + self.off;
        let since = at - self.last_cue;
        let u = from.floor();
        if let Some(g) = g.filter(|_| o.cue == Cue::Beat && !o.still) {
            self.src = Source::Grid;
            self.period = g.period_ms;
            let bpm = 60000. / self.period;
            if bpm > 143. {
                self.half = 2.;
            } else if bpm < 137. {
                self.half = 1.;
            }
            let adv = dt / (self.period * self.half);
            let phi = (at - g.anchor_ms) / g.period_ms;
            let e = residual(phi - from * self.half) / self.half;
            let fix = (e * (1. - (-dt / 150.).exp())).clamp(-0.6 * adv, 3. * adv);
            let mut k = from + adv + fix;
            if k.floor() > u {
                let p = phi - phi.floor();
                if (p > 0.2 && p < 0.97)
                    || since < 300f64.max(0.55 * self.period * self.half)
                    || o.hush
                {
                    k = u + 0.985;
                } else if self.due(at, self.period * self.half, o.every) {
                    self.swift = false;
                    self.cue(
                        at,
                        if o.ahead || at - self.last_any < 1500. {
                            1.
                        } else {
                            0.4
                        },
                        if self.seen < f.at_ms as f64 - 100. {
                            Why::Hold
                        } else {
                            Why::Beat
                        },
                        self.every,
                        k - k.floor(),
                    );
                } else {
                    self.tick = true;
                    self.last_cue = at;
                }
            }
            if !self.cued {
                self.run += (k - from).max(0.);
            }
            self.k = from.max(k) - self.off;
        } else {
            self.half = 1.;
            let mut sorted = [0.; 8];
            let s = &mut sorted[..self.iv.len()];
            s.copy_from_slice(&self.iv);
            s.sort_unstable_by(f64::total_cmp);
            let med = if s.len() > 3 { s[s.len() / 2] } else { 500. };
            let gap = if med < 430. && med > 330. {
                1.6 * med
            } else {
                GAP
            };
            let high = high && at - self.last_hit > 1000.;
            let span = self.span;
            let unit = self.beat_length(f.at_ms as f64, o.cue == Cue::Sound, med);
            let lit = at - self.lit_at;
            let x = lit / (self.every * unit);
            let power = if low {
                hit[0] / self.top[0]
            } else if mid {
                0.8 * hit[1] / self.top[1]
            } else {
                0.5
            };
            let pass = self.every <= 1.
                || (self.swift && (low || mid))
                || (x >= 0.8 && power >= 0.95 * (1. - smooth((x - 0.8) / (1.25 - 0.8))));
            let end = round(from - self.run) + span - 1.;
            if !o.still
                && !o.quiet
                && lit >= gap
                && since >= gap.min(300.)
                && pass
                && (low || mid || (high && lit >= 850.))
            {
                if span <= 1. {
                    self.pace = mix(self.pace, lit.clamp(400., 1000.), 0.3);
                }
                self.k = if span > 1. { u.max(end) } else { u } + 1. + START - self.off;
                self.src = Source::Sound;
                self.bar_at = Some(at);
                self.every = if self.swift {
                    self.every.min(o.every)
                } else {
                    o.every
                };
                self.swift = false;
                let (amp, why) = if low {
                    (mix(0.8, 1., hit[0]), Why::Low)
                } else if mid {
                    (0.7, Why::Mid)
                } else {
                    (0.45, Why::High)
                };
                self.cue(at, amp, why, self.every, START);
            } else {
                if low && lit < 60. && self.why == Why::Mid {
                    self.amp = mix(0.8, 1., hit[0]);
                    self.why = Why::Low;
                }
                let alone = o.still || at - self.last_hit.max(self.last_cue) > 1500.;
                if alone {
                    self.src = Source::Free;
                }
                let far = !alone && span > 1.;
                let lim = if alone {
                    f64::INFINITY
                } else if far {
                    end + WAIT
                } else {
                    u + WAIT
                };
                let mut k = from
                    + if alone {
                        dt / 2600.
                    } else if far {
                        dt / unit * if self.run < 0.7 * span { 1. } else { 0.5 }
                    } else {
                        dt / self.pace * if from - u < 0.7 { 1. } else { 0.5 }
                    };
                if alone && k.floor() > u {
                    if o.quiet {
                        k = u + 0.985;
                    } else {
                        self.cue(at, 0.35, Why::Free, 1., k - k.floor());
                    }
                }
                k = from.max(k.min(lim));
                if !self.cued {
                    self.run += k - from;
                }
                self.k = k - self.off;
            }
        }
        self.k
    }
    pub fn bar(&self) -> Option<f64> {
        let g = self.held?;
        let b = (self.at? - g.anchor_ms) / g.period_ms + g.downbeat? as f64;
        Some(((b % 4.) + 4.) % 4.)
    }
    pub fn origin(&self) -> f64 {
        if self.src != Source::Grid {
            return round(self.off) + residual(self.off) - (self.k + self.off).floor();
        }
        let Some(b) = self.bar() else {
            return self.off - round(self.k + self.off);
        };
        let n = 4. / self.half;
        let want = b / self.half;
        let offset = round((want - self.k) * self.half) / self.half;
        offset - n * round((self.k + offset - want) / n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audition_heard;
    use core_types::Hit;
    fn rows(s: &str) -> impl Iterator<Item = Vec<&str>> {
        s.lines().skip(1).map(|l| l.split(',').collect())
    }
    #[test]
    fn clock_contract() {
        let mut grids =
            rows(include_str!("../../../design/v2/contract/clock-grids.csv")).peekable();
        let mut hits = rows(include_str!("../../../design/v2/contract/clock-hits.csv")).peekable();
        let mut ops = rows(include_str!("../../../design/v2/contract/clock-ops.csv")).peekable();
        let mut clock = BeatClock::new();
        let mut f = audition_heard(0);
        let mut o = Options::default();
        let mut at = 0u64;
        for expected in rows(include_str!(
            "../../../design/v2/contract/expected-clock.csv"
        )) {
            let end = expected[0].parse::<u64>().unwrap();
            while at <= end {
                f.at_ms = at;
                let due = |v: &Vec<&str>| v[0].parse::<u64>().unwrap() <= at;
                while let Some(v) = grids.next_if(due) {
                    f.grid = if v[1].is_empty() {
                        None
                    } else {
                        Some(BeatGrid {
                            period_ms: v[1].parse().unwrap(),
                            anchor_ms: v[2].parse().unwrap(),
                            downbeat: v[3].parse().ok(),
                            confidence: v[4].parse().unwrap(),
                        })
                    };
                }
                while let Some(v) = hits.next_if(due) {
                    f.hits[v[1].parse::<usize>().unwrap()] = Some(Hit {
                        at_ms: v[2].parse().unwrap(),
                        strength: v[3].parse().unwrap(),
                    });
                }
                while let Some(v) = ops.next_if(due) {
                    match v[1] {
                        "swift" => o.swift = true,
                        "still" => o.still = true,
                        "beat" | "sound" => {
                            o.cue = if v[1] == "beat" {
                                Cue::Beat
                            } else {
                                Cue::Sound
                            };
                            o.still = false;
                        }
                        "stop" | "go" => {
                            let stop = v[1] == "stop";
                            o = Options {
                                quiet: stop,
                                hush: stop,
                                gone: stop,
                                ..Default::default()
                            };
                        }
                        op => o.every = op.strip_prefix('e').unwrap().parse().unwrap(),
                    }
                }
                clock.step(&f, at as f64 + 50., o);
                o.swift = false;
                at += 20;
            }
            assert_eq!(at, end + 20);
            for (value, item) in [clock.every, clock.span, clock.run]
                .into_iter()
                .zip(&expected[6..9])
            {
                assert!(
                    (value - item.parse::<f64>().unwrap()).abs() <= 0.00001,
                    "{end} {value} vs {item}"
                );
            }
            assert!(
                (clock.k - expected[1].parse::<f64>().unwrap()).abs() <= 0.00001,
                "{end}: {} vs {}",
                clock.k,
                expected[1]
            );
            assert_eq!(clock.half, expected[2].parse::<f64>().unwrap());
            assert_eq!(
                format!("{:?}", clock.src).to_lowercase(),
                expected[3],
                "{end}"
            );
            assert_eq!(
                format!("{:?}", clock.why).to_lowercase(),
                expected[4],
                "{end}"
            );
            if expected[5].is_empty() {
                assert_eq!(clock.bar(), None);
            } else {
                assert!(
                    (clock.bar().unwrap() - expected[5].parse::<f64>().unwrap()).abs() <= 0.00001,
                    "{end}"
                );
            }
        }
    }
    fn locked() -> (BeatClock, Heard) {
        let mut f = audition_heard(0);
        f.grid = Some(BeatGrid {
            period_ms: 500.,
            anchor_ms: 0.,
            downbeat: Some(0),
            confidence: 0.95,
        });
        let mut clock = BeatClock::new();
        clock.step(&f, 50., Options::default());
        assert!((clock.bar().unwrap() - 0.1).abs() < 1e-12);
        assert_eq!(clock.origin(), 0.);
        (clock, f)
    }
    #[test]
    fn three_drifting_kicks() {
        let (mut clock, mut f) = locked();
        for t in [80, 610, 1140] {
            f.at_ms = t;
            f.hits[0] = Some(Hit {
                at_ms: t as f64,
                strength: 1.,
            });
            clock.step(&f, t as f64 + 50., Options::default());
            assert_eq!(clock.held.is_none(), t == 1140);
        }
    }
    #[test]
    fn drift_does_not_duplicate_a_hit() {
        let mut c = BeatClock::new();
        let mut h = audition_heard(0);
        h.grid = None;
        let mut count = 0;
        for i in 0..100 {
            h.at_ms = i * 20;
            h.hits[0] = Some(Hit {
                at_ms: i as f64,
                strength: 1.,
            });
            c.step(
                &h,
                h.at_ms as f64,
                Options {
                    cue: Cue::Sound,
                    ..Default::default()
                },
            );
            if c.cued && c.why == Why::Low {
                count += 1;
            }
        }
        assert_eq!(count, 1);
        assert_eq!(c.slip.len(), 1);
    }
    #[test]
    fn competing_grid() {
        let (mut clock, mut f) = locked();
        let g = f.grid.as_mut().unwrap();
        g.period_ms = 400.;
        g.confidence = 0.5;
        for i in 1..=32 {
            f.at_ms = i * 64;
            clock.step(&f, f.at_ms as f64 + 50., Options::default());
            assert_eq!(clock.held.is_none(), i == 32);
        }
    }
}

#[test]
fn skipped_beats_tick_for_one_frame_without_restarting_the_tail() {
    let mut clock = BeatClock::new();
    let mut ticks = vec![];
    let mut lights = vec![];
    for at in (0..=4500).step_by(20) {
        let mut f = super::audition_heard(at);
        f.hits = [None; 3];
        f.grid = Some(BeatGrid {
            period_ms: 500.,
            anchor_ms: 0.,
            downbeat: Some(0),
            confidence: 1.,
        });
        clock.step(
            &f,
            at as f64,
            Options {
                every: 4.,
                ..Default::default()
            },
        );
        if clock.tick {
            ticks.push(at);
        }
        if clock.cued {
            assert!(clock.tick);
            lights.push(at);
        }
    }
    assert_eq!(ticks.len(), 9);
    assert!(ticks.windows(2).all(|pair| pair[1] - pair[0] >= 480));
    assert_eq!(
        lights,
        vec![ticks[0], ticks[1], ticks[2], ticks[3], ticks[7]]
    );
}
