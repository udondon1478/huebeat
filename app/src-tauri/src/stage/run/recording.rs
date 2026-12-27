use super::*;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::time::Instant;
use tokio::sync::oneshot;

// About five seconds at 50 Hz. A slow disk must never set the lighting cadence.
const CAPACITY: usize = 256;
const FLUSH_INTERVAL: Duration = Duration::from_secs(1);
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

pub(super) struct Row {
    pub ms: u64,
    pub flow: Kind,
    pub look: LookId,
    pub palette: PaletteId,
    pub beat: bool,
    pub held: bool,
    pub send_ms: u64,
    pub reconnect: bool,
    pub black: bool,
    pub flashes: usize,
    pub master: f64,
}

fn drain(rows: Receiver<Row>, mut out: impl Write) -> std::io::Result<()> {
    let mut deadline = Instant::now() + FLUSH_INTERVAL;
    loop {
        match rows.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(row) => writeln!(
                out,
                "{},{:?},{:?},{:?},{},{},{},{},{},{},{}",
                row.ms,
                row.flow,
                row.look,
                row.palette,
                row.beat,
                row.held,
                row.send_ms,
                row.reconnect,
                row.black,
                row.flashes,
                row.master
            )?,
            Err(RecvTimeoutError::Disconnected) => return out.flush(),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() >= deadline {
            out.flush()?;
            deadline = Instant::now() + FLUSH_INTERVAL;
        }
    }
}

pub(super) struct Recording<'a> {
    rows: SyncSender<Row>,
    done: oneshot::Receiver<std::io::Result<()>>,
    dropped: &'a AtomicU64,
}

impl<'a> Recording<'a> {
    pub fn start(stage: &'a Stage, seed: u64) -> Option<Self> {
        // A stuck writer may outlive the close deadline. Don't accumulate
        // threads or rotate a file while the previous writer still owns it.
        let permit = stage.csv_slot.clone().try_acquire_owned().ok()?;
        let dir = stage.dir.clone();
        #[cfg(test)]
        let pause = stage.pause_csv.clone();
        Self::spawn(&stage.csv_dropped, move |rows| {
            let _permit = permit;
            let out = record(&dir, seed)?;
            #[cfg(test)]
            let out = PausedWriter(out, pause);
            drain(rows, out)
        })
    }

    fn spawn(
        dropped: &'a AtomicU64,
        write: impl FnOnce(Receiver<Row>) -> std::io::Result<()> + Send + 'static,
    ) -> Option<Self> {
        let (rows, rx) = mpsc::sync_channel(CAPACITY);
        let (finished, done) = oneshot::channel();
        std::thread::Builder::new()
            .name("performance-csv".into())
            .spawn(move || {
                let _ = finished.send(write(rx));
            })
            .ok()?;
        Some(Self {
            rows,
            done,
            dropped,
        })
    }

    pub fn push(&self, row: Row) -> bool {
        match self.rows.try_send(row) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    pub async fn finish(self) -> bool {
        drop(self.rows);
        matches!(time::timeout(CLOSE_LIMIT, self.done).await, Ok(Ok(Ok(()))))
    }
}

#[cfg(test)]
struct PausedWriter<W>(W, Arc<std::sync::atomic::AtomicBool>);

#[cfg(test)]
impl<W: Write> Write for PausedWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if self.1.swap(false, Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(1500));
        }
        self.0.flush()
    }
}

#[tokio::test]
async fn full_queue_counts_loss_and_close_is_bounded() {
    let dropped = AtomicU64::new(0);
    let (release, wait) = mpsc::channel();
    let (count, received) = mpsc::channel();
    let log = Recording::spawn(&dropped, move |rows| {
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        count.send(rows.iter().count()).unwrap();
        Ok(())
    })
    .unwrap();
    for ms in 0..CAPACITY + 7 {
        assert!(log.push(Row {
            ms: ms as u64,
            flow: Kind::Idle,
            look: LookId::Tide,
            palette: PaletteId::Embers,
            beat: false,
            held: false,
            send_ms: 0,
            reconnect: false,
            black: false,
            flashes: 0,
            master: 1.,
        }));
    }
    assert_eq!(dropped.load(Ordering::Relaxed), 7);
    assert!(!time::timeout(CLOSE_LIMIT * 2, log.finish()).await.unwrap());
    release.send(()).unwrap();
    assert_eq!(
        received.recv_timeout(Duration::from_secs(1)).unwrap(),
        CAPACITY
    );
}
