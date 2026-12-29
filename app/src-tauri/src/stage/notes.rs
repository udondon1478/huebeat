use super::*;
#[cfg(test)]
mod tests;
use conductor::{ConductorView, Kind, LookId, PaletteId};
use std::collections::{BTreeMap, VecDeque};

const LIMIT: usize = 4000;

#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
enum Event {
    Peak,
    Palette,
    Swap,
    Pull(u64),
    Look,
    Hit,
}

impl Event {
    fn priority(self) -> usize {
        match self {
            Self::Peak => 2,
            Self::Swap | Self::Pull(_) | Self::Palette | Self::Look => 1,
            Self::Hit => 0,
        }
    }
}

// Keep the exact state under the cursor separate from the nearest event.
// A later peak must never change the description of the preceding build.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Scene {
    flow: Kind,
    look: LookId,
    palette: PaletteId,
    style: conductor::Style,
}

struct Span {
    start: u64,
    end: u64,
    segment: u64,
    scene: Scene,
}

#[derive(Clone, Copy, Deserialize, Serialize, Debug, PartialEq, Eq)]
pub enum Choice {
    Good,
    Different,
}

#[derive(Clone, Serialize)]
struct Moment {
    ms: u64,
    flow: &'static str,
    #[serde(skip)]
    csv_flow: Kind,
    look: String,
    palette: String,
    style: conductor::Style,
    nearest: Option<(u64, Event)>,
    choice: Option<Choice>,
}

#[derive(Default)]
pub(super) struct Review {
    pub path: Arc<std::sync::OnceLock<PathBuf>>,
    spans: Vec<Span>,
    events: [VecDeque<(u64, Event)>; 3],
    pull: Option<(u64, u64)>,
    saved: BTreeMap<u64, Moment>,
}

impl Review {
    // FIFO within each priority. No scan of the night's events on the send loop.
    fn push(&mut self, ms: u64, event: Event) {
        let rank = event.priority();
        if self.events.iter().map(VecDeque::len).sum::<usize>() == LIMIT {
            let Some(queue) = self.events[..=rank].iter_mut().find(|q| !q.is_empty()) else {
                return;
            };
            queue.pop_front();
        }
        self.events[rank].push_back((ms, event));
    }

    pub fn finish_pull(&mut self) {
        if let Some((at, _)) = self.pull.take() {
            let end = self.spans.last().map_or(at, |s| s.end);
            self.push(at, Event::Pull(end.saturating_sub(at)));
        }
    }

    // Capture transitions even when a late frame cannot be sent.
    pub fn capture(&mut self, ms: u64, segment: u64, changes: conductor::Changes) {
        if changes.peak {
            self.push(ms, Event::Peak);
        }
        if changes.palette {
            self.push(ms, Event::Palette);
        }
        if changes.swap {
            self.push(ms, Event::Swap);
        }
        if changes.look.is_some() {
            self.push(ms, Event::Look);
        }
        if changes.hit {
            self.push(ms, Event::Hit);
        }
        if self.pull.is_some_and(|(_, part)| part != segment) {
            self.finish_pull();
        }
        if changes.pull {
            self.pull = Some((ms, segment));
        }
        if changes.release {
            if let Some((at, _)) = self.pull.take() {
                self.push(at, Event::Pull(ms.saturating_sub(at)));
            }
        }
    }

    pub fn observe(&mut self, ms: u64, segment: u64, flow: Kind, v: ConductorView) {
        let scene = Scene {
            flow,
            look: v.look,
            palette: v.palette,
            style: v.style,
        };
        if let Some(last) = self.spans.last_mut().filter(|s| s.segment == segment) {
            last.end = ms;
            if last.scene == scene {
                last.end += 20;
                return;
            }
        }
        self.spans.push(Span {
            start: ms,
            end: ms + 20,
            segment,
            scene,
        });
    }

    fn moment(&self, ms: u64) -> Option<Moment> {
        let i = self.spans.partition_point(|s| s.start <= ms);
        let span = self.spans.get(i.checked_sub(1)?)?;
        if ms >= span.end {
            return None;
        }
        let scene = span.scene;
        let nearest = self
            .events
            .iter()
            .rev()
            .flatten()
            .min_by_key(|(at, _)| at.abs_diff(ms))
            .filter(|(at, _)| at.abs_diff(ms) <= 30_000)
            .copied();
        Some(Moment {
            ms,
            flow: run::flow(scene.flow),
            csv_flow: scene.flow,
            look: format!("{:?}", scene.look),
            palette: format!("{:?}", scene.palette),
            style: scene.style,
            nearest,
            choice: self.saved.get(&ms).and_then(|n| n.choice),
        })
    }

    fn toggle(&mut self, point: &mut Moment, choice: Choice) -> Result<(), ()> {
        let path = self.path.get().ok_or(())?;
        if !path.is_file() {
            return Err(());
        }
        let mut next = self.saved.clone();
        if point.choice == Some(choice) {
            point.choice = None;
            next.remove(&point.ms);
        } else {
            point.choice = Some(choice);
            next.insert(point.ms, point.clone());
        }
        let mut csv = String::from("ms,choice,flow,look,palette,style,event_ms,event,version\n");
        for n in next.values() {
            use std::fmt::Write;
            let event = n
                .nearest
                .map_or_else(|| ",".into(), |(at, e)| format!("{at},{e:?}"));
            writeln!(
                csv,
                "{},{:?},{:?},{},{},{},{},{}",
                n.ms,
                n.choice.unwrap(),
                n.csv_flow,
                n.look,
                n.palette,
                n.style,
                event,
                env!("CARGO_PKG_VERSION")
            )
            .unwrap();
        }
        crate::settings::write_atomic(&path.with_extension("notes.csv"), csv.as_bytes())
            .map_err(|_| ())?;
        self.saved = next;
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Snapshot {
    peaks: Vec<u64>,
    point: Option<Moment>,
    saved: Vec<Moment>,
    version: &'static str,
}

#[tauri::command]
pub async fn review_night(
    stage: tauri::State<'_, Arc<Stage>>,
    ms: Option<u64>,
    choice: Option<Choice>,
) -> Result<Option<Snapshot>, ()> {
    let review = {
        let s = stage.inner.lock().map_err(|_| ())?;
        if s.view.screen != "ended" || !s.view.restored || s.view.preview {
            return Err(());
        }
        stage
            .archive
            .lock()
            .map_err(|_| ())?
            .review
            .clone()
            .ok_or(())?
    };
    // No stage, archive or lamp locks during disk I/O.
    tokio::task::spawn_blocking(move || {
        let mut r = review.lock().map_err(|_| ())?;
        if r.path.get().is_none() {
            return Ok(None);
        }
        let mut point = ms.and_then(|t| r.moment(t));
        if let Some(choice) = choice {
            r.toggle(point.as_mut().ok_or(())?, choice)?;
        }
        Ok(Some(Snapshot {
            peaks: r.events[Event::Peak.priority()]
                .iter()
                .filter_map(|&(at, e)| (e == Event::Peak).then_some(at))
                .collect(),
            point,
            saved: r.saved.values().cloned().collect(),
            version: env!("CARGO_PKG_VERSION"),
        }))
    })
    .await
    .map_err(|_| ())?
}
