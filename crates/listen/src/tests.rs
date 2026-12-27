use super::*;
use core_types::{BeatGrid, BeatSource};
use std::{path::Path, time::Duration};

fn pulse(strength: f32) -> Output {
    let mut out = [[-8.; 300]; 2];
    for i in (0..300).step_by(25) {
        out[0][i] = strength;
        if i % 100 == 0 {
            out[1][i] = 5.;
        }
    }
    out
}
#[test]
fn pulse_confidence_and_bar() {
    for (level, expected) in [
        (5., [0.897, 0.932, 0.967]),
        (3., [0.876, 0.911, 0.946]),
        (0., [0.; 3]),
        (-1., [0.; 3]),
    ] {
        let mut tracker = Tracker::default();
        for (end, conf) in [300, 350, 400].into_iter().zip(expected) {
            let mut out = pulse(level);
            if end == 350 {
                out[1].rotate_right(50);
            }
            let g = tracker.update(end, out, None);
            if level < 0. {
                assert!(g.is_none());
                continue;
            }
            let g = g.unwrap();
            assert!((g.confidence - conf).abs() < 0.001);
            assert_eq!(g.downbeat, Some(if end == 350 { 2 } else { 0 }));
            assert!((g.period_ms - 500.).abs() < 0.01);
        }
    }
}
struct Empty;
impl BeatSource for Empty {
    fn push(&mut self, _: &[f32], _: f64) {}
    fn latest(&self) -> Option<BeatGrid> {
        None
    }
}
#[test]
fn wav_contract() {
    let path = std::env::temp_dir().join(format!("listen-{}.wav", std::process::id()));
    let mut w = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 2,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..88200 {
        w.write_sample(0_i16).unwrap()
    }
    w.finalize().unwrap();
    let (mut h, mut g) = (vec![], vec![]);
    let mut hits = vec![];
    wav_csv(&path, Empty, &mut h, &mut g, &mut hits).unwrap();
    assert_eq!(hits, b"at_ms,band,hit_ms,strength\n");
    std::fs::remove_file(path).unwrap();
    let h = String::from_utf8(h).unwrap();
    assert_eq!(h.lines().count(), 51);
    assert!(h.starts_with("at_ms,low,mid,high,loud,signal\n20,"));
    assert!(h.lines().all(|l| l.ends_with(",0") || l.starts_with("at_")));
    assert_eq!(
        String::from_utf8(g).unwrap(),
        "at_ms,period_ms,anchor_ms,downbeat,confidence\n1000,,,,0\n"
    );
}
#[test]
fn all_rates_and_channel_counts() {
    for rate in [44100, 48000, 96000] {
        for ch in [1, 2, 6] {
            let mut l = Listener::new(rate, ch, 700, Empty).unwrap();
            let x: Vec<_> = (0..rate / 5)
                .flat_map(|i| {
                    let t = i as f32 * std::f32::consts::TAU / rate as f32;
                    std::iter::repeat_n(
                        0.2 * ((70. * t).sin() + (900. * t).sin() + (6000. * t).sin()),
                        ch as usize,
                    )
                })
                .collect();
            let mut n = 0;
            for block in x.chunks(71 * ch as usize) {
                l.push(block, |h| {
                    n += 1;
                    assert_eq!(h.at_ms, 700 + n * 20);
                    if n >= 5 {
                        assert!(h.signal);
                        for v in [h.low, h.mid, h.high] {
                            assert!((v + 15.23).abs() < 0.12, "{rate} {v}")
                        }
                    }
                })
                .unwrap();
            }
            assert_eq!(n, 10);
        }
    }
}
#[test]
fn offline_inference_keeps_one_second_steps_even_when_slow() {
    struct Slow;
    impl Model for Slow {
        fn predict(&mut self, _: &[f32]) -> Result<Output, Error> {
            Ok(pulse(5.))
        }
        fn timed_predict(&mut self, mel: &[f32]) -> (Result<Output, Error>, f64) {
            (self.predict(mel), 900.)
        }
    }
    let mut n = Neural::offline(Slow);
    for hop in 1_u64..=501 {
        n.push(&[0.002; 441], 0.);
        assert_eq!(n.stats().calls, hop.saturating_sub(251) / 50);
        assert!(!n.stats().slow);
    }
    assert_eq!(n.stats().last_ms, 900.);
}

