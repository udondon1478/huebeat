use crate::{
    adapters::hue::{HueSink, Service},
    ipc::types::*,
};
use core_types::{Cancellation, Clock, Cue, LightSink, Operation, OutputTarget};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time;
pub mod desk;
mod diagnostics;
#[cfg(feature = "isolated-desktop")]
pub mod fixture;
mod forecast;
mod lifecycle;
pub mod notes;
mod registration;
mod resume;
mod run;
pub mod setup;
#[cfg(any(test, feature = "isolated-desktop"))]
mod signals;
mod sound;
mod sync;
#[cfg(test)]
mod tests;
mod trouble;
mod update;
mod view;
use resume::Preferences;
use trouble::Trouble;
pub use view::{AppView, PlayView};

pub struct Stage {
    clock: Arc<dyn Clock>,
    hue: Arc<Service>,
    pub dir: PathBuf,
    model: PathBuf,
    osc_target: Option<String>,
    inner: Mutex<State>,
    capture_slots: Arc<tokio::sync::Semaphore>,
    archive: Mutex<desk::Archive>,
    writer: Mutex<()>,
    csv_slot: Arc<tokio::sync::Semaphore>,
    csv_dropped: std::sync::atomic::AtomicU64,
    wake: tokio::sync::Notify,
    #[cfg(test)]
    pub(crate) pause_csv: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(test)]
    pub(crate) delay_candidate: Mutex<Option<tokio::sync::oneshot::Sender<bool>>>,
}
struct State {
    delivery: update::Delivery,
    closing: bool,
    task: Option<tokio::task::AbortHandle>,
    generation: u64,
    #[cfg(test)]
    process_exit: bool,
    prefs: Preferences,
    view: AppView,
    trouble: Trouble,
    active: Option<Cancellation>,
    frame: Cancellation,
    desk: desk::Desk,
    last_black: u64,
    invalid: bool,
    epoch: u64,
    last_meter: u64,
    preview: bool,
    emitting: Option<String>,
    shown_cap: Option<u8>,
    retry_release_until: Option<Instant>,
    black_revision: u64,
    saving_cue: bool,
}
impl Stage {
    pub fn begin_close(&self) -> bool {
        let mut s = self.inner.lock().unwrap();
        s.cancel_update();
        s.closing = true;
        s.epoch += 1;
        s.active.is_some()
    }

    pub fn release_strobe(&self) {
        self.inner.lock().unwrap().desk.release(self.clock.now_ms());
    }

