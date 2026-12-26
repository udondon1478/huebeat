use core_types::{
    sim::{ClickGrid, ClickSource, ManualClock},
    AudioSource, BeatClock, BeatUpdate, Clock, Color, FrameGovernor, FrameMode, Grid, GridSource,
    GridSync, InputSelection, LightChannel, LightFrame, Operation, OutputLamp, Palette,
    SafetyPolicy,
};
use effects::{scene_score, CueWhen, OutputGovernor, Scene, ShowEngine};
use std::collections::VecDeque;

fn lamps(count: u8, clustered: bool) -> Vec<OutputLamp> {
    (0..count)
        .map(|id| OutputLamp {
            id: id.to_string(),
            name: id.to_string(),
            archetype: None,
            channels: vec![id],
            position: Some(if clustered {
                [0.9, 0.9, 0.9]
            } else {
                [-(id as f32), 0.0, id as f32]
            }),
        })
        .collect()
}

fn palette(color: Color) -> Palette {
    Palette {
        name: "fixture".into(),
        colors: vec![color; 4],
    }
}

fn white() -> Palette {
    palette(Color::new(255, 255, 255))
}

fn update(time: u64, bpm: f32, downbeat: bool) -> BeatUpdate {
    BeatUpdate {
        grid: Grid {
            source: GridSource::Audio,
            sync: GridSync::Locked,
            bpm: Some(bpm),
            confidence: 1.0,
            next_beat_ms: None,
            next_bar_ms: None,
            beat_in_bar: None,
            phase: None,
        },
        beats: vec![time],
        downbeats: if downbeat { vec![time] } else { vec![] },
        band_hits: vec![],
    }
}

fn gray(levels: &[f32]) -> LightFrame {
    LightFrame {
        channels: levels
            .iter()
            .enumerate()
            .map(|(i, &level)| LightChannel {
                lamp_id: i.to_string(),
                channel_id: i as u8,
                rgb: [level; 3],
            })
            .collect(),
    }
}

#[test]
fn room_waves_keep_a_lit_head_in_ribbon_and_bulb_layouts() {
    let placements = [
        (0.50, 0.75, [0.10, 0.91, 0.36, 0.70]),
        (0.00, 0.75, [0.88, 0.73, 0.69, 0.96]),
        (0.65, 0.12, [0.20, 0.28, 0.65, 0.82]),
    ];
    let period = 60_000.0 / 128.0;
    for (ribbon_x, ribbon_z, bulbs) in placements {
        for count in 1..=4 {
            let mut outputs = lamps(count + 1, false);
            outputs[0].position = Some([ribbon_x, 0.0, ribbon_z]);
            for (lamp, x) in outputs[1..].iter_mut().zip(bulbs) {
                lamp.position = Some([x, 0.0, 0.65]);
            }
            let position = |channel: u8| outputs[usize::from(channel)].position.unwrap()[0];
            for brightness_limit in [0.30, 1.0] {
                let policy = SafetyPolicy {
                    brightness_limit,
                    ..SafetyPolicy::default()
                };
                for (scene, floor) in [(Scene::Sweep, 0.05), (Scene::Afterglow, 0.12)] {
                    let mut show = ShowEngine::new(&outputs, scene, |_| white());
                    let mut previous = None;
                    let mut next = 0;
                    for now in (0..(12.0 * period) as u64).step_by(17) {
                        let due = (next as f32 * period).round() as u64;
                        if now >= due {
                            show.ingest(&update(due, 128.0, next % 4 == 0), now, &policy);
                            next += 1;
                        }
                        let frame = show.tick(now, &policy, false);
                        if frame.general_limited {
                            assert_eq!(previous.as_ref(), Some(&frame.frame));
                        }
                        previous = Some(frame.frame.clone());
                        assert!(!frame.red_limited);
                        let mut active_x = Vec::new();
                        let floor = floor * brightness_limit;
                        for lamp in &frame.frame.channels {
                            if lamp.rgb[0] - floor > 0.0001
                                && !active_x.contains(&position(lamp.channel_id))
                            {
                                active_x.push(position(lamp.channel_id));
                            }
                            for same_x in frame.frame.channels.iter().filter(|other| {
                                position(other.channel_id) == position(lamp.channel_id)
                            }) {
                                assert_eq!(lamp.rgb, same_x.rgb);
                            }
                        }
                        assert!(
                            (1..=2).contains(&active_x.len()),
                            "{scene:?} {count} bulbs {now} ms"
                        );
                        if now == 0 {
                            let end = if scene == Scene::Sweep {
                                outputs
                                    .iter()
                                    .map(|lamp| lamp.position.unwrap()[0])
                                    .fold(1.0, f32::min)
                            } else {
                                outputs
                                    .iter()
                                    .map(|lamp| lamp.position.unwrap()[0])
                                    .fold(-1.0, f32::max)
                            };
                            assert_eq!(active_x, [end]);
                        }
                        let peak = frame
                            .frame
                            .channels
                            .iter()
                            .map(|lamp| lamp.rgb[0])
                            .fold(0.0, f32::max);
                        assert!(peak - floor >= 0.024, "wave disappeared between kicks {scene:?} {count} {brightness_limit} {now} {peak} {floor}");
                    }
                }
            }
        }
    }
}

