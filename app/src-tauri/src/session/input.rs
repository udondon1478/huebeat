use std::{sync::Arc, thread, time::Duration};

use core_types::{
    AudioRead, AudioSource, Cancellation, Clock, InputSelection, Operation, PortError,
    PortErrorKind,
};
use tokio::sync::{mpsc, oneshot, watch};

pub(crate) struct Capture {
    stop: Cancellation,
    reads: mpsc::Receiver<AudioRead>,
    lost: watch::Receiver<bool>,
    heartbeat: Arc<std::sync::atomic::AtomicU64>,
}

impl Capture {
    pub(crate) fn launch(
        source: Box<dyn AudioSource>,
        selection: InputSelection,
        clock: Arc<dyn Clock>,
    ) -> (Self, oneshot::Receiver<Result<(), PortError>>) {
        Self::launch_guarded(source, selection, clock, None)
    }

    pub(crate) fn launch_guarded(
        mut source: Box<dyn AudioSource>,
        mut selection: InputSelection,
        clock: Arc<dyn Clock>,
        slot: Option<tokio::sync::OwnedSemaphorePermit>,
    ) -> (Self, oneshot::Receiver<Result<(), PortError>>) {
        let stop = Cancellation::default();
        let cancellation = stop.clone();
        let (samples, reads) = mpsc::channel(32);
        let (status, lost) = watch::channel(false);
        let (opened, result) = oneshot::channel();
        let heartbeat = Arc::new(std::sync::atomic::AtomicU64::new(clock.now_ms()));
        let pulse = heartbeat.clone();
        thread::spawn(move || {
            // A driver call may never return. Keep its slot until this thread
            // actually exits, including when the receiver has been dropped.
            let _slot = slot;
            let operation = || Operation {
                deadline_ms: clock.now_ms().saturating_add(2_000),
                cancellation: cancellation.clone(),
            };
            let open = source.open(&selection, &operation());
            let failed = open.is_err();
            let _ = opened.send(open);
            if !failed {
                if let (
                    Some(id),
                    InputSelection::Loopback { device_id, .. }
                    | InputSelection::Line { device_id, .. },
                ) = (source.selected_device_id(), &mut selection)
                {
                    *device_id = Some(id);
                }
                let mut reopen_at = None;
                while !cancellation.is_cancelled() && !samples.is_closed() {
                    let now = clock.now_ms();
                    if let Some(deadline) = reopen_at {
                        if now >= deadline
                            && source.close().is_ok()
                            && source.open(&selection, &operation()).is_ok()
                        {
                            reopen_at = None;
                        } else if now >= deadline {
                            reopen_at = Some(now.saturating_add(1_000));
                        }
                    } else {
                        match source.read(now) {
                            Ok(AudioRead::Pending) => {}
                            Ok(AudioRead::Lost { .. }) | Err(_) => {
                                status.send_replace(true);
                                reopen_at = Some(now.saturating_add(1_000));
                            }
                            Ok(data) => {
                                let block = matches!(data, AudioRead::Block(_));
                                if samples.try_send(data).is_ok() && block {
                                    status.send_replace(false);
                                }
                            }
                        }
                    }
                    pulse.store(clock.now_ms(), std::sync::atomic::Ordering::Relaxed);
                    thread::sleep(Duration::from_millis(5));
                }
            }
            let _ = source.close();
        });
        (
            Self {
                stop,
                reads,
                lost,
                heartbeat,
            },
            result,
        )
    }

    pub(crate) fn stopped(&self, now: u64) -> bool {
        self.reads.is_closed()
            || now.saturating_sub(self.heartbeat.load(std::sync::atomic::Ordering::Relaxed)) >= 2000
    }
    pub(crate) fn read(&mut self, now: u64) -> AudioRead {
        if *self.lost.borrow() || self.reads.is_closed() {
            while self.reads.try_recv().is_ok() {}
            return AudioRead::Lost {
                at_ms: now,
                reason: "The audio endpoint is unavailable".into(),
            };
        }
        self.reads.try_recv().unwrap_or(AudioRead::Pending)
    }

    pub(super) fn unavailable() -> PortError {
        PortError {
            kind: PortErrorKind::InputLost,
            message: "The audio endpoint is unavailable".into(),
            retryable: true,
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