    #[cfg(test)]
    pub fn crash(&self) {
        let mut s = self.inner.lock().unwrap();
        s.process_exit = true;
        s.task.as_ref().unwrap().abort();
    }
    #[cfg(test)]
    pub fn crash_worker(&self) {
        self.inner.lock().unwrap().task.as_ref().unwrap().abort();
    }
    #[cfg(test)]
    pub fn confirm_fixture(&self) {
        let mut s = self.inner.lock().unwrap();
        if matches!(&s.prefs.input,Input::Synthetic{fixture} if fixture=="weak") {
            // A steady -49 dBFS signal just above a measured -52 dBFS floor.
            // Low stimulation guarantees that a spurious grid cannot open the gate.
            s.prefs.noise_floor_db = Some(-52.);
            s.prefs.low = true;
        }
        s.prefs.confirmed = true;
        s.prefs.save(&self.dir).unwrap();
    }
    pub fn new(
        clock: Arc<dyn Clock>,
        hue: Arc<Service>,
        dir: PathBuf,
        model: PathBuf,
        old: &PublicSettings,
    ) -> Arc<Self> {
        let loaded = Preferences::load(&dir, old);
        let pending = hue.pending();
        let corrupt = pending.is_err();
        let damaged = loaded.is_err();
        let invalid = corrupt;
        let mut prefs = loaded.unwrap_or_else(|_| Preferences {
            setup: Default::default(),
            input: old.input.clone(),
            target: None,
            cap: 100,
            low: true,
            cue: Cue::Beat,
            style: resume::initial_style(),
            ahead_ms: 40,
            noise_floor_db: None,
            confirmed: false,
            blackout: true,
        });
        let bridges = hue.list();
        let bad_registry = bridges.is_err();
        if bad_registry {
            prefs.setup.bridge = None;
            prefs.setup.checked = false;
            prefs.setup.lamps = false;
            prefs.confirmed = false;
        }
        let mut screen = if invalid {
            "error"
        } else if prefs.ready() && prefs.confirmed {
            "resume"
        } else {
            prefs.next()
        };
        let launch = update::consume(&dir.join("updated-version"), env!("CARGO_PKG_VERSION"));
        let enabled = !tauri::is_dev()
            && !cfg!(any(
                debug_assertions,
                feature = "isolated-desktop",
                feature = "update-fixture"
            ));
        let updated = enabled && launch == update::Launch::Updated;
        let unfinished = enabled && launch == update::Launch::Unfinished;
        if (updated || unfinished) && screen == "resume" {
            screen = "setup-done";
        }
        let mut failed_lamps = Vec::new();
        if screen != "resume" {
            if let Ok(Some(restore)) = pending {
                screen = "endfail";
                failed_lamps = restore.pending;
            }
        }
        let saved_bridge = prefs.setup.bridge.clone();
        let mut initial = view::SetupView::default();
        if let Some(id) = saved_bridge {
            initial.selected_bridge = bridges
                .unwrap_or_default()
                .into_iter()
                .map(|b| b.bridge)
                .find(|b| b.id == id);
            initial.paired = initial.selected_bridge.is_some();
        }
        Arc::new(Self {
            clock,
            hue,
            dir,
            model,
            osc_target: old.osc.target.clone(),
            inner: Mutex::new(State {
                delivery: Default::default(),
                closing: false,
                task: None,
                generation: 0,
                #[cfg(test)]
                process_exit: false,
                prefs,
                view: AppView {
                    updated,
                    unfinished,
                    screen,
                    setup: initial,
                    pending: failed_lamps.len(),
                    failed_lamps,
                    shortcut_enabled: false,
                    ..Default::default()
                },
                trouble: Trouble {
                    bridge: if corrupt {
                        Some("復元記録を読めません。保存先を確認してください")
                    } else {
                        bad_registry.then_some("登録を読めません。保存先を確認してください")
                    },
                    save_failed: damaged,
                    ..Default::default()
                },
                active: None,
                frame: Default::default(),
                desk: Default::default(),
                last_black: 0,
                invalid,
                epoch: 0,
                last_meter: 0,
                preview: false,
                emitting: None,
                shown_cap: None,
                retry_release_until: None,
                black_revision: 0,
                saving_cue: false,
            }),
            wake: Default::default(),
            #[cfg(test)]
            pause_csv: Default::default(),
            #[cfg(test)]
            delay_candidate: Default::default(),
            capture_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            archive: Default::default(),
            csv_slot: Arc::new(tokio::sync::Semaphore::new(1)),
            csv_dropped: Default::default(),
            writer: Mutex::new(()),
        })
    }
    pub fn shortcut_registered(&self, enabled: bool, conflict: bool) {
        let mut s = self.inner.lock().unwrap();
        s.view.shortcut_enabled = enabled;
        s.trouble.shortcut = conflict;
    }
    pub fn view(&self) -> AppView {
        let mut s = self.inner.lock().unwrap();
        s.view.revision += 1;
        let mut v = s.view.clone();
        let p = &s.prefs;
        v.blackout = p.blackout;
        if let Some(play) = &mut v.play {
            if !play.streaming || p.blackout {
                play.strobe_held = false;
                play.strobe_cooldown_ms = s.desk.cooldown.saturating_sub(self.clock.now_ms());
            }
            if let Some(start) = s.desk.disconnected {
                play.reconnect_ms = Some(self.clock.now_ms().saturating_sub(start));
            }
        }
        v.setup.registry_unreadable = self.hue.registry_unreadable();
        v.setup.input = Some(p.input.clone());
        v.setup.target = p.target.clone();
        v.setup.cap = p.cap;
        v.setup.low = p.low;
        v.setup.ahead_ms = p.ahead_ms;
        v.setup.confirmed = p.confirmed;
        v.setup.complete = [p.setup.audio, p.setup.checked, p.setup.lamps, p.confirmed];
        v.setup.inherited = [
            p.setup.input_label.is_empty(),
            !p.setup.native,
            p.setup.positions.is_empty(),
            !p.setup.native,
        ];
        v.unplaced = s.trouble.unplaced;
        v.preview = s.preview;
        v.setup.input_label = p.setup.input_label.clone();
        v.setup.confirmed_lamps = p.setup.positions.keys().cloned().collect();
        v.setup.omitted = p.setup.omitted.clone();
        v.setup.strobe_allowed = p.setup.strobe_allowed && !p.low;
        v.setup.lit = !p.blackout
            && v.play.as_ref().is_some_and(|p| p.streaming)
            && match v.screen {
                "setup-lamps" => s.emitting.is_some() && s.emitting == v.setup.identifying,
                "setup-bright" => s.shown_cap == Some(p.cap),
                _ => false,
            };
        v.setup.noise_floor_db = p.noise_floor_db;
        v.trouble = s.trouble.choose(self.clock.now_ms(), p.blackout);
        v
    }
    pub fn black(&self, force: bool) {
        if self.begin_black(force) {
            let _ = self.persist();
        }
    }
    fn begin_black(&self, force: bool) -> bool {
        let mut s = self.inner.lock().unwrap();
        let now = self.clock.now_ms();
        // While a release is pending, another toggle requests darkness again.
        let release = !force && s.prefs.blackout && s.retry_release_until.is_none();
        if s.invalid || (release && now.saturating_sub(s.last_black) < 400) {
            return false;
        }
        s.last_black = now;
        s.black_revision += 1;
        s.view.blackout_at_start = false;
        s.desk.release(now);
        s.desk.panel = false;
        s.retry_release_until = release.then(|| Instant::now() + Duration::from_millis(200));
        s.prefs.blackout = true;
        s.emitting = None;
        s.shown_cap = None;
        s.frame.cancel();
        self.wake.notify_one();
        true
    }