fn mean_light(frame: &LightFrame) -> f32 {
    frame
        .channels
        .iter()
        .map(|lamp| {
            let [r, g, b] = lamp.rgb;
            0.2126 * r + 0.7152 * g + 0.0722 * b
        })
        .sum::<f32>()
        / frame.channels.len() as f32
}

#[test]
fn calm_breathes_once_per_bar_across_bar_lines() {
    let policy = SafetyPolicy::default();
    let mut show = ShowEngine::new(&lamps(4, true), Scene::Calm, |_| white());
    let light: Vec<_> = (0..=6000)
        .step_by(20)
        .map(|now| {
            if now % 500 == 0 {
                show.ingest(&update(now, 120.0, now % 2000 == 0), now, &policy);
            }
            let result = show.tick(now, &policy, false);
            assert!(!result.general_limited && !result.red_limited);
            mean_light(&result.frame)
        })
        .collect();
    for bar in 0..3 {
        let bar = &light[bar * 100..=bar * 100 + 100];
        assert!((bar[0] - 0.16 * 0.30).abs() < 0.0001);
        assert!((bar[50] - 0.42 * 0.30).abs() < 0.0001);
        assert!((bar[100] - bar[0]).abs() < 0.0001);
        assert!(bar[..=50].windows(2).all(|p| p[0] <= p[1]));
        assert!(bar[50..].windows(2).all(|p| p[0] >= p[1]));
        assert!((bar[1] - bar[0]).abs() < 0.0003);
        assert!((bar[100] - bar[99]).abs() < 0.0003);
    }
}

#[test]
fn full_adds_room_brightness_and_kick_contrast_above_the_quieter_scenes() {
    let policy = SafetyPolicy::default();
    for count in [4, 10] {
        let outputs = lamps(count, false);
        let trace = |scene| {
            scene_score(&outputs, scene, white(), 128.0, &policy)
                .iter()
                .map(mean_light)
                .collect::<Vec<_>>()
        };
        let full = trace(Scene::Full);
        for scene in [Scene::Calm, Scene::Afterglow, Scene::Sparse] {
            let quiet = trace(scene);
            assert!(
                full.iter().sum::<f32>() > quiet.iter().sum::<f32>() * 1.12,
                "{scene:?} {count}: {} vs {}",
                full.iter().sum::<f32>(),
                quiet.iter().sum::<f32>()
            );
            for beat in 0..4 {
                let start = (beat as f32 * 60_000.0 / 128.0 / 20.0).floor() as usize;
                let end = ((beat + 1) as f32 * 60_000.0 / 128.0 / 20.0).floor() as usize;
                let rise = |trace: &[f32]| {
                    trace[start..end].iter().copied().fold(0.0, f32::max) - trace[start]
                };
                assert!(
                    rise(&full) > rise(&quiet) + 0.018,
                    "{scene:?} {count} beat {beat}: {} vs {}",
                    rise(&full),
                    rise(&quiet)
                );
            }
        }
    }
}

