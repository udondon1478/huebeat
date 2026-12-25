use analysis::AudioBeatClock;
use core_types::{AudioBlock, AudioRead, BeatClock, BeatControl, GridSource, GridSync};

struct Pattern {
    rate: u32,
    next_sample: u64,
    beat_times: Vec<f64>,
    kick_mute: std::ops::Range<usize>,
    complex: bool,
    syncopation: bool,
    gain: f32,
}

fn tone(age: f64, hz: f64, span: f64) -> f64 {
    if !(0.0..span).contains(&age) {
        return 0.0;
    }
    let envelope = (age / 2.0).min(1.0) * (-age * 4.0 / span).exp();
    (age * hz * std::f64::consts::TAU / 1000.0).sin() * envelope
}

impl Pattern {
    fn new(rate: u32, bpm: f64, beats: usize, complex: bool, ramp: f64) -> Self {
        let mut at = 100.0;
        let mut beat_times = Vec::new();
        for beat in 0..beats {
            beat_times.push(at);
            at += 60_000.0 / (bpm + ramp * beat as f64);
        }
        Self {
            rate,
            next_sample: 0,
            beat_times,
            kick_mute: 0..0,
            complex,
            syncopation: complex,
            gain: 1.0,
        }
    }

    fn next(&mut self) -> (AudioRead, u64) {
        let count = self.rate / 100;
        let first_sample = self.next_sample;
        let sample_ms = 1000.0 / self.rate as f64;
        let spans = &self.beat_times;
        let samples = (0..count)
            .map(|i| {
                let at = (first_sample + u64::from(i)) as f64 * sample_ms;
                let i = spans.partition_point(|&beat| beat <= at);
                if i == 0 || i >= spans.len() {
                    return 0.0;
                }
                let beat = i - 1;
                let age = at - spans[beat];
                let period = spans[i] - spans[beat];
                let weak = self.complex && beat % 4 == 2;
                let mut sample = if self.kick_mute.contains(&beat) {
                    0.0
                } else {
                    tone(age, 57.0, 100.0) * if weak { 0.035 } else { 0.7 }
                };
                if self.complex {
                    sample += 0.6 * tone(age - period * 0.5, 7900.0, 44.0);
                    if self.syncopation && (beat % 4 == 1 || beat % 4 == 3) {
                        sample += 0.45 * tone(age - period * 0.75, 230.0, 56.0);
                    }
                }
                sample as f32 * self.gain
            })
            .collect();
        self.next_sample += u64::from(count);
        (
            AudioRead::Block(AudioBlock {
                captured_at_ms: first_sample * 1000 / u64::from(self.rate),
                first_sample,
                sample_rate: self.rate,
                channels: 1,
                interleaved: samples,
                dropped_blocks: 0,
            }),
            self.next_sample * 1000 / u64::from(self.rate),
        )
    }
}

fn closest(beats: &[f64], at: u64) -> f64 {
    beats
        .iter()
        .map(|&b| (b - at as f64).abs())
        .fold(f64::INFINITY, f64::min)
}

fn measure(rate: u32, bpm: f64, complex: bool, ramp: f64, gain: f32) -> (f64, f64) {
    let mut pattern = Pattern::new(rate, bpm, 40, complex, ramp);
    pattern.gain = gain;
    let mut clock = AudioBeatClock::default();
    let mut errors = Vec::new();
    let mut bpm_error = 0.0_f64;
    while pattern.next_sample * 1000 / u64::from(rate) < pattern.beat_times[38] as u64 {
        let (input, now) = pattern.next();
        let update = clock.feed(input, now);
        if now > pattern.beat_times[16] as u64 {
            let beat = pattern
                .beat_times
                .partition_point(|&t| t <= now as f64)
                .saturating_sub(1);
            let actual = bpm + ramp * beat as f64;
            bpm_error =
                bpm_error.max((f64::from(update.grid.bpm.expect("grid must lock")) - actual).abs());
            errors.extend(
                update
                    .beats
                    .iter()
                    .map(|&at| closest(&pattern.beat_times, at)),
            );
            assert!(update.grid.next_bar_ms.is_none());
        }
    }
    errors.sort_by(f64::total_cmp);
    assert!(
        (20..=23).contains(&errors.len()),
        "cue count {}",
        errors.len()
    );
    let p95 = errors[(errors.len() * 95).div_ceil(100) - 1];
    println!("{rate} Hz / {bpm} BPM / complex={complex} / ramp={ramp} / gain={gain}: max BPM error {bpm_error:.3}, phase p95 {p95:.2} ms");
    (bpm_error, p95)
}

