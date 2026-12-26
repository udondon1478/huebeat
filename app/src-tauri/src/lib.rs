mod adapters;
mod config;
#[allow(dead_code)]
mod ipc;
mod platform;
mod session;
mod settings;
mod stage;

use std::sync::Arc;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    hue_client::diag::record("launch".into());
    tracing_subscriber::fmt::init();
    use ipc::commands::*;
    use session::{Event, Session};
    use tauri::Emitter;

    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            #[cfg(feature = "isolated-desktop")]
            assert_ne!(app.config().identifier, "pw.hue2.app");
            let config_dir = app.path().app_config_dir()?;
            let clock = Arc::new(adapters::sim::AppClock::default());
            let hue = Arc::new(adapters::hue::Service::new(
                config_dir.clone(),
                clock.clone(),
            ));
            let session = Session::with_adapters(
                clock.clone(),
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
                        tracing::warn!(%error, "IPC event emission failed");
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
            let old = store.state().settings;
            #[cfg(feature = "isolated-desktop")]
            let old = if stage::fixture::enabled() {
                tauri::async_runtime::block_on(stage::fixture::connect(&hue))
                    .map_err(|_| std::io::Error::other("Loopback fixture unavailable"))?
            } else {
                old
            };
            let keyboard = old.keyboard.clone();
            let stage = stage::Stage::new(
                clock,
                hue.clone(),
                config_dir,
                app.path().resource_dir()?.join("listen-model"),
                session.clone(),
                &old,
            );
            app.manage(platform::Controls::new(session.clone(), stage.clone()));
            app.manage(stage.clone());
            app.manage(hue);
            app.manage(adapters::audio::MonitorControl::default());
            app.manage(session);
            app.manage(std::sync::Mutex::new(store));
            if !cfg!(feature = "isolated-desktop") {
                platform::update_hotkey(app.handle(), &keyboard);
            }
            if stage.view().screen == "resume" {
                stage.start();
            } else if stage.view().screen != "error" {
                stage.continue_setup();
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(false) = event {
                window.state::<Session>().release_hold();
                window.state::<Arc<stage::Stage>>().release_strobe();
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let session = window.state::<Session>().inner().clone();
                let stage = window.state::<Arc<stage::Stage>>().inner().clone();
                if stage.active() || session.snapshot().session_id.is_some() {
                    api.prevent_close();
                    let window = window.clone();
                    tauri::async_runtime::spawn(async move {
                        stage.stop().await;
                        session.stop().await;
                        let _ = window.destroy();
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            stage::desk::play_control,
            stage::desk::play_archive,
            stage::setup::stage_view,
            stage::setup::stage_action,
            save_diagnostics,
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
            trial_start,
            trial_action,
            trial_save,
            trial_version,
            v1_restore,
            v1_get_settings,
            v1_update_settings,
            v1_repair_files,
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
fn save_diagnostics(
    app: tauri::AppHandle,
    warnings: Vec<(u64, ipc::types::FaultCode)>,
) -> Result<String, ()> {
    use std::io::Write;
    let dir = app.path().app_config_dir().map_err(|_| ())?;
    std::fs::create_dir_all(&dir).map_err(|_| ())?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ())?
        .as_millis();
    let path = dir.join(format!("huebeat-{now}.txt"));
    let mut file = std::fs::File::create_new(&path).map_err(|_| ())?;
    writeln!(
        file,
        "huebeat {}\n{}\n{}",
        env!("CARGO_PKG_VERSION"),
        hue_client::diag::export(),
        audio_capture::diagnostics()
    )
    .map_err(|_| ())?;
    for (ms, code) in warnings {
        writeln!(file, "warning unix_ms={ms} {code:?}").map_err(|_| ())?
    }
    Ok(path.display().to_string())
}