#[test]
fn colored_full_stays_inside_both_budgets_at_live_tempo() {
    let is_red = |[r, g, b]: [f32; 3]| r > 0.0 && r >= 0.8 * (r + g + b);
    for brightness_limit in [0.30, 1.0] {
        let policy = SafetyPolicy {
            brightness_limit,
            ..SafetyPolicy::default()
        };
        for bpm in [120.0, 128.0, 150.0, 174.0, 180.0, 181.0, 240.0] {
            let interval = 60_000.0 / bpm;
            for count in [1, 2, 4, 10] {
                let mut show = ShowEngine::new(&lamps(count, true), Scene::Full, |_| hardstyle());
                let mut individual: Vec<_> = (0..count).map(|_| BinaryCounter::default()).collect();
                let mut area = BinaryCounter::default();
                let mut next = 0;
                let mut previous = None;
                let mut peaks = [0.0_f32; 32];
                let mut floors = [1.0_f32; 32];
                for now in (0..(32.0 * interval) as u64).step_by(17) {
                    let due = (next as f32 * interval).round() as u64;
                    if next < 32 && now >= due {
                        show.ingest(&update(due, bpm, next % 4 == 0), now, &policy);
                        next += 1;
                    }
                    let frame = show.tick(now, &policy, false);
                    if frame.general_limited {
                        assert_eq!(previous.as_ref(), Some(&frame.frame));
                    }
                    previous = Some(frame.frame.clone());
                    assert!(!frame.red_limited, "{brightness_limit} {bpm} {count} {now}");
                    let mut average = [0.0; 3];
                    for (lamp, counter) in frame.frame.channels.iter().zip(&mut individual) {
                        counter.observe(now, is_red(lamp.rgb));
                        for (sum, value) in average.iter_mut().zip(lamp.rgb) {
                            *sum += value / f32::from(count);
                        }
                    }
                    area.observe(now, is_red(average));
                    let value = mean_light(&frame.frame);
                    peaks[next - 1] = peaks[next - 1].max(value);
                    floors[next - 1] = floors[next - 1].min(value);
                }
                assert!(
                    individual[0].total_cycles > 0,
                    "red/non-red switching must exercise the counter"
                );
                if count == 1 {
                    assert!(
                        area.total_cycles > 0,
                        "the single-lamp area must also cross the red threshold"
                    );
                }
                if bpm <= 180.0 {
                    for (beat, (peak, floor)) in peaks.into_iter().zip(floors).enumerate() {
                        assert!(
                            peak - floor > 0.015,
                            "lost kick {beat}: {brightness_limit} {bpm} {count}"
                        );
                    }
                }
            }
        }
    }
}

fn hardstyle() -> Palette {
    Palette {
        name: "Hardstyle fixture".into(),
        colors: vec![
            Color::new(255, 0, 51),
            Color::new(41, 41, 255),
            Color::new(255, 102, 0),
            Color::new(224, 224, 255),
        ],
    }
}

