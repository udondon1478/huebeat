mod adapters;
mod config;
mod ipc;
mod platform;
mod settings;
mod stage;

use std::sync::Arc;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    hue_client::diag::record("launch".into());
    tracing_subscriber::fmt::init();

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            #[cfg(feature = "isolated-desktop")]
            assert_ne!(app.config().identifier, "pw.hue2.app");
            let config_dir = app.path().app_config_dir()?;
            let clock = Arc::new(adapters::AppClock::default());
            let hue = Arc::new(adapters::hue::Service::new(
                config_dir.clone(),
                clock.clone(),
            ));
            let store = settings::Store::open(&config_dir);
            if store.load_fault().is_some() {
                tracing::warn!("Unreadable legacy settings preserved");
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
                &old,
            );
            app.manage(platform::Controls::new(stage.clone()));
            app.manage(stage.clone());
            app.manage(std::sync::Mutex::new(store));
            if !cfg!(feature = "isolated-desktop") {
                platform::update_hotkey(app.handle(), &keyboard);
            }
            if stage.view().screen == "resume" {
                stage.start();
            } else if stage.view().screen.starts_with("setup-") {
                stage.continue_setup();
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(false) = event {
                window.state::<Arc<stage::Stage>>().release_strobe();
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let stage = window.state::<Arc<stage::Stage>>().inner().clone();
                if stage.begin_close() {
                    api.prevent_close();
                    let window = window.clone();
                    tauri::async_runtime::spawn(async move {
                        stage.stop().await;
                        let _ = window.destroy();
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            stage::desk::play_control,
            stage::desk::play_archive,
            stage::notes::review_night,
            stage::setup::stage_view,
            stage::setup::stage_action,
        ])
        .run(tauri::generate_context!())
        .expect("error while running huebeat");
}
