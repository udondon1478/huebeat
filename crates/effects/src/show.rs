use crate::governor::{spacing_ms, OutputGovernor};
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
            Genre::Hardcore,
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
}

fn envelope(phase: f32, delay: f32, attack: f32, decay: f32) -> f32 {
    let age = phase - delay;
    if age < 0.0 {
        0.0
    } else if age < attack {
        age / attack
    } else {
        (1.0 - (age - attack) / decay).max(0.0)
    }
}

fn sample(
    scene: Scene,
    lamp: &Lamp,
    count: usize,
    pulse: Pulse,
    now: u64,
    contrast: f32,
) -> (f32, usize) {
    let phase = now.saturating_sub(pulse.start) as f32 / pulse.duration;
    let h = lamp.height;
    let x = lamp.horizontal;
    let beat = pulse.beat % 4;
    let upper = usize::from(h >= count.div_ceil(2));
    let sparse_width = count.div_ceil(4);
    let sparse_start = beat * sparse_width % count;
    let (floor, level, delay, attack, decay, slot) = match scene {
        Scene::Calm => (0.20, 0.33, 0.0, 0.35, 0.62, 1),
        Scene::FloorKick => (
            0.04,
            if h < count.div_ceil(3) { 0.96 } else { 0.08 },
            0.0,
            0.03,
            0.53,
            0,
        ),
        Scene::Sweep => (0.06, 0.88, x * 0.36, 0.10, 0.51, 0),
        Scene::Split => (
            0.07,
            if upper == beat % 2 || count == 1 {
                0.91
            } else {
                0.27
            },
            upper as f32 * 0.10,
            0.07,
            0.48,
            2 + upper,
        ),
        Scene::Sparse => (
            0.02,
            if (h + count - sparse_start) % count < sparse_width {
                0.93
            } else {
                0.03
            },
            0.0,
            0.06,
            0.20,
            1,
        ),
        Scene::Unison => (0.04, 0.94, 0.0, 0.03, 0.29, 2),
        Scene::Afterglow => (0.12, 0.70, (1.0 - x) * 0.21, 0.15, 0.61, 1),
        Scene::Full => (
            0.46,
            if beat == 0 { 0.54 } else { 0.41 },
            x * 0.07,
            0.12,
            0.73,
            h % 4,
        ),
    };
    (
        floor + f32::min(level, contrast) * pulse.strength * envelope(phase, delay, attack, decay),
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
    last_kick: Option<u64>,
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
            last_kick: None,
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

    fn kick(&mut self, time: u64, period: f32, strength: f32, policy: &SafetyPolicy) {
        if self.last_kick.is_some_and(|last| time <= last) {
            return;
        }
        self.last_kick = Some(time);
        let beat = self.beat;
        self.beat = self.beat.wrapping_add(1);
        if spacing_ms(policy).is_some_and(|spacing| {
            let interval = if period < spacing {
                (spacing / period).ceil() * period
            } else {
                spacing
            };
            self.pulse
                .is_none_or(|last| time.saturating_sub(last.start) >= interval.floor() as u64)
        }) {
            self.pulse = Some(Pulse {
                start: time,
                duration: period,
                beat,
                strength,
            });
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
                        && self.last_kick.is_none_or(|last| beat > last)
                    {
                        self.beat -= self.beat % 4;
                    }
                    self.kick(beat, period, 1.0, policy);
                }
            }
        } else {
            for hit in update.band_hits.iter().filter(|hit| hit.band == Band::Low) {
                if hit.timestamp_ms <= now && hit.strength.is_finite() {
                    self.kick(
                        hit.timestamp_ms,
                        period,
                        hit.strength.clamp(0.3, 1.0),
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
        let colors: [LinearRgb; 4] = std::array::from_fn(|i| linear(palette.slot(i)));
        let pulse = self.pulse.unwrap_or(Pulse {
            start: 0,
            duration: 500.0,
            beat: 0,
            strength: 0.0,
        });
        // Near the flash budget, use visible sub-threshold pulses. A sudden
        // blackout can close a flash earlier than its natural decay would.
        let contrast = if spacing_ms(policy)
            .is_some_and(|spacing| pulse.duration >= spacing && pulse.duration < spacing * 1.2)
        {
            0.098 / policy.brightness_limit.max(0.098)
        } else {
            1.0
        };
        let mut channels = Vec::new();
        for lamp in &self.lamps {
            let (level, slot) = sample(self.scene, lamp, self.lamps.len(), pulse, now, contrast);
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
        let base = self.scene_frame(now, policy);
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

    /// Render before the application applies its session fade and output governor.
    pub fn render_for_output(&mut self, now: u64, policy: &SafetyPolicy) -> LightFrame {
        let frame = self.scene_frame(now, policy);
        self.last_base = Some(frame.clone());
        frame
    }

    fn scene_frame(&mut self, now: u64, policy: &SafetyPolicy) -> LightFrame {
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
        base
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
                show.kick(due, period, 1.0, policy);
                beat += 1;
            }
            show.tick(now, policy, false).frame
        })
        .collect()
}
