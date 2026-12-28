//! Bounded in-memory observations. Never store bodies, paths, errors or resource names.
use std::{
    collections::VecDeque,
    sync::{LazyLock, Mutex},
    time::Instant,
};
static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
// A stalled sink can generate both timeouts and frame notes at frame rate.
// Neither may evict connection events from LOG.
static TIMEOUTS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static FRAMES: Mutex<VecDeque<Summary>> = Mutex::new(VecDeque::new());

#[derive(Clone)]
struct Summary {
    at: u128,
    start: u64,
    first: u64,
    last: u64,
    reason: &'static str,
    black: bool,
    count: u64,
    max_elapsed: u64,
}

pub fn try_frame(start: u64, show_ms: u64, reason: &'static str, elapsed: u64, black: bool) {
    if let Ok(mut frames) = FRAMES.try_lock() {
        summarize(&mut frames, start, show_ms, reason, elapsed, black);
    }
}

fn summarize(
    frames: &mut VecDeque<Summary>,
    start: u64,
    show_ms: u64,
    reason: &'static str,
    elapsed: u64,
    black: bool,
) {
    // Interleaved reasons (e.g. slow and unknown) belong to separate runs.
    if let Some(i) = frames.iter().rposition(|s| {
        s.start == start
            && s.reason == reason
            && s.black == black
            && show_ms.checked_sub(s.last).is_some_and(|gap| gap <= 1000)
    }) {
        let mut s = frames.remove(i).unwrap();
        s.last = show_ms;
        s.count = s.count.saturating_add(1);
        s.max_elapsed = s.max_elapsed.max(elapsed);
        frames.push_back(s);
        return;
    }
    if frames.len() >= 128 {
        frames.pop_front();
    }
    frames.push_back(Summary {
        at: START.elapsed().as_millis(),
        start,
        first: show_ms,
        last: show_ms,
        reason,
        black,
        count: 1,
        max_elapsed: elapsed,
    });
}
pub fn record(line: String) {
    let mut log = LOG.lock().unwrap();
    append(&mut log, line, 1024);
}
/// Best effort on the frame path, even while diagnostics are being exported.
pub fn try_record(line: String) {
    if let Ok(mut log) = TIMEOUTS.try_lock() {
        append(&mut log, line, 128);
    }
}
fn append(log: &mut VecDeque<String>, line: String, limit: usize) {
    if log.len() >= limit {
        log.pop_front();
    }
    log.push_back(format!("{}ms {line}", START.elapsed().as_millis()));
}
pub fn export() -> String {
    let mut lines = LOG.lock().unwrap().clone();
    lines.extend(TIMEOUTS.lock().unwrap().clone());
    let frames = FRAMES.lock().unwrap().clone();
    lines.extend(frames.iter().map(|s| {
        format!(
            "{}ms frame reason={} show_ms={} last_ms={} count={} max_elapsed_ms={} black={}",
            s.at, s.reason, s.first, s.last, s.count, s.max_elapsed, s.black
        )
    }));
    lines.make_contiguous().join("\n")
}

#[test]
fn frame_and_timeout_flood_preserves_connection_failure() {
    record("identity ok=false duration_ms=317".into());
    for i in 0..2048 {
        try_record("operation timeout".into());
        try_frame(42, i * 20, "stale", i, false);
    }
    let log = export();
    assert!(log.contains("identity ok=false duration_ms=317"));
    // Concurrent exports may drop individual notes. Exact counts are tested
    // with a private queue below.
    assert!(log.contains("frame reason=stale show_ms="));
    let _busy = FRAMES.lock().unwrap();
    try_frame(42, 40960, "stale", 0, false);
}

#[test]
fn frame_runs_keep_peak_and_split_on_gap_blackout_or_restart() {
    let mut frames = VecDeque::new();
    for i in 0..5000 {
        summarize(&mut frames, 1, i * 20, "slow", 5000 - i, false);
        summarize(&mut frames, 1, i * 20, "stale", i, false);
    }
    assert_eq!(frames.len(), 2);
    assert_eq!((frames[0].count, frames[0].max_elapsed), (5000, 5000));
    assert_eq!((frames[1].count, frames[1].max_elapsed), (5000, 4999));
    summarize(&mut frames, 1, 100000, "slow", 3, true);
    summarize(&mut frames, 1, 102000, "slow", 4, true);
    summarize(&mut frames, 2, 102001, "slow", 5, true);
    assert_eq!(frames.len(), 5);
    for start in 3..200 {
        summarize(&mut frames, start, 0, "slow", 1, false);
    }
    assert_eq!(frames.len(), 128);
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
