use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    future::Future,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    adapters::{audio::MonitorControl, hue::Service},
    session::{fault, Session},
    settings,
};

use super::{types::*, WireResult};

#[tauri::command]
pub fn trial_version() -> &'static str {
    env!("TRIAL_REVISION")
}

#[tauri::command]
pub async fn trial_start(app: AppHandle, target: Target) -> Result<Snapshot, Fault> {
    let session = app.state::<Session>();
    let generation = session.stop_generation();
    let monitor = app.state::<MonitorControl>();
    let mut slot = monitor.gate.lock().await;
    slot.stop().await;
    session.start_trial(target, generation)
}

#[tauri::command]
pub fn trial_action(
    session: State<'_, Session>,
    id: String,
    step: usize,
    action: crate::session::trial::Action,
) -> Result<crate::session::trial::View, Fault> {
    session.trial_action(&id, step, action)
}

#[tauri::command]
pub fn trial_save(app: AppHandle) -> Result<String, Fault> {
    let report = app.state::<Session>().trial_report()?;
    let error = || {
        fault(
            FaultCode::SaveFailed,
            FaultSource::Settings,
            "Could not save trial results",
        )
    };
    let dir = app.path().app_config_dir().map_err(|_| error())?;
    std::fs::create_dir_all(&dir).map_err(|_| error())?;
    std::fs::write(dir.join("trial-result.txt"), &report).map_err(|_| error())?;
    Ok(report)
}

fn decode<A: DeserializeOwned>(command: &str, args: Value) -> Result<A, Fault> {
    if !super::validate::args(command, &args) {
        return Err(fault(
            FaultCode::InvalidArgument,
            FaultSource::Session,
            "Invalid command arguments",
        ));
    }
    serde_json::from_value(args).map_err(|_| {
        fault(
            FaultCode::InvalidArgument,
            FaultSource::Session,
            "Invalid command arguments",
        )
    })
}

fn reply<T>(result: Result<T, Fault>) -> WireResult<T> {
    match result {
        Ok(value) => WireResult::success(value),
        Err(error) => WireResult::failure(error),
    }
}

#[tauri::command]
pub fn v1_snapshot(session: State<'_, Session>, args: Value) -> SnapshotResult {
    reply(decode::<SnapshotArgs>("v1_snapshot", args).map(|_| session.snapshot()))
}

#[tauri::command]
pub async fn v1_start(app: AppHandle, args: Value) -> StartResult {
    hue_client::diag::record("v1_start".into());
    let args = match decode("v1_start", args) {
        Ok(args) => args,
        Err(error) => return WireResult::failure(error),
    };
    let monitor = app.state::<MonitorControl>();
    let session = app.state::<Session>();
    let generation = session.stop_generation();
    let mut slot = monitor.gate.lock().await;
    slot.stop().await;
    reply(session.start_if_current(args, generation))
}

#[tauri::command]
pub async fn v1_stop(app: AppHandle, args: Value) -> StopResult {
    hue_client::diag::record("v1_stop".into());
    match decode_stop(args) {
        Ok(_) => WireResult::success(app.state::<Session>().stop().await),
        Err(error) => WireResult::failure(error),
    }
}

fn decode_stop(mut args: Value) -> Result<StopArgs, Fault> {
    // A session ID added by an older caller cannot prevent emergency stop.
    if let Some(fields) = args.as_object_mut() {
        if fields
            .get("session_id")
            .is_some_and(|id| id.is_string() || id.is_null())
        {
            fields.remove("session_id");
        }
    }
    decode("v1_stop", args)
}

#[cfg(test)]
#[test]
fn stop_accepts_a_stale_session_id() {
    assert!(decode_stop(serde_json::json!({"session_id": "old"})).is_ok());
    assert!(decode_stop(serde_json::json!({"session_id": null})).is_ok());
    assert!(decode_stop(serde_json::json!({"session_id": false})).is_err());
}

#[tauri::command]
pub fn v1_blackout(session: State<'_, Session>, args: Value) -> BlackoutResult {
    reply(decode("v1_blackout", args).and_then(|args| session.blackout(args)))
}

#[tauri::command]
pub fn v1_live(session: State<'_, Session>, args: Value) -> LiveResult {
    reply(decode("v1_live", args).and_then(|args| session.live(args)))
}

