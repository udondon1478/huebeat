use crate::{
    ipc::types::*,
    session::{fault, Session},
};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Sender},
};
use tauri::Manager;

static SUSPENDED: AtomicBool = AtomicBool::new(false);
static RESUMES: AtomicU64 = AtomicU64::new(0);

pub fn suspend_state() -> (bool, u64) {
    (
        SUSPENDED.load(Ordering::Acquire),
        RESUMES.load(Ordering::Acquire),
    )
}

pub struct Controls(Sender<Command>);

enum Command {
    Shortcut(Result<Option<(u32, u32)>, ()>),
    Streaming(bool),
}

impl Controls {
    pub fn new(session: Session, stage: std::sync::Arc<crate::stage::Stage>) -> Self {
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || run(session, receive, stage));
        Self(send)
    }

    pub fn streaming(&self, streaming: bool) {
        let _ = self.0.send(Command::Streaming(streaming));
    }
}

pub fn update_hotkey(app: &tauri::AppHandle, bindings: &[KeyboardBinding]) {
    let mut global = bindings
        .iter()
        .filter(|binding| binding.scope == KeyboardBindingScope::Global);
    let chord = match (global.next(), global.next()) {
        (None, None) => Ok(None),
        (Some(binding), None)
            if binding.action == ShortcutAction::Action(ShortcutActionAction::Blackout) =>
        {
            parse_chord(&binding.chord).map(Some)
        }
        _ => Err(()),
    };
    let controls = app.state::<Controls>();
    let _ = controls.0.send(Command::Shortcut(chord));
}

fn parse_chord(chord: &str) -> Result<(u32, u32), ()> {
    let mut keys = chord.split('+').map(str::trim);
    let key = keys.next_back().ok_or(())?.to_ascii_uppercase();
    let mut modifiers = 0;
    for modifier in keys {
        let flag = match modifier.to_ascii_lowercase().as_str() {
            "alt" => 1,
            "ctrl" | "control" => 2,
            "shift" => 4,
            "win" | "super" | "meta" => 8,
            _ => return Err(()),
        };
        if modifiers & flag != 0 {
            return Err(());
        }
        modifiers |= flag;
    }
    let key = match key.as_bytes() {
        [key] if key.is_ascii_alphanumeric() && modifiers != 0 => u32::from(*key),
        _ => {
            let number = key
                .strip_prefix('F')
                .ok_or(())?
                .parse::<u32>()
                .map_err(|_| ())?;
            if !(1..=24).contains(&number) {
                return Err(());
            }
            0x6F + number
        }
    };
    Ok((modifiers, key))
}

fn shortcut_failure(session: &Session) {
    session.report_fault(fault(
        FaultCode::ShortcutConflict,
        FaultSource::Control,
        "The global blackout shortcut could not be registered",
    ));
}

#[cfg(windows)]
fn run(
    session: Session,
    receive: mpsc::Receiver<Command>,
    stage: std::sync::Arc<crate::stage::Stage>,
) {
    use std::time::Duration;
    use windows::Win32::{
        Foundation::HANDLE,
        System::Power::{
            PowerRegisterSuspendResumeNotification, PowerUnregisterSuspendResumeNotification,
            SetThreadExecutionState, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, ES_CONTINUOUS,
            ES_SYSTEM_REQUIRED, HPOWERNOTIFY,
        },
        UI::{
            Input::KeyboardAndMouse::{
                RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
            },
            WindowsAndMessaging::{
                PeekMessageW, DEVICE_NOTIFY_CALLBACK, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND,
                PM_REMOVE, WM_HOTKEY,
            },
        },
    };
    unsafe extern "system" fn power_event(
        _: *const std::ffi::c_void,
        event: u32,
        _: *const std::ffi::c_void,
    ) -> u32 {
        match event {
            PBT_APMSUSPEND => SUSPENDED.store(true, Ordering::Release),
            PBT_APMRESUMEAUTOMATIC => {
                RESUMES.fetch_add(1, Ordering::AcqRel);
                SUSPENDED.store(false, Ordering::Release);
            }
            _ => {}
        }
        0
    }
    let mut subscription = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(power_event),
        Context: std::ptr::null_mut(),
    };
    let mut notification = std::ptr::null_mut();
    let power_result = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            HANDLE((&mut subscription as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast()),
            &mut notification,
        )
    };
    if power_result.is_err() {
        tracing::warn!("Windows suspend/resume notification registration failed");
    }
    let mut registered = None;
    let mut streaming = false;
    let mut legacy = false;
    loop {
        match receive.recv_timeout(Duration::from_millis(2)) {
            Ok(Command::Shortcut(Ok(chord))) => {
                if registered != chord {
                    if registered.take().is_some() {
                        let _ = unsafe { UnregisterHotKey(None, 1) };
                    }
                    if let Some((modifiers, key)) = chord {
                        let result = unsafe {
                            RegisterHotKey(
                                None,
                                1,
                                HOT_KEY_MODIFIERS(modifiers) | MOD_NOREPEAT,
                                key,
                            )
                        };
                        if result.is_ok() {
                            registered = chord;
                            session.clear_fault(FaultCode::ShortcutConflict);
                        } else {
                            shortcut_failure(&session);
                        }
                    }
                }
                stage.shortcut_registered(registered == Some((6, 66)));
                if chord.is_none() {
                    session.clear_fault(FaultCode::ShortcutConflict);
                }
            }
            Ok(Command::Shortcut(Err(()))) => {
                stage.shortcut_registered(false);
                if registered.take().is_some() {
                    let _ = unsafe { UnregisterHotKey(None, 1) };
                }
                shortcut_failure(&session);
            }
            Ok(Command::Streaming(next)) => legacy = next,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let next = legacy || stage.active();
        if next != streaming {
            let flags = if next {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            unsafe { SetThreadExecutionState(flags) };
            streaming = next;
        }
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool()
        {
            if registered.is_some() {
                if stage.active() {
                    stage.black(true);
                    continue;
                }
                let _ = session.blackout(BlackoutArgs {
                    enabled: true,
                    session_id: None,
                });
            }
        }
    }
    if registered.is_some() {
        let _ = unsafe { UnregisterHotKey(None, 1) };
    }
    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    if !notification.is_null() {
        let _ = unsafe {
            PowerUnregisterSuspendResumeNotification(HPOWERNOTIFY(notification as isize))
        };
    }
}

#[cfg(not(windows))]
fn run(
    session: Session,
    receive: mpsc::Receiver<Command>,
    _stage: std::sync::Arc<crate::stage::Stage>,
) {
    for command in receive {
        if let Command::Shortcut(Err(()) | Ok(Some(_))) = command {
            shortcut_failure(&session);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_explicit_global_chords() {
        assert_eq!(parse_chord("Ctrl+Shift+B"), Ok((6, 66)));
        assert_eq!(parse_chord("F12"), Ok((0, 0x7B)));
        assert!(parse_chord("B").is_err());
        assert!(parse_chord("Ctrl+Ctrl+B").is_err());
        assert!(parse_chord("Ctrl+F25").is_err());
    }
}
