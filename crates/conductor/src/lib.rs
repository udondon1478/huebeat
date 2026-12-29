//! Deterministic musical direction. Only the beat clock uses output time.
mod clock;
use clock::BeatClock;
pub use clock::{Source, Why};
pub use core_types::{Cue, Duck, Style};
mod section;
#[path = "gate.rs"]
mod silence;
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
    Wipe,
}
use LookId::*;
pub const LOOKS: [LookId; 10] = [Drift, Pass, Rest, Heart, Tide, Call, Swap, Full, Rise, Wipe];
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
        hits: {
            let p = 476.1904762;
            let t = at_ms as f64 - 30.;
            let times = [
                (t / p).floor() * p,
                (((t / p - 1.) / 2.).floor() * 2. + 1.) * p,
                (t / (p / 2.)).floor() * (p / 2.),
            ];
            std::array::from_fn(|i| {
                (times[i] >= 0.).then_some(core_types::Hit {
                    at_ms: (times[i] * 100.).round() / 100.,
                    strength: [0.9, 0.7, 0.5][i],
                })
            })
        },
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
    pulse(k - k.floor(), 0.12, d)
}
fn tail(run: f64, span: f64, d: f64) -> f64 {
    pulse((run / span).min(0.985), 0.12 / span, d)
}
fn pulse(p: f64, attack: f64, d: f64) -> f64 {
    if p < attack {
        (p / attack * PI / 2.).sin()
    } else {
        (-(p - attack) * d).exp() * ((1. - p) * 8.).min(1.)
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
struct Lamp {
    lead: bool,
    i: f64,
    n: f64,
    all: f64,
    total: f64,
}
#[derive(Clone)]
struct Pose {
    n: f64,
    np: f64,
    span: f64,
    low: bool,
    t: f64,
    k: f64,
    kp: f64,
    still: f64,
    tension: f64,
    pick: f64,
    accent: bool,
    level: f64,
    tier: f64,
    firm: f64,
    dim: f64,
    rest: f64,
    fine: f64,
    snap: f64,
    x: f64,
    look: LookId,
    prev: LookId,
    held: Option<Light>,
    cols: [[f64; 3]; 3],
}
impl Lamp {
    fn values(
        &self,
        id: LookId,
        s: &Pose,
        k: f64,
        number: f64,
        live: impl Fn(f64) -> f64,
    ) -> [f64; 3] {
        let turn = |a: &[f64]| a[k.rem_euclid(a.len() as f64) as usize];
        let lead = |base: f64, depth: f64, decay: f64, key: f64, accent: f64| {
            [
                mix(
                    base + depth * live(decay),
                    breath::BASE
                        + breath::DEPTH
                            * wave(s.t / if s.low { breath::LOW } else { breath::PERIOD }),
                    s.still,
                ),
                key,
                accent,
            ]
        };
        let tint = if s.low { breath::TINT } else { 1. };
        match id {
            Drift => {
                use drift::*;
                let c = noise(s.t / COLOR_PERIOD + OFFSET, self.all * COLOR_SPREAD);
                if self.lead {
                    lead(LEAD, LEAD_DEPTH, DECAY, LEAD_KEY + LEAD_TINT * c * tint, 0.)
                } else {
                    [BASE + DEPTH * noise(s.t / PERIOD, self.all * SPREAD), c, 0.]
                }
            }
            Rest => {
                use rest::*;
                if self.lead {
                    let fade = if s.span > 1. {
                        FADE * (1. - live(0.9))
                    } else {
                        0.
                    };
                    return lead(
                        LEAD,
                        LEAD_DEPTH * BEAT[number.rem_euclid(BEAT.len() as f64) as usize],
                        DECAY,
                        LEAD_KEY + fade,
                        0.,
                    );
                }
                let d = (s.t / PERIOD % self.n - self.i).abs();
                let a = smooth(WIDTH - d.min(self.n - d));
                [BASE + DEPTH * a, KEY + TINT * a, 0.]
            }
            Tide => {
                use tide::*;
                let u = s.t / PERIOD % 1.;
                let g = STEPS.min(self.total);
                let h = (u.min(2. * MOVE + HIGH - u) / MOVE).clamp(0., 1.);
                let a = smooth(
                    (h * (g - 1. + OVERLAP) - (self.all * g / self.total).floor()) / OVERLAP,
                );
                if self.lead {
                    lead(
                        LEAD + LEAD_RISE * a,
                        LEAD_DEPTH,
                        DECAY,
                        LEAD_KEY + LEAD_TINT * a * tint,
                        0.,
                    )
                } else {
                    [BASE + DEPTH * a, KEY + TINT * a, 0.]
                }
            }
            Pass => {
                use pass::*;
                let n = if self.lead {
                    self.total - self.n
                } else {
                    self.n
                };
                let m = if n > 0. { n.min(3.) } else { 3. };
                let at = number.rem_euclid(m + 1.);
                if self.lead {
                    lead(
                        LEAD,
                        LEAD_DEPTH * if at != 0. { AWAY } else { 1. },
                        DECAY,
                        LEAD_KEY,
                        if at == 0. { BALL } else { 0. },
                    )
                } else if at == self.i % m + 1. {
                    [BASE + PEAK, BULB_KEY, BALL]
                } else {
                    [BASE, BULB_KEY, 0.]
                }
            }
            Swap => {
                use swap::*;
                let a = ((k / BEATS).floor() + if self.lead { 0. } else { 1. }).rem_euclid(2.);
                if self.lead {
                    lead(LEAD, LEAD_DEPTH, DECAY, a, 0.)
                } else {
                    [BASE + DEPTH * a, a, 0.]
                }
            }
            Heart => {
                use heart::*;
                if self.lead {
                    lead(BASE, DEPTH, DECAY, KEY, 0.)
                } else {
                    [
                        BULB + WAVE * wave(k / PERIOD + self.i / self.n),
                        BULB_KEY,
                        if self.i == s.pick % self.n && s.accent {
                            ACCENT
                        } else {
                            0.
                        },
                    ]
                }
            }
            Call => {
                use call::*;
                if self.lead {
                    lead(LEAD, LEAD_DEPTH * turn(&BEAT), DECAY, turn(&HUE), 0.)
                } else {
                    [
                        BASE + if k.rem_euclid(BEATS) < BEATS / 2. {
                            0.
                        } else {
                            REPLY * live(DECAY)
                        },
                        BULB_KEY,
                        ACCENT,
                    ]
                }
            }
            Full => {
                use full::*;
                if self.lead {
                    lead(LEAD, LEAD_DEPTH, DECAY, KEY, turn(&FLASH))
                } else {
                    [
                        BASE + DEPTH * live(DECAY),
                        BULB_KEY,
                        if self.n > 1. && self.i == (k / BEATS).floor().rem_euclid(self.n) {
                            ACCENT
                        } else {
                            0.
                        },
                    ]
                }
            }
            Wipe => {
                use wipe::*;
                let side = (k / BEATS).floor().rem_euclid(2.);
                let threshold = if self.lead {
                    0.
                } else {
                    1. + self.i % (BEATS - 1.)
                };
                let c = if k.rem_euclid(BEATS) >= threshold {
                    side
                } else {
                    1. - side
                };
                if self.lead {
                    lead(LEAD, LEAD_DEPTH, DECAY, c, 0.)
                } else {
                    [BASE + DEPTH * live(DECAY), c, 0.]
                }
            }
            Rise => {
                use rise::*;
                let c = mix(KEY, TINT, s.tension);
                if self.lead {
                    lead(LEAD + LEAD_SLOPE * s.tension, LEAD_DEPTH, DECAY, c, 0.)
                } else {
                    [
                        BASE + SLOPE * s.tension + DEPTH * noise(s.t / PERIOD, self.all * SPREAD),
                        c,
                        0.,
                    ]
                }
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Changes {
    pub hit: bool,
    pub palette: bool,
    pub swap: bool,
    pub pull: bool,
    pub release: bool,
    pub look: Option<LookId>,
    pub peak: bool,
}
#[derive(Clone, Copy, Debug)]
pub enum Hand {
    Style(Style),
    Cue(Cue),
    Keep(bool),
    Next,
    Strength(f32),
    Look(LookId),
    Palette(PaletteId),
    Auto,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConductorView {
    pub style: Style,
    pub changes: Changes,
    pub duck: f64,
    pub pulled: bool,
    pub gap: f64,
    pub gaps: usize,
    pub pass: bool,
    pub sunk: f64,
    pub fade: f64,
    pub flip: bool,
    pub returning: bool,
    /// Last strong arrival (ev.hit), in conductor seconds, independent of beat cues.
    pub last_strike: Option<f64>,
    pub kind: Kind,
    pub look: LookId,
    pub palette: PaletteId,
    pub src: Source,
    pub why: Why,
    pub cue: Cue,
    pub cued: bool,
    pub every: f64,
    pub span: f64,
    pub run: f64,
    pub fresh_hits: [bool; 3],
    pub open: bool,
    pub ever: bool,
    pub air: f64,
    pub period_ms: Option<f64>,
    pub anchor_ms: Option<f64>,
    pub downbeat: Option<u8>,
    pub confidence: f32,
    pub k: f64,
    pub remaining_s: f64,
    pub keep: bool,
    pub level: f64,
}
#[derive(Clone)]
pub struct Conductor {
    style: Style,
    changes: Changes,
    palette_pending: bool,
    prior_look: LookId,
    duck: f64,
    pulled: bool,
    gap: f64,
    gaps: Vec<(f64, f64)>,
    pass: bool,
    grip: Option<Vec<([f64; 3], f64)>>,
    sunk: f64,
    spent: bool,
    cued_at: f64,
    sunk_for: f64,
    lamps: Vec<Lamp>,
    sec: Section,
    clock: BeatClock,
    gate: silence::Gate,
    cue: Cue,
    ahead: bool,
    still: f64,
    fine: f64,
    fine_n: f64,
    slot: usize,
    back: [f64; 4],
    heard_mid: bool,
    now: Option<Pose>,
    aim: Aim,
    snare: f64,
    soft: bool,
    tight: bool,
    widen: f64,
    built: f64,
    build_start: Option<f64>,
    last: Option<u64>,
    last_bar: Option<f64>,
    seed: u64,
    t: f64,

    wave_at: Option<f64>,
    tier: f64,
    settled: f64,
    rest: f64,
    anim: f64,
    drop_at: f64,
    started: bool,
    look: LookId,
    prev: LookId,
    prev_off: f64,
    look_at: f64,
    dwell: f64,
    x: f64,
    duration: f64,
    look_hist: Vec<LookId>,
    pal: PaletteId,
    from: PaletteId,
    pal_t: f64,
    flip: bool,
    flip_from: bool,
    returning: bool,
    pal_dur: f64,
    pal_at: f64,
    pal_hist: Vec<PaletteId>,
    level: f64,
    dim: f64,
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
#[derive(Clone, Default)]
struct Aim {
    level: f64,
    tier: f64,
    firm: f64,
    rest: f64,
    fine: f64,
    tension: f64,
}
impl Conductor {
    fn entering_drive(&self, changed: bool) -> bool {
        self.fixed.is_none() && changed && self.sec.kind == Drive && self.clock.every > 1.
    }

    fn spacing(&mut self, kind: Kind) -> f64 {
        if self.fixed.is_some() {
            return solo(self.look);
        }
        self.soft = self.sec.heat < if self.soft { soft::HIGH } else { soft::LOW };
        let mut n = spacing(kind);
        if kind == Build {
            let start = *self.build_start.get_or_insert(self.t);
            if self.sec.tension > ramp::TENSION
                && (self.t - start) * 1000. > ramp::BARS * BAR * self.clock.period * self.clock.half
            {
                self.tight = true;
            }
            return if self.tight { 1. } else { n };
        }
        self.tight = false;
        self.build_start = None;
        if kind == Groove && self.soft {
            return 4.;
        }
        if matches!(kind, Groove | Drive) {
            if kind == Groove && self.sec.heat < soft::SLOW {
                n = slow(self.look).unwrap_or(n);
            }
            if self.bias < 1. {
                n = (2. * n).min(4.);
            } else if self.bias > 1. {
                n = (n / 2.).max(1.);
            }
        }
        n
    }
    fn every(&mut self, kind: Kind, dt: f64) -> f64 {
        let n = self.spacing(kind);
        if kind == Build {
            self.built = self.t;
        }
        let current = self.clock.every;
        self.widen = if n > current { self.widen + dt } else { 0. };
        let quiet = matches!(kind, Break | Quiet) && self.t - self.built > WAIT;
        if n > current && self.fixed.is_none() && self.widen < WAIT && !quiet {
            current
        } else {
            n
        }
    }

    pub fn new(places: &[LampPlace], seed: u64, noise_floor_db: Option<f32>) -> Self {
        let mut order: Vec<_> = (0..places.len()).collect();
        order.sort_by(|&a, &b| places[a].x.total_cmp(&places[b].x));
        let none = places.iter().all(|p| p.kind == LampKind::Bulb);
        let lamps = places
            .iter()
            .enumerate()
            .map(|(idx, _)| {
                let is_lead =
                    |j: usize| places[j].kind == LampKind::Ribbon || (none && j == order[0]);
                let lead = is_lead(idx);
                let mut group: Vec<_> = order
                    .iter()
                    .copied()
                    .filter(|&j| is_lead(j) == lead)
                    .collect();
                if lead {
                    group.sort_unstable()
                }
                let rank = |list: &[usize]| list.iter().position(|&j| j == idx).unwrap() as f64;
                Lamp {
                    lead,
                    i: rank(&group),
                    n: group.len() as f64,
                    all: rank(&order),
                    total: places.len() as f64,
                }
            })
            .collect();
        let mut conductor = Self {
            style: Style::default(),
            changes: Changes::default(),
            palette_pending: false,
            prior_look: Drift,
            duck: 1.,
            pulled: false,
            gap: 0.,
            gaps: vec![],
            pass: false,
            grip: None,
            sunk: 0.,
            spent: false,
            cued_at: -9.,
            sunk_for: 0.,
            lamps,
            clock: BeatClock::new(),
            sec: Section::new(),
            gate: silence::Gate::new(noise_floor_db.map(f64::from)),
            cue: Cue::Beat,
            ahead: false,
            still: 1.,
            fine: 0.,
            fine_n: 0.,
            slot: 0,
            back: [0.; 4],
            heard_mid: false,
            now: None,
            aim: Aim::default(),
            snare: 0.,
            soft: false,
            tight: false,
            widen: 0.,
            built: -99.,
            build_start: None,
            last: None,
            last_bar: None,
            seed: (seed % 2147483647).max(1),
            t: 0.,

            wave_at: None,
            tier: 0.,
            settled: -99.,
            rest: 0.,
            anim: 0.,
            drop_at: -9.,
            started: false,
            look: Drift,
            prev: Drift,
            prev_off: 0.,
            look_at: 0.,
            dwell: 30.,
            x: 1.,
            duration: 2.,
            look_hist: vec![],
            pal: PaletteId::Candle,
            from: PaletteId::Candle,
            pal_t: 1.,
            flip: false,
            flip_from: false,
            returning: false,
            pal_dur: 1.,
            pal_at: 0.,
            pal_hist: vec![PaletteId::Candle],
            level: 0.05,
            dim: 1.,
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
    fn swap_colors(&mut self, dur: f64, back: bool) {
        if !(self.returning && self.pal_t < 0.5) {
            self.from = self.pal;
            self.flip_from = self.flip;
            self.flip = !self.flip;
            self.pal_t = 0.;
        }
        self.pal_dur = dur;
        self.returning = back;
        self.changes.swap = !back;
    }
    fn palette(&mut self, p: PaletteId, dur: f64) {
        self.palette_pending = true;
        if !(self.returning && self.pal_t < 0.5) {
            self.flip_from = self.flip;
        }
        self.flip = false;
        self.returning = false;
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
        let calm_peak = self.low_stimulation && kind == Peak;
        self.choose_from(kind == Peak, dur, |id| {
            id.fits(kind) || calm_peak && id == Tide
        });
    }
    /// Looks that suit both outcomes, so the verdict does not have to change the look.
    fn choose_strike(&mut self) {
        let calm = self.low_stimulation;
        self.choose_from(false, 0.14, |id| {
            if calm {
                id == Tide
            } else {
                id.fits(Peak) && id.fits(Drive)
            }
        });
    }
    fn choose_from(&mut self, peak: bool, dur: f64, fits: impl Fn(LookId) -> bool) {
        let mut best = (f64::INFINITY, self.look);
        for id in ORDER {
            if id == Wipe && !self.style.looks {
                continue;
            }
            if self.low_stimulation && id.uses_beat() {
                continue;
            }
            if !fits(id) {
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
                + if peak && id != Full && !self.style.looks {
                    0.8
                } else {
                    0.
                };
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
        self.prev_off = self.clock.off;
        self.look = id;
        self.clock.off = self.clock.origin();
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

        self.fixed = Some(level);
        self.level = level;
        self.pal = palette;
        self.from = palette;
        self.flip = false;
        self.flip_from = false;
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
            self.clock.held = None;
            self.last_bar = None;
            self.now = None;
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
            Hand::Style(style) => self.style = style,
            Hand::Cue(cue) => self.cue = cue,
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
            last_strike: (self.drop_at >= 0.).then_some(self.drop_at),
            kind: self.sec.kind,
            look: self.look,
            palette: self.pal,
            src: self.clock.src,
            why: self.clock.why,
            cue: self.cue,
            cued: self.clock.cued,
            every: self.clock.every,
            span: self.clock.span,
            run: self.clock.run,
            style: self.style,
            changes: self.changes,
            duck: self.pull(),
            pulled: self.pulled || self.grip.is_some(),
            gap: self.gap,
            gaps: self.gaps.len(),
            pass: self.pass,
            sunk: self.sunk,
            fade: self.pal_t,
            flip: self.flip,
            returning: self.returning,
            fresh_hits: self.clock.fresh_hits,
            open: self.gate.open,
            ever: self.gate.ever,
            air: self.gate.air,
            period_ms: self.clock.held.map(|g| g.period_ms),
            anchor_ms: self.clock.held.map(|g| g.anchor_ms),
            downbeat: self.clock.held.and_then(|g| g.downbeat),
            confidence: self.clock.held.map_or(0., |g| g.confidence),
            k: self.clock.k,
            remaining_s: (self.manual_until - self.t).max(0.),
            keep: self.keep,
            level: self.level,
        }
    }
    fn foresee(&mut self) {
        self.ahead = true;
        self.gate.woke = false;
        if self.gate.open {
            self.gate.calm = 0.;
            self.gate.air = 1.;
        }
    }
    pub fn ahead(&self, heard: &Heard, seconds: f32) -> Vec<Light> {
        if !seconds.is_finite() || seconds <= 0. {
            return Vec::new();
        }
        let mut c = self.clone();
        c.foresee();
        let mut f = *heard;
        let lead = self
            .clock
            .at
            .map(|x| x as u64)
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
        let first = !self.gate.ever;
        let fixed = self.fixed.is_some();
        let sound = fixed
            || if self.ahead {
                self.gate.open && f.signal
            } else {
                self.gate.step(
                    f,
                    dt,
                    f.hits
                        .iter()
                        .flatten()
                        .any(|h| h.at_ms > f.at_ms as f64 - 60. && h.strength > 0.3),
                )
            };
        let away = first || self.gate.shut > APART;
        let prior_kind = self.sec.kind;
        let prior_pull = self.grip.is_some() || self.duck < 0.6;
        self.changes = Changes::default();
        let ev = self.sec.step(
            &Heard {
                signal: sound,
                ..*f
            },
            self.t,
            dt,
            !self.gate.open && away,
            self.gate.woke && away,
        );
        if self.gate.woke {
            self.level = self.level.max(0.45);
        }
        let kind = self.sec.kind;
        let enter = self.entering_drive(ev.changed);
        // The first seconds of an arrival look like a peak whatever the verdict will be.
        let strike = !fixed && (ev.hit || ev.drop);
        let power = if fixed { 0. } else { self.sec.power };
        let hot = !fixed && (kind == Peak || power >= 0.5);
        let every = self.every(if hot { Peak } else { kind }, dt);
        let quiet = |after| !fixed && (!self.gate.open || self.gate.calm > after);
        self.clock.step(
            f,
            output_at_ms as f64,
            clock::Options {
                every,
                swift: strike || enter,
                cue: self.cue,
                ahead: self.ahead,
                still: self.low_stimulation || (!fixed && !self.gate.ever),
                quiet: quiet(0.12),
                hush: quiet(0.3),
                gone: quiet(0.5),
            },
        );
        self.rest = if self.fixed.is_some() {
            0.
        } else {
            let calm = match kind {
                _ if hot => 0.,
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
        let c = &self.clock;
        let free = c.src == Source::Free;
        let cued = c.cued;
        self.still = ema(
            self.still,
            if free { 1. } else { 0. },
            dt,
            if free { 0.5 } else { 0.06 },
        );
        if !self.ahead {
            self.fine_n =
                self.fine_n * (-dt / 1.5).exp() + if c.fresh_hits[2] { 1. / 1.5 } else { 0. };
        }
        self.fine = ema(
            self.fine,
            if self.low_stimulation {
                0.
            } else {
                smooth((self.fine_n - 3.) / 5.)
            },
            dt,
            2.,
        );
        let mid = f.hits[1].filter(|h| h.strength > 0.55);
        if c.fresh_hits[1] && mid.is_some_and(|h| (h.at_ms - c.last_cue).abs() < 120.) {
            self.heard_mid = true;
        }
        if c.tick {
            if !self.ahead {
                self.back[self.slot] +=
                    0.4 * ((self.heard_mid as u8 as f64) - self.back[self.slot]);
            }
            self.slot = (c.k + c.off + 1e-6).floor().rem_euclid(4.) as usize;
            self.heard_mid = false;
        }
        let snap = if self.low_stimulation {
            0.
        } else if c.src == Source::Grid {
            smooth((self.back[self.slot] - 0.45) / 0.3)
        } else if c.src == Source::Sound && mid.is_some_and(|h| f.at_ms as f64 - h.at_ms < 90.) {
            1.
        } else {
            0.
        };
        let pace = if (c.span > 1. || free) && !self.low_stimulation {
            0.2
        } else {
            0.6
        };
        self.anim += dt * (1. - pace * self.rest);
        let bar = self.clock.bar();
        let boundary = bar.is_none() || bar.zip(self.last_bar).is_some_and(|(b, l)| b < l - 2.);
        self.last_bar = bar;
        let auto = !self.keep && self.t > self.manual_until;
        if ev.hit && !fixed {
            self.drop_at = self.t;
        }
        if auto {
            if ev.hit {
                if self.style.color && !self.low_stimulation && ev.big {
                    if self.t - self.pal_at > color::GAP {
                        self.choose_palette(color::DUR, false);
                    } else if self.pal_t >= 1. || self.returning {
                        self.swap_colors(color::DUR, false);
                    }
                }
                if self.low_stimulation || !(self.look.fits(Peak) && self.look.fits(Drive)) {
                    self.choose_strike();
                }
            } else if ev.drop && !self.low_stimulation {
                self.choose(Peak, 1.2);
                if self.t - self.pal_at > 180. {
                    self.choose_palette(1.2, false)
                }
            } else if self.look == Wipe && !self.style.looks {
                self.choose(kind, 1.2);
            } else if ev.changed && kind != Idle && !self.look.fits(kind) {
                self.choose(
                    kind,
                    if matches!(kind, Groove | Drive) {
                        1.2
                    } else {
                        3.
                    },
                )
            } else if self.t - self.look_at > self.dwell && boundary && kind != Idle {
                self.choose(kind, 2.);
                self.pick = (self.rnd() * 99.).floor();
                self.accent = kind != Quiet && self.rnd() < 0.45
            }
            if !self.started && self.gate.open {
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
        if auto
            && self.flip
            && self.pal_t >= 1.
            && (matches!(kind, Idle | Quiet | Break) || self.low_stimulation || !self.style.color)
        {
            self.swap_colors(color::BACK, true);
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
        let base = if kind == Peak { None } else { level(kind) };
        let mut target = match base {
            Some(base) => base * mix(0.85, 1.1, self.sec.e),
            None => mix(HEAT[0], HEAT[1], self.sec.heat),
        };
        let peak = level(Peak).unwrap_or(1.) * mix(0.85, 1.1, self.sec.e);
        target = mix(target, peak, power);

        target = (target * self.bias * wave).min(1.);
        if kind == Idle && self.gate.ever {
            target = self.level;
        }
        if power > 0. {
            self.settled = self.t;
        }
        // Music quieter than the strongest passages does not keep the afterglow.
        let [from, to] = tier::THIN;
        let thin = smooth((self.sec.hi - self.sec.avg3 - from) / (to - from));
        let tau = if power > self.tier {
            0.09
        } else {
            mix(tier::FALL, 2.2, thin)
        };
        self.tier = ema(self.tier, power, dt, tau);
        let tau = if strike || power > 0. && target > self.level {
            0.09
        } else if target > self.level {
            1.4
        } else if matches!(kind, Idle | Quiet | Break) {
            2.2
        } else {
            // Come down from a peak slowly while the music stays strong.
            let late = smooth((self.t - self.settled - 8.) / 6.);
            mix(tier::SLOW, 2.2, thin.max(late))
        };
        self.level = self
            .fixed
            .unwrap_or_else(|| ema(self.level, target, dt, tau));
        if self.gate.woke {
            self.dim = self.dim.max(dim::WOKE);
        }
        let tau = if strike {
            dim::DROP
        } else if self.sec.dim > self.dim {
            dim::RISE
        } else {
            dim::FALL
        } * if self.low_stimulation { dim::CALM } else { 1. };
        self.dim = if fixed {
            1.
        } else {
            ema(self.dim, self.sec.dim, dt, tau)
        };

        let rest = matches!(kind, Idle | Quiet | Break | Build);
        let deep = if self.style.duck == Duck::Bulb
            && !self.low_stimulation
            && !fixed
            && !rest
            && !strike
            && self.sec.hole > 0.
            && self.sec.back < duck::BACK
        {
            1. - duck::DEPTH * smooth((self.sec.hole - duck::FROM) / duck::SPAN)
        } else {
            1.
        };
        // Once released, keep opening between cues.
        if deep < 1. {
            self.pulled = true;
        } else if strike || rest || free || cued || self.low_stimulation || fixed {
            self.pulled = false;
        }
        if deep < self.duck {
            self.duck = ema(self.duck, deep, dt, duck::PULL);
        } else if !self.pulled {
            self.duck = ema(
                self.duck,
                1.,
                dt,
                if rest && !strike {
                    duck::CALM
                } else {
                    duck::OPEN
                },
            );
        }
        self.sink(
            dt,
            self.sec.hole > 0. && self.sec.back < duck::BACK,
            strike,
            rest,
            free,
            fixed,
        );
        self.x = (self.x + dt / self.duration).min(1.);
        self.pal_t = (self.pal_t + dt / self.pal_dur).min(1.);
        self.changes.hit = ev.hit && !fixed;
        self.changes.palette = std::mem::take(&mut self.palette_pending);
        self.changes.look = (self.prior_look != self.look).then_some(self.look);
        self.prior_look = self.look;
        self.changes.peak = kind == Peak && prior_kind != Peak;
        let pulling = self.grip.is_some() || self.duck < 0.6;
        self.changes.pull = !prior_pull && pulling;
        self.changes.release = prior_pull && !pulling;
        self.render(dt, snap);
        // Lift only the entire-room minimum, preserving hue and lamp ratios.
        if self.fixed.is_none() && self.bias > 0. {
            let max = self.out.iter().flatten().copied().fold(0., f64::max);
            if max > 0. && max < SEEN {
                for v in self.out.iter_mut().flatten() {
                    *v *= SEEN / max;
                }
            }
        }
        let mut frame = self.out.clone();
        if self.fixed.is_none() && self.bias > 0. && self.gate.air < 1. {
            for x in frame.iter_mut().flatten() {
                *x *= self.gate.air;
            }
        }
        frame
    }
    fn pull(&self) -> f64 {
        if let Some(grip) = &self.grip {
            if let Some(i) = self.lamps.iter().position(|lamp| lamp.lead) {
                return 1. - self.sunk * (1. - grip[i].1);
            }
        }
        self.duck
    }

    fn sink(&mut self, dt: f64, out: bool, strike: bool, rest: bool, free: bool, fixed: bool) {
        let bar = self.clock.bar().unwrap_or(2.) % 4.;
        let on =
            matches!(self.style.duck, Duck::Ribbon | Duck::Both) && !self.low_stimulation && !fixed;
        // Keep the recent bass gaps even while the effect is disabled.
        if out {
            self.gap = self.sec.hole;
        } else {
            if (sink::FROM..sink::LONG).contains(&self.gap) {
                self.gaps.push((self.t, self.gap));
            }
            self.gap = 0.;
        }
        self.gaps.retain(|&(t, _)| self.t - t < sink::MEM);
        // A strike can precede the bass return. Do not retrigger in that gap.
        if strike {
            self.spent = true;
        } else if !out {
            self.spent = false;
        }
        let can = on && out && !rest && !self.spent;
        let usual = self.gaps.iter().map(|g| g.1).fold(0., f64::max);
        let deep = can && self.sec.hole >= sink::FROM.max(sink::USUAL * usual);
        let take = || self.out.iter().map(|&rgb| (rgb, 1.)).collect();
        if !out {
            self.sunk_for = 0.;
        } else if self.grip.is_some() {
            self.sunk_for += dt;
        }
        let over = self.sunk_for >= sink::MOST;
        if self.clock.cued {
            self.cued_at = self.t;
            self.pass = !(0.5..=3.5).contains(&bar)
                || ((self.sec.hole + sink::LEAD) * 1000. / self.clock.period).round() % 4. == 0.;
        }
        self.pass &= can;
        if deep && !over && self.grip.is_none() && self.t - self.cued_at > sink::AFTER {
            self.grip = Some(take());
            self.pass = false;
        }
        let Some(grip) = &mut self.grip else { return };
        if self.pass {
            // A passing beat is part of the same pull.
            *grip = take();
            self.sunk = 0.;
        } else if deep && !over {
            self.sunk = 1.;
            for ((rgb, v), lamp) in grip.iter_mut().zip(&self.lamps) {
                let peak = rgb.iter().copied().fold(1e-9, f64::max);
                let to = if lamp.lead {
                    sink::FLOOR
                } else if self.style.duck == Duck::Both {
                    sink::BOTH
                } else {
                    sink::BULB
                } * self.level
                    * self.dim;
                *v = v.min(ema(
                    *v,
                    to / peak,
                    dt,
                    if lamp.lead { sink::PULL } else { sink::EASE },
                ));
            }
        } else if on && (rest || over) && !strike {
            self.sunk *= (-dt / sink::CALM).exp();
            if self.sunk < 0.02 {
                self.grip = None;
            }
        } else if !on || can || strike || free || self.clock.cued {
            self.grip = None;
        }
        if self.grip.is_none() {
            self.sunk = 0.;
        }
    }

    fn render(&mut self, dt: f64, snap: f64) {
        let open = 1. - smooth((self.t - self.drop_at - 0.7) / 0.8);
        let c = &self.clock;
        let span = c.span;
        let far = span > 1.;
        let base = if far { c.k - c.run + 0.25 } else { c.k };
        let k = c.k + c.off;
        let kn = base + c.off;
        let kp = base + self.prev_off;
        let flow = self.still > 0.02 || open > 0. || self.gate.woke || self.now.is_none();
        if c.cued || flow {
            self.aim = Aim {
                level: self.level,
                tier: self.tier,
                firm: if matches!(self.sec.kind, Groove | Drive | Peak) {
                    smooth((self.sec.heat - tier::FROM) / (tier::TO - tier::FROM))
                } else {
                    0.
                },
                rest: self.rest,
                fine: self.fine,
                tension: self.sec.tension,
            };
        }
        if c.cued {
            self.snare = snap;
        }
        if c.cued || flow || far {
            let previous = self.now.as_ref().filter(|_| far);
            let glide = |value: fn(&Pose) -> f64, goal: f64| {
                previous
                    .filter(|_| !flow)
                    .map_or(goal, |p| ema(value(p), goal, dt, GLIDE * span))
            };
            let pt = smooth(self.pal_t);
            let cols = std::array::from_fn(|i| {
                let at = |flip: bool| if flip && i < 2 { 1 - i } else { i };
                let a = LINEAR_PALETTES[self.from as usize][at(self.flip_from)];
                let b = LINEAR_PALETTES[self.pal as usize][at(self.flip)];
                std::array::from_fn(|j| mix(a[j], b[j], pt))
            });
            self.now = Some(Pose {
                low: self.low_stimulation,
                t: self.anim,
                span,
                n: ((kn + 1e-6) / span).floor(),
                np: ((kp + 1e-6) / span).floor(),
                k: (kn + 1e-6).floor(),
                kp: (kp + 1e-6).floor(),
                still: self.still,
                tension: glide(|p| p.tension, self.aim.tension),
                pick: self.pick,
                accent: self.accent,
                level: glide(|p| p.level, self.aim.level),
                tier: glide(|p| p.tier, self.aim.tier),
                firm: glide(|p| p.firm, self.aim.firm),
                dim: match &self.now {
                    Some(p) if !c.cued && !flow => p.dim,
                    _ => self.dim,
                },
                rest: glide(|p| p.rest, self.aim.rest),
                fine: glide(|p| p.fine, self.aim.fine),
                snap: previous.map_or(snap, |p| ema(p.snap, self.snare, dt, GLIDE * span)),
                x: smooth(self.x),
                look: self.look,
                prev: self.prev,
                held: self.snap.clone(),
                cols,
            });
        }
        // Between cues the light may only sink; a rise waits for the next cue, or the guard would hold it.
        let n = self.now.as_mut().unwrap();
        n.dim = n.dim.min(self.dim);
        let n = &*n;
        let live = |d| c.amp * if far { tail(c.run, span, d) } else { hit(k, d) };
        let spark = if self.low_stimulation {
            0.
        } else {
            SPARK * n.tier * live(7.) * (1. - self.still)
        };
        let firm = if self.low_stimulation {
            0.
        } else {
            n.firm * (1. - n.tier)
        };
        let white = tint((60., 0.12));
        for (i, l) in self.lamps.iter().enumerate() {
            let one = |id: LookId, beat, number| {
                let mut b = l.values(id, n, beat, number, live);
                if self.fixed.is_none() {
                    if !l.lead {
                        b[1] = (b[1] + FINE * n.fine * if l.i % 2. != 0. { 1. } else { -1. })
                            .clamp(0., 1.);
                        if !matches!(id, Full | Call | Heart) {
                            b[1] += if b[1] > 0.5 { -1. } else { 1. } * SNARE * n.snap;
                            if id != Pass {
                                b[0] *= 1. + 0.25 * n.snap;
                            }
                        }
                    }
                    b[0] *= if l.lead {
                        1. - (1. - tier::LOW) * firm * (1. - live(3.))
                    } else {
                        1. - (1. - tier::BULB) * firm
                    };
                    let (base, depth) = if l.lead { (0.42, 0.4) } else { (0.5, 0.55) };
                    b[0] = mix(
                        mix(
                            b[0] * id.even(),
                            base,
                            depth * n.rest * if far { CALM[usize::from(!l.lead)] } else { 1. },
                        ),
                        0.9,
                        if id == self.look { open } else { 0. },
                    );
                }
                b
            };
            let b = one(n.look, n.k, n.n);
            self.val[i] = if n.x >= 1. {
                b
            } else {
                let a = n
                    .held
                    .as_ref()
                    .map_or_else(|| one(n.prev, n.kp, n.np), |v| v[i]);
                std::array::from_fn(|j| mix(a[j], b[j], n.x))
            };
            let [strength, color, accent] = self.val[i];
            let dim = n.dim
                * if l.lead {
                    1.
                } else {
                    n.dim.powf(dim::BULB) * self.duck
                };
            let y = (n.level * dim * strength).clamp(0., 1.);
            let warm = smooth((0.02 - y) / 0.02) * 0.5;
            for (j, out) in self.out[i].iter_mut().enumerate() {
                let c = mix(
                    mix(mix(n.cols[0][j], n.cols[1][j], color), n.cols[2][j], accent),
                    1.,
                    spark,
                );
                let mut lin = mix(c, white[j], warm) * y;
                if let Some(grip) = &self.grip {
                    let (rgb, v) = grip[i];
                    lin = mix(lin, rgb[j] * v, self.sunk);
                }
                *out = ema(*out, lin, dt, if lin > *out { 0.02 } else { 0.07 });
            }
        }
    }
}
#[cfg(test)]
mod tests;
