#[cfg(test)]
mod tests;
use super::*;
use tauri_plugin_updater::{Update, UpdaterExt};

const KEY: &str = include_str!("../../updater.pub");
const ENDPOINT: &str =
    "https://github.com/udondon1478/huebeat/releases/latest/download/latest.json";

#[derive(Clone, Serialize)]
pub struct Offer {
    version: String,
    notes: String,
    phase: &'static str,
    received: u64,
    total: Option<u64>,
}
#[derive(Default)]
pub(super) struct Delivery {
    pub(super) checked: bool,
    request: Option<Update>,
    job: Option<tokio::task::AbortHandle>,
    pub(super) installing: bool,
    serial: u64,
}
impl State {
    pub(super) fn cancel_update(&mut self) {
        if self.delivery.installing {
            return;
        }
        self.delivery.serial += 1;
        if let Some(job) = self.delivery.job.take() {
            job.abort()
        }
        self.delivery.request = None;
        self.view.offer = None;
    }
    fn idle_end(&self) -> bool {
        self.view.screen == "ended"
            && self.view.restored
            && self.view.ended_at != 0
            && self.view.play.is_some()
            && !self.preview
            && self.active.is_none()
            && !self.closing
            && !self.delivery.installing
    }
}

#[derive(PartialEq, Debug)]
pub(super) enum Launch {
    Normal,
    Updated,
    Unfinished,
}

pub(super) fn consume(path: &std::path::Path, version: &str) -> Launch {
    let fresh = path
        .metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().unwrap_or_default() < Duration::from_secs(600));
    let Ok(marker) = std::fs::read_to_string(path) else {
        return Launch::Normal;
    };
    // The installer may still be replacing an old version opened by hand.
    if marker != version && fresh {
        return Launch::Unfinished;
    }
    let _ = std::fs::remove_file(path);
    if marker == version {
        Launch::Updated
    } else {
        Launch::Normal
    }
}

impl Stage {
    pub(super) fn check_update(self: &Arc<Self>, app: tauri::AppHandle) {
        if cfg!(any(
            debug_assertions,
            feature = "isolated-desktop",
            feature = "update-fixture"
        )) || tauri::is_dev()
            || KEY.trim().is_empty()
        {
            return;
        }
        self.check_with(move || {
            app.updater_builder()
                // Default cleanup hides all windows even if ShellExecuteW fails.
                .on_before_exit(|| {})
                .pubkey(KEY.trim())
                .endpoints(vec![ENDPOINT.parse().unwrap()])
                .ok()?
                .build()
                .ok()
        });
    }

    fn check_with(
        self: &Arc<Self>,
        build: impl FnOnce() -> Option<tauri_plugin_updater::Updater> + Send + 'static,
    ) {
        let mut s = self.inner.lock().unwrap();
        if s.delivery.checked || !s.idle_end() || !matches!(self.hue.pending(), Ok(None)) {
            return;
        }
        s.delivery.checked = true;
        let id = s.delivery.serial;
        let stage = self.clone();
        s.delivery.job = Some(
            tauri::async_runtime::spawn(async move {
                let Some(client) = build() else { return };
                let Ok(Ok(Some(u))) = time::timeout(Duration::from_secs(5), client.check()).await
                else {
                    return;
                };
                let v = &u.version;
                let expected = format!(
                    "https://github.com/udondon1478/huebeat/releases/download/v{v}/huebeat_{v}_x64-setup.exe"
                );
                if u.download_url.as_str() != expected || v.contains('-') {
                    return;
                }
                let mut s = stage.inner.lock().unwrap();
                if s.delivery.serial != id || !s.idle_end() {
                    return;
                }
                s.view.offer = Some(Offer {
                    version: u.version.clone(),
                    notes: u
                        .body
                        .as_deref()
                        .unwrap_or_default()
                        .lines()
                        .take(3)
                        .map(|l| l.chars().take(120).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    phase: "ready",
                    received: 0,
                    total: None,
                });
                s.delivery.request = Some(u);
            })
            .inner()
            .abort_handle(),
        );
    }
    pub(super) fn download_update(self: &Arc<Self>) {
        let mut s = self.inner.lock().unwrap();
        if !s.idle_end() || !matches!(self.hue.pending(), Ok(None)) {
            return;
        }
        let Some(u) = s.delivery.request.take() else {
            return;
        };
        let id = s.delivery.serial;
        s.view.offer.as_mut().unwrap().phase = "download";
        let stage = self.clone();
        s.delivery.job = Some(
            tauri::async_runtime::spawn(async move {
                let bytes = fetch(&u, |n, total| {
                    let mut s = stage.inner.lock().unwrap();
                    if s.delivery.serial == id {
                        if let Some(o) = &mut s.view.offer {
                            o.received += n as u64;
                            o.total = total;
                            if total == Some(o.received) {
                                o.phase = "installing";
                            }
                        }
                    }
                })
                .await;
                stage.finish_update(id, &u.version, bytes, |data| {
                    #[cfg(test)]
                    {
                        drop(data);
                        panic!("test must not install")
                    }
                    #[cfg(not(test))]
                    {
                        u.install(data).is_ok()
                    }
                });
            })
            .inner()
            .abort_handle(),
        );
    }
    fn finish_update(
        &self,
        id: u64,
        version: &str,
        bytes: Option<Vec<u8>>,
        install: impl FnOnce(Vec<u8>) -> bool,
    ) {
        let marker = self.dir.join("updated-version");
        let mut s = self.inner.lock().unwrap();
        if s.delivery.serial != id || !s.idle_end() {
            return;
        }
        if let Some(data) = bytes {
            if matches!(self.hue.pending(), Ok(None)) {
                s.delivery.installing = true;
                if let Some(o) = &mut s.view.offer {
                    o.phase = "installing";
                }
                drop(s);
                if std::fs::write(&marker, version).is_ok() && install(data) {
                    return;
                }
                let _ = std::fs::remove_file(marker);
                s = self.inner.lock().unwrap();
                s.delivery.installing = false;
            }
        }
        if let Some(o) = &mut s.view.offer {
            o.phase = "failed";
        }
    }
}

const MAX_DOWNLOAD: u64 = 300_000_000;

async fn fetch(u: &Update, mut progress: impl FnMut(usize, Option<u64>)) -> Option<Vec<u8>> {
    // The plugin callback cannot interrupt a chunked response. Bound each
    // read before retaining bytes and use the plugin for both verifications.
    let mut builder = reqwest::Client::builder().user_agent("huebeat-updater");
    if u.no_proxy {
        builder = builder.no_proxy();
    }
    let response = builder
        .build()
        .ok()?
        .get(u.download_url.clone())
        .headers(u.headers.clone())
        .send();
    let stall = Duration::from_secs(30);
    let mut response = time::timeout(stall, response)
        .await
        .ok()?
        .ok()?
        .error_for_status()
        .ok()?;
    let total = response.content_length();
    if total.is_some_and(|n| n > MAX_DOWNLOAD) {
        return None;
    }
    let mut data = Vec::new();
    let mut deadline = time::Instant::now() + stall;
    while let Some(chunk) = time::timeout_at(deadline, response.chunk())
        .await
        .ok()?
        .ok()?
    {
        if chunk.is_empty() {
            continue;
        }
        if data.len() as u64 + chunk.len() as u64 > MAX_DOWNLOAD {
            return None;
        }
        data.extend_from_slice(&chunk);
        progress(chunk.len(), total);
        deadline = time::Instant::now() + stall;
    }
    u.verify(&data).ok()?;
    Some(data)
}
