use analysis::AudioBeatClock;
use core_types::{AudioBlock, AudioRead, BeatClock, BeatControl, GridSource, GridSync};

struct Pattern {
    rate: u32,
    next_sample: u64,
    beat_times: Vec<f64>,
    kick_mute: std::ops::Range<usize>,
    complex: bool,
    syncopation: bool,
    bass: bool,
    decay: f64,
    bass_level: f64,
    overlap: std::ops::Range<usize>,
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
            bass: false,
            decay: 25.,
            bass_level: 0.12,
            overlap: 0..0,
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
                    tone(age, 57.0, self.decay * 4.) * if weak { 0.035 } else { 0.7 }
                };
                if self.complex {
                    if self.bass {
                        sample += self.bass_level * tone(age - period * 0.5, 82.0, 130.0);
                    }
                    if self.overlap.contains(&beat) {
                        sample += 0.65 * tone((at - 100.0) % 500.0, 55.0, 100.0);
                    }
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
fn a_mark_for_the_old_tempo_is_not_an_inferred_downbeat_for_a_new_song() {
    let mut clock = AudioBeatClock::default();
    let mut p = Pattern::new(48_000, 120., 32, false, 0.);
    p.beat_times
        .extend((0..32).map(|i| 16_100. + f64::from(i) * 60_000. / 140.));
    while p.next_sample / 48 < 25_000 {
        let (input, now) = p.next();
        clock.feed(input, now);
        if now == 12100 {
            clock.control(BeatControl::MarkDownbeat, now).unwrap();
            assert!(clock.snapshot(now).next_bar_ms.is_some());
        }
    }
    let grid = clock.snapshot(25_000);
    assert!((grid.bpm.unwrap() - 140.).abs() < 0.3);
    assert!(grid.next_bar_ms.is_none());
}

#[test]
fn downbeat_mark_survives_an_already_corrected_half_beat_switch() {
    for bpm in [122., 128.] {
        let mut p = Pattern::new(48_000, bpm, 72, false, 0.);
        let period = 60_000. / bpm;
        for t in &mut p.beat_times[32..] {
            *t += period / 2.;
        }
        let mark = p.beat_times[44].round() as u64;
        let mut clock = AudioBeatClock::default();
        let mut marked = false;
        let mut bars = Vec::new();
        while p.next_sample / 48 < p.beat_times[66] as u64 {
            let (input, now) = p.next();
            if !marked && now >= mark {
                clock.control(BeatControl::MarkDownbeat, now).unwrap();
                marked = true;
            }
            let update = clock.feed(input, now);
            if marked {
                assert!(
                    update.grid.next_bar_ms.is_some(),
                    "lost bar at {bpm} BPM, {} ms after Y",
                    now - mark
                );
                bars.extend(update.downbeats);
            }
        }
        for beat in (48..=64).step_by(4) {
            assert!(
                bars.iter()
                    .any(|&t| (t as f64 - p.beat_times[beat]).abs() < 30.),
                "missing downbeat {beat} at {bpm} BPM"
            );
        }
    }
}

#[test]
fn abrupt_changes_relock_with_bass_hats_and_syncopation() {
    abrupt(25., 0.12);
}

#[test]
#[ignore = "full decay and bass sweep, use release mode"]
fn decay_and_bass_sweep() {
    for decay in [25., 35., 45., 60., 100., 120.] {
        for level in [0.12, 0.2, 0.3, 0.5] {
            abrupt(decay, level);
        }
    }
}

fn abrupt(decay: f64, level: f64) {
    for (from, to, shift, overlap) in [
        (120., 128., 0., 0),
        (126., 140., 0., 0),
        (120., 174., 0., 0),
        (120., 120., 250., 0),
        (120., 128., 0., 64),
    ] {
        let mut p = Pattern::new(48_000, from, 32, true, 0.);
        p.bass = true;
        p.decay = decay;
        p.bass_level = level;
        p.overlap = 32..32 + overlap;
        let start = 100. + 32. * 60_000. / from + shift;
        p.beat_times
            .extend((0..overlap + 48).map(|i| start + i as f64 * 60_000. / to));
        let change = 32 + overlap;
        let mut clock = AudioBeatClock::default();
        let mut cues = Vec::new();
        while p.next_sample / 48 < p.beat_times[change + 46] as u64 {
            let (input, now) = p.next();
            let update = clock.feed(input, now);
            if overlap > 0 && (start..p.beat_times[change]).contains(&(now as f64)) {
                assert!(
                    (update.grid.bpm.unwrap() - from as f32).abs() < 1.,
                    "mix at {now}: {:?}",
                    update.grid
                );
            }
            if now > p.beat_times[change + 22] as u64 {
                assert!(
                    (update.grid.bpm.unwrap() - to as f32).abs() <= 0.3,
                    "{from}->{to} at {now}: {:?}",
                    update.grid
                );
            }
            cues.extend(update.beats);
        }
        let locked = p.beat_times[change..change + 46]
            .windows(12)
            .position(|beats| {
                beats
                    .iter()
                    .all(|at| cues.iter().any(|&cue| (cue as f64 - at).abs() < 30.))
            });
        println!("complex {from}->{to} shift={shift} mix={overlap} decay={decay} bass={level}: {locked:?} beats");
        assert!(locked.is_some_and(|n| n <= if shift > 0. { 20 } else { 12 }));
    }
}

#[test]
fn tempo_ramp_over_64_beats_stays_in_phase() {
    let mut p = Pattern::new(48_000, 120., 24, true, 0.);
    let mut at = 12100.;
    for beat in 1..=80 {
        p.beat_times.push(at);
        at += 60_000. / (120. + f64::from(beat.min(64)) / 8.);
    }
    let mut clock = AudioBeatClock::default();
    let mut cues = Vec::new();
    while p.next_sample / 48 < at as u64 {
        let (input, now) = p.next();
        cues.extend(clock.feed(input, now).beats);
    }
    assert!(p.beat_times[24..]
        .iter()
        .all(|&t| cues.iter().any(|&c| (c as f64 - t).abs() < 30.)));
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
fn returning_from_manual_uses_the_new_song_even_after_mark_and_scale() {
    let mut clock = AudioBeatClock::default();
    let mut p = Pattern::new(48_000, 120., 24, false, 0.);
    p.beat_times
        .extend((0..32).map(|i| 12_100. + f64::from(i) * 60_000. / 140.));
    while p.next_sample / 48 < 21_000 {
        let (input, now) = p.next();
        if now == 10_000 {
            clock
                .control(BeatControl::Override(Some(100.)), now)
                .unwrap();
            clock.control(BeatControl::MarkDownbeat, now).unwrap();
            clock.control(BeatControl::Scale(2.), now).unwrap();
        }
        let grid = clock.feed(input, now).grid;
        if now >= 10_000 {
            assert_eq!(grid.bpm, Some(200.));
        }
    }
    clock.control(BeatControl::Override(None), 21_000).unwrap();
    let grid = clock.snapshot(21_000);
    assert_eq!(grid.source, GridSource::Audio);
    assert!((grid.bpm.unwrap() - 140.).abs() <= 0.3);
    assert!(closest(&p.beat_times, grid.next_beat_ms.unwrap()) <= 30.);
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