#[test]
fn neural_delayed_updates_hold_confidence_and_hide_pre_gap_results() {
    // Release each result exactly 45 hops (900 ms) after its window ends.
    // Synchronize with the worker instead of depending on wall-clock sleeps.
    struct Delayed(std::sync::mpsc::Receiver<()>);
    impl Model for Delayed {
        fn predict(&mut self, _: &[f32]) -> Result<Output, Error> {
            self.0.recv()?;
            Ok(pulse(5.))
        }
        fn timed_predict(&mut self, mel: &[f32]) -> (Result<Output, Error>, f64) {
            (self.predict(mel), 900.)
        }
    }
    let (release, wait) = std::sync::mpsc::channel();
    let (published, ready) = std::sync::mpsc::channel();
    let mut n = Neural::live_notifying(Delayed(wait), move || {
        let _ = published.send(());
    })
    .unwrap();
    let mut last = None;
    for hop in 1..=546 {
        let update = matches!(hop, 345 | 395 | 445 | 545);
        if update {
            release.send(()).unwrap();
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        // The fourth window ends at 500, before this gap.
        let sample = if (501..=525).contains(&hop) {
            0.
        } else {
            0.002
        };
        n.push(&[sample; 441], 0.);
        if hop >= 526 {
            assert!(n.latest().is_none(), "hop {hop}");
        } else if hop >= 345 {
            let confidence = n.latest().unwrap().confidence;
            if update {
                assert_eq!(n.stats().last_ms, 900.);
                assert_eq!(n.stats().slow, hop >= 445);
                assert!(confidence > 0.89);
                last = Some(confidence);
            }
            assert_eq!(Some(confidence), last, "hop {hop}");
        }
    }
    assert_eq!(n.stats().calls, 4);
}

#[test]
fn stalled_worker_never_blocks_or_preserves_old_confidence() {
    struct Block(std::sync::mpsc::Receiver<()>);
    impl Model for Block {
        fn predict(&mut self, _: &[f32]) -> Result<Output, Error> {
            self.0.recv()?;
            Ok(pulse(6.))
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let (published, ready) = std::sync::mpsc::channel();
    let worker = Neural::live_notifying(Block(rx), move || {
        let _ = published.send(());
    })
    .unwrap();
    let mut l = Listener::new(48000, 2, 0, worker).unwrap();
    let mut count = 0;
    let mut confidence = vec![];
    for i in 0..570 {
        if i == 300 {
            tx.send(()).unwrap();
        }
        let mut x = [0.002; 1920];
        if i % 25 == 0 {
            x[0] = 1.;
            x[1] = 1.;
        }
        l.push(&x, |h| {
            count += 1;
            confidence.push(h.grid.map_or(0., |g| g.confidence))
        })
        .unwrap();
        if i == 300 {
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    }
    assert_eq!(count, 570);
    assert!(confidence[320] > 0.);
    assert!(confidence[420] < confidence[320]);
    assert_eq!(confidence[500], 0.);
}

#[test]
#[ignore = "requires the staged final0 model and runtime"]
fn model_across_rates() {
    let dir = std::env::var("LISTEN_MODEL_DIR").unwrap();
    for (rate, ch) in [(44100, 2), (48000, 2), (96000, 6)] {
        let model = Final0::load(Path::new(&dir)).unwrap();
        let mut l = Listener::new(rate, ch, 0, Neural::offline(model)).unwrap();
        let mut g = None;
        for i in 0..501 {
            let x: Vec<_> = (0..rate / 50)
                .flat_map(|j| {
                    let t = ((i * rate / 50 + j) % (rate / 2)) as f32 / rate as f32;
                    let y = (std::f32::consts::TAU * (56. * t - 1.8 * (-70. * t).exp())).sin()
                        * (-16. * t).exp();
                    std::iter::repeat_n(y, ch as usize)
                })
                .collect();
            l.push(&x, |h| g = h.grid).unwrap();
        }
        let g = g.unwrap();
        println!("{rate} {ch} {g:?}");
        assert!(
            (g.period_ms - 500.).abs() < 3.
                && (g.anchor_ms - 10000.).abs() < 35.
                && g.confidence >= 0.75
        );
    }
}
#[test]
fn grid_contract() {
    let data = include_bytes!("../../../design/v2/contract/grid-logits.pcm");
    let ends = include_str!("../../../design/v2/contract/grid-windows.csv");
    let expected = include_str!("../../../design/v2/contract/expected-grid.csv");
    assert_eq!(data.len(), 1112 * 1200);
    assert_eq!(ends.lines().count(), 1113);
    assert_eq!(expected.lines().count(), 1113);
    let mut tracker = Tracker::default();
    for (i, (end, row)) in ends.lines().zip(expected.lines()).skip(1).enumerate() {
        let cols: Vec<_> = row.split(',').collect();
        let fields: Vec<_> = end.split(',').collect();
        assert_eq!(fields.len(), 3);
        let end = fields[0];
        let gap = (!fields[1].is_empty())
            .then(|| (fields[1].parse().unwrap(), fields[2].parse().unwrap()));
        assert_eq!(cols[0], end);
        let out = std::array::from_fn(|k| {
            std::array::from_fn(|j| {
                let pos = i * 1200 + k * 600 + j * 2;
                i16::from_le_bytes([data[pos], data[pos + 1]]) as f32 / 1000.
            })
        });
        let got = tracker.update(end.parse().unwrap(), out, gap);
        assert_eq!(
            got.is_none(),
            cols[1].is_empty(),
            "window {i}: {row} {got:?}"
        );
        if let Some(g) = got {
            assert!(
                (g.period_ms - cols[1].parse::<f64>().unwrap()).abs() < 0.01,
                "{i}: {row} {g:?}"
            );
            assert!(
                (g.anchor_ms - cols[2].parse::<f64>().unwrap()).abs() < 0.05,
                "{i}: {row} {g:?}"
            );
            assert_eq!(
                g.downbeat.map(|x| x.to_string()).unwrap_or_default(),
                cols[3],
                "window {i}"
            );
            assert!(
                (g.confidence - cols[4].parse::<f32>().unwrap()).abs() < 0.0001,
                "{i}: {row} {g:?}"
            );
        }
    }
}