pub(crate) fn validate_settings(args: &Value) -> bool {
    super::validate::args("v1_update_settings", args)
}

#[tauri::command]
pub fn v1_get_settings(
    store: State<'_, std::sync::Mutex<settings::Store>>,
    args: Value,
) -> GetSettingsResult {
    reply(decode::<GetSettingsArgs>("v1_get_settings", args).map(|_| store.lock().unwrap().state()))
}

#[tauri::command]
pub fn v1_update_settings(
    session: State<'_, Session>,
    store: State<'_, std::sync::Mutex<settings::Store>>,
    app: AppHandle,
    args: Value,
) -> UpdateSettingsResult {
    reply(decode("v1_update_settings", args).and_then(|args| {
        let mut store = store.lock().unwrap();
        let result = session.update_settings(&mut store, args);
        let state = store.state();
        crate::platform::update_hotkey(&app, &state.settings.keyboard);
        if let Err(error) = &result {
            session.report_fault(error.clone());
        }
        result
    }))
}

#[tauri::command]
pub fn v1_repair_files(
    session: State<'_, Session>,
    store: State<'_, std::sync::Mutex<settings::Store>>,
    service: State<'_, Arc<Service>>,
    app: AppHandle,
    args: Value,
) -> RepairFilesResult {
    reply(
        decode::<RepairFilesArgs>("v1_repair_files", args).and_then(|args| {
            if !args.confirmed {
                return Err(fault(
                    FaultCode::InvalidArgument,
                    FaultSource::Settings,
                    "Confirm the repair first",
                ));
            }
            match args.kind {
                RepairFilesArgsKind::Settings => {
                    let mut store = store.lock().unwrap();
                    session.repair_files(false, || {
                        store.repair()?;
                        let state = store.state();
                        session.apply_settings(&state);
                        session.clear_fault(FaultCode::SettingsCorrupt);
                        crate::platform::update_hotkey(&app, &state.settings.keyboard);
                        Ok(())
                    })
                }
                RepairFilesArgsKind::Bridges => {
                    session.repair_files(false, || service.repair_registry())
                }
                RepairFilesArgsKind::Restore => {
                    session.repair_files(true, || service.repair_journal())
                }
            }
        }),
    )
}

#[tauri::command]
pub async fn v1_test_pattern(app: AppHandle, args: Value) -> TestPatternResult {
    hue_client::diag::record("v1_test_pattern".into());
    let args = match decode("v1_test_pattern", args) {
        Ok(args) => args,
        Err(error) => return WireResult::failure(error),
    };
    let monitor = app.state::<MonitorControl>();
    let mut slot = monitor.gate.lock().await;
    slot.stop().await;
    reply(app.state::<Session>().test_pattern(args))
}

#[tauri::command]
pub fn v1_list_scenes(
    store: State<'_, std::sync::Mutex<settings::Store>>,
    args: Value,
) -> ListScenesResult {
    reply(
        decode::<ListScenesArgs>("v1_list_scenes", args)
            .map(|_| store.lock().unwrap().state().settings.show.scenes),
    )
}

#[tauri::command]
pub fn v1_list_palettes(
    store: State<'_, std::sync::Mutex<settings::Store>>,
    args: Value,
) -> ListPalettesResult {
    reply(
        decode::<ListPalettesArgs>("v1_list_palettes", args)
            .map(|_| store.lock().unwrap().state().settings.show.palettes),
    )
}

macro_rules! unsupported {
    ($command:ident, $args:ty, $result:ty) => {
        #[tauri::command]
        pub fn $command(args: Value) -> $result {
            reply(decode::<$args>(stringify!($command), args).and_then(|_| {
                Err(fault(
                    FaultCode::Unsupported,
                    FaultSource::Session,
                    "Command unavailable in the mock session",
                ))
            }))
        }
    };
}

#[tauri::command]
pub async fn v1_restore(app: AppHandle, args: Value) -> RestoreResult {
    match decode("v1_restore", args) {
        Ok(args) => reply(app.state::<Session>().restore(args).await),
        Err(error) => WireResult::failure(error),
    }
}
unsupported!(
    v1_list_midi_inputs,
    ListMidiInputsArgs,
    ListMidiInputsResult
);
unsupported!(v1_midi_learn, MidiLearnArgs, MidiLearnResult);
unsupported!(
    v1_midi_cancel_learn,
    MidiCancelLearnArgs,
    MidiCancelLearnResult
);

