//! V1 wire DTOs. Semantic validation belongs at the command boundary.
pub mod commands;
pub mod types;
mod validate;

use serde::{Deserialize, Serialize};
use types::Fault;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum WireResult<T> {
    Ok { ok: Flag<true>, value: T },
    Err { ok: Flag<false>, error: Fault },
}

impl<T> WireResult<T> {
    pub fn success(value: T) -> Self {
        Self::Ok { ok: Flag, value }
    }

    pub fn failure(error: Fault) -> Self {
        Self::Err { ok: Flag, error }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "bool", into = "bool")]
pub struct Flag<const EXPECTED: bool>;

impl<const EXPECTED: bool> From<Flag<EXPECTED>> for bool {
    fn from(_: Flag<EXPECTED>) -> Self {
        EXPECTED
    }
}

impl<const EXPECTED: bool> TryFrom<bool> for Flag<EXPECTED> {
    type Error = &'static str;

    fn try_from(value: bool) -> Result<Self, Self::Error> {
        if value == EXPECTED {
            Ok(Self)
        } else {
            Err("unexpected result flag")
        }
    }
}

fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

fn optional_nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Constant<const EXPECTED: u8>;

impl<const EXPECTED: u8> From<Constant<EXPECTED>> for u8 {
    fn from(_: Constant<EXPECTED>) -> Self {
        EXPECTED
    }
}

impl<const EXPECTED: u8> TryFrom<u8> for Constant<EXPECTED> {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value == EXPECTED {
            Ok(Self)
        } else {
            Err("unexpected numeric literal")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Number", into = "serde_json::Number")]
pub enum TempoRatio {
    Half,
    Double,
}

impl From<TempoRatio> for serde_json::Number {
    fn from(ratio: TempoRatio) -> Self {
        match ratio {
            TempoRatio::Half => Self::from_f64(0.5).unwrap(),
            TempoRatio::Double => 2.into(),
        }
    }
}

impl TryFrom<serde_json::Number> for TempoRatio {
    type Error = &'static str;

    fn try_from(value: serde_json::Number) -> Result<Self, Self::Error> {
        match value.as_f64() {
            Some(0.5) => Ok(Self::Half),
            Some(2.0) => Ok(Self::Double),
            _ => Err("expected half or double tempo"),
        }
    }
}

#[cfg(test)]
fn round_trip<T: serde::de::DeserializeOwned + Serialize>(
    value: serde_json::Value,
) -> serde_json::Value {
    serde_json::to_value(serde_json::from_value::<T>(value).unwrap()).unwrap()
}

#[cfg(test)]
#[test]
fn shared_fixtures_round_trip() {
    use serde_json::Value;
    let fixtures: Vec<Value> =
        serde_json::from_str(include_str!("../../../ipc-fixtures/v1/examples.json")).unwrap();
    for fixture in fixtures {
        let name = fixture["name"].as_str().unwrap();
        if let Some(value) = fixture.get("invalid_args") {
            assert!(
                !validate::args(name, value),
                "{name} accepted invalid arguments"
            );
        }
        for (key, convert) in [
            ("args", types::args_round_trip as fn(&str, Value) -> Value),
            ("result", types::result_round_trip),
            ("event", types::event_round_trip),
        ] {
            if let Some(value) = fixture.get(key) {
                let validates = match key {
                    "args" => validate::args(name, value),
                    "result" => validate::result(name, value),
                    "event" => validate::event(name, value),
                    _ => unreachable!(),
                };
                assert!(validates, "{name} {key} failed schema validation");
                assert_eq!(convert(name, value.clone()), *value, "{name} {key}");
            }
        }
    }
}
