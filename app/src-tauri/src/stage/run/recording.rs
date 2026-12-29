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
    pub heard: core_types::Heard,
    pub view: conductor::ConductorView,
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
    let mut next_audio = 0;
    let mut deadline = Instant::now() + FLUSH_INTERVAL;
    loop {
        match rows.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(row) => {
                let v = row.view;
                let h = row.heard;
                let cue = match v.cue {
                    Cue::Beat => "b",
                    Cue::Sound => "s",
                };
                let src = match v.src {
                    Source::Free => "f",
                    Source::Sound => "s",
                    Source::Grid => "g",
                };
                use conductor::Why;
                let why = if !v.cued {
                    ""
                } else {
                    match v.why {
                        Why::Beat => "B",
                        Why::Hold => "H",
                        Why::Low => "l",
                        Why::Mid => "m",
                        Why::High => "h",
                        Why::Free => "f",
                    }
                };
                write!(
                    out,
                    "{},{:?},{:?},{:?},{},{},{},{},{},{},{},{cue},{src},{why}",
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
                )?;
                if row.ms >= next_audio {
                    write!(
                        out,
                        ",{:.0},{:.0},{:.0},{:.0},{:.2}",
                        h.low,
                        h.mid,
                        h.high,
                        h.loud,
                        h.grid.map_or(0., |g| g.confidence)
                    )?;
                    next_audio = row.ms + 100;
                } else {
                    write!(out, ",,,,,")?;
                }
                for (fresh, hit) in v.fresh_hits.into_iter().zip(h.hits) {
                    write!(out, ",")?;
                    if let Some(hit) = hit.filter(|_| fresh) {
                        write!(out, "{:.0}:{:.2}", h.at_ms as f64 - hit.at_ms, hit.strength)?;
                    }
                }
                writeln!(out, ",{},{:.2}", v.style, v.duck)?;
            }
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
    pub fn start(
        stage: &'a Stage,
        seed: u64,
        path: Arc<std::sync::OnceLock<PathBuf>>,
    ) -> Option<Self> {
        // A stuck writer may outlive the close deadline. Don't accumulate
        // threads or rotate a file while the previous writer still owns it.
        let permit = stage.csv_slot.clone().try_acquire_owned().ok()?;
        let dir = stage.dir.clone();
        #[cfg(test)]
        let pause = stage.pause_csv.clone();
        Self::spawn(&stage.csv_dropped, move |rows| {
            let _permit = permit;
            let out = record(&dir, seed, &path)?;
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
            heard: conductor::audition_heard(0),
            view: Conductor::new(&[], 7, None).view(),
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

#[test]
fn audio_columns_are_sparse_and_hits_are_not_repeated() {
    let (send, recv) = mpsc::channel();
    let mut c = Conductor::new(&[], 7, None);
    let mut h = conductor::audition_heard(40);
    for ms in [0, 20, 100] {
        h.at_ms = ms + 40;
        c.step(&h, h.at_ms + 40);
        let view = c.view();
        send.send(Row {
            ms,
            heard: h,
            view,
            flow: view.kind,
            look: view.look,
            palette: view.palette,
            beat: true,
            held: false,
            send_ms: 1,
            reconnect: false,
            black: false,
            flashes: 0,
            master: 1.,
        })
        .unwrap();
    }
    drop(send);
    let mut out = Vec::new();
    drain(recv, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    let rows: Vec<Vec<_>> = text.lines().map(|l| l.split(',').collect()).collect();
    assert!(rows.iter().all(|r| r.len() == 24));
    assert_eq!(&rows[0][22..], ["s000", "1.00"]);
    assert_eq!(&rows[0][11..13], ["b", "g"]);
    assert_eq!(rows[0][19], "40:0.90");
    assert!(rows[1][14..22].iter().all(|v| v.is_empty()));
    assert_eq!(rows[2][18], "0.95");
    assert!(rows[2][19..22].iter().all(|v| v.is_empty()));
}
