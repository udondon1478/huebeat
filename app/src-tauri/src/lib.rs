mod adapters;
mod config;
mod engine;
#[allow(dead_code)]
mod ipc;
mod platform;
mod session;
mod settings;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use config::AppConfig;
use core_types::{Color, Palette};
use effects::Panic;
use hue_client::{DiscoveredBridge, EntertainmentConfig, PairedBridge};
use palette::PaletteStore;
use serde::Serialize;
use tauri::{Manager, State};

struct AppState {
    config_dir: std::path::PathBuf,
    config: Mutex<AppConfig>,
    palettes: Arc<Mutex<PaletteStore>>,
    engine: Mutex<Option<engine::RunningEngine>>,
}

impl AppState {
    fn save_config(&self) {
        let cfg = self.config.lock().unwrap().clone();
        if let Err(e) = config::save(&self.config_dir, &cfg) {
            tracing::error!("config save failed: {e}");
        }
    }

    fn save_palettes(&self) {
        let path = config::palettes_path(&self.config_dir);
        if let Err(e) = self.palettes.lock().unwrap().save(&path) {
            tracing::error!("palette save failed: {e}");
        }
    }
}

#[tauri::command]
fn list_audio_devices() -> Vec<audio_capture::AudioDeviceInfo> {
    audio_capture::list_devices()
}

#[tauri::command]
async fn discover_bridges() -> Result<Vec<DiscoveredBridge>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        hue_client::discover_bridges(Duration::from_secs(3)).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum PairResult {
    Paired { bridge: PairedBridge },
    WaitingForButton,
}

