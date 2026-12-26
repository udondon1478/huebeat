//! Deterministic musical direction. Only the beat clock uses output time.
mod section;
pub use section::Kind;
use section::Section;
use Kind::*;
fn ema(y: f64, x: f64, dt: f64, tau: f64) -> f64 {
    mix(y, x, 1. - (-dt / tau).exp())
}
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteId {
    Embers,
    Dusk,
    Deepsea,
    Wisteria,
    Moss,
    Ice,
    Garnet,
    Amber,
    Mist,
    Neon,
    Citrus,
    Candle,
}
struct Palette {
    id: PaletteId,
    mood: [f64; 2],
    colors: [(f64, f64); 3],
}
include!("tuning.rs");

// Gamut mapping depends only on the palette. Cache it across frames and forecasts.
static LINEAR_PALETTES: std::sync::LazyLock<[[[f64; 3]; 3]; PALETTES.len()]> =
    std::sync::LazyLock::new(|| PALETTES.map(|palette| palette.colors.map(tint)));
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
    let p = k - k.floor();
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
#[derive(Clone)]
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
impl BeatClock {
    fn bar(&self, g: Option<BeatGrid>) -> Option<f64> {
        let g = g?;
        Some(((self.at? as f64 - g.anchor_ms) / g.period_ms + g.downbeat? as f64).rem_euclid(4.))
    }
    fn origin(&self, g: Option<BeatGrid>) -> f64 {
        let round = |x: f64| (x + 0.5).floor();
        let Some(bar) = self.bar(g) else {
            return -round(self.k);
        };
        let n = 4. / self.half;
        let want = bar / self.half;
        let off = round((want - self.k) * self.half) / self.half;
        off - n * round((self.k + off - want) / n)
    }
}
#[derive(Clone)]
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
    fn values(&self, look: LookId, s: &Conductor, k: f64) -> [f64; 3] {
        let Self {
            strip,
            none,
            i,
            n,
            all,
            total,
        } = *self;
        let t = s.anim;
        let swell = s.swell;
        let accent = s.accent && i == s.pick % n;
        match look {
            Drift => [
                drift::BASE + drift::DEPTH * noise(t / drift::PERIOD, all * drift::SPREAD),
                noise(
                    t / drift::COLOR_PERIOD + drift::OFFSET,
                    all * drift::COLOR_SPREAD,
                ),
                0.,
            ],
            Rest => {
                let u = smooth(rest::WIDTH - distance(t / rest::PERIOD % total, all, total));
                [rest::BASE + rest::DEPTH * u, rest::KEY + rest::TINT * u, 0.]
            }
            Tide => {
                let u = tide::SWELL * swell + tide::WAVE * wave(t / tide::PERIOD);
                if strip {
                    [tide::BASE + tide::DEPTH * u, tide::KEY + tide::TINT * u, 0.]
                } else {
                    [
                        tide::BULB - tide::DIP * u * (tide::EVEN + tide::ODD * (i % 2.)),
                        tide::BULB_KEY + tide::BULB_TINT * noise(t / tide::COLOR_PERIOD, i),
                        0.,
                    ]
                }
            }
            Pass if strip => [
                pass::RIBBON + pass::DEPTH * wave(k / pass::PERIOD),
                pass::KEY,
                0.,
            ],
            Pass => {
                let n = n.max(2.);
                let u = k / pass::BEATS;
                let p = (u.floor() + smooth((u.fract() - pass::FADE) / (1. - pass::FADE)))
                    .rem_euclid(n);
                let d = distance(p, i, n);
                [
                    pass::BASE + pass::PEAK * smooth(1. - d),
                    (pass::BULB_KEY + pass::TINT * (1. - d)).clamp(0., 1.),
                    if self.n > 2. && accent {
                        pass::ACCENT
                    } else {
                        0.
                    },
                ]
            }
            Swap => {
                let u = k / swap::BEATS;
                let a = wave(
                    (u.floor() + smooth((u.fract() - swap::FADE) / (1. - swap::FADE)) + all % 2.)
                        / 2.,
                );
                [
                    swap::BASE + swap::DEPTH * a + swap::PULSE * hit(k / swap::PERIOD, swap::DECAY),
                    a,
                    0.,
                ]
            }
            Heart if strip || none && i == 0. => [
                heart::BASE + heart::DEPTH * hit(k, heart::DECAY),
                heart::KEY,
                0.,
            ],
            Heart => [
                heart::BULB + heart::WAVE * wave(k / heart::PERIOD + i / n),
                heart::BULB_KEY,
                if accent { heart::ACCENT } else { 0. },
            ],
            Call => {
                let on = (strip || none && i % 2. == 0.) == ((k / call::BEATS).fract() < 0.5);
                [
                    call::BASE
                        + if on {
                            call::DEPTH * hit(k, call::DECAY) + call::ANSWER
                        } else {
                            0.
                        },
                    if strip { call::KEY } else { call::BULB_KEY },
                    0.,
                ]
            }
            Full => [
                full::BASE + full::DEPTH * hit(k, full::DECAY),
                if strip { full::KEY } else { full::BULB_KEY },
                if !strip && n > 1. && i == (k / full::BEATS).floor() % n {
                    full::ACCENT
                } else {
                    0.
                },
            ],
            Rise => [
                rise::BASE
                    + rise::SLOPE * s.sec.tension
                    + rise::DEPTH * noise(t / rise::PERIOD, all * rise::SPREAD),
                mix(rise::KEY, rise::TINT, s.sec.tension),
                0.,
            ],
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Hand {
    Keep(bool),
    Next,
    Strength(f32),
    Look(LookId),
    Palette(PaletteId),
    Auto,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConductorView {
    pub kind: Kind,
    pub look: LookId,
    pub palette: PaletteId,
    pub w: f64,
    pub k: f64,
    pub remaining_s: f64,
    pub keep: bool,
    pub level: f64,
}
#[derive(Clone)]
pub struct Conductor {
    lamps: Vec<Lamp>,
    sec: Section,
    clock: BeatClock,
    grid: Option<BeatGrid>,
    last: Option<u64>,
    last_bar: Option<f64>,
    seed: u64,
    t: f64,
    free: f64,
    w: f64,
    swell: f64,
    wave_at: Option<f64>,
    lift: f64,
    bloom: f64,
    rest: f64,
    anim: f64,
    drop_at: f64,
    started: bool,
    look: LookId,
    prev: LookId,
    off: f64,
    prev_off: f64,
    look_at: f64,
    dwell: f64,
    x: f64,
    duration: f64,
    look_hist: Vec<LookId>,
    pal: PaletteId,
    from: PaletteId,
    pal_t: f64,
    pal_dur: f64,
    pal_at: f64,
    pal_hist: Vec<PaletteId>,
    level: f64,
    bias: f64,
    keep: bool,
    manual_until: f64,
    low_stimulation: bool,
    fixed: Option<f64>,
    accent: bool,
    pick: f64,
    out: Light,
    val: Light,
    snap: Option<Light>,
}
impl Conductor {
    pub fn new(places: &[LampPlace], seed: u64, noise_floor_db: Option<f32>) -> Self {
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
        let mut conductor = Self {
            lamps,
            clock: BeatClock {
                at: None,
                k: 0.,
                p: 500.,
                half: 1.,
            },

            sec: Section::new(noise_floor_db),
            grid: None,
            last: None,
            last_bar: None,
            seed: (seed % 2147483647).max(1),
            t: 0.,
            free: 0.,
            w: 0.,
            swell: 0.,
            wave_at: None,
            lift: 0.,
            bloom: 0.,
            rest: 0.,
            anim: 0.,
            drop_at: -9.,
            started: false,
            look: Drift,
            prev: Drift,
            off: 0.,
            prev_off: 0.,
            look_at: 0.,
            dwell: 30.,
            x: 1.,
            duration: 2.,
            look_hist: vec![],
            pal: PaletteId::Candle,
            from: PaletteId::Candle,
            pal_t: 1.,
            pal_dur: 1.,
            pal_at: 0.,
            pal_hist: vec![PaletteId::Candle],
            level: 0.05,
            bias: 1.,
            keep: false,
            manual_until: -1.,
            low_stimulation: false,
            fixed: None,
            accent: false,
            pick: 0.,
            out: vec![[0.; 3]; places.len()],
            val: vec![[0.; 3]; places.len()],
            snap: None,
        };
        for _ in 0..3 {
            conductor.rnd();
        }
        conductor
    }
    fn rnd(&mut self) -> f64 {
        self.seed = self.seed * 16807 % 2147483647;
        self.seed as f64 / 2147483647.
    }
    fn palette(&mut self, p: PaletteId, dur: f64) {
        self.from = self.pal;
        self.pal = p;
        self.pal_t = 0.;
        self.pal_dur = dur;
        self.pal_at = self.t;
        if self.pal_hist.len() == 7 {
            self.pal_hist.remove(0);
        }
        self.pal_hist.push(p);
    }
    fn choose_palette(&mut self, dur: f64, start: bool) {
        let [a, b] = self.sec.mood;
        let hue = PALETTES[self.pal as usize].colors[0].0;
        let mut best = (f64::INFINITY, self.pal);
        for p in &PALETTES {
            if self.pal_hist.contains(&p.id) {
                continue;
            }
            let similar = ((p.colors[0].0 - hue + 540.) % 360. - 180.).abs() < 40.;
            let score = if start {
                0.
            } else {
                (p.mood[0] - a).hypot(p.mood[1] - b)
            } + 0.5 * self.rnd()
                + if similar { 0.4 } else { 0. };
            if score < best.0 {
                best = (score, p.id)
            }
        }
        self.palette(best.1, dur)
    }
    fn choose(&mut self, kind: Kind, dur: f64) {
        let mut best = (f64::INFINITY, self.look);
        for id in ORDER {
            if self.low_stimulation && id.uses_beat() {
                continue;
            }
            let calm_peak = self.low_stimulation && kind == Peak && id == Tide;
            if !calm_peak && !id.fits(kind)
                || (id.uses_beat() && !id.free() && self.w <= 0.35 && kind != Peak)
            {
                continue;
            }
            let recent = self
                .look_hist
                .iter()
                .rposition(|x| *x == id)
                .map_or(0., |r| 0.5 + r as f64 * 0.4);
            let score = if id == self.look { 3. } else { 0. }
                + recent
                + self.rnd()
                + if kind == Peak && id != Full { 0.8 } else { 0. };
            if score < best.0 {
                best = (score, id)
            }
        }
        self.look_at = self.t;
        self.dwell = mix(28., 64., self.rnd());
        if best.1 != self.look {
            self.enter(best.1, dur);
            if self.look_hist.len() == 4 {
                self.look_hist.remove(0);
            }
            self.look_hist.push(best.1);
        }
    }
    fn enter(&mut self, id: LookId, dur: f64) {
        self.snap = (self.x < 1.).then(|| self.val.clone());
        self.prev = self.look;
        self.prev_off = self.off;
        self.look = id;
        self.off = self.clock.origin(self.grid);
        self.x = 0.;
        self.duration = dur;
    }
    pub fn audition(&mut self, look: LookId, level: f64, palette: PaletteId) {
        let look = if self.low_stimulation && look.uses_beat() {
            Drift
        } else {
            look
        };
        self.keep = true;
        self.look = look;
        self.prev = look;
        self.x = 1.;
        self.w = if self.low_stimulation { 0. } else { 1. };
        self.fixed = Some(level);
        self.level = level;
        self.pal = palette;
        self.from = palette;
        self.pal_t = 1.;
    }
    /// Set before processing hands or frames. A missing grid alone means lost beat,
    /// which still permits free-running peak choreography.
    pub fn set_low_stimulation(&mut self, on: bool) {
        if on == self.low_stimulation {
            return;
        }
        self.low_stimulation = on;
        if on {
            self.grid = None;
            self.last_bar = None;
            self.w = 0.;
            if self.look.uses_beat() {
                self.look = if matches!(self.sec.kind, Peak | Drive) {
                    Tide
                } else {
                    Drift
                };
                self.look_at = self.t;
            }
            self.prev = self.look;
            self.snap = None;
            self.x = 1.;
        }
    }
    pub fn hand(&mut self, h: Hand) {
        match h {
            Hand::Keep(v) => self.keep = v,
            Hand::Next => {
                self.keep = false;
                self.manual_until = -1.;
                self.choose(self.sec.kind, 1.2);
                self.choose_palette(2.5, false)
            }
            Hand::Strength(v) => {
                if v.is_finite() {
                    self.bias = f64::from(v).max(0.)
                }
            }
            Hand::Look(id) if self.low_stimulation && id.uses_beat() => {}
            Hand::Look(id) => {
                self.manual_until = self.t + 120.;
                self.enter(id, 0.4);
                self.look_at = self.t;
            }
            Hand::Palette(p) => {
                self.manual_until = self.t + 120.;
                self.palette(p, 2.5)
            }
            Hand::Auto => {
                self.keep = false;
                self.manual_until = -1.;
                self.fixed = None;
                self.bias = 1.;
            }
        }
    }
    pub fn view(&self) -> ConductorView {
        ConductorView {
            kind: self.sec.kind,
            look: self.look,
            palette: self.pal,
            w: self.w,
            k: self.clock.k,
            remaining_s: (self.manual_until - self.t).max(0.),
            keep: self.keep,
            level: self.level,
        }
    }
    pub fn ahead(&self, heard: &Heard, seconds: f32) -> Vec<Light> {
        if !seconds.is_finite() || seconds <= 0. {
            return Vec::new();
        }
        let mut c = self.clone();
        let mut f = *heard;
        let lead = self
            .clock
            .at
            .unwrap_or(f.at_ms)
            .saturating_sub(self.last.unwrap_or(f.at_ms));
        (0..(seconds * 50.) as usize)
            .map(|_| {
                f.at_ms = f.at_ms.saturating_add(20);
                c.step(&f, f.at_ms.saturating_add(lead))
            })
            .collect()
    }
    pub fn step(&mut self, f: &Heard, output_at_ms: u64) -> Light {
        let f = &Heard {
            grid: if self.low_stimulation { None } else { f.grid },
            ..*f
        };
        let dt = self.last.replace(f.at_ms).map_or(0.02, |at| {
            f.at_ms.saturating_sub(at).min(100) as f64 / 1000.
        });
        self.t += dt;
        self.grid = f.grid;
        self.clock.step(f.grid, output_at_ms);
        let ev = self.sec.step(f, self.t, dt);
        let kind = self.sec.kind;
        let trust = smooth((f.grid.map_or(0., |g| g.confidence as f64) - 0.72) / 0.18);
        self.w = ema(self.w, trust, dt, if trust > self.w { 1.6 } else { 0.5 });
        self.rest = if self.fixed.is_some() {
            0.
        } else {
            let calm = match kind {
                Peak | Build => 0.,
                Idle | Quiet | Break => 1.,
                Groove | Drive => 1. - smooth((self.sec.heat - 0.12) / (0.4 - 0.12)),
            };
            ema(
                self.rest,
                calm,
                dt,
                if calm > self.rest { 2.5 } else { 0.8 },
            )
        };
        let pace = 1. - 0.6 * self.rest;
        self.anim += dt * pace;
        self.free += dt * pace / 2.6;
        let low_hi = if self.fixed.is_some() {
            -16.
        } else {
            self.sec.low_hi
        };
        let s = ((self.sec.low - (low_hi - 16.)) / 16.).clamp(0., 1.);
        self.swell = ema(self.swell, s, dt, if s > self.swell { 0.8 } else { 2. });
        // Both phases are sampled before this frame's automatic transitions.
        let (prev_off, off) = (self.prev_off, self.off);
        let bar = self.clock.bar(f.grid);
        let boundary = self.w <= 0.4
            || bar.is_none()
            || bar.zip(self.last_bar).is_some_and(|(b, l)| b < l - 2.);
        self.last_bar = bar;
        let auto = !self.keep && self.t > self.manual_until;
        if ev.back {
            self.lift = 1.
        }
        if ev.drop > 0.45 {
            self.bloom = ev.drop
        }
        if auto {
            if ev.drop > 0.45 {
                self.choose(Peak, 0.14);
                self.drop_at = self.t;
                if self.t - self.pal_at > 180. {
                    self.choose_palette(0.25, false)
                }
            } else if ev.changed && !self.look.fits(kind) {
                self.choose(
                    kind,
                    if matches!(kind, Groove | Drive) {
                        1.2
                    } else {
                        3.
                    },
                )
            } else if self.t - self.look_at > self.dwell && boundary {
                self.choose(kind, 2.);
                self.pick = (self.rnd() * 99.).floor();
                self.accent = kind != Quiet && self.rnd() < 0.45
            }
            if !self.started && !self.sec.idle() {
                self.started = true;
                self.choose_palette(3., true)
            } else if ev.track && self.t - self.pal_at > 90. {
                self.choose_palette(14., false)
            } else if self.t - self.pal_at > 240.
                && kind != Peak
                && (ev.changed || self.look_at == self.t)
            {
                self.choose_palette(8., false)
            }
        }
        if self.sec.flat_for < 0.1 {
            self.wave_at = None
        }
        let start = self.wave_at.is_none() && self.sec.flat_for > 210.;
        let u = self.wave_at.map(|at| self.t - at);
        if boundary && (start || u.is_some_and(|u| u > 210.)) {
            self.wave_at = Some(self.t);
            if auto {
                self.choose(kind, 2.)
            }
        }
        let wave = match u {
            None if start && boundary => 1.25,
            Some(u) if u < 32. => 1.25,
            Some(u) if u < 48. => 0.75,
            _ => 1.,
        };
        self.lift = ema(self.lift, 0., dt, 8.);
        self.bloom = ema(self.bloom, 0., dt, 5.);
        let mut target = match level(kind) {
            Some(base) => base * mix(0.85, 1.1, self.sec.e),
            None => mix(HEAT[0], HEAT[1], self.sec.heat),
        };
        if kind == Peak {
            target *= mix(0.68, 1., smooth(self.bloom / 0.5))
        }
        target = (target * self.bias * wave * (1. + 0.35 * self.lift)).min(1.);
        let tau = if ev.drop > 0.45 || kind == Peak && target > self.level {
            0.09
        } else if target > self.level {
            1.4
        } else {
            2.2
        };
        self.level = self
            .fixed
            .unwrap_or_else(|| ema(self.level, target, dt, tau));
        self.x = (self.x + dt / self.duration).min(1.);
        self.pal_t = (self.pal_t + dt / self.pal_dur).min(1.);
        self.render(dt, prev_off, off);
        // Lift only the entire-room minimum, preserving hue and lamp ratios.
        if f.signal && self.fixed.is_none() && self.bias > 0. {
            let max = self.out.iter().flatten().copied().fold(0., f64::max);
            if max > 0. && max < 0.021 {
                for v in self.out.iter_mut().flatten() {
                    *v *= 0.021 / max;
                }
            }
        }
        self.out.clone()
    }
    fn values(&self, l: &Lamp, id: LookId, offset: f64, open: f64) -> [f64; 3] {
        let k = if id.uses_beat() {
            self.clock.k + offset
        } else {
            self.free
        };
        let mut b = l.values(id, self, k);
        if id.uses_beat() && self.w <= 0.995 {
            let mut q = l.values(id, self, self.free);
            q[0] = 0.5 + (q[0] - 0.5) * 0.55;
            b = std::array::from_fn(|j| mix(q[j], b[j], self.w));
        }
        if self.fixed.is_none() {
            b[0] = mix(mix(b[0] * id.even(), 0.5, 0.55 * self.rest), 0.9, open);
        }
        b
    }
    fn render(&mut self, dt: f64, prev_off: f64, off: f64) {
        let open = 1. - smooth((self.t - self.drop_at - 0.7) / (1.5 - 0.7));
        let x = smooth(self.x);
        let pt = smooth(self.pal_t);
        let cols: [[f64; 3]; 3] = std::array::from_fn(|i| {
            let a = LINEAR_PALETTES[self.from as usize][i];
            let b = LINEAR_PALETTES[self.pal as usize][i];
            std::array::from_fn(|j| mix(a[j], b[j], pt))
        });
        let white = tint((60., 0.12));
        for (i, l) in self.lamps.iter().enumerate() {
            let a = self
                .snap
                .as_ref()
                .map_or_else(|| self.values(l, self.prev, prev_off, 0.), |v| v[i]);
            let b = self.values(l, self.look, off, open);
            self.val[i] = std::array::from_fn(|j| mix(a[j], b[j], x));
            let [strength, color, accent] = self.val[i];
            let y = (self.level * strength).clamp(0., 1.);
            let warm = smooth((0.05 - y) / 0.05) * 0.5;
            for (j, out) in self.out[i].iter_mut().enumerate() {
                let c = mix(mix(cols[0][j], cols[1][j], color), cols[2][j], accent);
                let lin = mix(c, white[j], warm) * y;
                *out = ema(*out, lin, dt, if lin > *out { 0.035 } else { 0.07 })
            }
        }
    }
}
#[cfg(test)]
mod tests;
