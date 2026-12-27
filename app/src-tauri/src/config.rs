//! Persistent app configuration (TOML in the Tauri app-config dir).

use std::path::PathBuf;
use std::sync::Mutex;

static LEGACY_WRITER: Mutex<()> = Mutex::new(());

pub(crate) fn replace_after_migration(
    path: &std::path::Path,
    original: &[u8],
    replacement: &[u8],
) -> std::io::Result<()> {
    let _writer = LEGACY_WRITER.lock().unwrap();
    hue_client::credentials::replace_legacy_settings(path, original, replacement)
}

use hue_client::PairedBridge;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    pub bridge: Option<PairedBridge>,
    pub entertainment_config_id: Option<String>,
    /// See `audio_capture::list_devices` ids; None = default loopback.
    pub audio_device: Option<String>,
    /// "host:port" OSC destination; None disables OSC output.
    pub osc_target: Option<String>,
    // Keep unrelated TOML intact when removing migrated bridge credentials.
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, toml::Value>,
}

pub fn config_path(app_config_dir: &std::path::Path) -> PathBuf {
    app_config_dir.join("config.toml")
}
