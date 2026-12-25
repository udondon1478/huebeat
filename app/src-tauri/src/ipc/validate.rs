use serde_json::Value;
use std::sync::LazyLock;

static SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../src/ipc/schema.json"))
        .expect("generated IPC schema")
});

pub fn args(command: &str, value: &Value) -> bool {
    matches(&SCHEMA["Commands"][1][command][1], value)
}

#[cfg(test)]
pub fn result(command: &str, value: &Value) -> bool {
    if value.as_object().map(|object| object.len()) != Some(2) {
        return false;
    }
    match value["ok"].as_bool() {
        Some(true) => value
            .get("value")
            .is_some_and(|value| matches(&SCHEMA["Commands"][1][command][2], value)),
        Some(false) => value
            .get("error")
            .is_some_and(|error| matches(&SCHEMA["Fault"], error)),
        None => false,
    }
}

#[cfg(test)]
pub fn event(event: &str, value: &Value) -> bool {
    matches(&SCHEMA["Events"][1][event], value)
}

fn matches(shape: &Value, value: &Value) -> bool {
    match shape[0].as_str() {
        Some("literal") => &shape[1] == value,
        Some("boolean") => value.is_boolean(),
        Some("string") => value.is_string(),
        Some("number") => value.as_f64().is_some_and(f64::is_finite),
        Some("range") => value.as_f64().is_some_and(|number| {
            (shape[1].as_f64().unwrap()..=shape[2].as_f64().unwrap()).contains(&number)
                && (shape[3] != true || number.fract() == 0.0)
        }),
        Some("ref") => matches(&SCHEMA[shape[1].as_str().unwrap()], value),
        Some("array") => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| matches(&shape[1], item))),
        Some("union") => shape
            .as_array()
            .unwrap()
            .iter()
            .skip(1)
            .any(|item| matches(item, value)),
        Some("tuple") => value.as_array().is_some_and(|items| {
            let types = &shape.as_array().unwrap()[1..];
            types.len() == items.len()
                && types.iter().zip(items).all(|(ty, item)| matches(ty, item))
        }),
        Some("object") => value.as_object().is_some_and(|object| {
            let fields = shape[1].as_object().unwrap();
            object.keys().all(|key| fields.contains_key(key))
                && fields.iter().all(|(key, field)| {
                    let optional = field[0] == "optional";
                    match object.get(key) {
                        Some(value) => matches(if optional { &field[1] } else { field }, value),
                        None => optional,
                    }
                })
        }),
        _ => false,
    }
}
