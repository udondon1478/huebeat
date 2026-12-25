use crate::governor::{luminance, saturated_red, spacing_ms, OutputGovernor};
use core_types::{
    Band, BeatUpdate, Color, FrameGovernor, FrameMode, Genre, GovernedFrame, LightChannel,
    LightFrame, LinearRgb, OutputLamp, Palette, SafetyPolicy,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Scene {
    Calm,
    FloorKick,
    Sweep,
    Split,
    Sparse,
    Unison,
    Afterglow,
    Full,
}

impl Scene {
    pub const ALL: [Self; 8] = [
        Self::Calm,
        Self::FloorKick,
        Self::Sweep,
        Self::Split,
        Self::Sparse,
        Self::Unison,
        Self::Afterglow,
        Self::Full,
    ];

    pub const fn id(self) -> &'static str {
        [
            "calm",
            "floor-kick",
            "sweep",
            "split",
            "sparse",
            "unison",
            "afterglow",
            "full",
        ][self as usize]
    }

    pub const fn default_genre(self) -> Genre {
        [
            Genre::Ambient,
            Genre::House,
            Genre::Techno,
            Genre::Reggaeton,
            Genre::DrumAndBass,
            Genre::Trance,
            Genre::Rnb,
            Genre::Hardstyle,
        ][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueWhen {
    Now,
    Beat,
    Bar,
}

const HOLD_HEARTBEAT_MS: u64 = 750;

#[derive(Clone)]
struct Lamp {
    output: OutputLamp,
    horizontal: f32,
    height: usize,
}

fn layout(outputs: &[OutputLamp]) -> Vec<Lamp> {
    let mut lamps: Vec<_> = outputs
        .iter()
        .filter(|lamp| !lamp.channels.is_empty())
        .cloned()
        .map(|output| Lamp {
            output,
            horizontal: 0.0,
            height: 0,
        })
        .collect();
    let coordinate = |lamp: &Lamp, axis: usize| {
        lamp.output
            .position
            .map(|p| p[axis])
            .filter(|p| p.is_finite())
            .unwrap_or(0.0)
    };
    lamps.sort_by(|a, b| {
        coordinate(a, 0)
            .total_cmp(&coordinate(b, 0))
            .then(a.output.id.cmp(&b.output.id))
    });
    let span = lamps.len().saturating_sub(1).max(1) as f32;
    for (index, lamp) in lamps.iter_mut().enumerate() {
        lamp.horizontal = index as f32 / span;
    }
    lamps.sort_by(|a, b| {
        coordinate(a, 2)
            .total_cmp(&coordinate(b, 2))
            .then(a.horizontal.total_cmp(&b.horizontal))
    });
    for (index, lamp) in lamps.iter_mut().enumerate() {
        lamp.height = index;
    }
    lamps
}

#[derive(Clone, Copy)]
struct Pulse {
    start: u64,
    duration: f32,
    beat: usize,
    strength: f32,
    split_group: usize,
}

const IDLE_PULSE: Pulse = Pulse {
    start: 0,
    duration: 500.0,
    beat: 0,
    strength: 0.0,
    split_group: 0,
};

#[derive(Clone, Copy)]
struct Motion {
    min: f32,
    max: f32,
    decay_ms: f32,
    chase_ms: f32,
    period_beats: u8,
}

impl Scene {
    const fn motion(self) -> Motion {
        let (min, max, decay_ms, chase_ms, period_beats) = match self {
            Self::Calm => (0.16, 0.42, 1400.0, 0.0, 4),
            Self::FloorKick => (0.05, 1.0, 330.0, 0.0, 1),
            Self::Sweep => (0.05, 1.0, 300.0, 380.0, 1),
            Self::Split => (0.08, 0.95, 260.0, 80.0, 1),
            Self::Sparse => (0.03, 0.90, 420.0, 0.0, 1),
            Self::Unison => (0.04, 1.0, 240.0, 0.0, 1),
            Self::Afterglow => (0.12, 0.80, 1100.0, 260.0, 1),
            Self::Full => (0.35, 1.0, 380.0, 60.0, 1),
        };
        Motion {
            min,
            max,
            decay_ms,
            chase_ms,
            period_beats,
        }
    }
}

fn pulse_envelope(age: f32, end: f32, decay_ms: f32, release_at: f32) -> f32 {
    let attack = 18.0_f32.min(end * 0.25);
    if age < 0.0 || age >= end {
        0.0
    } else if age < attack {
        age / attack
    } else {
        let release = ((end - age) / (end * (1.0 - release_at))).clamp(0.0, 1.0);
        (-(age - attack) / decay_ms).exp() * release
    }
}

fn sparse_reacts(rank: usize, beat: usize, count: usize) -> bool {
    // Draw independently for each lamp. Limit density to half the room and
    // fill in an empty selection so even a one-lamp room shows every kick.
    // Rotate which lamps are considered first when several draws succeed.
    let anchor = beat.wrapping_mul(count.div_ceil(4)).wrapping_add(17) % count;
    let draw = |rank: usize| {
        let seed =
            (beat as u32).wrapping_mul(0x9e37_79b9) ^ (rank as u32).wrapping_add(0x85eb_ca6b);
        let hash = (seed ^ (seed >> 16)).wrapping_mul(0x7feb_352d);
        (hash ^ (hash >> 15)) % 100 < 38
    };
    if !draw(rank) {
        return rank == anchor && !(0..count).any(draw);
    }
    let order = (rank + count - anchor) % count;
    let earlier = (0..order)
        .filter(|offset| draw((anchor + offset) % count))
        .count();
    earlier < count.div_ceil(2)
}

fn sample(
    scene: Scene,
    lamp: &Lamp,
    count: usize,
    pulse: Pulse,
    clock: Pulse,
    now: u64,
    contrast: f32,
) -> (f32, usize) {
    let motion = scene.motion();
    let span = motion.max - motion.min;
    let beat_elapsed = now.saturating_sub(clock.start) as f32;
    if scene == Scene::Calm {
        if clock.strength == 0.0 {
            return (motion.min, 1);
        }
        let beats =
            (clock.beat % usize::from(motion.period_beats)) as f32 + beat_elapsed / clock.duration;
        let phase = beats / f32::from(motion.period_beats);
        let breathe = (1.0 - (std::f32::consts::TAU * phase).cos()) * 0.5;
        let half_cycle = clock.duration * f32::from(motion.period_beats) * 0.5;
        let decay = half_cycle / motion.decay_ms;
        let breathe = (-decay * breathe).exp_m1() / (-decay).exp_m1();
        return (motion.min + span * breathe, 1);
    }
    let rank = lamp.height;
    let x = lamp.horizontal;
    let beat = pulse.beat % 4;
    let upper = usize::from(rank >= count.div_ceil(2));
    let (amount, stagger, release_at, slot) = match scene {
        Scene::FloorKick => (
            match rank {
                0 => 1.0,
                1 if count == 2 => 0.52,
                1 => 1.0,
                _ => 0.0,
            },
            0.0,
            0.47,
            0,
        ),
        Scene::Sweep => (1.0, if count == 1 { 0.54 } else { x }, 0.60, 0),
        Scene::Split => (
            if count == 1 || upper == pulse.split_group {
                1.0
            } else {
                0.20
            },
            upper as f32,
            0.47,
            2 + upper,
        ),
        Scene::Sparse => (
            if sparse_reacts(rank, pulse.beat, count) {
                1.0
            } else {
                0.0
            },
            0.0,
            0.18,
            1,
        ),
        Scene::Unison => (1.0, 0.0, 0.35, 2),
        Scene::Afterglow => (0.56, 1.0 - x, 0.67, 1),
        Scene::Full => {
            let group = rank % 2;
            let half = usize::from(beat_elapsed >= clock.duration * 0.5);
            let slot = (clock.beat + 2 * group + half) % 4;
            let stagger = if beat % 2 == 0 { x } else { 1.0 - x };
            (1.0, if count == 1 { 0.0 } else { stagger }, 0.74, slot)
        }
        Scene::Calm => unreachable!(),
    };
    // Leave a shared recovery interval before the next kick. A long nominal
    // chase fits into the beat without generating overlapping area pulses.
    let delay = stagger * motion.chase_ms.min(pulse.duration * 0.34);
    let age = now.saturating_sub(pulse.start) as f32 - delay;
    let window = if scene == Scene::Sparse && count == 1 {
        pulse.duration * 0.62
    } else {
        pulse.duration - delay
    };
    let envelope = pulse_envelope(age, window, motion.decay_ms, release_at);
    let tail = if scene == Scene::Afterglow && pulse.strength > 0.0 {
        // Keep a quiet bed across kicks. The accent has its own recovery
        // interval so the next kick remains legible over the wash.
        span * 0.44
            * pulse.strength
            * (-(now.saturating_sub(pulse.start) as f32) / motion.decay_ms).exp()
    } else {
        0.0
    };
    let tail_swing = if scene == Scene::Afterglow {
        span * 0.44 * (1.0 - (-pulse.duration / motion.decay_ms).exp())
    } else {
        0.0
    };
    (
        motion.min
            + tail
            + (span * amount * pulse.strength).min((contrast - tail_swing).max(0.0)) * envelope,
        slot,
    )
}

fn linear(Color { r, g, b }: Color) -> LinearRgb {
    [r, g, b].map(|value| {
        let s = f32::from(value) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn mix(a: LinearRgb, b: LinearRgb, t: f32) -> LinearRgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn full_colors(mut colors: [LinearRgb; 4]) -> [LinearRgb; 4] {
    if colors == [[0.0; 3]; 4] {
        return colors;
    }
    // Desaturate red just enough to keep every slot outside the red threshold.
    // Match all slots in linear luminance so a half-beat swap spends no flash
    // budget. The same target applies to each lamp, hence also to the area mean.
    for color in &mut colors {
        if saturated_red(*color) {
            *color = mix(*color, [1.0; 3], 0.15);
        }
    }
    let levels = colors.map(luminance);
    let darkest = levels.into_iter().fold(1.0, f32::min);
    let brightest = levels.into_iter().fold(0.0, f32::max);
    let target = (darkest + 0.45 * (brightest - darkest)).max(0.56);
    colors.map(|color| {
        let light = luminance(color);
        if light >= target {
            color.map(|value| value * (target / light))
        } else {
            mix(color, [1.0; 3], (target - light) / (1.0 - light))
        }
    })
}

/// Scene scheduling and final output for one prepared area. Keep this instance
/// across safety overrides. The caller supplies monotonic timestamps and
/// owns session authorization, hold IDs and cancellation on loss of focus.
pub struct ShowEngine {
    lamps: Vec<Lamp>,
    palettes: [Palette; 8],
    color: Option<Palette>,
    scene: Scene,
    cue: Option<(Scene, CueWhen, u64, u64)>,
    transition: Option<(LightFrame, u64, u64)>,
    beat: usize,
    clock_pulse: Option<Pulse>,
    pulse: Option<Pulse>,
    frozen: Option<LightFrame>,
    last_base: Option<LightFrame>,
    white: Option<(u64, u64)>,
    master: f32,
    governor: OutputGovernor,
}

impl ShowEngine {
    pub fn new(
        outputs: &[OutputLamp],
        scene: Scene,
        palette_for: impl FnMut(Genre) -> Palette,
    ) -> Self {
        Self {
            lamps: layout(outputs),
            palettes: Scene::ALL.map(Scene::default_genre).map(palette_for),
            color: None,
            scene,
            cue: None,
            transition: None,
            beat: 0,
            clock_pulse: None,
            pulse: None,
            frozen: None,
            last_base: None,
            white: None,
            master: 1.0,
            governor: OutputGovernor::default(),
        }
    }

    pub fn active(&self) -> Scene {
        self.scene
    }

    pub fn pending(&self) -> Option<(Scene, CueWhen)> {
        self.cue.map(|(scene, when, _, _)| (scene, when))
    }

    pub fn transition_until_ms(&self) -> Option<u64> {
        self.transition.as_ref().map(|(_, _, end)| *end)
    }

    fn activate(&mut self, scene: Scene, now: u64, crossfade_ms: u64) {
        self.transition = self
            .last_base
            .clone()
            .filter(|_| crossfade_ms > 0)
            .map(|frame| (frame, now, now.saturating_add(crossfade_ms)));
        self.scene = scene;
        self.cue = None;
    }

    pub fn cue(&mut self, scene: Scene, when: CueWhen, now: u64, crossfade_ms: u64) {
        if scene == self.scene {
            self.cancel_cue();
        } else if when == CueWhen::Now || self.pending().is_some_and(|(queued, _)| queued == scene)
        {
            self.activate(scene, now, crossfade_ms);
        } else {
            self.cue = Some((scene, when, now, crossfade_ms));
        }
    }

    pub fn cancel_cue(&mut self) {
        self.cue = None;
    }

    pub fn fire_next(&mut self, now: u64) {
        if let Some((scene, _, _, fade)) = self.cue {
            self.activate(scene, now, fade);
        }
    }

    /// Use the selected genre or fixed palette here. None restores scene color.
    pub fn set_color(&mut self, color: Option<Palette>) {
        self.color = color;
    }

    pub fn set_master(&mut self, master: f32) {
        self.master = if master.is_finite() {
            master.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    pub fn set_freeze(&mut self, enabled: bool) {
        match (enabled, &self.frozen) {
            (true, None) => self.frozen = self.last_base.clone(),
            (false, _) => self.frozen = None,
            _ => {}
        }
    }

    /// Call only on a new authorized press. Renewals must not extend this TTL.
    pub fn start_white(&mut self, now: u64, ttl_ms: u64) {
        self.white = Some((now.saturating_add(ttl_ms), now));
    }

    /// Refresh an active press. An expired press needs a new hold ID.
    pub fn refresh_white(&mut self, now: u64) {
        if self.white_active(now) {
            if let Some((_, heartbeat)) = &mut self.white {
                *heartbeat = now;
            }
        }
    }

    fn white_active(&self, now: u64) -> bool {
        self.white.is_some_and(|(expires, heartbeat)| {
            now < expires && now.saturating_sub(heartbeat) < HOLD_HEARTBEAT_MS
        })
    }

    pub fn end_white(&mut self) {
        self.white = None;
    }

    pub fn cancel_holds(&mut self) {
        self.end_white();
        self.set_freeze(false);
    }

    fn kick(
        &mut self,
        time: u64,
        period: f32,
        strength: f32,
        split_group: Option<usize>,
        policy: &SafetyPolicy,
    ) {
        if self.clock_pulse.is_some_and(|last| time <= last.start) {
            return;
        }
        let beat = self.beat;
        self.beat = self.beat.wrapping_add(1);
        let pulse = Pulse {
            start: time,
            duration: period,
            beat,
            strength,
            split_group: split_group.unwrap_or(beat % 2),
        };
        self.clock_pulse = Some(pulse);
        if spacing_ms(policy).is_some_and(|spacing| {
            let interval = if period < spacing {
                (spacing / period).ceil() * period
            } else {
                spacing
            };
            self.pulse
                .is_none_or(|last| time.saturating_sub(last.start) >= interval.floor() as u64)
        }) {
            self.pulse = Some(pulse);
        }
    }

    pub fn ingest(&mut self, update: &BeatUpdate, now: u64, policy: &SafetyPolicy) {
        if let Some((_, when, queued, _)) = self.cue {
            let boundaries = if when == CueWhen::Bar {
                &update.downbeats
            } else {
                &update.beats
            };
            if boundaries
                .iter()
                .any(|&boundary| boundary > queued && boundary <= now)
            {
                self.fire_next(now);
            }
        }
        let period = beat_period(update.grid.bpm);
        // Prefer grid beats as the single kick timing source when available.
        // The low-band detector provides a fallback before grid lock.
        if update.grid.sync != core_types::GridSync::Free || !update.beats.is_empty() {
            for &beat in &update.beats {
                if beat <= now {
                    if update.downbeats.contains(&beat)
                        && self.clock_pulse.is_none_or(|last| beat > last.start)
                    {
                        self.beat -= self.beat % 4;
                    }
                    let mut bands = [0.0_f32; 4];
                    for hit in &update.band_hits {
                        if hit.timestamp_ms.abs_diff(beat) <= 60 && hit.strength.is_finite() {
                            let band = &mut bands[hit.band.index()];
                            *band = band.max(hit.strength.clamp(0.0, 1.0));
                        }
                    }
                    let [low, low_mid, high_mid, high] = bands;
                    let bass = low.max(low_mid);
                    let treble = high.max(high_mid);
                    let split = (bass > 0.0 || treble > 0.0).then_some(usize::from(treble > bass));
                    let strength = if self.scene == Scene::Full && split.is_some() {
                        (0.70 + 0.18 * bass + 0.12 * treble).min(1.0)
                    } else {
                        1.0
                    };
                    self.kick(beat, period, strength, split, policy);
                }
            }
        } else {
            for hit in update.band_hits.iter().filter(|hit| hit.band == Band::Low) {
                if hit.timestamp_ms <= now && hit.strength.is_finite() {
                    self.kick(
                        hit.timestamp_ms,
                        period,
                        hit.strength.clamp(0.3, 1.0),
                        Some(0),
                        policy,
                    );
                }
            }
        }
    }

    fn render(&self, now: u64, policy: &SafetyPolicy) -> LightFrame {
        let palette = self
            .color
            .as_ref()
            .unwrap_or(&self.palettes[self.scene as usize]);
        let mut colors: [LinearRgb; 4] = std::array::from_fn(|i| linear(palette.slot(i)));
        let chromatic_full =
            self.scene == Scene::Full && colors[1..].iter().any(|&rgb| rgb != colors[0]);
        if self.scene == Scene::Full {
            colors = full_colors(colors);
        }
        let pulse = self.pulse.unwrap_or(IDLE_PULSE);
        let clock = self.clock_pulse.unwrap_or(IDLE_PULSE);
        // Near the flash budget, use visible sub-threshold pulses. A sudden
        // blackout can close a flash earlier than its natural decay would.
        let mut contrast = if spacing_ms(policy)
            .is_some_and(|spacing| pulse.duration >= spacing && pulse.duration < spacing * 1.2)
        {
            0.098 / policy.brightness_limit.max(0.098)
        } else {
            1.0
        };
        if chromatic_full {
            // A moderately bright color can cross the general threshold only
            // very late in its tail, leaving no room for abrupt black at the
            // next kick. Keep a strong, predictable luminance swing for
            // these palettes regardless of which slots are selected.
            let peak_luma = luminance(colors[0]) * policy.brightness_limit;
            contrast = contrast.min(0.098 / peak_luma.max(0.098));
        }
        let mut channels = Vec::new();
        for lamp in &self.lamps {
            let (level, slot) = sample(
                self.scene,
                lamp,
                self.lamps.len(),
                pulse,
                clock,
                now,
                contrast,
            );
            for &channel_id in &lamp.output.channels {
                channels.push(LightChannel {
                    lamp_id: lamp.output.id.clone(),
                    channel_id,
                    rgb: colors[slot].map(|v| v * level),
                });
            }
        }
        LightFrame { channels }
    }

    /// Call once per output tick. Forced black also cancels momentary controls.
    pub fn tick(&mut self, now: u64, policy: &SafetyPolicy, forced_black: bool) -> GovernedFrame {
        if forced_black {
            self.cancel_holds();
        }
        let mut base = self.render(now, policy);
        if let Some((from, start, end)) = &self.transition {
            if now >= *end {
                self.transition = None;
            } else {
                let blend = now.saturating_sub(*start) as f32 / (end - start) as f32;
                for (channel, previous) in base.channels.iter_mut().zip(&from.channels) {
                    channel.rgb = mix(previous.rgb, channel.rgb, blend);
                }
            }
        }
        let mut frame = self.frozen.clone().unwrap_or(base);
        let base = frame.clone();
        let white = self.white_active(now);
        if white {
            for channel in &mut frame.channels {
                channel.rgb = [1.0; 3];
            }
        } else {
            self.end_white();
        }
        for channel in &mut frame.channels {
            channel.rgb = channel.rgb.map(|v| v * self.master);
        }
        let mode = if forced_black {
            FrameMode::ForcedBlack
        } else {
            FrameMode::Standard
        };
        let result = self.governor.apply(now, policy, mode, frame);
        if !forced_black && !white && !result.general_limited && !result.red_limited {
            self.last_base = Some(base);
        }
        result
    }
}

fn beat_period(bpm: Option<f32>) -> f32 {
    (60_000.0
        / bpm
            .filter(|bpm| bpm.is_finite() && *bpm > 0.0)
            .unwrap_or(120.0))
    .clamp(20.0, 60_000.0)
}

/// Sample a 4/4 example at the output tick rate using the live scene and governor.
pub fn scene_score(
    outputs: &[OutputLamp],
    scene: Scene,
    palette: Palette,
    bpm: f32,
    policy: &SafetyPolicy,
) -> Vec<LightFrame> {
    let mut show = ShowEngine::new(outputs, scene, |_| palette.clone());
    let period = beat_period(Some(bpm));
    let mut beat = 0;
    (0..(period * 4.0).ceil() as u64)
        .step_by(20)
        .map(|now| {
            let due = (beat as f32 * period).round() as u64;
            if beat < 4 && due <= now {
                show.kick(due, period, 1.0, None, policy);
                beat += 1;
            }
            show.tick(now, policy, false).frame
        })
        .collect()
}

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn planned_intensities_and_decay_are_used_by_the_motion_profiles() {
        let planned = [
            (0.16, 0.42, 1400.0, 0.0, 4),
            (0.05, 1.00, 330.0, 0.0, 1),
            (0.05, 1.00, 300.0, 380.0, 1),
            (0.08, 0.95, 260.0, 80.0, 1),
            (0.03, 0.90, 420.0, 0.0, 1),
            (0.04, 1.00, 240.0, 0.0, 1),
            (0.12, 0.80, 1100.0, 260.0, 1),
            (0.35, 1.00, 380.0, 60.0, 1),
        ];
        for (scene, (min, max, decay, chase, period)) in Scene::ALL.into_iter().zip(planned) {
            let motion = scene.motion();
            assert_eq!(
                (
                    motion.min,
                    motion.max,
                    motion.decay_ms,
                    motion.chase_ms,
                    motion.period_beats
                ),
                (min, max, decay, chase, period)
            );
            if scene != Scene::Calm {
                let sample = pulse_envelope(18.0 + decay, 3000.0, motion.decay_ms, 0.60);
                assert!((sample - (-1.0_f32).exp()).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn full_half_beat_swaps_preserve_lamp_and_area_flash_metrics() {
        let raw = [
            [1.0, 0.0, 0.0],
            [0.02, 0.02, 0.25],
            [1.0, 0.22, 0.0],
            [0.0, 0.8, 0.6],
        ];
        let colors = full_colors(raw);
        let outputs = [OutputLamp {
            id: "test".into(),
            name: "Test lamp".into(),
            channels: vec![0],
            position: None,
        }];
        let lamp = &layout(&outputs)[0];
        let pulse = Pulse {
            start: 0,
            duration: 468.75,
            beat: 0,
            strength: 1.0,
            split_group: 0,
        };
        let (_, kick_slot) = sample(Scene::Full, lamp, 1, pulse, pulse, 233, 1.0);
        let (_, half_slot) = sample(Scene::Full, lamp, 1, pulse, pulse, 235, 1.0);
        assert_ne!(colors[kick_slot], colors[half_slot]);
        for level in [0.35, 0.70, 1.0] {
            for count in [1, 4, 10] {
                let area = |step: usize| {
                    let mut sum = [0.0; 3];
                    for rank in 0..count {
                        let rgb = colors[(step + 2 * rank) % 4].map(|v| v * level * 0.30);
                        assert!(!saturated_red(rgb));
                        assert!(
                            (luminance(rgb) - luminance(colors[0]) * level * 0.30).abs() < 1e-6
                        );
                        for (sum, v) in sum.iter_mut().zip(rgb) {
                            *sum += v / count as f32;
                        }
                    }
                    sum
                };
                for step in 0..4 {
                    let before = area(step);
                    let after = area(step + 1);
                    assert!(!saturated_red(before) && !saturated_red(after));
                    assert!((luminance(before) - luminance(after)).abs() < 1e-6);
                }
            }
        }
    }
}
