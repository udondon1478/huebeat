use super::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub native: bool,
    pub audio: bool,
    pub input_label: String,
    pub bridge: Option<String>,
    pub checked: bool,
    pub lamps: bool,
    pub positions: std::collections::BTreeMap<String, f32>,
    pub omitted: Vec<String>,
    pub strobe_allowed: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Preferences {
    #[serde(default)]
    pub setup: Progress,
    pub input: Input,
    pub target: Option<Target>,
    pub cap: u8,
    pub low: bool,
    #[serde(default)]
    pub cue: Cue,
    #[serde(default = "initial_style")]
    pub style: conductor::Style,
    pub ahead_ms: u64,
    pub noise_floor_db: Option<f32>,
    pub confirmed: bool,
    pub blackout: bool,
}
pub(super) fn initial_style() -> conductor::Style {
    conductor::Style {
        color: true,
        duck: true,
        looks: true,
    }
}
impl Preferences {
    pub fn load(dir: &Path, old: &PublicSettings) -> std::io::Result<Self> {
        let path = dir.join("performance.json");
        let mut p: Self = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self {
                setup: Default::default(),
                input: old.input.clone(),
                target: old.target.clone(),
                cap: 100,
                low: old.output.low_stimulation,
                cue: Cue::Beat,
                style: initial_style(),
                ahead_ms: 40,
                noise_floor_db: None,
                confirmed: false,
                blackout: false,
            },
            Err(e) => return Err(e),
        };
        if !p.setup.native && p.target != old.target {
            p.target = old.target.clone();
            p.confirmed = false;
            p.cap = 100;
        }
        if !(10..=100).contains(&p.cap) || p.ahead_ms > 500 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        if !p.setup.native {
            if let Some(Target::Hue { bridge_id, .. }) = &p.target {
                p.setup.bridge = Some(bridge_id.clone());
                p.setup.checked = true;
                p.setup.lamps = true;
                p.setup.audio = p.has_input();
            }
        }
        if dir.join("blackout.pending").exists() {
            p.blackout = true;
        }
        Ok(p)
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        crate::settings::write_atomic(&dir.join("performance.json"), &serde_json::to_vec(self)?)
    }
    pub fn ready(&self) -> bool {
        matches!(self.target, Some(Target::Hue { .. }))
            && self.setup.audio
            && self.setup.checked
            && self.setup.lamps
            && self.has_input()
    }
    pub fn next(&self) -> &'static str {
        if !self.setup.audio || !self.has_input() {
            "setup-sound"
        } else if self.setup.bridge.is_none() {
            "setup-find"
        } else if !self.ready() {
            "setup-noarea"
        } else if !self.confirmed {
            "setup-bright"
        } else {
            "setup-done"
        }
    }
    fn has_input(&self) -> bool {
        match &self.input {
            Input::Line {
                device_id,
                channels,
            } => device_id.is_some() && channels.is_some(),
            Input::Loopback { device_id, .. } => device_id.is_some(),
            Input::Synthetic { .. } => cfg!(any(test, feature = "isolated-desktop")),
        }
    }
}
