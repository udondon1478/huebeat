use super::*;
use crate::adapters::{input::Capture, input_selection};
use core_types::{AudioRead, BeatGrid, BeatSource, Heard};
use listen::{Final0, Listener, Neural};
// A long gap needs a fresh tracker, not another 80 MB model load. Only the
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

// Keep the last real sample position. Silent notifications can run ahead
// of delayed audio, so only a real block can confirm the missing length.
#[derive(Default)]
struct Bridge {
    next: Option<(u64, u32, u16)>,
}
impl Bridge {
    fn block(&mut self, first: u64, frames: u64, rate: u32, channels: u16) -> Option<u64> {
        let (next, old_rate, old_channels) = self.next.replace((first + frames, rate, channels))?;
        let gap = first.checked_sub(next)?;
        (rate == old_rate && channels == old_channels && gap <= u64::from(rate) * 2).then_some(gap)
    }
    fn silent(&mut self, next: u64) -> bool {
        if self
            .next
            .is_some_and(|(last, rate, _)| next.saturating_sub(last) > u64::from(rate) * 2)
        {
            self.next = None;
        }
        self.next.is_some()
    }
}

fn fill_gap(listener: &mut Listener<Beats>, mut frames: u64, channels: u16) {
    let zeros = [0.; 4096];
    let channels = usize::from(channels);
    while frames > 0 {
        let n = (frames as usize).min(zeros.len() / channels);
        if n == 0 {
            let _ = listener.push(&vec![0.; channels], |_| {});
            frames -= 1;
        } else {
            let _ = listener.push(&zeros[..n * channels], |_| {});
            frames -= n as u64;
        }
    }
}

fn silence(
    bridge: &mut Bridge,
    listener: &mut Option<Listener<Beats>>,
    next: u64,
    now: u64,
) -> Heard {
    if !bridge.silent(next) {
        *listener = None;
    }
    quiet(now)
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
            let mut bridge = Bridge::default();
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
                        let aligned = listener.is_some()
                            && sync.observe(
                                b.first_sample.saturating_sub(origin),
                                b.sample_rate,
                                b.captured_at_ms,
                            );
                        let gap = bridge.block(
                            b.first_sample,
                            (b.interleaved.len() / b.channels as usize) as u64,
                            b.sample_rate,
                            b.channels,
                        );
                        if let Some((frames, l)) = gap.filter(|_| aligned).zip(listener.as_mut()) {
                            if frames > 0 {
                                fill_gap(l, frames, b.channels);
                            }
                        } else {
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
                        if let Some(l) = &mut listener {
                            let _ = l.push(&b.interleaved, |h| {
                                tx.send_replace((sync.adjust(h), false, missing));
                            });
                        } else {
                            tx.send_replace((quiet(now), true, missing));
                        }
                    }
                    AudioRead::Pending => std::thread::sleep(Duration::from_millis(3)),
                    AudioRead::Silent { next_sample, .. } => {
                        tx.send_replace((
                            silence(&mut bridge, &mut listener, next_sample, now),
                            false,
                            missing,
                        ));
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    AudioRead::Lost { .. } => {
                        bridge = Bridge::default();
                        listener = None;
                        tx.send_replace((quiet(now), true, missing));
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

#[test]
fn bridge_contract() {
    let mut bridge = Bridge::default();
    for line in include_str!("../../../../design/v2/contract/expected-bridge.csv")
        .lines()
        .skip(1)
    {
        let fields: Vec<_> = line.split(',').collect();
        let at = fields[1].parse().unwrap();
        match fields[0] {
            "silent" => assert_eq!(bridge.silent(at), fields[6] == "1", "{line}"),
            "block" => {
                let gap = bridge.block(
                    at,
                    fields[2].parse().unwrap(),
                    fields[3].parse().unwrap(),
                    fields[4].parse().unwrap(),
                );
                assert_eq!(
                    gap,
                    (!fields[5].is_empty()).then(|| fields[5].parse().unwrap()),
                    "{line}"
                );
            }
            _ => panic!("{line}"),
        }
    }
}

#[test]
fn silence_only_emits_quiet_and_padding_never_replays_heard() {
    let mut bridge = Bridge::default();
    let mut listener = Some(Listener::new(48000, 2, 0, Beats(None)).unwrap());
    assert_eq!(bridge.block(0, 960, 48000, 2), None);
    listener
        .as_mut()
        .unwrap()
        .push(&[0.2; 1920], |_| {})
        .unwrap();
    for i in 1..=75 {
        let now = 20 + i * 20;
        let h = silence(&mut bridge, &mut listener, 960 + i * 960, now);
        assert_eq!(h, quiet(now));
        assert!(listener.is_some());
    }
    let gap = bridge.block(72960, 960, 48000, 2).unwrap();
    let l = listener.as_mut().unwrap();
    fill_gap(l, gap, 2);
    let mut times = Vec::new();
    l.push(&[0.2; 1920], |h| times.push(h.at_ms)).unwrap();
    assert_eq!(times, [1540]);
    silence(&mut bridge, &mut listener, 73920 + 96001, 3541);
    assert!(listener.is_none());
}
