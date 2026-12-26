use super::*;
use crate::session::{input::Capture, input_selection};
use core_types::{AudioRead, BeatGrid, BeatSource, Heard};
use listen::{Final0, Listener, Neural};
// A gap needs a fresh tracker, not another 80 MB model load. Only the
// background inference threads ever wait for this mutex.
#[derive(Clone)]
struct SharedModel(Arc<Mutex<Final0>>);
impl listen::Model for SharedModel {
    fn predict(&mut self, mel: &[f32]) -> Result<listen::Output, listen::Error> {
        self.0
            .lock()
            .map_err(|_| "inference worker stopped")?
            .predict(mel)
    }
}
struct Beats(Option<Neural>);
impl BeatSource for Beats {
    fn push(&mut self, x: &[f32], t: f64) {
        if let Some(n) = &mut self.0 {
            n.push(x, t)
        }
    }
    fn latest(&self) -> Option<BeatGrid> {
        self.0.as_ref()?.latest()
    }
}
pub fn quiet(now: u64) -> Heard {
    Heard {
        at_ms: now,
        low: -100.,
        mid: -100.,
        high: -100.,
        loud: -100.,
        signal: false,
        grid: None,
    }
}
pub fn start(stage: &Stage, input: Input) -> tokio::sync::watch::Receiver<(Heard, bool, bool)> {
    let clock = stage.clock.clone();
    let model = stage.model.clone();
    let (tx, rx) = tokio::sync::watch::channel((quiet(clock.now_ms()), false, false));
    std::thread::spawn(move || {
        let model = if model.is_absolute() && model.join("onnxruntime.dll").is_file() {
            Final0::load(&model)
                .ok()
                .map(|m| SharedModel(Arc::new(Mutex::new(m))))
        } else {
            None
        };
        let selection = input_selection(input);
        while !tx.is_closed() {
            let source = crate::adapters::audio::source(
                clock.clone(),
                &selection,
                &crate::settings::defaults().settings.analyzer,
            );
            #[cfg(test)]
            let source: Box<dyn core_types::AudioSource> =
                if matches!(selection, core_types::InputSelection::Synthetic { .. }) {
                    Box::<super::signals::Signal>::default()
                } else {
                    source
                };
            let (mut capture, opened) = Capture::launch(source, selection.clone(), clock.clone());
            if !matches!(opened.blocking_recv(), Ok(Ok(()))) {
                tx.send_replace((quiet(clock.now_ms()), true, false));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            let mut listener: Option<Listener<Beats>> = None;
            let mut next = None;
            let mut missing = false;
            while !tx.is_closed() {
                let now = clock.now_ms();
                match capture.read(now) {
                    AudioRead::Block(b) => {
                        if next != Some((b.first_sample, b.sample_rate, b.channels)) {
                            let neural = model.clone().and_then(|m| Neural::live(m).ok());
                            missing = neural.is_none();
                            listener = Listener::new(
                                b.sample_rate,
                                b.channels,
                                b.captured_at_ms,
                                Beats(neural),
                            )
                            .ok();
                        }
                        next = Some((
                            b.first_sample + (b.interleaved.len() / b.channels as usize) as u64,
                            b.sample_rate,
                            b.channels,
                        ));
                        if let Some(l) = &mut listener {
                            let _ = l.push(&b.interleaved, |h| {
                                tx.send_replace((h, false, missing));
                            });
                        } else {
                            tx.send_replace((quiet(now), true, missing));
                        }
                    }
                    AudioRead::Pending => std::thread::sleep(Duration::from_millis(3)),
                    r => {
                        next = None;
                        listener = None;
                        tx.send_replace((quiet(now), matches!(r, AudioRead::Lost { .. }), missing));
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        }
    });
    rx
}
