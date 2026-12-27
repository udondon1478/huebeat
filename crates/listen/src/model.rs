use crate::{Frame, Frontend, Output, Tracker};
use core_types::{BeatGrid, BeatSource};
use ort::{session::Session, value::TensorRef};
use std::{
    collections::VecDeque,
    path::Path,
    sync::mpsc::{self, Receiver, SyncSender},
    time::Instant,
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub trait Model: Send {
    fn predict(&mut self, mel: &[f32]) -> Result<Output, Error>;
}
pub struct Final0(Session);
impl Final0 {
    /// Absolute path to the installer-owned model directory.
    pub fn load(dir: &Path) -> Result<Self, Error> {
        let dir = dir.canonicalize()?;
        ort::init_from(dir.join("onnxruntime.dll"))?.commit();
        Ok(Self(
            Session::builder()?
                .with_intra_threads(1)?
                .with_inter_threads(1)?
                .commit_from_file(dir.join("final0.onnx"))?,
        ))
    }
}
impl Model for Final0 {
    fn predict(&mut self, mel: &[f32]) -> Result<Output, Error> {
        let x = TensorRef::from_array_view(([1, 300, 128], mel))?;
        let y = self.0.run(ort::inputs![x])?;
        let mut out = [[0.; 300]; 2];
        for (i, v) in out.iter_mut().enumerate() {
            let (shape, data) = y
                .get(["beat", "downbeat"][i])
                .ok_or("missing output")?
                .try_extract_tensor::<f32>()?;
            if **shape != [1, 300] || !data.iter().all(|a| a.is_finite()) {
                return Err("invalid Beat This output".into());
            }
            v.copy_from_slice(data);
        }
        Ok(out)
    }
}
struct Job {
    end: u64,
    mel: Vec<f32>,
    rise: Vec<[f32; 3]>,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub calls: u64,
    pub last_ms: f64,
    pub slow: bool,
    pub errors: u64,
}
struct Estimate {
    end: u64,
    grid: Option<BeatGrid>,
    stats: Stats,
}
struct Engine<M> {
    model: M,
    tracker: Tracker,
    stats: Stats,
}
impl<M: Model> Engine<M> {
    fn run(&mut self, j: Job, live: bool) -> Estimate {
        let start = Instant::now();
        let mut grid = match self.model.predict(&j.mel) {
            Ok(out) => self.tracker.update(j.end, out, &j.rise),
            Err(_) => {
                self.stats.errors += 1;
                self.tracker = Tracker::default();
                None
            }
        };
        self.stats.calls += 1;
        self.stats.last_ms = start.elapsed().as_secs_f64() * 1000.;
        if live && self.stats.last_ms > 800. {
            self.stats.slow = true
        }
        if self.stats.slow {
            if let Some(g) = &mut grid {
                g.confidence *= 0.85
            }
        }
        Estimate {
            end: j.end,
            grid,
            stats: self.stats,
        }
    }
}
enum Backend {
    Live(SyncSender<Job>, Receiver<Estimate>, bool),
    Offline(Box<dyn FnMut(Job) -> Estimate + Send>),
}
pub struct Neural {
    backend: Backend,
    front: Frontend,
    frames: VecDeque<Frame>,
    partial: Vec<f32>,
    hops: u64,
    origin: Option<f64>,
    next: u64,
    estimate: Estimate,
}
impl Neural {
    /// Inference never runs on the producer thread. At most one job is in flight.
    pub fn live<M: Model + 'static>(model: M) -> std::io::Result<Self> {
        Self::live_notifying(model, || {})
    }
    pub(crate) fn live_notifying<M: Model + 'static>(
        model: M,
        published: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (tx, jobs) = mpsc::sync_channel(1);
        let (results, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("beat-this".into())
            .spawn(move || {
                #[cfg(windows)]
                crate::scheduling::background();
                let mut engine = Engine {
                    model,
                    tracker: Tracker::default(),
                    stats: Stats::default(),
                };
                while let Ok(job) = jobs.recv() {
                    if results.send(engine.run(job, true)).is_err() {
                        break;
                    }
                    published();
                }
            })?;
        Ok(Self::new(Backend::Live(tx, rx, false)))
    }
    /// File analysis waits for each window and is independent of machine load.
    pub fn offline<M: Model + 'static>(model: M) -> Self {
        let mut engine = Engine {
            model,
            tracker: Tracker::default(),
            stats: Stats::default(),
        };
        Self::new(Backend::Offline(Box::new(move |j| engine.run(j, false))))
    }
    fn new(backend: Backend) -> Self {
        Self {
            backend,
            front: Frontend::default(),
            frames: VecDeque::with_capacity(400),
            partial: Vec::with_capacity(441),
            hops: 0,
            origin: None,
            next: 300,
            estimate: Estimate {
                end: 0,
                grid: None,
                stats: Stats::default(),
            },
        }
    }
    pub fn stats(&self) -> Stats {
        self.estimate.stats
    }
    fn hop(&mut self) {
        let frame = self.front.push(self.partial.as_slice().try_into().unwrap());
        self.partial.clear();
        self.hops += 1;
        if self.hops == 1 {
            return;
        }
        if self.frames.len() == 400 {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
        let end = self.hops - 1;
        if let Backend::Live(_, rx, busy) = &mut self.backend {
            if let Ok(e) = rx.try_recv() {
                *busy = false;
                self.next = e.end + if e.stats.slow { 100 } else { 50 };
                self.estimate = e;
            }
            if *busy {
                return;
            }
        }
        if end < self.next {
            return;
        }
        let job = Job {
            end,
            mel: self
                .frames
                .iter()
                .skip(self.frames.len() - 300)
                .flat_map(|f| f.mel)
                .collect(),
            rise: self.frames.iter().map(|f| f.rise).collect(),
        };
        match &mut self.backend {
            Backend::Live(tx, _, busy) => {
                *busy = tx.try_send(job).is_ok();
            }
            Backend::Offline(run) => {
                self.estimate = run(job);
                self.next = end + 50
            }
        }
    }
}
impl BeatSource for Neural {
    fn push(&mut self, mut x: &[f32], first: f64) {
        self.origin.get_or_insert(first);
        while !x.is_empty() {
            let n = (441 - self.partial.len()).min(x.len());
            self.partial.extend_from_slice(&x[..n]);
            x = &x[n..];
            if self.partial.len() == 441 {
                self.hop()
            }
        }
    }
    fn latest(&self) -> Option<BeatGrid> {
        let mut g = self.estimate.grid?;
        let age = self.hops - self.estimate.end;
        if age >= 150 {
            return None;
        }
        let grace = if self.stats().slow { 110 } else { 65 };
        if age > grace {
            g.confidence *= (150 - age) as f32 / (150 - grace) as f32
        }
        let beats = ((self.hops as f64 * 20. - g.anchor_ms) / g.period_ms).round();
        g.anchor_ms += self.origin? + beats * g.period_ms;
        g.downbeat = g
            .downbeat
            .map(|v| (v as i64 + beats as i64).rem_euclid(4) as u8);
        Some(g)
    }
}
