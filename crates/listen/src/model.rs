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
    /// Shared models delegate this call after acquiring their lock.
    fn timed_predict(&mut self, mel: &[f32]) -> (Result<Output, Error>, f64) {
        let start = Instant::now();
        let result = self.predict(mel);
        (result, start.elapsed().as_secs_f64() * 1000.)
    }
}

// design/v2/prototype/live.js. All positions and intervals are 20 ms hops.
struct Pace {
    slow: bool,
    run: u32,
    need: u32,
    left: Option<u64>,
}
impl Default for Pace {
    fn default() -> Self {
        Self {
            slow: false,
            run: 0,
            need: 5,
            left: None,
        }
    }
}
impl Pace {
    fn done(&mut self, ms: f64, end: u64) -> u64 {
        if !self.slow {
            self.run = if ms > 800. { self.run + 1 } else { 0 };
            if self.run >= 3 {
                self.need = if self.left.is_some_and(|left| end - left <= 15000) {
                    (self.need * 2).min(40)
                } else {
                    5
                };
                self.slow = true;
                self.run = 0;
            }
        } else {
            self.run = if ms < 600. { self.run + 1 } else { 0 };
            if self.run >= self.need {
                self.slow = false;
                self.run = 0;
                self.left = Some(end);
            }
        }
        if self.slow {
            100
        } else {
            50
        }
    }
}

fn fresh(age: u64, step: u64, lag: u64) -> f32 {
    ((step + lag + 25 + 85).saturating_sub(age) as f32 / 85.).min(1.)
}

#[derive(Default)]
struct Hush {
    run: u32,
    cut: Option<u64>,
    hush: u32,
    veil: Option<u64>,
}
impl Hush {
    fn step(&mut self, hop: u64, peak: f32) {
        if peak < 0.001 {
            self.run += 1;
        } else {
            if self.run > 15 {
                self.cut = Some(hop - 1);
                self.hush = self.run;
                if self.run > 20 {
                    self.veil = self.cut;
                }
            }
            self.run = 0;
        }
    }
    fn hides(&self, end: u64) -> bool {
        self.veil.is_some_and(|veil| end <= veil)
    }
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
    gap: Option<(u64, u32)>,
    mel: Vec<f32>,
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
    step: u64,
    grid: Option<BeatGrid>,
    stats: Stats,
}
struct Engine<M> {
    model: M,
    pace: Pace,
    tracker: Tracker,
    stats: Stats,
}
impl<M: Model> Engine<M> {
    fn run(&mut self, j: Job, live: bool) -> Estimate {
        let (result, ms) = self.model.timed_predict(&j.mel);
        let grid = match result {
            Ok(out) => self.tracker.update(j.end, out, j.gap),
            Err(_) => {
                self.stats.errors += 1;
                self.tracker = Tracker::default();
                None
            }
        };
        self.stats.calls += 1;
        self.stats.last_ms = ms;
        let step = if live { self.pace.done(ms, j.end) } else { 50 };
        self.stats.slow = self.pace.slow;
        Estimate {
            end: j.end,
            step,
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
    hush: Hush,
    lag: u64,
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
                    pace: Pace::default(),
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
            pace: Pace::default(),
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
            hush: Hush::default(),
            lag: 0,
            origin: None,
            next: 300,
            estimate: Estimate {
                end: 0,
                step: 50,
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
        self.hops += 1;
        let peak = self.partial.iter().map(|x| x.abs()).fold(0., f32::max);
        self.hush.step(self.hops, peak);
        self.partial.clear();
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
                self.next = e.end + e.step;
                self.lag = self.hops - e.end;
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
            gap: self.hush.cut.map(|at| (at, self.hush.hush)),
            mel: self
                .frames
                .iter()
                .skip(self.frames.len() - 300)
                .flat_map(|f| f.mel)
                .collect(),
        };
        match &mut self.backend {
            Backend::Live(tx, _, busy) => {
                *busy = tx.try_send(job).is_ok();
            }
            Backend::Offline(run) => {
                self.estimate = run(job);
                self.lag = self.hops - end;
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
        if self.hush.hides(self.estimate.end) {
            return None;
        }
        let factor = fresh(age, self.estimate.step, self.lag);
        if factor == 0. {
            return None;
        }
        g.confidence *= factor;
        let beats = ((self.hops as f64 * 20. - g.anchor_ms) / g.period_ms).round();
        g.anchor_ms += self.origin? + beats * g.period_ms;
        g.downbeat = g
            .downbeat
            .map(|v| (v as i64 + beats as i64).rem_euclid(4) as u8);
        Some(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pace_contract() {
        let mut pace = Pace::default();
        let mut count = 0;
        for line in include_str!("../../../design/v2/contract/expected-pace.csv")
            .lines()
            .skip(1)
        {
            let mut fields = line.split(',');
            let ms = fields.next().unwrap().parse().unwrap();
            let end = fields.next().unwrap().parse().unwrap();
            let step: u64 = fields.next().unwrap().parse().unwrap();
            assert_eq!(pace.done(ms, end), step, "{line}");
            assert_eq!(pace.slow, fields.next() == Some("1"), "{line}");
            count += 1;
        }
        assert_eq!(count, 238);
    }

    #[test]
    fn fresh_contract() {
        let mut count = 0;
        for line in include_str!("../../../design/v2/contract/expected-fresh.csv")
            .lines()
            .skip(1)
        {
            let mut fields = line.split(',');
            let age = fields.next().unwrap().parse().unwrap();
            let step = fields.next().unwrap().parse().unwrap();
            let lag = fields.next().unwrap().parse().unwrap();
            let expected: f32 = fields.next().unwrap().parse().unwrap();
            assert!((fresh(age, step, lag) - expected).abs() < 1e-6, "{line}");
            count += 1;
        }
        assert_eq!(count, 110);
    }

    #[test]
    fn hush_contract() {
        let mut h = Hush::default();
        let mut count = 0;
        for line in include_str!("../../../design/v2/contract/expected-hush.csv")
            .lines()
            .skip(1)
        {
            let mut fields = line.split(',');
            let hop: u64 = fields.next().unwrap().parse().unwrap();
            let peak = fields.next().unwrap().parse().unwrap();
            h.step(hop, peak);
            let cut = fields.next().unwrap();
            assert_eq!(
                h.cut,
                (!cut.is_empty()).then(|| cut.parse().unwrap()),
                "{line}"
            );
            assert_eq!(
                h.hush,
                fields.next().unwrap().parse::<u32>().unwrap(),
                "{line}"
            );
            for d in [1, 0, 30] {
                assert_eq!(
                    h.hides(hop.saturating_sub(d)),
                    fields.next() == Some("1"),
                    "{line}"
                );
            }
            count += 1;
        }
        assert_eq!(count, 500);
    }

    #[test]
    fn hush_counts_first_hop_and_absolute_peak_of_last_sample() {
        let mut n = Neural::new(Backend::Offline(Box::new(|_| unreachable!())));
        n.push(&[0.; 441 * 16], 0.);
        let mut x = [0.; 441];
        x[440] = -0.001;
        n.push(&x, 320.);
        assert_eq!((n.hush.cut, n.hush.hush), (Some(16), 16));
    }
}
