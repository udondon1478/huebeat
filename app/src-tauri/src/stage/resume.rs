use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub struct Preferences {
    pub input: Input,
    pub target: Option<Target>,
    pub cap: u8,
    pub low: bool,
    pub ahead_ms: u64,
    pub noise_floor_db: Option<f32>,
    pub confirmed: bool,
    pub blackout: bool,
}
impl Preferences {
    pub fn load(dir: &Path, old: &PublicSettings) -> std::io::Result<Self> {
        let path = dir.join("performance.json");
        let mut p: Self = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self {
                input: old.input.clone(),
                target: old.target.clone(),
                cap: 100,
                low: old.output.low_stimulation,
                ahead_ms: 40,
                noise_floor_db: None,
                confirmed: false,
                blackout: false,
            },
            Err(e) => return Err(e),
        };
        if p.target != old.target {
            p.target = old.target.clone();
            p.confirmed = false;
            p.cap = 100;
        }
        if !(10..=100).contains(&p.cap) || p.ahead_ms > 500 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok(p)
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        crate::settings::write_atomic(&dir.join("performance.json"), &serde_json::to_vec(self)?)
    }
    pub fn ready(&self) -> bool {
        matches!(self.target, Some(Target::Hue { .. }))
            && match &self.input {
                Input::Line {
                    device_id,
                    channels,
                } => device_id.is_some() && channels.is_some(),
                Input::Loopback { device_id, .. } => device_id.is_some(),
                Input::Synthetic { .. } => cfg!(any(test, feature = "isolated-desktop")),
            }
    }
}