#[test]
fn full_and_calm_preserve_palette_chroma_during_live_rendering() {
    let ambient = Palette {
        name: "Ambient fixture".into(),
        colors: vec![
            Color::new(77, 208, 225),
            Color::new(178, 235, 242),
            Color::new(159, 168, 218),
            Color::new(232, 234, 246),
        ],
    };
    let unit_chroma = |rgb: [f32; 3]| {
        let peak = rgb.into_iter().fold(0.0_f32, f32::max);
        rgb.map(|value| value / peak)
    };
    let decode = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    for (scene, palette) in [(Scene::Full, hardstyle()), (Scene::Calm, ambient)] {
        let expected: Vec<_> = palette
            .colors
            .iter()
            .map(|color| unit_chroma([color.r, color.g, color.b].map(decode)))
            .collect();
        for brightness_limit in [0.30, 1.0] {
            let policy = SafetyPolicy {
                brightness_limit,
                ..SafetyPolicy::default()
            };
            for count in [4, 10] {
                let samples =
                    scene_score(&lamps(count, false), scene, palette.clone(), 128.0, &policy);
                let mut used = [false; 4];
                for lamp in samples.iter().flat_map(|frame| &frame.channels) {
                    let rgb = unit_chroma(lamp.rgb);
                    let match_index = expected
                        .iter()
                        .position(|color| {
                            color
                                .iter()
                                .zip(rgb)
                                .all(|(want, got)| (want - got).abs() < 1e-5)
                        })
                        .expect("rendered color kept the palette's linear RGB ratios");
                    used[match_index] = true;
                }
                if scene == Scene::Full {
                    assert!(
                        used[0] && used[2] && used[3],
                        "expected saturated red, amber and white"
                    );
                } else {
                    assert_eq!(
                        used,
                        [true, false, false, false],
                        "use the first Ambient cyan"
                    );
                }
            }
        }
    }
}

#[test]
fn all_kicks_survive_and_fast_beats_are_thinned_before_render() {
    let policy = SafetyPolicy::default();
    for bpm in [120.0, 128.0, 174.0, 180.0, 181.0, 240.0] {
        let interval = 60_000.0 / bpm;
        for count in [1, 2, 4, 10] {
            for scene in Scene::ALL.into_iter().filter(|&scene| scene != Scene::Calm) {
                let mut show = ShowEngine::new(&lamps(count, true), scene, |_| white());
                let mut previous = None;
                let mut ranges = [(1.0_f32, 0.0_f32); 16];
                let mut next = 0;
                for now in (0..(16.0 * interval) as u64).step_by(17) {
                    let due = (next as f32 * interval).round() as u64;
                    if next < 16 && now >= due {
                        show.ingest(&update(due, bpm, next % 4 == 0), now, &policy);
                        next += 1;
                    }
                    let output = show.tick(now, &policy, false);
                    if output.general_limited {
                        assert_eq!(previous.as_ref(), Some(&output.frame));
                    }
                    previous = Some(output.frame.clone());
                    assert!(
                        !output.red_limited,
                        "{scene:?} {count} lamps at {bpm} BPM, {now} ms"
                    );
                    let peak = output
                        .frame
                        .channels
                        .iter()
                        .map(|lamp| lamp.rgb[0])
                        .fold(0.0_f32, f32::max);
                    let (low, high) = &mut ranges[next - 1];
                    *low = low.min(peak);
                    *high = high.max(peak);
                }
                for (i, (low, high)) in ranges.into_iter().enumerate() {
                    assert_eq!(
                        high - low > 0.055,
                        bpm <= 180.0 || i % 2 == 0,
                        "{scene:?} {bpm} {count} {i}: {low}..{high}"
                    );
                }
            }
        }
    }
}

#[test]
fn scores_have_distinct_motion_with_one_color_and_match_live_frames() {
    let policy = SafetyPolicy::default();
    for count in [1, 2, 4, 10] {
        for clustered in [false, true] {
            let outputs = lamps(count, clustered);
            let scores: Vec<_> = Scene::ALL
                .into_iter()
                .map(|scene| scene_score(&outputs, scene, white(), 120.0, &policy))
                .collect();
            for (index, score) in scores.iter().enumerate() {
                for (prior, earlier) in scores[..index].iter().enumerate() {
                    let difference: f32 = score
                        .iter()
                        .zip(earlier)
                        .flat_map(|(a, b)| {
                            a.channels
                                .iter()
                                .zip(&b.channels)
                                .map(|(a, b)| (a.rgb[0] - b.rgb[0]).abs())
                        })
                        .sum();
                    assert!(
                        difference / (score.len() * count as usize) as f32 > 0.008,
                        "{count} lamps: {:?} and {:?}, sum={difference}",
                        Scene::ALL[index],
                        Scene::ALL[prior]
                    );
                }
                let scene = Scene::ALL[index];
                let mut show = ShowEngine::new(&outputs, scene, |_| white());
                for (i, expected) in score.iter().enumerate() {
                    let now = i as u64 * 20;
                    if now % 500 == 0 {
                        show.ingest(&update(now, 120.0, now == 0), now, &policy);
                    }
                    assert_eq!(&show.tick(now, &policy, false).frame, expected);
                }
            }
        }
    }
}