#[tauri::command]
pub async fn v1_list_inputs(args: Value) -> ListInputsResult {
    if let Err(error) = decode::<ListInputsArgs>("v1_list_inputs", args) {
        return WireResult::failure(error);
    }
    reply(
        tokio::task::spawn_blocking(crate::adapters::audio::devices)
            .await
            .map_err(|_| {
                fault(
                    FaultCode::InputLost,
                    FaultSource::Input,
                    "Input enumeration failed",
                )
            }),
    )
}

#[tauri::command]
pub async fn v1_monitor_input(app: AppHandle, args: Value) -> MonitorInputResult {
    hue_client::diag::record("v1_monitor_input".into());
    let args: MonitorInputArgs = match decode("v1_monitor_input", args) {
        Ok(args) => args,
        Err(error) => return WireResult::failure(error),
    };
    let monitor = app.state::<MonitorControl>();
    let mut slot = monitor.gate.lock().await;
    let analyzer = app
        .state::<std::sync::Mutex<settings::Store>>()
        .lock()
        .unwrap()
        .state()
        .settings
        .analyzer;
    let clock = app.state::<Arc<Service>>().clock.clone();
    reply(
        slot.set(
            app.state::<Session>().inner().clone(),
            clock,
            args.input,
            analyzer,
        )
        .await,
    )
}

#[tauri::command]
pub fn v1_subscribe_analysis_detail(
    session: State<'_, Session>,
    args: Value,
) -> SubscribeAnalysisDetailResult {
    reply(
        decode::<SubscribeAnalysisDetailArgs>("v1_subscribe_analysis_detail", args)
            .map(|args| session.set_analysis_subscription(args.enabled)),
    )
}

#[tauri::command]
pub fn v1_list_saved_bridges(
    service: State<'_, Arc<Service>>,
    args: Value,
) -> ListSavedBridgesResult {
    reply(
        decode::<ListSavedBridgesArgs>("v1_list_saved_bridges", args).and_then(|_| service.list()),
    )
}

#[tauri::command]
pub fn v1_scene_previews(
    store: State<'_, std::sync::Mutex<settings::Store>>,
    service: State<'_, Arc<Service>>,
    session: State<'_, Session>,
    args: Value,
) -> ScenePreviewsResult {
    reply(decode("v1_scene_previews", args).and_then(|args| {
        let settings = store.lock().unwrap().state().settings;
        let snapshot = session.snapshot();
        let target = snapshot.target.as_ref().or(settings.target.as_ref());
        let mut area = snapshot.area.or_else(|| match target {
            Some(Target::Sim) => Some(crate::session::wire_area(
                &core_types::OutputTarget::Sim,
                crate::adapters::sim::lamps(),
            )),
            Some(target) => service.cached_area(target),
            None => None,
        });
        if let (Some(area), Some(target)) = (&mut area, target) {
            crate::session::apply_layout(area, target, &settings.layout);
        }
        crate::adapters::show::previews(args, &settings, area.as_ref(), target.is_some())
    }))
}

async fn setup<T>(
    app: &AppHandle,
    operation_id: Id,
    stage: SetupStage,
    task: impl Future<Output = Result<T, Fault>>,
) -> WireResult<T> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let emit = |stage, fault| {
        let event = SetupEvent {
            version: super::Constant,
            seq: (SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1).into(),
            operation_id: operation_id.clone(),
            stage,
            fault,
        };
        let _ = app.emit("huebeat:v1:setup", event);
    };
    emit(stage, None);
    let result = task.await;
    emit(SetupStage::Idle, result.as_ref().err().cloned());
    reply(result)
}

macro_rules! setup_command {
    ($name:ident, $args:ty, $result:ty, $stage:ident, $invoke:expr) => {
        #[tauri::command]
        pub async fn $name(app: AppHandle, args: Value) -> $result {
            let args: $args = match decode(stringify!($name), args) {
                Ok(args) => args,
                Err(error) => return WireResult::failure(error),
            };
            let service = app.state::<Arc<Service>>().inner().clone();
            let operation = args.operation_id.clone();
            setup(&app, operation, SetupStage::$stage, async {
                ($invoke)(service, args).await
            })
            .await
        }
    };
}

