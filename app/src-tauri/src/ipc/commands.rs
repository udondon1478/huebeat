use serde::de::DeserializeOwned;
use serde_json::Value;
use tauri::{AppHandle, Manager, State};

use crate::{
    session::{fault, Session},
    settings,
};

use super::{types::*, WireResult};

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
    reply(decode("v1_start", args).and_then(|args| app.state::<Session>().start(args)))
}

#[tauri::command]
pub async fn v1_stop(app: AppHandle, args: Value) -> StopResult {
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
        let result = store.update(args);
        let state = store.state();
        session.apply_settings(&state);
        crate::platform::update_hotkey(&app, &state.settings.keyboard);
        if let Err(error) = &result {
            session.report_fault(error.clone());
        }
        result
    }))
}

#[tauri::command]
pub async fn v1_test_pattern(app: AppHandle, args: Value) -> TestPatternResult {
    reply(
        decode("v1_test_pattern", args).and_then(|args| app.state::<Session>().test_pattern(args)),
    )
}

macro_rules! with_no_devices {
    ($command:ident, $args:ty, $result:ty) => {
        #[tauri::command]
        pub fn $command(args: Value) -> $result {
            reply(decode::<$args>(stringify!($command), args).map(|_| Vec::new()))
        }
    };
}

with_no_devices!(v1_list_inputs, ListInputsArgs, ListInputsResult);
with_no_devices!(
    v1_list_saved_bridges,
    ListSavedBridgesArgs,
    ListSavedBridgesResult
);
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

unsupported!(v1_monitor_input, MonitorInputArgs, MonitorInputResult);
unsupported!(
    v1_subscribe_analysis_detail,
    SubscribeAnalysisDetailArgs,
    SubscribeAnalysisDetailResult
);
unsupported!(
    v1_discover_bridges,
    DiscoverBridgesArgs,
    DiscoverBridgesResult
);
unsupported!(v1_probe_bridge, ProbeBridgeArgs, ProbeBridgeResult);
unsupported!(v1_pair_bridge, PairBridgeArgs, PairBridgeResult);
unsupported!(
    v1_confirm_bridge_trust,
    ConfirmBridgeTrustArgs,
    ConfirmBridgeTrustResult
);
unsupported!(v1_check_bridge, CheckBridgeArgs, CheckBridgeResult);
unsupported!(v1_forget_bridge, ForgetBridgeArgs, ForgetBridgeResult);
unsupported!(v1_list_areas, ListAreasArgs, ListAreasResult);
#[tauri::command]
pub async fn v1_restore(app: AppHandle, args: Value) -> RestoreResult {
    match decode("v1_restore", args) {
        Ok(args) => reply(app.state::<Session>().restore(args).await),
        Err(error) => WireResult::failure(error),
    }
}
unsupported!(v1_scene_previews, ScenePreviewsArgs, ScenePreviewsResult);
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
