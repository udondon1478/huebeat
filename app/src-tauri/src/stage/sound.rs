use super::*;
use crate::adapters::{input::Capture, input_selection};
use core_types::{AudioRead, BeatGrid, BeatSource, Heard};
use listen::{Final0, Listener, Neural};
// A gap needs a fresh tracker, not another 80 MB model load. Only the
// background inference threads ever wait for this mutex.
#[derive(Clone)]
struct SharedModel(Arc<Mutex<Final0>>);
impl listen::Model for SharedModel {
    fn predict(&mut self, mel: &[f32]) -> Result<listen::Output, listen::Error> {
        self.timed_predict(mel).0
    }
    fn timed_predict(&mut self, mel: &[f32]) -> (Result<listen::Output, listen::Error>, f64) {
        match self.0.lock() {
            Ok(mut model) => model.timed_predict(mel),
            Err(_) => (Err("inference worker stopped".into()), 0.),
        }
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
        hits: [None; 3],
        at_ms: now,
        low: -100.,
        mid: -100.,
        high: -100.,
        loud: -100.,
        signal: false,
        grid: None,
    }
}
pub fn stopped(rx: &tokio::sync::watch::Receiver<(Heard, bool, bool)>) -> bool {
    rx.has_changed().is_err()
}

#[test]
fn worker_exit_is_distinct_from_silence() {
    let (tx, rx) = tokio::sync::watch::channel((quiet(0), false, false));
    assert!(!stopped(&rx));
    drop(tx);
    assert!(stopped(&rx));
    let t = Trouble {
        audio_stopped: stopped(&rx),
        ..Default::default()
    };
    assert!(t.choose(0, false).unwrap().contains("音の処理"));
}

pub fn start(stage: &Stage, input: Input) -> tokio::sync::watch::Receiver<(Heard, bool, bool)> {
    let clock = stage.clock.clone();
    let slots = stage.capture_slots.clone();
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
        #[cfg(windows)]
        let _priority = listen::AudioThread::register().ok();
        #[cfg(any(test, feature = "isolated-desktop"))]
        let mut injected = false;
        while !tx.is_closed() {
            let Ok(slot) = slots.clone().try_acquire_owned() else {
                tx.send_replace((quiet(clock.now_ms()), true, false));
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let source = crate::adapters::audio::source(clock.clone(), &selection);
            #[cfg(any(test, feature = "isolated-desktop"))]
            let source: Box<dyn core_types::AudioSource> =
                if matches!(selection, core_types::InputSelection::Synthetic { .. }) {
                    Box::new(super::signals::Signal::new(std::mem::replace(
                        &mut injected,
                        true,
                    )))
                } else {
                    source
                };
            let (mut capture, _opened) =
                Capture::launch_guarded(source, selection.clone(), clock.clone(), Some(slot));
            let mut sync = super::sync::SampleClock::default();
            let mut origin = 0;
            let mut last_data = clock.now_ms();
            let mut listener: Option<Listener<Beats>> = None;
            let mut next = None;
            let mut missing = false;
            while !tx.is_closed() {
                let now = clock.now_ms();
                if capture.stopped(now)
                    || (!matches!(selection, core_types::InputSelection::Loopback { .. })
                        && now.saturating_sub(last_data) >= 2000)
                {
                    break;
                }
                let data = capture.read(now);
                if matches!(selection, core_types::InputSelection::Loopback { .. })
                    && now.saturating_sub(last_data) >= 5000
                {
                    // A suspended endpoint can remain pending forever. Reopen quietly.
                    break;
                }
                if !matches!(data, AudioRead::Pending) {
                    last_data = now;
                }
                match data {
                    AudioRead::Block(b) => {
                        if next != Some((b.first_sample, b.sample_rate, b.channels))
                            || !sync.observe(
                                b.first_sample.saturating_sub(origin),
                                b.sample_rate,
                                b.captured_at_ms,
                            )
                        {
                            origin = b.first_sample;
                            sync.reset(b.captured_at_ms);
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
                                tx.send_replace((sync.adjust(h), false, missing));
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
            let capture_failed = capture.stopped(clock.now_ms());
            drop(capture);
            if !tx.is_closed() {
                let lost = !matches!(selection, core_types::InputSelection::Loopback { .. })
                    || capture_failed;
                tx.send_replace((quiet(clock.now_ms()), lost, false));
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
    rx
}