setup_command!(
    v1_discover_bridges,
    DiscoverBridgesArgs,
    DiscoverBridgesResult,
    Discovering,
    |service: Arc<Service>, _: DiscoverBridgesArgs| async move { service.discover().await }
);
setup_command!(
    v1_probe_bridge,
    ProbeBridgeArgs,
    ProbeBridgeResult,
    Checking,
    |service: Arc<Service>, args: ProbeBridgeArgs| async move { service.probe(&args.ip).await }
);
setup_command!(
    v1_check_bridge,
    CheckBridgeArgs,
    CheckBridgeResult,
    Checking,
    |service: Arc<Service>, args: CheckBridgeArgs| async move { service.check(&args.bridge_id).await }
);

#[tauri::command]
pub async fn v1_list_areas(app: AppHandle, args: Value) -> ListAreasResult {
    let args: ListAreasArgs = match decode("v1_list_areas", args) {
        Ok(args) => args,
        Err(error) => return WireResult::failure(error),
    };
    let service = app.state::<Arc<Service>>();
    let layout = app
        .state::<std::sync::Mutex<settings::Store>>()
        .lock()
        .unwrap()
        .state()
        .settings
        .layout;
    setup(&app, args.operation_id, SetupStage::LoadingAreas, async {
        let mut areas = service.areas(&args.bridge_id).await?;
        for area in &mut areas {
            let target = Target::Hue {
                bridge_id: args.bridge_id.clone(),
                area_id: area.id.clone(),
            };
            crate::session::apply_layout(area, &target, &layout);
        }
        Ok(areas)
    })
    .await
}

#[tauri::command]
pub async fn v1_pair_bridge(app: AppHandle, args: Value) -> PairBridgeResult {
    hue_client::diag::record("v1_pair_bridge".into());
    let args: PairBridgeArgs = match decode("v1_pair_bridge", args) {
        Ok(args) => args,
        Err(error) => return WireResult::failure(error),
    };
    let control = app.state::<MonitorControl>();
    let _gate = control.gate.lock().await;
    let service = app.state::<Arc<Service>>();
    setup(
        &app,
        args.operation_id,
        SetupStage::WaitingForButton,
        async {
            setup_idle(&app)?;
            service
                .pair(
                    &args.probe_id,
                    &args.accepted_sha256,
                    args.replace_bridge_id.as_deref(),
                )
                .await
        },
    )
    .await
}

#[tauri::command]
pub async fn v1_confirm_bridge_trust(app: AppHandle, args: Value) -> ConfirmBridgeTrustResult {
    hue_client::diag::record("v1_confirm_bridge_trust".into());
    let args: ConfirmBridgeTrustArgs = match decode("v1_confirm_bridge_trust", args) {
        Ok(args) => args,
        Err(error) => return WireResult::failure(error),
    };
    let control = app.state::<MonitorControl>();
    let _gate = control.gate.lock().await;
    let service = app.state::<Arc<Service>>();
    setup(&app, args.operation_id, SetupStage::Checking, async {
        setup_idle(&app)?;
        service
            .confirm(&args.bridge_id, &args.probe_id, &args.accepted_sha256)
            .await
    })
    .await
}

#[tauri::command]
pub async fn v1_forget_bridge(app: AppHandle, args: Value) -> ForgetBridgeResult {
    let args: ForgetBridgeArgs = match decode("v1_forget_bridge", args) {
        Ok(args) => args,
        Err(error) => return WireResult::failure(error),
    };
    let control = app.state::<MonitorControl>();
    let _gate = control.gate.lock().await;
    if let Err(error) = setup_idle(&app) {
        return WireResult::failure(error);
    }
    reply(app.state::<Arc<Service>>().forget(&args.bridge_id).await)
}

fn setup_idle(app: &AppHandle) -> Result<(), Fault> {
    if app.state::<Session>().snapshot().session_id.is_some() {
        return Err(fault(
            FaultCode::Busy,
            FaultSource::Hue,
            "Stop the active session before changing bridge trust",
        ));
    }
    Ok(())
}
