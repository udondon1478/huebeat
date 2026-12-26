//! Keep one Guard per output area across reconnects. Lamp positions are stable
//! (one RGB per lamp, in lamp-id order). Serialize shape, send and sent. Drop
//! the ticket on failure. Do not reorder or modify the proposed light.
use core_types::MonotonicMs;
use std::collections::VecDeque;
pub type Light = Vec<[f64; 3]>;

#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub cap: f64,
    pub master: f64,
    pub blackout: bool,
    pub strobe_allowed: bool,
    pub strobe_held: bool,
    pub low_stimulation: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            cap: 0.5,
            master: 1.,
            blackout: false,
            strobe_allowed: false,
            strobe_held: false,
            low_stimulation: false,
        }
    }
}

/// Persist the latch in the host, independently of the transient strobe button.
#[derive(Default)]
pub struct Desk {
    pub policy: Policy,
    last_black: Option<u64>,
}
impl Desk {
    pub fn restore(blackout: bool, now: u64) -> Self {
        Self {
            policy: Policy {
                blackout,
                ..Default::default()
            },
            last_black: blackout.then_some(now),
        }
    }
    pub fn black(&mut self, now: u64) -> bool {
        if !self.policy.blackout {
            self.policy.blackout = true;
            self.policy.strobe_held = false;
            self.last_black = Some(now)
        } else if self.last_black.is_none_or(|t| now.saturating_sub(t) >= 400) {
            self.policy.blackout = false
        }
        self.policy.blackout
    }
}

#[derive(Clone, Default)]
struct Window(VecDeque<u64>);
impl Window {
    fn since(&self, start: u64) -> usize {
        self.0.iter().filter(|&&t| t >= start).count()
    }
    // Reserve even a grouped edge if a slow submission could move it
    // outside the group. The reservation never enters committed history.
    fn reserve(&self, t: u64, fresh: bool) -> Self {
        let mut q = self.clone();
        if fresh {
            let at = t.max(self.0.back().map_or(0, |a| a.saturating_add(61)));
            q.expire(at);
            q.0.push_back(at);
        }
        q
    }
    fn expire(&mut self, t: u64) {
        while self.0.front().is_some_and(|&a| t - a >= 1000) {
            self.0.pop_front();
        }
    }
    fn group(&mut self, t: u64) {
        if self.0.back().is_none_or(|&a| t - a > 60) {
            self.0.push_back(t)
        }
    }
}
#[derive(Clone, Default)]
struct Track {
    lo: f64,
    hi: f64,
    dir: i8,
    half: bool,
    done: Window,
}
#[derive(Clone, Copy)]
enum Axis {
    Component,
    Luma,
    Red,
    Redness,
    Rise,
}
impl Axis {
    fn big(self, a: f64, b: f64, legacy: bool) -> bool {
        if legacy {
            let (a, b) = (a as f32, b as f32);
            return match self {
                Self::Component => b - a > f32::EPSILON * b * 8.,
                Self::Luma => b - a >= 0.1 && a < 0.8,
                Self::Red => b - a > 0.5,
                Self::Rise | Self::Redness => unreachable!(),
            };
        }
        match self {
            Self::Component => b - a > 8. * f64::from(f32::EPSILON) * b,
            Self::Luma => b - a >= 0.1 && a < 0.8,
            Self::Red => b - a > 0.5,
            Self::Redness => b - a > 0.0625,
            Self::Rise => b - a > 0.004 && b - a > 0.5 * b,
        }
    }
}
impl Track {
    fn push(&mut self, t: u64, x: f64, axis: Axis, legacy: bool) -> bool {
        self.done.expire(t);
        let d = if self.dir != 1 && axis.big(self.lo, x, legacy) {
            1
        } else if self.dir != -1 && axis.big(x, self.hi, legacy) {
            -1
        } else {
            0
        };
        if d == 0 {
            self.lo = self.lo.min(x);
            self.hi = self.hi.max(x)
        } else {
            if self.half {
                self.done.0.push_back(t)
            }
            self.half = !self.half;
            self.lo = x;
            self.hi = x;
            self.dir = d
        }
        d == 1
    }
    fn with_black(&self, axis: Axis, legacy: bool) -> usize {
        self.done.0.len()
            + usize::from(self.half && self.dir != -1 && axis.big(0., self.hi, legacy))
    }
}