#[test]
fn cue_color_crossfade_freeze_master_and_white_ttl() {
    let outputs = lamps(2, false);
    let policy = SafetyPolicy::default();
    let mut show = ShowEngine::new(&outputs, Scene::Calm, |_| white());
    show.cue(Scene::Sweep, CueWhen::Bar, 100, 0);
    show.ingest(&update(500, 120.0, false), 500, &policy);
    assert_eq!(show.active(), Scene::Calm);
    show.cancel_cue();
    show.ingest(&update(2000, 120.0, true), 2000, &policy);
    assert_eq!(show.active(), Scene::Calm);
    show.cue(Scene::Sweep, CueWhen::Bar, 2010, 0);
    show.ingest(&update(4000, 120.0, true), 4000, &policy);
    assert_eq!(show.active(), Scene::Sweep);
    show.cue(Scene::Sparse, CueWhen::Beat, 4050, 0);
    show.ingest(&update(4500, 120.0, false), 4500, &policy);
    assert_eq!(show.active(), Scene::Sparse);
    show.set_color(Some(palette(Color::new(0, 255, 0))));
    let previous = show.tick(4600, &policy, false).frame;
    show.cue(Scene::Full, CueWhen::Now, 4600, 100);
    assert_eq!(show.active(), Scene::Full);
    assert_eq!(show.tick(4600, &policy, false).frame, previous);
    let base = show.tick(4700, &policy, false).frame;
    assert!(base
        .channels
        .iter()
        .all(|lamp| lamp.rgb[1] > 5.0 * lamp.rgb[0]));
    show.set_freeze(true);
    show.set_master(0.5);
    show.ingest(&update(5000, 120.0, false), 5000, &policy);
    let frozen = show.tick(5000, &policy, false).frame;
    for (a, b) in frozen.channels.iter().zip(base.channels) {
        assert_eq!(a.rgb, b.rgb.map(|x| x * 0.5));
    }
    show.start_white(5100, 500);
    assert_eq!(
        show.tick(5599, &policy, false).frame.channels[0].rgb,
        [0.15; 3]
    );
    assert_eq!(show.tick(5600, &policy, false).frame, frozen);
    show.start_white(6000, 500);
    assert_eq!(show.tick(6001, &policy, true).frame, frozen.black());
    assert_ne!(
        show.tick(6002, &policy, false).frame.channels[0].rgb,
        [0.15; 3]
    );

    show.start_white(8000, 5000);
    show.refresh_white(8500);
    assert_eq!(
        show.tick(9249, &policy, false).frame.channels[0].rgb,
        [0.15; 3]
    );
    show.refresh_white(9250);
    assert_ne!(
        show.tick(9250, &policy, false).frame.channels[0].rgb,
        [0.15; 3]
    );
}

#[test]
fn simulated_click_grid_drives_the_same_frames_as_the_score() {
    let clock = ManualClock::default();
    let mut source = ClickSource::default();
    source
        .open(
            &InputSelection::Synthetic {
                fixture: "click".into(),
            },
            &Operation {
                deadline_ms: 1000,
                cancellation: Default::default(),
            },
        )
        .unwrap();
    let mut grid = ClickGrid::default();
    let outputs = lamps(4, false);
    let policy = SafetyPolicy::default();
    let mut show = ShowEngine::new(&outputs, Scene::Sweep, |_| white());
    for frame in scene_score(&outputs, Scene::Sweep, white(), 120.0, &policy) {
        let now = clock.now_ms();
        let update = grid.feed(source.read(now).unwrap(), now);
        show.ingest(&update, now, &policy);
        assert_eq!(show.tick(now, &policy, false).frame, frame);
        clock.advance(20);
    }
}

