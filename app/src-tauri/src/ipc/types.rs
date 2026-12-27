use serde::{Deserialize, Serialize};

pub type Id = String;

pub type Position = [serde_json::Number; 3];

pub type ChannelPair = [serde_json::Number; 2];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Input {
    #[serde(rename = "synthetic")]
    Synthetic { fixture: Id },
    #[serde(rename = "loopback")]
    Loopback {
        #[serde(deserialize_with = "super::required_nullable")]
        device_id: Option<Id>,
        #[serde(deserialize_with = "super::required_nullable")]
        channels: Option<ChannelPair>,
    },
    #[serde(rename = "line")]
    Line {
        #[serde(deserialize_with = "super::required_nullable")]
        device_id: Option<Id>,
        #[serde(deserialize_with = "super::required_nullable")]
        channels: Option<ChannelPair>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeviceKind {
    #[serde(rename = "loopback")]
    Loopback,
    #[serde(rename = "line")]
    Line,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceChannelsItem {
    pub index: serde_json::Number,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: Id,
    pub label: String,
    pub kind: DeviceKind,
    pub is_default: bool,
    pub channels: Vec<DeviceChannelsItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Target {
    #[serde(rename = "sim")]
    Sim,
    #[serde(rename = "hue")]
    Hue { bridge_id: Id, area_id: Id },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discovery {
    pub ip: String,
    pub label: String,
    #[serde(deserialize_with = "super::required_nullable")]
    pub id: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bridge {
    pub id: Id,
    pub ip: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BridgeHealth {
    #[serde(rename = "legacy")]
    Legacy,
    #[serde(rename = "unchecked")]
    Unchecked,
    #[serde(rename = "checking")]
    Checking,
    #[serde(rename = "reachable")]
    Reachable,
    #[serde(rename = "unreachable")]
    Unreachable,
    #[serde(rename = "trust_changed")]
    TrustChanged,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeStatus {
    pub bridge: Bridge,
    pub health: BridgeHealth,
    #[serde(deserialize_with = "super::required_nullable")]
    pub checked_at_ms: Option<serde_json::Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trust {
    pub probe_id: Id,
    pub ip: String,
    pub fingerprint_sha256: String,
    pub expires_at_ms: serde_json::Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lamp {
    pub id: Id,
    pub name: String,
    #[serde(deserialize_with = "super::required_nullable")]
    pub archetype: Option<String>,
    pub channels: Vec<serde_json::Number>,
    #[serde(deserialize_with = "super::required_nullable")]
    pub bridge_position: Option<Position>,
    #[serde(deserialize_with = "super::required_nullable")]
    pub position: Option<Position>,
    #[serde(deserialize_with = "super::required_nullable")]
    pub role: Option<Id>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AreaAvailability {
    #[serde(rename = "available")]
    Available,
    #[serde(rename = "busy")]
    Busy,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub id: Id,
    pub name: String,
    pub availability: AreaAvailability,
    pub lamps: Vec<Lamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShortcutActionAction {
    #[serde(rename = "blackout")]
    Blackout,
    #[serde(rename = "stop")]
    Stop,
    #[serde(rename = "fire_next")]
    FireNext,
    #[serde(rename = "cancel_cue")]
    CancelCue,
    #[serde(rename = "freeze")]
    Freeze,
    #[serde(rename = "tap")]
    Tap,
    #[serde(rename = "mark_downbeat")]
    MarkDownbeat,
    #[serde(rename = "master")]
    Master,
    #[serde(rename = "white")]
    White,
    #[serde(rename = "strobe")]
    Strobe,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum ShortcutActionPad {
    #[serde(rename = "scene_pad")]
    ScenePad { slot: serde_json::Number },
    #[serde(rename = "color_pad")]
    ColorPad { slot: serde_json::Number },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ShortcutAction {
    Action(ShortcutActionAction),
    Pad(ShortcutActionPad),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum KeyboardBindingScope {
    #[serde(rename = "window")]
    Window,
    #[serde(rename = "global")]
    Global,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyboardBinding {
    pub action: ShortcutAction,
    pub chord: String,
    pub scope: KeyboardBindingScope,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSettings {
    pub brightness_limit: serde_json::Number,
    pub low_stimulation: bool,
    pub general_flashes_per_second: serde_json::Number,
    pub red_flashes_per_second: serde_json::Number,
    pub allow_strobe: bool,
    pub strobe_flashes_per_second: serde_json::Number,
    pub strobe_max_hold_ms: serde_json::Number,
    pub white_max_hold_ms: serde_json::Number,
    pub reconnect_window_ms: serde_json::Number,
    pub recovery_fade_ms: serde_json::Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicSettingsOsc {
    #[serde(deserialize_with = "super::required_nullable")]
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublicSettings {
    pub schema_version: super::Constant<1>,
    pub input: Input,
    #[serde(deserialize_with = "super::required_nullable")]
    pub target: Option<Target>,
    pub output: OutputSettings,
    pub keyboard: Vec<KeyboardBinding>,
    pub osc: PublicSettingsOsc,
    #[serde(flatten)]
    pub other: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsState {
    pub revision: serde_json::Number,
    pub saved_revision: serde_json::Number,
    pub dirty: bool,
    pub settings: PublicSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FaultCode {
    #[serde(rename = "invalid_argument")]
    InvalidArgument,
    #[serde(rename = "busy")]
    Busy,
    #[serde(rename = "stale_session")]
    StaleSession,
    #[serde(rename = "stale_revision")]
    StaleRevision,
    #[serde(rename = "input_lost")]
    InputLost,
    #[serde(rename = "bridge_unavailable")]
    BridgeUnavailable,
    #[serde(rename = "area_missing")]
    AreaMissing,
    #[serde(rename = "area_busy")]
    AreaBusy,
    #[serde(rename = "authentication")]
    Authentication,
    #[serde(rename = "link_button")]
    LinkButton,
    #[serde(rename = "trust_required")]
    TrustRequired,
    #[serde(rename = "trust_changed")]
    TrustChanged,
    #[serde(rename = "stream_failed")]
    StreamFailed,
    #[serde(rename = "restore_pending")]
    RestorePending,
    #[serde(rename = "save_failed")]
    SaveFailed,
    #[serde(rename = "settings_corrupt")]
    SettingsCorrupt,
    #[serde(rename = "shortcut_conflict")]
    ShortcutConflict,
    #[serde(rename = "scene_failed")]
    SceneFailed,
    #[serde(rename = "preview_failed")]
    PreviewFailed,
    #[serde(rename = "unsupported")]
    Unsupported,
    #[serde(rename = "transport")]
    Transport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FaultSource {
    #[serde(rename = "input")]
    Input,
    #[serde(rename = "hue")]
    Hue,
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "settings")]
    Settings,
    #[serde(rename = "scene")]
    Scene,
    #[serde(rename = "control")]
    Control,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fault {
    pub code: FaultCode,
    pub source: FaultSource,
    pub retryable: bool,
    pub message: String,
    pub lamp_ids: Vec<Id>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RestoreTargetKind {
    #[serde(rename = "hue")]
    Hue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreTarget {
    pub kind: RestoreTargetKind,
    pub bridge_id: Id,
    pub area_id: Id,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestorePendingItem {
    pub lamp_id: Id,
    pub name: String,
    #[serde(deserialize_with = "super::required_nullable")]
    pub fault: Option<Fault>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restore {
    pub id: Id,
    pub target: RestoreTarget,
    pub pending: Vec<RestorePendingItem>,
}