#[derive(Clone, Default)]
struct Lamp {
    rise: Track,
    last: Option<u64>,
    recent: VecDeque<(u64, f64)>,
}
impl Lamp {
    fn jump(&mut self, t: u64, v: f64) -> bool {
        while self.recent.front().is_some_and(|&(a, _)| t - a > 200) {
            self.recent.pop_front();
        }
        let jump = self.last.is_none_or(|a| t - a > 200)
            && self
                .recent
                .front()
                .is_some_and(|&(_, lo)| Axis::Rise.big(lo, v, false));
        if jump {
            self.last = Some(t);
            self.recent.clear()
        }
        // Monotone queue, minimum first.
        while self.recent.back().is_some_and(|&(_, x)| x >= v) {
            self.recent.pop_back();
        }
        self.recent.push_back((t, v));
        jump
    }
}
#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub lamps: Vec<usize>,
    pub mean: usize,
    pub marks: usize,
    pub jumps: usize,
}

// This is the wire image, not a new output transform. Match the Hue
// encoder's f32 sRGB and 16-bit rounding, then the receiver's decoder.
fn wire_value(v: f64) -> f32 {
    let x = (v as f32).clamp(0., 1.);
    let y = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    let s = (y * 65535.).round() as u16 as f32 / 65535.;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

// Keep this in addition to every original test, including the old f32
// limits. Rounding can hide or delay a reversal. Count both phases of a
// pair independently and reserve the next fall for immediate blackout.
#[derive(Default, Clone)]
struct Wire {
    lo: f32,
    hi: f32,
    dir: i8,
    up: Window,
    down: Window,
}
impl Wire {
    fn push(&mut self, t: u64, v: f32, edge: f32) {
        for q in [&mut self.up, &mut self.down] {
            // Allow one frame of differential transport delay. Three
            // periods at 174 BPM take 1034 ms.
            while q.0.front().is_some_and(|&at| t - at >= 1020) {
                q.0.pop_front();
            }
        }
        if self.dir != 1 && v - self.lo >= edge {
            self.up.0.push_back(t);
            self.dir = 1;
        } else if self.dir != -1 && self.hi - v >= edge {
            self.down.0.push_back(t);
            self.dir = -1;
        } else {
            self.lo = self.lo.min(v);
            self.hi = self.hi.max(v);
            return;
        }
        self.lo = v;
        self.hi = v;
    }
}
#[derive(Clone)]
struct History {
    wire: Vec<[Wire; 3]>,
    area: [[Wire; 5]; 2],
    tracks: Vec<[Track; 13]>,
    lamps: Vec<Lamp>,
    marks: Window,
    jumps: Window,
}
impl History {
    fn new(n: usize) -> Self {
        Self {
            wire: vec![Default::default(); n],
            area: Default::default(),
            tracks: vec![Default::default(); n + 1],
            lamps: vec![Lamp::default(); n],
            marks: Window::default(),
            jumps: Window::default(),
        }
    }
    fn push(&mut self, t: u64, f: &Light, normal_since: u64) -> usize {
        self.marks.expire(t);
        self.jumps.expire(t);
        let mut mean = [0.; 3];
        let mut old = [0f32; 3];
        let mut mark = false;
        let mut jump = false;
        let mut pending = Vec::new();
        for (lamp, &c) in self.lamps.iter_mut().zip(f) {
            for i in 0..3 {
                mean[i] += c[i];
                old[i] += c[i] as f32
            }
            let v = c.into_iter().fold(0., f64::max);
            mark |= lamp.rise.push(t, v, Axis::Rise, false);
            jump |= lamp.jump(t, v);
            // A held value can register a jump later, when cooldown ends.
            // Lows at or before the last jump will already have expired.
            if let Some(last) = lamp.last {
                if lamp
                    .recent
                    .iter()
                    .any(|&(a, low)| a > last && Axis::Rise.big(low, v, false))
                {
                    pending.push(last.saturating_add(201));
                }
            }
        }
        let cost = |q: &Window, extra: usize| {
            if q.since(normal_since) + extra > 3 {
                5
            } else {
                q.0.len() + extra
            }
        };
        let mut future = self.jumps.reserve(t, jump);
        let mut budget = cost(&self.marks.reserve(t, mark), 0).max(cost(&future, 0));
        if mark {
            self.marks.group(t)
        }
        if jump {
            self.jumps.group(t)
        }
        // Equal release times can only trigger on the same held frame.
        // Pack distinct groups as early as possible, expiring old ones.
        pending.sort_unstable();
        pending.dedup();
        for due in pending {
            future = future.reserve(due, true);
            budget = budget.max(cost(&future, 0));
        }
        let mut record = |w: &mut Wire, v, edge| {
            w.push(t, v, edge);
            budget = budget
                .max(cost(&w.up, 0))
                .max(cost(&w.down, usize::from(w.dir == 1)));
        };
        // Decode each lamp first. Match the receiver's f32 averaging order.
        let mut area = [0f32; 3];
        for (channels, rgb) in self.wire.iter_mut().zip(f) {
            for ((w, &v), sum) in channels.iter_mut().zip(rgb).zip(&mut area) {
                let decoded = wire_value(v);
                record(w, decoded, 1e-6);
                *sum += decoded / f.len() as f32;
            }
        }
        let [r, g, b] = area;
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        // A wider reversal can cross its threshold later, in another window.
        for (row, edge) in self.area.iter_mut().zip([0.004, 0.05]) {
            for (w, v) in row.iter_mut().zip([r, g, b, r.max(g).max(b), y]) {
                record(w, v, edge);
            }
        }
        for (i, tracks) in self.tracks.iter_mut().enumerate() {
            let [r, g, b] = f
                .get(i)
                .copied()
                .unwrap_or_else(|| mean.map(|x| x / f.len() as f64));
            // Keep the prototype's extra redness test alongside the binary boundary.
            let sum = r + g + b;
            let redness = if sum > 0. && r / sum >= 0.8 {
                (r - g - b).max(0.)
            } else {
                0.
            };
            let modern = [
                r,
                g,
                b,
                r.max(g).max(b),
                0.2126 * r + 0.7152 * g + 0.0722 * b,
                f64::from(r > 0. && r >= 0.8 * (r + g + b)),
            ];
            // Match the previous governor's operations including f32 summation,
            // luminance and saturation rounding, even on threshold values.
            let [r, g, b] = f
                .get(i)
                .map(|c| c.map(|x| x as f32))
                .unwrap_or_else(|| old.map(|x| x / f.len() as f32));
            let legacy = [
                r,
                g,
                b,
                r.max(g).max(b),
                0.2126 * r + 0.7152 * g + 0.0722 * b,
                f32::from(r > 0. && r >= 0.8 * (r + g + b)),
            ];
            for (k, (track, v)) in tracks
                .iter_mut()
                .zip(
                    modern
                        .into_iter()
                        .chain(legacy.map(f64::from))
                        .chain([redness]),
                )
                .enumerate()
            {
                let axis = match k {
                    4 | 10 => Axis::Luma,
                    5 | 11 => Axis::Red,
                    12 => Axis::Redness,
                    _ => Axis::Component,
                };
                let old = (6..12).contains(&k);
                track.push(t, v, axis, old);
                let extra = track.with_black(axis, old) - track.done.0.len();
                budget = budget.max(cost(&track.done, extra))
            }
        }
        budget
    }
    fn counts(&self) -> Counts {
        let mut lamps: Vec<_> = self
            .tracks
            .iter()
            .map(|row| row.iter().map(|q| q.done.0.len()).max().unwrap())
            .collect();
        for (n, channels) in lamps.iter_mut().zip(&self.wire) {
            for w in channels {
                *n = (*n).max(w.down.0.len()).max(w.up.0.len());
            }
        }
        let mut mean = lamps.pop().unwrap();
        for w in self.area.iter().flatten() {
            mean = mean.max(w.down.0.len()).max(w.up.0.len());
        }
        Counts {
            mean,
            lamps,
            marks: self.marks.0.len(),
            jumps: self.jumps.0.len(),
        }
    }
}

#[derive(Default)]
struct Strobe {
    from: Option<u64>,
    end: Option<u64>,
    used: bool,
}
impl Strobe {
    fn step(&mut self, t: u64, p: &Policy) -> (Option<u64>, u64) {
        if !p.strobe_held {
            self.used = false
        }
        let enabled = p.strobe_allowed && p.strobe_held && !p.low_stimulation && !p.blackout;
        if self.from.is_some_and(|a| !enabled || t - a >= 5000) {
            self.end = Some(t);
            self.from = None
        }
        if enabled && !self.used && self.end.is_none_or(|a| t - a >= 10000) {
            self.from = Some(t);
            self.used = true
        }
        (
            self.from.map(|a| t - a),
            self.end.map_or(0, |a| 1000u64.saturating_sub(t - a)),
        )
    }
}
pub struct Ticket {
    out: Light,
    pub held: bool,
    pub strobe: bool,
    at: u64,
    next: History,
    ramp: u64,
}
impl Ticket {
    pub fn out(&self) -> &Light {
        &self.out
    }
}
pub struct Guard {
    history: History,
    at: Option<u64>,
    clock: u64,
    out: Light,
    strobe: Strobe,
    ramp: u64,
}
fn unit(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0., 1.)
    } else {
        0.
    }
}
impl Guard {
    pub fn new(lamps: usize) -> Self {
        assert!(lamps > 0);
        Self {
            history: History::new(lamps),
            at: None,
            clock: 0,
            out: vec![[0.; 3]; lamps],
            strobe: Strobe::default(),
            ramp: 0,
        }
    }
    pub fn counts(&self) -> Counts {
        self.history.counts()
    }
    pub fn shape(&mut self, at_ms: MonotonicMs, mut light: Light, p: &Policy) -> Ticket {
        let t = self.clock.max(at_ms);
        self.clock = t;
        let dt = self.at.map_or(20, |a| t - a);
        let (pulse, back) = self.strobe.step(t, p);
        let cap = unit(p.cap);
        let mut ramp = self.ramp.max(back);
        let mut next = self.history.clone();
        // During the one-second strobe fade allow four including old pulses,
        // but reserve no more than three completions in the new normal stream.
        let since = if pulse.is_some() {
            u64::MAX
        } else {
            self.strobe.end.unwrap_or(0)
        };
        let mut held = false;
        if p.blackout || light.len() != self.out.len() {
            light = vec![[0.; 3]; self.out.len()];
            ramp = 0;
            next.push(t, &light, since);
        } else {
            let limit = if p.low_stimulation {
                1
            } else if pulse.is_some() || back > 0 {
                4
            } else {
                3
            };
            for (rgb, prev) in light.iter_mut().zip(&self.out) {
                *rgb = match pulse {
                    // 4 periods minus the lit time leave 1040 ms for
                    // the preceding fall, including frame rounding.
                    Some(ms) if ms % 285 < 100 => [cap, 0.62 * cap, 0.30 * cap],
                    Some(_) => [0.; 3],
                    None => rgb.map(|x| unit(x * unit(p.master)) * cap),
                };
                if pulse.is_none() && ramp > 0 {
                    let a = (dt as f64 / ramp as f64).min(1.);
                    for j in 0..3 {
                        rgb[j] = prev[j] + (rgb[j] - prev[j]) * a
                    }
                }
            }
            if next.push(t, &light, since) > limit {
                held = true;
                light.clone_from(&self.out);
                next.clone_from(&self.history);
                next.push(t, &light, since);
                ramp = 200.max(back)
            } else if pulse.is_none() {
                ramp = ramp.saturating_sub(dt)
            }
        }
        Ticket {
            out: light,
            held,
            strobe: pulse.is_some(),
            at: t,
            next,
            ramp,
        }
    }
    pub fn sent(&mut self, ticket: Ticket, done_at_ms: MonotonicMs) {
        let t = ticket.at.max(done_at_ms);
        if t == ticket.at {
            self.history = ticket.next
        } else {
            // Recount the actual submission. A late send can straddle the
            // grouping boundary or expire a sample in the 200 ms minimum.
            self.history.push(t, &ticket.out, 0);
        }
        self.clock = self.clock.max(t);
        self.at = Some(t);
        self.ramp = ticket.ramp;
        self.out = ticket.out
    }
}