#[test]
fn general_area_and_red_budgets_and_continuous_dim_levels() {
    let policy = SafetyPolicy {
        brightness_limit: 1.0,
        ..SafetyPolicy::default()
    };
    let mut area = OutputGovernor::default();
    for i in 0..4 {
        let mut levels = [0.0; 4];
        levels[i] = 1.0;
        let on = area.apply(i as u64 * 200, &policy, FrameMode::Standard, gray(&levels));
        assert_eq!(on.general_limited, i == 3);
        area.apply(
            i as u64 * 200 + 50,
            &policy,
            FrameMode::ForcedBlack,
            gray(&levels),
        );
    }
    let mut red = OutputGovernor::default();
    for i in 0..4 {
        let mut frame = gray(&[0.0, 0.0, 0.0, 0.0]);
        frame.channels[0].rgb = [0.35, 0.0, 0.0];
        let on = red.apply(i * 190, &policy, FrameMode::Standard, frame.clone());
        assert!(!on.general_limited);
        assert_eq!(on.red_limited, i == 3);
        red.apply(i * 190 + 50, &policy, FrameMode::ForcedBlack, frame);
    }

    let mut chase = OutputGovernor::default();
    for i in 0..40 {
        let mut levels = [0.0; 10];
        levels[i % 10] = 1.0;
        assert!(
            !chase
                .apply(i as u64 * 40, &policy, FrameMode::Standard, gray(&levels))
                .general_limited
        );
    }

    // Each cyan lamp visits once, yet the area crosses the saturated-red
    // boundary several times. The area, not an individual lamp, blocks red.
    let mut red_area = OutputGovernor::default();
    let mut all_red = gray(&[0.0; 4]);
    for lamp in &mut all_red.channels {
        lamp.rgb = [0.5, 0.0, 0.0];
    }
    assert!(
        !red_area
            .apply(0, &policy, FrameMode::Standard, all_red.clone())
            .red_limited
    );
    for i in 0..3 {
        let mut cyan = all_red.clone();
        cyan.channels[i].rgb = [0.0, 0.35, 0.35];
        let time = i as u64 * 250;
        assert!(
            !red_area
                .apply(time + 100, &policy, FrameMode::Standard, cyan)
                .red_limited
        );
        let out = red_area.apply(time + 200, &policy, FrameMode::Standard, all_red.clone());
        assert_eq!(out.red_limited, i == 2);
        assert!(!out.general_limited);
    }

    let mut low = OutputGovernor::default();
    for i in 1..100 {
        let level = i as f32 / 10000.0;
        let frame = low.apply(i, &policy, FrameMode::Standard, gray(&[level]));
        assert_eq!(frame.frame.channels[0].rgb[0], level);
    }
}

#[derive(Default)]
struct BinaryCounter {
    high: bool,
    paired_edge: bool,
    completions: VecDeque<u64>,
    total_cycles: usize,
}

impl BinaryCounter {
    fn observe(&mut self, now: u64, high: bool) {
        if high != self.high {
            if self.paired_edge {
                self.completions.push_back(now);
                self.total_cycles += 1;
            }
            self.high = high;
            self.paired_edge = !self.paired_edge;
        }
        self.completions.retain(|t| now - t < 1000);
        assert!(self.completions.len() <= 3, "four flashes by {now}");
    }
}

