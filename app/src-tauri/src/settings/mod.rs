//! Offline public settings and migration from the legacy TOML file.

use crate::ipc::types::*;

pub fn defaults() -> SettingsState {
    serde_json::from_value(serde_json::json!({
        "revision": 0, "saved_revision": 0, "dirty": false,
        "settings": {
            "schema_version": 1, "input": {"kind": "line", "device_id": null, "channels": null},
            "target": null,
            "analyzer": {
                "sensitivity": [0.5, 0.5, 0.5, 0.5], "min_interval_ms": [0, 0, 0, 0],
                "low_only": false, "threshold_mode": "auto", "manual_threshold": [0.5, 0.5, 0.5, 0.5],
                "silence_dbfs": -60, "silence_free_ms": 8000, "hold_bars": 32, "latency_offset_ms": 0
            },
            "output": {
                "brightness_limit": 0.3, "low_stimulation": false, "general_flashes_per_second": 3,
                "red_flashes_per_second": 3, "allow_strobe": false, "strobe_flashes_per_second": 4,
                "strobe_max_hold_ms": 5000, "white_max_hold_ms": 5000, "reconnect_window_ms": 30000,
                "recovery_fade_ms": 1000
            },
            "layout": {"lamps": []}, "show": {
                "initial_scene_id": "quiet", "scene_pad_ids": effects::Scene::ALL.map(effects::Scene::id), "color_pad_ids": [],
                "initial_color": {"kind": "scene"}, "scenes": crate::adapters::show::scenes(), "palettes": crate::adapters::show::palettes(), "auto_sections": false
            },
            "keyboard": [], "midi": [], "osc": {"target": null}, "ui": {"reduce_motion": false, "master_side": "right"}
        }
    })).expect("valid mock defaults")
}

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::session::fault;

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

    pub fn update(&mut self, args: UpdateSettingsArgs) -> Result<SettingsState, Fault> {
        if args.expected_rev != self.state.revision {
            return Err(fault(
                FaultCode::StaleRevision,
                FaultSource::Settings,
                "Settings have changed",
            ));
        }

        let mut merged = serde_json::to_value(&self.state.settings).expect("serializable settings");
        let mut patch = serde_json::to_value(args.patch).expect("serializable patch");
        if let Some(ui) = patch.as_object_mut().unwrap().remove("ui") {
            merged["ui"]
                .as_object_mut()
                .unwrap()
                .extend(ui.as_object().unwrap().clone());
        }
        merged
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let settings = serde_json::from_value(merged).expect("typed settings patch");
        if self.state.settings != settings {
            self.state.settings = settings;
            self.state.revision = (self.state.revision.as_u64().unwrap() + 1).into();
            self.state.dirty = true;
        }
        if args.persist {
            if let Some(fault) = &self.load_fault {
                return Err(fault.clone());
            }
            let mut saved = self.state.clone();
            saved.saved_revision = saved.revision.clone();
            saved.dirty = false;
            let data = serde_json::to_vec_pretty(&saved).expect("serializable settings");
            if write_atomic(&self.path, &data).is_err() {
                let mut failure = fault(
                    FaultCode::SaveFailed,
                    FaultSource::Settings,
                    "Unable to save settings",
                );
                failure.retryable = true;
                return Err(failure);
            }
            self.state = saved;
        }
        Ok(self.state())
    }
}

fn load(path: &Path, dir: &Path) -> io::Result<SettingsState> {
    match fs::read(path) {
        Ok(bytes) => {
            let mut state: SettingsState =
                serde_json::from_slice(&bytes).map_err(io::Error::other)?;
            let mut patch = serde_json::to_value(&state.settings).map_err(io::Error::other)?;
            patch.as_object_mut().unwrap().remove("schema_version");
            let valid = crate::ipc::commands::validate_settings(&serde_json::json!({
                "expected_rev": state.revision, "patch": patch, "persist": false
            }));
            if !valid
                || state.revision.as_u64().is_none()
                || state.revision != state.saved_revision
                || state.dirty
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid saved settings",
                ));
            }
            let original = state.settings.show.clone();
            let show = &mut state.settings.show;
            show.initial_scene_id =
                crate::adapters::show::canonical_scene_id(&show.initial_scene_id).into();
            for id in &mut show.scene_pad_ids {
                *id = crate::adapters::show::canonical_scene_id(id).into();
            }
            let builtins = crate::adapters::show::scenes();
            for scene in &mut show.scenes {
                if scene.builtin {
                    if let Some(builtin) = builtins.iter().find(|entry| {
                        entry.id == crate::adapters::show::canonical_scene_id(&scene.id)
                    }) {
                        scene.id.clone_from(&builtin.id);
                        scene.name.clone_from(&builtin.name);
                        if builtin.chase_ms.is_none() {
                            scene.period_beats.clone_from(&builtin.period_beats);
                            scene.chase_ms = None;
                        }
                    }
                }
            }
            state.dirty = state.settings.show != original;
            Ok(state)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut state = match fs::read_to_string(crate::config::config_path(dir)) {
                Ok(text) => migrate(&text)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => defaults(),
                Err(error) => return Err(error),
            };
            match palette::PaletteStore::load(&crate::config::palettes_path(dir)) {
                Ok(palettes) => import_palettes(&mut state, palettes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(io::Error::other("legacy palettes are unreadable")),
            }
            Ok(state)
        }
        Err(error) => Err(error),
    }
}

