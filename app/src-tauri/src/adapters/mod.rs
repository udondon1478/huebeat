pub mod audio;
pub mod hue;
pub mod input;
pub mod osc;

use crate::ipc::types::*;
use core_types::{Clock, InputSelection, LampKind, LampPlace, OutputLamp, OutputTarget};
use serde_json::Number;
use std::time::Instant;

pub struct AppClock(Instant);

impl Default for AppClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for AppClock {
    fn now_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
}

pub fn input_selection(input: Input) -> InputSelection {
    let pair = |channels: ChannelPair| channels.map(|channel| channel.as_f64().unwrap() as u16);
    match input {
        Input::Synthetic { fixture } => InputSelection::Synthetic { fixture },
        Input::Loopback {
            device_id,
            channels,
        } => InputSelection::Loopback {
            device_id,
            channels: channels.map(pair),
        },
        Input::Line {
            device_id,
            channels,
        } => InputSelection::Line {
            device_id,
            channels: channels.map(pair),
        },
    }
}
pub(crate) fn wire_area(target: &OutputTarget, lamps: Vec<OutputLamp>) -> Area {
    let (id, name) = match target {
        OutputTarget::Sim => ("sim".into(), "Simulation".into()),
        OutputTarget::Hue { area_id, .. } => (area_id.clone(), area_id.clone()),
    };
    Area {
        id,
        name,
        availability: AreaAvailability::Available,
        lamps: lamps
            .into_iter()
            .map(|lamp| Lamp {
                id: lamp.id,
                name: lamp.name,
                archetype: lamp.archetype,
                channels: lamp.channels.into_iter().map(Number::from).collect(),
                position: lamp.position.map(|position| position.map(number)),
                bridge_position: if matches!(target, OutputTarget::Hue { .. }) {
                    lamp.position.map(|position| position.map(number))
                } else {
                    None
                },
                role: None,
            })
            .collect(),
    }
}
pub fn number(value: f32) -> Number {
    Number::from_f64(f64::from(value)).unwrap_or_else(|| 0.into())
}
pub fn fault(code: FaultCode, source: FaultSource, message: &str) -> Fault {
    Fault {
        code,
        source,
        retryable: false,
        message: message.into(),
        lamp_ids: Vec::new(),
    }
}
pub(crate) fn places(lamps: &[OutputLamp]) -> Vec<LampPlace> {
    lamps
        .iter()
        .enumerate()
        .map(|(i, l)| LampPlace {
            lamp: l.id.clone(),
            kind: if l
                .archetype
                .as_deref()
                .is_some_and(|a| a.contains("lightstrip"))
            {
                LampKind::Ribbon
            } else {
                LampKind::Bulb
            },
            x: l.position.map_or_else(
                || {
                    if lamps.len() == 1 {
                        0.
                    } else {
                        2. * i as f32 / (lamps.len() - 1) as f32 - 1.
                    }
                },
                |p| p[0],
            ),
        })
        .collect()
}