#[test]
fn submission_delay_cannot_expire_a_cycle_early() {
    let policy = SafetyPolicy::default();
    for red in [false, true] {
        let mut governor = OutputGovernor::default();
        let mut scopes: [BinaryCounter; 4] = Default::default();
        // The first completion is decided at 100 but sent at 120. A fourth
        // pulse at 1100 would fit the decision times, not the actual sends.
        for (at, sent, on) in [
            (0, 0, true),
            (100, 120, false),
            (300, 300, true),
            (400, 400, false),
            (600, 600, true),
            (700, 700, false),
            (1100, 1100, true),
            (1110, 1110, false),
            (1120, 1120, true),
            (1130, 1130, false),
        ] {
            let mut frame = gray(&[1.; 3]);
            if red {
                for c in &mut frame.channels {
                    c.rgb = [1., 0., 0.];
                }
            }
            let mode = if on {
                FrameMode::Standard
            } else {
                FrameMode::ForcedBlack
            };
            let output = governor.apply(at, &policy, mode, frame);
            governor.confirm_submission(sent);
            let mut mean = 0.;
            for (i, c) in output.frame.channels.iter().enumerate() {
                scopes[i].observe(sent, c.rgb[0] > 0.1);
                mean += c.rgb[0] / 3.;
            }
            scopes[3].observe(sent, mean > 0.1);
            assert_eq!(mean > 0.1, on && at != 1100);
        }
        assert!(scopes.iter().all(|s| s.total_cycles == 4));
    }
}

#[test]
fn randomized_overrides_and_transitions_respect_both_rolling_budgets() {
    let policy = SafetyPolicy::default();
    for red in [false, true] {
        for seed in 1..=24_u64 {
            let mut rng = seed;
            let mut governor = OutputGovernor::default();
            let mut scopes: [BinaryCounter; 4] = Default::default();
            let mut area_counter = BinaryCounter::default();
            let mut uniform_governor = OutputGovernor::default();
            let mut now = 0;
            for _ in 0..2000 {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                now += 1 + (rng >> 16) % 43;
                let code = (rng % 5) as usize;
                let mode = if code == 0 {
                    FrameMode::ForcedBlack
                } else {
                    FrameMode::Standard
                };
                let levels: Vec<_> = (0..4).map(|i| if i != code { 1.0 } else { 0.0 }).collect();
                let mut wanted = gray(&levels);
                if red {
                    for lamp in &mut wanted.channels {
                        lamp.rgb[1..].fill(0.0);
                    }
                }
                let output = governor.apply(now, &policy, mode, wanted);
                let count = output
                    .frame
                    .channels
                    .iter()
                    .zip(&mut scopes)
                    .map(|(lamp, scope)| {
                        let high = lamp.rgb[0] > 0.1;
                        scope.observe(now, high);
                        usize::from(high)
                    })
                    .sum::<usize>();
                // Use uniform binary area inputs in a separate randomized stream
                // so pair counts can be checked without the production thresholds.
                assert!(mode != FrameMode::ForcedBlack || count == 0);
                let mut uniform = gray(&[1.0]);
                if red {
                    uniform.channels[0].rgb = [1.0, 0.0, 0.0];
                }
                let level = if code == 2 { 0.0 } else { 1.0 };
                uniform.channels[0].rgb = uniform.channels[0].rgb.map(|v| v * level);
                let area = uniform_governor.apply(now, &policy, mode, uniform);
                area_counter.observe(now, area.frame.channels[0].rgb[0] > 0.1);
            }
        }
    }
}

#[test]
fn white_holds_and_forced_black_share_one_budget_across_scene_changes() {
    let policy = SafetyPolicy::default();
    let mut show = ShowEngine::new(&lamps(4, true), Scene::Calm, |_| white());
    show.tick(0, &policy, true);
    for (i, scene) in Scene::ALL.into_iter().skip(1).take(4).enumerate() {
        let now = 20 + i as u64 * 150;
        show.cue(scene, CueWhen::Now, now, 100);
        show.start_white(now, 1000);
        let flash = show.tick(now, &policy, false);
        assert_eq!(flash.general_limited, i == 3);
        assert_eq!(
            flash.frame.channels[0].rgb,
            [if i == 3 { 0.0 } else { 0.30 }; 3]
        );
        show.refresh_white(now + 20);
        assert_eq!(show.tick(now + 40, &policy, false).frame, flash.frame);
        let dark = show.tick(now + 60, &policy, true);
        assert!(dark.frame.channels.iter().all(|lamp| lamp.rgb == [0.0; 3]));
    }
    show.start_white(1200, 1000);
    assert_eq!(
        show.tick(1200, &policy, false).frame.channels[0].rgb,
        [0.30; 3]
    );
}