fn migrate(text: &str) -> io::Result<SettingsState> {
    let legacy: crate::config::AppConfig = toml::from_str(text).map_err(io::Error::other)?;
    let mut state = defaults();
    if legacy.audio_device.is_some() {
        state.settings.input = Input::Loopback {
            device_id: legacy.audio_device,
            channels: None,
        };
    }
    state.settings.osc.target = legacy.osc_target;
    if let Some(genre) = legacy
        .palette_override
        .and_then(|id| core_types::Genre::from_id(&id))
    {
        state.settings.show.initial_color = ColorChoice::Fixed {
            palette_id: genre.as_str().into(),
        };
    }
    let numbers = |items: [f32; 4]| {
        items.map(|item| serde_json::Number::from_f64(f64::from(item)).unwrap_or_else(|| 0.into()))
    };
    state.settings.analyzer.low_only = legacy.analyzer.low_only;
    state.settings.analyzer.sensitivity = numbers(legacy.analyzer.sensitivity);
    state.settings.analyzer.min_interval_ms = numbers(legacy.analyzer.min_interval_ms);
    state.settings.analyzer.manual_threshold = numbers(legacy.analyzer.manual_threshold);
    state.settings.analyzer.threshold_mode = serde_json::from_value(
        serde_json::to_value(legacy.analyzer.threshold_mode).map_err(io::Error::other)?,
    )
    .map_err(io::Error::other)?;
    // Bridge credentials and pairing remain in the legacy file until the Hue migration is wired.
    state.dirty = true;
    Ok(state)
}

fn import_palettes(state: &mut SettingsState, store: palette::PaletteStore) {
    let convert = |id: Id, palette: core_types::Palette| {
        (!palette.colors.is_empty()).then(|| Palette {
            id,
            name: palette.name.clone(),
            colors: std::array::from_fn(|index| {
                let color = palette.slot(index);
                [color.r.into(), color.g.into(), color.b.into()]
            }),
        })
    };
    for (genre, palette) in store.genre_map {
        if let Some(entry) = state
            .settings
            .show
            .palettes
            .iter_mut()
            .find(|entry| entry.id == genre.as_str())
        {
            if let Some(migrated) = convert(entry.id.clone(), palette) {
                *entry = migrated;
            }
        }
    }
    state.settings.show.palettes.extend(
        store
            .custom
            .into_iter()
            .enumerate()
            .filter_map(|(index, palette)| {
                convert(format!("legacy-palette-{}", index + 1), palette)
            }),
    );
    state.dirty = true;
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

pub fn safety_policy(output: &OutputSettings) -> core_types::SafetyPolicy {
    core_types::SafetyPolicy {
        brightness_limit: output.brightness_limit.as_f64().unwrap().clamp(0.0, 1.0) as f32,
        low_stimulation: output.low_stimulation,
        general_flashes_per_second: output.general_flashes_per_second.as_f64().unwrap().min(3.0)
            as u8,
        red_flashes_per_second: output.red_flashes_per_second.as_f64().unwrap().min(3.0) as u8,
        allow_strobe: output.allow_strobe,
        strobe_flashes_per_second: output.strobe_flashes_per_second.as_f64().unwrap().min(4.0)
            as u8,
        strobe_max_hold_ms: output.strobe_max_hold_ms.as_f64().unwrap().min(5_000.0) as u64,
    }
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
        let update = serde_json::from_value(serde_json::json!({
            "expected_rev": 0, "patch": {"ui": {"reduce_motion": true}}, "persist": true
        }))
        .unwrap();
        assert_eq!(
            store.update(update).unwrap_err().code,
            FaultCode::SettingsCorrupt
        );
        assert_eq!(fs::read(&path).unwrap(), b"{invalid");
        fs::remove_file(&path).unwrap();

        let mut store = Store::open(&dir);
        for (revision, flag) in [(0, true), (1, false)] {
            let ui = if revision == 0 {
                serde_json::json!({"reduce_motion": flag, "master_side": "left"})
            } else {
                serde_json::json!({"reduce_motion": flag})
            };
            let update = serde_json::from_value(serde_json::json!({
                "expected_rev": revision,
                "patch": {"ui": ui, "input": {"kind":"line", "device_id":"fixture", "channels":[2,3]}},
                "persist": true
            }))
            .unwrap();
            let saved = store.update(update).unwrap();
            assert_eq!(saved, Store::open(&dir).state());
            assert!(!saved.dirty);
            assert_eq!(saved.settings.ui.reduce_motion, flag);
            assert_eq!(
                saved.settings.ui.master_side,
                Some(PublicSettingsUiMasterSide::Left)
            );
            assert_eq!(
                saved.settings.input,
                Input::Line {
                    device_id: Some("fixture".into()),
                    channels: Some([2.into(), 3.into()]),
                }
            );
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