#[test]
fn steady_patterns_meet_tempo_and_phase_targets() {
    for rate in [44_100, 48_000] {
        for bpm in [120.0, 128.0, 174.0] {
            for complex in [false, true] {
                let (error, p95) = measure(rate, bpm, complex, 0.0, 1.0);
                assert!(error <= 0.3 && p95 <= 30.0);
            }
        }
    }
}

#[test]
fn gradually_changing_tempo_reports_tracking_error() {
    let (tempo_error, phase) = measure(48_000, 128.0, true, 0.10, 1.0);
    assert!(tempo_error <= 0.8 && phase <= 30.0);
}

#[test]
fn holds_through_32_bars_and_drop() {
    let mut pattern = Pattern::new(44_100, 128.0, 152, true, 0.0);
    pattern.kick_mute = 16..144;
    let mut clock = AudioBeatClock::default();
    let mut cues = 0;
    let mut drop_error = f64::INFINITY;
    while pattern.next_sample * 1000 / u64::from(pattern.rate) < pattern.beat_times[147] as u64 {
        let (input, now) = pattern.next();
        let update = clock.feed(input, now);
        for cue in update.beats {
            if closest(&pattern.beat_times[16..144], cue) < 90.0 {
                cues += 1;
                assert!(closest(&pattern.beat_times, cue) <= 30.0);
            }
            drop_error = drop_error.min((pattern.beat_times[144] - cue as f64).abs());
        }
        if now > pattern.beat_times[22] as u64 && now < pattern.beat_times[143] as u64 {
            assert_eq!(update.grid.sync, GridSync::Holding);
        }
    }
    println!("32-bar hold: {cues} cues, drop error {drop_error:.2} ms");
    assert_eq!(cues, 128);
    assert!(drop_error <= 30.0);
}

#[test]
fn manual_controls_survive_detection_and_silence() {
    let mut clock = AudioBeatClock::default();
    clock.control(BeatControl::Tap, 0).unwrap();
    clock.control(BeatControl::Tap, 600).unwrap();
    clock.control(BeatControl::MarkDownbeat, 600).unwrap();
    assert_eq!(clock.snapshot(601).beat_in_bar, Some(1));
    assert_eq!(clock.snapshot(601).next_bar_ms, Some(3000));
    clock.control(BeatControl::Scale(2.0), 601).unwrap();
    assert_eq!(clock.snapshot(601).bpm, Some(200.0));
    clock.control(BeatControl::Scale(0.5), 601).unwrap();
    clock.control(BeatControl::Nudge(12), 601).unwrap();
    clock.control(BeatControl::LatencyOffset(25), 601).unwrap();
    assert_eq!(clock.snapshot(638).next_beat_ms, Some(1237));
    clock.control(BeatControl::LatencyOffset(-25), 638).unwrap();
    assert_eq!(clock.snapshot(638).next_beat_ms, Some(1187));
    let mut pattern = Pattern::new(48_000, 128.0, 30, true, 0.0);
    while pattern.next_sample / 48 < 10_000 {
        let (input, now) = pattern.next();
        let update = clock.feed(input, now);
        assert_eq!(update.grid.bpm, Some(100.0));
        assert_eq!(update.grid.source, GridSource::Manual);
    }
    assert_eq!(clock.snapshot(10_000).next_bar_ms, Some(10_187));
    clock.control(BeatControl::Override(None), 10_000).unwrap();
    assert_eq!(clock.snapshot(10_000).source, GridSource::Audio);
    assert!(clock.snapshot(10_000).next_bar_ms.is_some());
    assert!((clock.snapshot(10_000).bpm.unwrap() - 128.0).abs() <= 0.3);
    clock.feed(
        AudioRead::Silent {
            since_ms: 10_000,
            next_sample: 48 * 19_000,
        },
        19_000,
    );
    assert_eq!(clock.snapshot(19_000).sync, GridSync::Free);
    assert!(clock.analysis_frame().unwrap().intensity < 0.1);
}