#[tauri::command]
async fn pair_bridge(state: State<'_, AppState>, ip: String) -> Result<PairResult, String> {
    match hue_client::pair(&ip, "huebeat#desktop").await {
        Ok(bridge) => {
            state.config.lock().unwrap().bridge = Some(bridge.clone());
            state.save_config();
            Ok(PairResult::Paired { bridge })
        }
        Err(hue_client::HueError::LinkButtonNotPressed) => Ok(PairResult::WaitingForButton),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
async fn list_entertainment_configs(
    state: State<'_, AppState>,
) -> Result<Vec<EntertainmentConfig>, String> {
    let bridge = state
        .config
        .lock()
        .unwrap()
        .bridge
        .clone()
        .ok_or("bridge not paired")?;
    let client = hue_client::HueClient::new(&bridge).map_err(|e| e.to_string())?;
    client
        .entertainment_configs()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> AppConfig {
    let mut public = state.config.lock().unwrap().clone();
    public.bridge = None;
    public
}

/// Store + live-apply a config. `persist` = Some(false) skips the TOML
/// write: fader drags call this many times per second (throttled in the UI)
/// and each write is a synchronous `fs::write` on the command thread, so
/// intermediate positions stay in memory only and the UI sends a final
/// `persist: true` call on release. Omitting the flag persists.
#[tauri::command]
fn set_config(state: State<'_, AppState>, config: AppConfig, persist: Option<bool>) {
    {
        let mut cfg = state.config.lock().unwrap();
        *cfg = config;
    }
    if persist.unwrap_or(true) {
        state.save_config();
    }
    // Live-apply effect + analyzer settings when running.
    let cfg = state.config.lock().unwrap().clone();
    if let Some(engine) = state.engine.lock().unwrap().as_ref() {
        engine.set_effect_settings(cfg.effects);
        engine.set_analyzer_settings(cfg.analyzer.to_analyzer_config());
    }
}

#[derive(Serialize)]
struct PaletteEntry {
    genre: String,
    palette: Palette,
}

#[tauri::command]
fn get_palettes(state: State<'_, AppState>) -> Vec<PaletteEntry> {
    let store = state.palettes.lock().unwrap();
    core_types::Genre::ALL
        .iter()
        .map(|&g| PaletteEntry {
            genre: g.as_str().to_string(),
            palette: store.palette_for(g),
        })
        .collect()
}

/// Store + live-apply one genre palette. As with `set_config`, `persist` =
/// Some(false) keeps a color-picker drag out of the filesystem; the UI
/// persists once the picker is released.
#[tauri::command]
fn set_genre_palette(
    state: State<'_, AppState>,
    genre_id: String,
    name: String,
    colors: Vec<String>,
    persist: Option<bool>,
) -> Result<(), String> {
    let genre = core_types::Genre::from_id(&genre_id).ok_or("unknown genre")?;
    let colors: Vec<Color> = colors.iter().filter_map(|h| Color::from_hex(h)).collect();
    if colors.is_empty() {
        return Err("no valid colors".into());
    }
    let palette = Palette { name, colors };
    state
        .palettes
        .lock()
        .unwrap()
        .genre_map
        .insert(genre, palette.clone());
    if persist.unwrap_or(true) {
        state.save_palettes();
    }
    apply_palette_if_active(&state, genre, &palette);
    Ok(())
}

/// Live-apply a palette when its genre is the one currently lighting the
/// room (either detected or forced by override).
///
/// Lock-order rule for everything that touches both mutexes: read
/// `state.palettes` first and release it, *then* take `state.engine`. Never
/// lock `palettes` while holding `engine` — the palette must already be in
/// hand when this is called.
fn apply_palette_if_active(state: &AppState, genre: core_types::Genre, palette: &Palette) {
    if let Some(engine) = state.engine.lock().unwrap().as_ref() {
        if *engine.current_genre.lock().unwrap() == genre {
            engine.set_palette(palette.clone());
        }
    }
}

/// Genre currently lighting the room, or None when the engine is stopped.
fn active_genre(state: &AppState) -> Option<core_types::Genre> {
    state
        .engine
        .lock()
        .unwrap()
        .as_ref()
        .map(|e| *e.current_genre.lock().unwrap())
}

#[tauri::command]
fn reset_genre_palette(state: State<'_, AppState>, genre_id: String) -> Result<Palette, String> {
    let genre = core_types::Genre::from_id(&genre_id).ok_or("unknown genre")?;
    let palette = state.palettes.lock().unwrap().reset_genre(genre);
    state.save_palettes();
    apply_palette_if_active(&state, genre, &palette);
    Ok(palette)
}

#[tauri::command]
fn reset_all_palettes(state: State<'_, AppState>) -> Vec<PaletteEntry> {
    state.palettes.lock().unwrap().reset_all();
    state.save_palettes();
    // Resolve genre + palette before taking the engine lock (see the
    // lock-order rule on `apply_palette_if_active`).
    if let Some(genre) = active_genre(&state) {
        let p = state.palettes.lock().unwrap().palette_for(genre);
        apply_palette_if_active(&state, genre, &p);
    }
    get_palettes(state)
}

#[tauri::command]
fn set_palette_override(state: State<'_, AppState>, genre_id: Option<String>) {
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.palette_override = genre_id.clone();
    }
    state.save_config();
    // Palette first, engine second (see `apply_palette_if_active`).
    if let Some(g) = genre_id.as_deref().and_then(core_types::Genre::from_id) {
        let p = state.palettes.lock().unwrap().palette_for(g);
        if let Some(engine) = state.engine.lock().unwrap().as_ref() {
            engine.set_palette(p);
        }
    }
}

#[tauri::command]
fn set_panic(state: State<'_, AppState>, mode: Option<String>) -> Result<(), String> {
    let panic = match mode.as_deref() {
        None => None,
        Some("blackout") => Some(Panic::Blackout),
        Some("white_flash") => Some(Panic::WhiteFlash),
        Some("freeze") => Some(Panic::Freeze),
        Some(other) => return Err(format!("unknown panic mode {other}")),
    };
    if let Some(engine) = state.engine.lock().unwrap().as_ref() {
        engine.set_panic(panic);
    }
    Ok(())
}

#[derive(Serialize)]
struct StartResult {
    streaming: bool,
}

#[tauri::command]
async fn start_engine(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<StartResult, String> {
    if state.engine.lock().unwrap().is_some() {
        return Err("engine already running".into());
    }
    let cfg = state.config.lock().unwrap().clone();
    let running = engine::start(app, cfg, state.palettes.clone()).await?;
    // Give the stream connect a moment so the UI gets an accurate flag.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let streaming = running.streaming.load(std::sync::atomic::Ordering::SeqCst);
    *state.engine.lock().unwrap() = Some(running);
    Ok(StartResult { streaming })
}

#[tauri::command]
fn stop_engine(state: State<'_, AppState>) {
    if let Some(engine) = state.engine.lock().unwrap().take() {
        engine.stop();
    }
}

#[tauri::command]
fn engine_status(state: State<'_, AppState>) -> engine::EngineStatus {
    let guard = state.engine.lock().unwrap();
    match guard.as_ref() {
        Some(e) => engine::EngineStatus {
            running: true,
            streaming: e.streaming.load(std::sync::atomic::Ordering::SeqCst),
            genre: e.current_genre.lock().unwrap().as_str().to_string(),
            palette: e.current_palette.lock().unwrap().clone(),
            bpm: *e.last_bpm.lock().unwrap(),
            message: None,
        },
        None => engine::EngineStatus {
            running: false,
            streaming: false,
            genre: "unknown".into(),
            palette: palette::default_palette(core_types::Genre::Unknown),
            bpm: 0.0,
            message: None,
        },
    }
}

#[tauri::command]
async fn run_test_pattern(state: State<'_, AppState>, seconds: u64) -> Result<(), String> {
    let (bridge, config_id) = {
        let cfg = state.config.lock().unwrap();
        (
            cfg.bridge.clone().ok_or("bridge not paired")?,
            cfg.entertainment_config_id
                .clone()
                .ok_or("entertainment area not selected")?,
        )
    };
    if state.engine.lock().unwrap().is_some() {
        return Err("stop the engine before running the test pattern".into());
    }
    engine::test_pattern(&bridge, &config_id, seconds.clamp(1, 30)).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt::init();
    if legacy_requested() {
        run_legacy();
    } else {
        run_sim();
    }
}

fn run_sim() {
    use ipc::commands::*;
    use session::{Event, Session};
    use tauri::Emitter;

    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            let config_dir = app.path().app_config_dir()?;
            let clock = Arc::new(adapters::sim::AppClock::default());
            let hue = Arc::new(adapters::hue::Service::new(
                config_dir.clone(),
                clock.clone(),
            ));
            let session = Session::with_adapters(
                clock,
                move |event| {
                    let result = match event {
                        Event::State(snapshot) => {
                            if let Some(controls) = handle.try_state::<platform::Controls>() {
                                controls.streaming(
                                    matches!(
                                        snapshot.state,
                                        ipc::types::SessionState::Running
                                            | ipc::types::SessionState::Degraded
                                    ) && snapshot.output_state == ipc::types::OutputState::Ready,
                                );
                            }
                            handle.emit("huebeat:v1:state", snapshot)
                        }
                        Event::Telemetry(telemetry) => {
                            handle.emit("huebeat:v1:telemetry", telemetry)
                        }
                        Event::Analysis(detail) => {
                            handle.emit("huebeat:v1:analysis_detail", detail)
                        }
                        #[cfg(test)]
                        Event::FrameTiming { .. } => Ok(()),
                    };
                    if let Err(error) = result {
                        tracing::warn!(%error, "sim event emission failed");
                    }
                },
                adapters::production(hue.clone()),
                None,
            );
            session.load_restoration(hue.pending());
            let store = settings::Store::open(&config_dir);
            session.apply_settings(&store.state());
            if let Some(fault) = store.load_fault() {
                session.report_fault(fault);
            }
            let keyboard = store.state().settings.keyboard;
            app.manage(platform::Controls::new(session.clone()));
            app.manage(hue);
            app.manage(adapters::audio::MonitorControl::default());
            app.manage(session);
            app.manage(std::sync::Mutex::new(store));
            platform::update_hotkey(app.handle(), &keyboard);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(false) = event {
                window.state::<Session>().release_hold();
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let session = window.state::<Session>().inner().clone();
                if session.snapshot().session_id.is_some() {
                    api.prevent_close();
                    let window = window.clone();
                    tauri::async_runtime::spawn(async move {
                        session.stop().await;
                        let _ = window.destroy();
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            launch_mode,
            v1_snapshot,
            v1_start,
            v1_stop,
            v1_blackout,
            v1_live,
            v1_list_inputs,
            v1_monitor_input,
            v1_subscribe_analysis_detail,
            v1_discover_bridges,
            v1_probe_bridge,
            v1_pair_bridge,
            v1_confirm_bridge_trust,
            v1_list_saved_bridges,
            v1_check_bridge,
            v1_forget_bridge,
            v1_list_areas,
            v1_test_pattern,
            v1_restore,
            v1_get_settings,
            v1_update_settings,
            v1_list_scenes,
            v1_list_palettes,
            v1_scene_previews,
            v1_list_midi_inputs,
            v1_midi_learn,
            v1_midi_cancel_learn,
        ])
        .run(tauri::generate_context!())
        .expect("error while running simulator");
}

#[tauri::command]
fn launch_mode() -> &'static str {
    if legacy_requested() {
        "legacy"
    } else {
        "sim"
    }
}

fn legacy_requested() -> bool {
    std::env::args_os().any(|arg| arg == "--legacy")
}

fn run_legacy() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let config_dir = app
                .path()
                .app_config_dir()
                .expect("app config dir unavailable");
            let cfg = config::load(&config_dir);
            let palettes =
                PaletteStore::load(&config::palettes_path(&config_dir)).unwrap_or_default();
            app.manage(AppState {
                config_dir,
                config: Mutex::new(cfg),
                palettes: Arc::new(Mutex::new(palettes)),
                engine: Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            launch_mode,
            list_audio_devices,
            discover_bridges,
            pair_bridge,
            list_entertainment_configs,
            get_config,
            set_config,
            get_palettes,
            set_genre_palette,
            reset_genre_palette,
            reset_all_palettes,
            set_palette_override,
            set_panic,
            start_engine,
            stop_engine,
            engine_status,
            run_test_pattern,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
