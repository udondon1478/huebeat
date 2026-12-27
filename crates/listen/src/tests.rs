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
fn requires_all_three_checks_and_tracks_bar() {
    for (level, attack) in [(5., 6.), (3., 6.), (5., 0.)] {
        let mut tracker = Tracker::default();
        let mut rise = [[0.; 3]; 400];
        for i in (0..400).step_by(25) {
            rise[i][1] = attack
        }
        for end in [300, 350, 400] {
            let mut out = pulse(level);
            // Sliding a six-second window by one second shifts the bar by two beats.
            if end == 350 {
                out[1].rotate_right(50);
            }
            let g = tracker.update(end, out, &rise[..end as usize]).unwrap();
            assert_eq!(g.confidence > 0.75, end == 400 && level > 3. && attack > 0.);
            assert_eq!(g.downbeat, Some(if end == 350 { 1 } else { 3 }));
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
        let mut x = [0.; 1920];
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
