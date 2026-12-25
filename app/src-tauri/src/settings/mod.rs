//! Public settings for the mock session. The legacy file is accessed only by legacy startup.

use crate::ipc::types::*;

pub fn defaults() -> SettingsState {
    serde_json::from_value(serde_json::json!({
        "revision": 0, "saved_revision": 0, "dirty": false,
        "settings": {
            "schema_version": 1, "input": {"kind": "synthetic", "fixture": "click"},
            "target": {"kind": "sim"},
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
                "initial_scene_id": "sim", "scene_pad_ids": [], "color_pad_ids": [],
                "initial_color": {"kind": "scene"}, "scenes": [], "palettes": [], "auto_sections": false
            },
            "keyboard": [], "midi": [], "osc": {"target": null}, "ui": {"reduce_motion": false}
        }
    })).expect("valid mock defaults")
}
