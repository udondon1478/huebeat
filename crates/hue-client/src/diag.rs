//! Bounded in-memory observations. Never store bodies, paths, errors or resource names.
use std::{
    collections::VecDeque,
    sync::{LazyLock, Mutex},
    time::Instant,
};
static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
pub fn record(line: String) {
    let mut log = LOG.lock().unwrap();
    append(&mut log, line);
}
/// Best effort on the frame path, even while diagnostics are being exported.
pub fn try_record(line: String) {
    if let Ok(mut log) = LOG.try_lock() {
        append(&mut log, line);
    }
}
fn append(log: &mut VecDeque<String>, line: String) {
    if log.len() >= 1024 {
        log.pop_front();
    }
    log.push_back(format!("{}ms {line}", START.elapsed().as_millis()));
}
pub fn export() -> String {
    LOG.lock()
        .unwrap()
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}
pub struct Stage(&'static str, Instant);
impl Stage {
    pub fn new(name: &'static str) -> Self {
        Self(name, Instant::now())
    }
    pub fn finish(mut self, ok: bool) {
        record(format!(
            "{} ok={ok} duration_ms={}",
            self.0,
            self.1.elapsed().as_millis()
        ));
        self.0 = "";
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            record(format!(
                "{} incomplete duration_ms={}",
                self.0,
                self.1.elapsed().as_millis()
            ))
        }
    }
}
pub async fn timed<T, E>(
    name: &'static str,
    f: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, E> {
    let stage = Stage::new(name);
    let result = f.await;
    stage.finish(result.is_ok());
    result
}
pub(crate) fn resource(path: &str) -> &'static str {
    match path.split('/').nth(1) {
        Some("light") => "light",
        Some("entertainment") => "entertainment",
        Some("entertainment_configuration") => "areas",
        _ => "other",
    }
}
fn metadata(v: &serde_json::Value) -> String {
    let model = match v["modelid"].as_str() {
        Some(m @ ("BSB001" | "BSB002" | "BSB003")) => m,
        _ => "unknown",
    };
    let version = v["swversion"]
        .as_str()
        .filter(|v| (6..=12).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or("unknown");
    format!("model={model} firmware={version}")
}
pub(crate) async fn body(
    resp: reqwest::Response,
    method: &'static str,
    name: &'static str,
) -> crate::Result<serde_json::Value> {
    let status = resp.status();
    let bytes = resp.bytes().await;
    let body = bytes
        .as_ref()
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok());
    let errors = body
        .as_ref()
        .and_then(|v| v["errors"].as_array())
        .map(Vec::len);
    record(format!(
        "{method} {name} http={} bytes={:?} errors={errors:?}",
        status.as_u16(),
        bytes.as_ref().ok().map(|b| b.len())
    ));
    if !status.is_success() {
        return Err(crate::HueError::HttpStatus(status));
    }
    bytes?;
    let v = body.ok_or(crate::HueError::Transport)?;
    if name == "config" && v.is_object() {
        record(metadata(&v))
    }
    Ok(v)
}
#[test]
fn secrets_excluded() {
    let v = serde_json::json!({"modelid":"private","swversion":"192.0.2.1","name":"private","clientkey":"private","bridgeid":"private","body":"private"});
    assert_eq!(metadata(&v), "model=unknown firmware=unknown");
    assert_eq!(resource("resource/light/private"), "light");
}
