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
    match decode::<StopArgs>("v1_stop", args) {
        Ok(_) => WireResult::success(app.state::<Session>().stop().await),
        Err(error) => WireResult::failure(error),
    }
}

#[tauri::command]
pub fn v1_blackout(session: State<'_, Session>, args: Value) -> BlackoutResult {
    reply(decode("v1_blackout", args).and_then(|args| session.blackout(args)))
}

#[tauri::command]
pub fn v1_live(session: State<'_, Session>, args: Value) -> LiveResult {
    reply(decode("v1_live", args).and_then(|args| session.live(args)))
}

#[tauri::command]
pub fn v1_get_settings(args: Value) -> GetSettingsResult {
    reply(decode::<GetSettingsArgs>("v1_get_settings", args).map(|_| settings::defaults()))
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
with_no_devices!(v1_list_scenes, ListScenesArgs, ListScenesResult);
with_no_devices!(v1_list_palettes, ListPalettesArgs, ListPalettesResult);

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
unsupported!(v1_test_pattern, TestPatternArgs, TestPatternResult);
unsupported!(v1_restore, RestoreArgs, RestoreResult);
unsupported!(v1_update_settings, UpdateSettingsArgs, UpdateSettingsResult);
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