    // One outstanding writer per stage, regardless of how many times T is pressed.
    // Snapshot only under the same writer lock as blackout and setup. A pending
    // blackout (including release) owns persistence of the entire preferences.
    fn save_cue(&self) {
        loop {
            let _write = self.writer.lock().unwrap();
            let prefs = {
                let mut s = self.inner.lock().unwrap();
                if s.prefs.blackout || self.hue.registry_unreadable() {
                    s.saving_cue = false;
                    return;
                }
                s.prefs.clone()
            };
            let failed = prefs.save(&self.dir).is_err();
            let mut s = self.inner.lock().unwrap();
            s.trouble.cue_save_failed = failed;
            if s.prefs.cue == prefs.cue && s.prefs.style == prefs.style {
                s.saving_cue = false;
                return;
            }
        }
    }
    // Serialize disk writes, but never hold the performance lock over fsync.
    fn persist(&self) -> Result<(), ()> {
        self.persist_with(|| {})
    }
    fn persist_with(&self, after_snapshot: impl FnOnce()) -> Result<(), ()> {
        self.persist_using(after_snapshot, |path| std::fs::remove_file(path))
    }
    fn persist_using(
        &self,
        after_snapshot: impl FnOnce(),
        mut remove: impl FnMut(&Path) -> std::io::Result<()>,
    ) -> Result<(), ()> {
        let _write = self.writer.lock().unwrap();
        let (mut prefs, retry_release_until, revision) = {
            let s = self.inner.lock().unwrap();
            (s.prefs.clone(), s.retry_release_until, s.black_revision)
        };
        let release = retry_release_until.is_some();
        after_snapshot();
        let marker = self.dir.join("blackout.pending");
        let mark_black = || crate::settings::write_atomic(&marker, b"black");
        if release {
            prefs.blackout = false;
        }
        // The incomplete setup is only a display fallback while the registry
        // is unreadable. Persist blackout independently of the progress marks.
        if self.hue.registry_unreadable() {
            let result = if prefs.blackout || release {
                mark_black()
            } else {
                Ok(())
            };
            let mut s = self.inner.lock().unwrap();
            if s.black_revision == revision {
                s.retry_release_until = None;
            }
            return result.map_err(|_| ());
        }
        // A release can overtake the first blackout writer. Keep a durable
        // fallback until the release has been saved and is still current.
        let mut save = || -> std::io::Result<()> {
            if release {
                mark_black()?;
            }
            prefs.save(&self.dir)?;
            if let Some(deadline) = retry_release_until {
                // Always try once, even after a slow save. Only retries have a deadline.
                let mut waits = [5, 10, 15].into_iter();
                loop {
                    if self.inner.lock().unwrap().black_revision != revision {
                        return Ok(());
                    }
                    match remove(&marker) {
                        Ok(()) => break,
                        Err(e) => {
                            let Some(ms) = waits.next() else {
                                return Err(e);
                            };
                            let delay = Duration::from_millis(ms);
                            if Instant::now() + delay >= deadline {
                                return Err(e);
                            }
                            std::thread::sleep(delay);
                            if Instant::now() >= deadline {
                                return Err(e);
                            }
                        }
                    }
                }
            } else if marker.try_exists()? {
                remove(&marker)?;
            }
            Ok(())
        };
        let failed = save().is_err();
        let recording_blackout = prefs.blackout || release;
        let mut s = self.inner.lock().unwrap();
        // A filesystem call can race a new blackout.
        // Restore the marker before handing the writer to the next request.
        let superseded = release && s.black_revision != revision;
        if (failed && recording_blackout) || superseded {
            drop(s);
            let _ = mark_black();
            s = self.inner.lock().unwrap();
        }
        if s.black_revision == revision {
            if release && !failed {
                s.prefs.blackout = false;
            }
            s.retry_release_until = None;
        }
        s.trouble.save_failed = failed;
        if !failed {
            s.trouble.cue_save_failed = false;
        }
        if failed {
            s.prefs.setup.strobe_allowed = false;
            if recording_blackout {
                s.prefs.blackout = true;
                s.frame.cancel();
                self.wake.notify_one();
            }
            return Err(());
        }
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.inner.lock().unwrap().active.is_some()
    }
    pub async fn stop(&self) {
        let (generation, abort) = {
            let s = self.inner.lock().unwrap();
            let Some(c) = &s.active else { return };
            c.cancel();
            s.frame.cancel();
            self.wake.notify_one();
            (s.generation, s.task.clone())
        };
        let done = || async {
            loop {
                {
                    let s = self.inner.lock().unwrap();
                    if s.active.is_none() || s.generation != generation {
                        return;
                    }
                }
                time::sleep(Duration::from_millis(20)).await;
            }
        };
        // Bound even an unresponsive adapter. Only abort this performance,
        // never the supervisor that owns final cleanup or a later start.
        if time::timeout(Duration::from_secs(12), done())
            .await
            .is_err()
        {
            if let Some(task) = abort {
                task.abort();
            }
            let _ = time::timeout(Duration::from_secs(6), done()).await;
        }
    }
}
