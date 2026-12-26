use crate::{
    adapters::hue::{HueSink, Service},
    ipc::types::*,
    session::Session,
};
use core_types::{Cancellation, Clock, LightSink, Operation, OutputTarget};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time;
#[cfg(feature = "isolated-desktop")]
pub mod fixture;
mod lifecycle;
mod resume;
mod run;
pub mod setup;
#[cfg(test)]
mod signals;
mod sound;
#[cfg(test)]
mod tests;
mod trouble;
mod view;
use resume::Preferences;
use trouble::Trouble;
pub use view::{AppView, PlayView};

pub struct Stage {
    clock: Arc<dyn Clock>,
    hue: Arc<Service>,
    pub dir: PathBuf,
    model: PathBuf,
    pub session: Session,
    inner: Mutex<State>,
    writer: Mutex<()>,
    wake: tokio::sync::Notify,
}
struct State {
    #[cfg(test)]
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    prefs: Preferences,
    view: AppView,
    trouble: Trouble,
    active: Option<Cancellation>,
    frame: Cancellation,
    last_black: u64,
    invalid: bool,
}
impl Stage {
    #[cfg(test)]
    pub fn crash(&self) {
        self.inner.lock().unwrap().task.take().unwrap().abort();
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
        session: Session,
        old: &PublicSettings,
    ) -> Arc<Self> {
        let loaded = Preferences::load(&dir, old);
        let corrupt = hue.pending().is_err();
        let invalid = loaded.is_err() || corrupt;
        let prefs = loaded.unwrap_or_else(|_| Preferences {
            input: old.input.clone(),
            target: None,
            cap: 100,
            low: true,
            ahead_ms: 40,
            noise_floor_db: None,
            confirmed: false,
            blackout: true,
        });
        let screen = if invalid {
            "error"
        } else if !prefs.ready() {
            "setup-sound"
        } else if prefs.confirmed {
            "resume"
        } else {
            "setup-bright"
        };
        Arc::new(Self {
            clock,
            hue,
            dir,
            model,
            session,
            inner: Mutex::new(State {
                #[cfg(test)]
                task: None,
                prefs,
                view: AppView {
                    screen,
                    shortcut_enabled: old
                        .keyboard
                        .iter()
                        .any(|b| b.scope == KeyboardBindingScope::Global),
                    ..Default::default()
                },
                trouble: Trouble {
                    bridge: corrupt
                        .then_some("復元記録を読めません。従来の準備で記録を確認してください"),
                    save_failed: invalid,
                    ..Default::default()
                },
                active: None,
                frame: Default::default(),
                last_black: 0,
                invalid,
            }),
            wake: Default::default(),
            writer: Mutex::new(()),
        })
    }
    pub fn view(&self) -> AppView {
        let conflict = self
            .session
            .snapshot()
            .faults
            .iter()
            .any(|f| f.code == FaultCode::ShortcutConflict);
        let mut s = self.inner.lock().unwrap();
        s.trouble.shortcut = conflict;
        s.view.revision += 1;
        let mut v = s.view.clone();
        let p = &s.prefs;
        v.blackout = p.blackout;
        v.setup.input = Some(p.input.clone());
        v.setup.target = p.target.clone();
        v.setup.cap = p.cap;
        v.setup.low = p.low;
        v.setup.ahead_ms = p.ahead_ms;
        v.setup.confirmed = p.confirmed;
        v.setup.complete = [
            p.ready(),
            matches!(p.target, Some(Target::Hue { .. })),
            !v.setup.lamps.is_empty(),
            p.confirmed,
        ];
        v.setup.noise_floor_db = p.noise_floor_db;
        v.trouble = s.trouble.choose(self.clock.now_ms(), p.blackout);
        v
    }
    pub fn black(&self, force: bool) {
        let mut s = self.inner.lock().unwrap();
        let now = self.clock.now_ms();
        if s.invalid || (s.prefs.blackout && !force && now.saturating_sub(s.last_black) < 400) {
            return;
        }
        s.last_black = now;
        s.prefs.blackout = force || !s.prefs.blackout;
        if s.prefs.blackout {
            s.frame.cancel();
            self.wake.notify_one();
        }
        drop(s);
        let _ = self.persist();
    }
    // Serialize disk writes, but never hold the performance lock over fsync.
    fn persist(&self) -> Result<(), ()> {
        let _write = self.writer.lock().unwrap();
        let prefs = self.inner.lock().unwrap().prefs.clone();
        let failed = prefs.save(&self.dir).is_err();
        let mut s = self.inner.lock().unwrap();
        s.trouble.save_failed = failed;
        if failed {
            s.prefs.blackout = true;
            s.frame.cancel();
            self.wake.notify_one();
            return Err(());
        }
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.inner.lock().unwrap().active.is_some()
    }
    pub async fn stop(&self) {
        {
            let s = self.inner.lock().unwrap();
            if let Some(c) = &s.active {
                c.cancel();
                s.frame.cancel();
                self.wake.notify_one();
            }
        }
        while self.active() {
            time::sleep(Duration::from_millis(20)).await;
        }
    }
}