#[test]
fn silence_decays_then_automatically_recovers() {
    let mut clock = AudioBeatClock::default();
    let mut pattern = Pattern::new(48_000, 120.0, 50, false, 0.0);
    while pattern.next_sample / 48 < 7000 {
        let (input, now) = pattern.next();
        clock.feed(input, now);
    }
    let before = clock.analysis_frame().unwrap().intensity;
    assert_eq!(clock.snapshot(7000).sync, GridSync::Locked);
    clock.feed(
        AudioRead::Silent {
            since_ms: 7000,
            next_sample: 48 * 7500,
        },
        7500,
    );
    let quiet = clock.analysis_frame().unwrap().intensity;
    assert!(quiet < before);
    assert_ne!(clock.snapshot(7500).sync, GridSync::Free);
    pattern.next_sample = 48 * 7500;
    while pattern.next_sample / 48 < 8500 {
        let (input, now) = pattern.next();
        clock.feed(input, now);
    }
    assert!(clock.analysis_frame().unwrap().intensity > quiet);
    assert_eq!(clock.snapshot(8500).sync, GridSync::Locked);
    assert_eq!(
        clock
            .feed(
                AudioRead::Lost {
                    at_ms: 8500,
                    reason: "unplugged".into()
                },
                8500
            )
            .grid
            .sync,
        GridSync::Free
    );
}

#[test]
fn hats_only_have_no_reliable_beat_phase() {
    let mut clock = AudioBeatClock::default();
    let mut pattern = Pattern::new(48_000, 128.0, 20, true, 0.0);
    pattern.kick_mute = 0..20;
    pattern.syncopation = false;
    let mut acquired = false;
    while pattern.next_sample / 48 < 8000 {
        let (input, now) = pattern.next();
        acquired |= clock.feed(input, now).grid.sync != GridSync::Free;
    }
    assert!(!acquired, "offbeat hats must not select an arbitrary phase");
}

#[test]
fn marked_downbeat_survives_reacquisition_after_long_silence() {
    let mut clock = AudioBeatClock::default();
    let mut pattern = Pattern::new(48_000, 120.0, 70, false, 0.0);
    while pattern.next_sample / 48 < 6100 {
        let (input, now) = pattern.next();
        clock.feed(input, now);
    }
    clock.control(BeatControl::MarkDownbeat, 6100).unwrap();
    clock.feed(
        AudioRead::Silent {
            since_ms: 6100,
            next_sample: 48 * 16_000,
        },
        16_000,
    );
    assert_eq!(clock.snapshot(16_000).sync, GridSync::Free);
    pattern.next_sample = 48 * 16_000;
    while pattern.next_sample / 48 < 23_000 {
        let (input, now) = pattern.next();
        clock.feed(input, now);
    }
    let grid = clock.snapshot(23_000);
    assert_eq!(grid.sync, GridSync::Locked);
    assert!(grid.next_bar_ms.unwrap().abs_diff(24_100) < 10);
}

#[test]
fn manual_tempo_remains_fixed_when_long_silence_suspends_cues() {
    let mut clock = AudioBeatClock::default();
    clock
        .control(BeatControl::Override(Some(122.0)), 0)
        .unwrap();
    let update = clock.feed(
        AudioRead::Silent {
            since_ms: 0,
            next_sample: 384_000,
        },
        8000,
    );
    assert_eq!(update.grid.sync, GridSync::Free);
    assert_eq!(update.grid.bpm, Some(122.0));
    assert!(update.beats.is_empty());
    let mut pattern = Pattern::new(48_000, 120.0, 30, false, 0.0);
    pattern.next_sample = 384_000;
    let (input, now) = pattern.next();
    let update = clock.feed(input, now);
    assert_eq!(update.grid.sync, GridSync::Locked);
    assert_eq!(update.grid.bpm, Some(122.0));
}

#[test]
fn line_input_rates_and_levels() {
    for rate in [44_100, 48_000, 96_000] {
        let (error, phase) = measure(rate, 128.0, true, 0.0, 0.1);
        assert!(error <= 0.3 && phase <= 30.0);
    }
    let (error, phase) = measure(96_000, 128.0, true, 0.0, 1.3);
    assert!(error <= 0.3 && phase <= 30.0);
}
