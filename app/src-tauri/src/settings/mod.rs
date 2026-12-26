//! Offline public settings and migration from the legacy TOML file.

use crate::ipc::types::*;

pub fn defaults() -> SettingsState {
    serde_json::from_value(serde_json::json!({
        "revision": 0, "saved_revision": 0, "dirty": false,
        "settings": {
            "schema_version": 1, "input": {"kind": "line", "device_id": null, "channels": null},
            "target": null,
            "output": {
                "brightness_limit": 0.3, "low_stimulation": false, "general_flashes_per_second": 3,
                "red_flashes_per_second": 3, "allow_strobe": false, "strobe_flashes_per_second": 4,
                "strobe_max_hold_ms": 5000, "white_max_hold_ms": 5000, "reconnect_window_ms": 30000,
                "recovery_fade_ms": 1000
            },
            "keyboard": [], "midi": [], "osc": {"target": null}, "ui": {"reduce_motion": false, "master_side": "right"}
        }
    })).expect("valid built-in settings")
}

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::adapters::fault;

pub struct Store {
    path: PathBuf,
    state: SettingsState,
    load_fault: Option<Fault>,
}

impl Store {
    pub fn open(dir: &Path) -> Self {
        let path = dir.join("settings-v1.json");
        let (state, load_fault) = match load(&path, dir) {
            Ok(state) => (state, None),
            Err(_) => (
                defaults(),
                Some(fault(
                    FaultCode::SettingsCorrupt,
                    FaultSource::Settings,
                    "Settings cannot be read. The existing file has been preserved.",
                )),
            ),
        };
        Self {
            path,
            state,
            load_fault,
        }
    }

    pub fn state(&self) -> SettingsState {
        self.state.clone()
    }

    pub fn load_fault(&self) -> Option<Fault> {
        self.load_fault.clone()
    }

    pub fn save_keyboard(&mut self, keyboard: &[KeyboardBinding]) -> io::Result<()> {
        if self.load_fault.is_some() {
            return Err(io::Error::other("Unreadable legacy settings"));
        }
        let mut saved = self.state();
        saved.settings.keyboard = keyboard.to_vec();
        let next = saved
            .revision
            .as_u64()
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| io::Error::other("Invalid revision"))?;
        saved.revision = next.into();
        saved.saved_revision = next.into();
        saved.dirty = false;
        write_atomic(&self.path, &serde_json::to_vec_pretty(&saved)?)?;
        self.state = saved;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn archive_corrupt(path: &Path) -> io::Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let archive = path.with_extension(format!("corrupt-{}-{timestamp}", std::process::id()));
    fs::rename(path, archive)
}

fn load(path: &Path, dir: &Path) -> io::Result<SettingsState> {
    match fs::read(path) {
        Ok(bytes) => {
            let state: SettingsState = serde_json::from_slice(&bytes)?;
            let channels = match &state.settings.input {
                Input::Line { channels, .. } | Input::Loopback { channels, .. } => {
                    channels.as_ref()
                }
                Input::Synthetic { .. } => None,
            };
            if channels.is_some_and(|c| {
                c.iter()
                    .any(|v| v.as_u64().is_none_or(|i| i > u16::MAX.into()))
            }) || state.revision.as_u64().is_none()
                || state.revision != state.saved_revision
                || state.dirty
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid saved settings",
                ));
            }
            Ok(state)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match fs::read_to_string(crate::config::config_path(dir)) {
                Ok(text) => migrate(&text),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(defaults()),
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

fn migrate(text: &str) -> io::Result<SettingsState> {
    migrate_with_devices(text, audio_capture::list_devices)
}

fn migrate_with_devices(
    text: &str,
    devices: impl FnOnce() -> Vec<audio_capture::AudioDeviceInfo>,
) -> io::Result<SettingsState> {
    let legacy: crate::config::AppConfig = toml::from_str(text).map_err(io::Error::other)?;
    let mut state = defaults();
    if let Some(selector) = legacy.audio_device {
        if let Some(name) = selector.strip_prefix("input:") {
            let mut matches = devices().into_iter().filter(|device| {
                device.kind == audio_capture::DeviceKind::Input
                    && (device.id == selector || device.name == name)
            });
            if let (Some(device), None) = (matches.next(), matches.next()) {
                let channels = match device.channels {
                    0 => None,
                    1 => Some([0.into(), 0.into()]),
                    2 => Some([0.into(), 1.into()]),
                    _ => None,
                };
                state.settings.input = Input::Line {
                    device_id: Some(device.id),
                    channels,
                };
            }
        } else {
            state.settings.input = Input::Loopback {
                device_id: Some(selector),
                channels: None,
            };
        }
    }
    state.settings.osc.target = legacy.osc_target;
    state.dirty = true;
    Ok(state)
}

pub(crate) fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().expect("settings file has a parent");
    fs::create_dir_all(dir)?;
    let temporary = dir.join(format!(
        ".huebeat-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = file.write_all(contents).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_public_fields_and_preserves_corrupt_files() {
        let migrated = migrate("audio_device = 'fixture'\nosc_target = '127.0.0.1:9000'").unwrap();
        assert!(migrated.dirty);
        assert_eq!(
            migrated.settings.osc.target.as_deref(),
            Some("127.0.0.1:9000")
        );
        assert!(!migrated.settings.output.allow_strobe);
        assert!(migrated.settings.keyboard.is_empty());
        assert!(
            matches!(migrated.settings.input, Input::Loopback { device_id: Some(id), .. } if id == "fixture")
        );

        let dir = std::env::temp_dir().join(format!("huebeat-c1-settings-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("settings-v1.json");
        fs::write(&path, b"{invalid").unwrap();
        let mut store = Store::open(&dir);
        assert_eq!(store.load_fault().unwrap().code, FaultCode::SettingsCorrupt);
        assert!(store.save_keyboard(&[]).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{invalid");
        let mut value = serde_json::to_value(defaults()).unwrap();
        value["settings"]["show"] = serde_json::json!({"custom": true});
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let mut store = Store::open(&dir);
        let keyboard = KeyboardBinding {
            scope: KeyboardBindingScope::Global,
            chord: "Ctrl+Shift+B".into(),
            action: ShortcutAction::Action(ShortcutActionAction::Blackout),
        };
        store.save_keyboard(&[keyboard.clone()]).unwrap();
        assert_eq!(Store::open(&dir).state().settings.keyboard, vec![keyboard]);
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["settings"]["show"], value["settings"]["show"]);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn legacy_line_input_requires_one_exact_matching_device() {
        let input = |id: &str| audio_capture::AudioDeviceInfo {
            id: id.into(),
            name: "Mixer".into(),
            kind: audio_capture::DeviceKind::Input,
            is_default: false,
            channels: 2,
        };
        let migrate = |devices| {
            migrate_with_devices("audio_device = 'input:Mixer'", || devices)
                .unwrap()
                .settings
                .input
        };
        assert_eq!(
            migrate(vec![input("input:id:fixture")]),
            Input::Line {
                device_id: Some("input:id:fixture".into()),
                channels: Some([0.into(), 1.into()]),
            }
        );
        assert_eq!(
            migrate(vec![input("input:id:fixture"), input("input:id:other")]),
            defaults().settings.input
        );
        assert_eq!(migrate(Vec::new()), defaults().settings.input);
    }
}
