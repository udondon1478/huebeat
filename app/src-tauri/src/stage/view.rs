use super::*;
#[derive(Default, Clone, Serialize)]
pub struct AppView {
    pub revision: u64,
    pub screen: &'static str,
    pub setup: SetupView,
    pub play: Option<PlayView>,
    pub trouble: Option<&'static str>,
    pub pending: usize,
    pub restored: bool,
    pub blackout: bool,
    pub failed_lamps: Vec<RestorePendingItem>,
    pub blackout_at_start: bool,
    pub shortcut_enabled: bool,
}
#[derive(Default, Clone, Serialize)]
pub struct SetupView {
    pub complete: [bool; 4],
    pub discoveries: Vec<Discovery>,
    pub selected_bridge: Option<Bridge>,
    pub trust: Option<Trust>,
    pub problem: Option<BridgeProblem>,
    pub devices: Vec<Device>,
    pub meters: Vec<f32>,
    pub input: Option<Input>,
    pub signal_ms: u64,
    pub noise_floor_db: Option<f32>,
    pub measuring_ms: Option<u64>,
    pub bridges: Vec<BridgeStatus>,
    pub pairing_seconds: u16,
    pub paired: bool,
    pub areas: Vec<Area>,
    pub target: Option<Target>,
    pub lamps: Vec<Lamp>,
    pub identifying: Option<String>,
    pub confirmed_lamps: Vec<String>,
    pub omitted: Vec<String>,
    pub cap: u8,
    pub low: bool,
    pub ahead_ms: u64,
    pub confirmed: bool,
    pub strobe_allowed: bool,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum BridgeProblem {
    Unreachable,
    ButtonNotPressed,
    KeyRejected,
    CertificateChanged,
    Unsupported(u16),
    NoArea,
    AreaGone,
    LampUnmapped,
    AreaBusy,
    StreamFailed(String),
}
#[derive(Clone, Serialize)]
pub struct SentLight {
    pub end_ms: u64,
    pub flow: &'static str,
    pub at_ms: u64,
    pub rgb: Vec<[f64; 3]>,
}
#[derive(Default, Clone, Serialize)]
pub struct PlayView {
    pub brightness: u8,
    pub hand: bool,
    pub strobe_held: bool,
    pub strobe_cooldown_ms: u64,
    pub connected_since_ms: Option<u64>,
    pub started_ms: u64,
    pub confidence: f32,
    pub anchor_ms: Option<f64>,
    pub flow: &'static str,
    pub look: String,
    pub palette: String,
    pub w: f64,
    pub beat: Option<f64>,
    pub downbeat: Option<u8>,
    pub period_ms: Option<f64>,
    pub remaining_s: f64,
    pub keep: bool,
    pub strength: f32,
    pub master: f64,
    pub sent: Vec<[f64; 3]>,
    pub ahead: Vec<Vec<[f64; 3]>>,
    pub at_ms: u64,
    pub reconnect_ms: Option<u64>,
    pub signal: bool,
    pub held: bool,
    pub streaming: bool,
}
