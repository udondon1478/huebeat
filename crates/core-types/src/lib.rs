//! Shared audio and lighting contracts.

mod ports;
pub use ports::*;
pub mod sim;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Duck {
    Off = 0,
    Bulb = 1,
    #[default]
    Ribbon = 2,
    Both = 3,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: false,
            duck: Duck::Off,
            looks: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    #[serde(default = "enabled")]
    pub color: bool,
    #[serde(default)]
    pub duck: Duck,
    #[serde(default = "enabled")]
    pub looks: bool,
}
fn enabled() -> bool {
    true
}
impl std::fmt::Display for Style {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "s{}{}{}",
            self.color as u8, self.duck as u8, self.looks as u8
        )
    }
}

/// Preferred timing source for lighting cues.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cue {
    #[default]
    Beat,
    Sound,
}

/// Frequency band for multi-band beat detection (Sound2Light style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    /// Kick / bass, default 20-150 Hz
    Low,
    /// Snare body / toms, default 150-800 Hz
    LowMid,
    /// Claps / vocals / synth stabs, default 800-4000 Hz
    HighMid,
    /// Hi-hats / cymbals / air, default 4000-16000 Hz
    High,
}

impl Band {
    pub const ALL: [Band; 4] = [Band::Low, Band::LowMid, Band::HighMid, Band::High];

    pub fn index(self) -> usize {
        match self {
            Band::Low => 0,
            Band::LowMid => 1,
            Band::HighMid => 2,
            Band::High => 3,
        }
    }
}

/// sRGB color, 0..255.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim_start_matches('#');
        if hex.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(hex, 16).ok()?;
        Some(Self::new((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Linear interpolation in RGB space, t in 0..1.
    pub fn lerp(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Color::new(l(self.r, other.r), l(self.g, other.g), l(self.b, other.b))
    }

    pub fn scaled(self, factor: f32) -> Color {
        let f = factor.clamp(0.0, 1.0);
        Color::new(
            (self.r as f32 * f) as u8,
            (self.g as f32 * f) as u8,
            (self.b as f32 * f) as u8,
        )
    }
}

/// A named color palette; slot order matters (bands map to slots).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Palette {
    pub name: String,
    pub colors: Vec<Color>,
}

impl Palette {
    /// Color for a palette slot, wrapping if the palette has fewer slots.
    pub fn slot(&self, i: usize) -> Color {
        if self.colors.is_empty() {
            Color::new(255, 255, 255)
        } else {
            self.colors[i % self.colors.len()]
        }
    }
}

/// One 50 Hz frame of light output: RGB per entertainment channel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LegacyLightFrame {
    /// (channel_id, color) pairs; channel ids come from the Hue
    /// entertainment configuration.
    pub channels: Vec<(u8, Color)>,
}
