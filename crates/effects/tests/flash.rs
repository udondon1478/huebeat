use core_types::{
    Color, FrameGovernor, FrameMode, LightChannel, LightFrame, OutputLamp, Palette, SafetyPolicy,
};
use effects::{scene_score, OutputGovernor, Scene};
fn frame(values: Vec<[f32; 3]>) -> LightFrame {
    LightFrame {
        channels: values
            .into_iter()
            .enumerate()
            .map(|(i, rgb)| LightChannel {
                lamp_id: i.to_string(),
                channel_id: i as u8,
                rgb,
            })
            .collect(),
    }
}
fn check(limit: f32, rate: u64, single: bool, hi: [f32; 3], lo: [f32; 3]) {
    let policy = SafetyPolicy {
        brightness_limit: limit,
        ..Default::default()
    };
    let mut governor = OutputGovernor::default();
    let mut falls = vec![];
    let mut on = false;
    for now in (0..4000).step_by(20) {
        let high = now * 2 * rate / 1000 % 2 == 0;
        let mut colors = vec![if high { hi } else { lo }; 4];
        if single {
            colors[1..].fill([0.; 3]);
        }
        let out = governor.apply(now, &policy, FrameMode::Standard, frame(colors));
        let first = out.frame.channels[0].rgb;
        assert!(first == hi.map(|v| v * limit) || first == lo.map(|v| v * limit));
        let next = first == hi.map(|v| v * limit);
        if on && !next {
            falls.push(now);
        }
        on = next;
    }
    assert!(!falls.is_empty());
    assert!(
        falls.windows(4).all(|w| w[3] - w[0] >= 1000),
        "{hi:?} {limit} {rate} {single} {falls:?}"
    );
}
#[test]
fn six_colors_four_limits_three_rates_two_layouts() {
    for hi in [
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0.5, 0., 1.],
        [1., 0.27, 0.01],
        [1.; 3],
    ] {
        for cap in [0.1, 0.3, 0.5, 1.] {
            for rate in [4, 8, 25] {
                for one in [true, false] {
                    check(cap, rate, one, hi, hi.map(|v| v * 0.05));
                }
            }
        }
    }
}
#[test]
fn compare_motion() {
    let lamps: Vec<_> = (0..4)
        .map(|i| OutputLamp {
            id: i.to_string(),
            name: i.to_string(),
            archetype: None,
            channels: vec![i],
            position: Some([i as f32 / 2. - 1., 0., 0.]),
        })
        .collect();
    for scene in Scene::ALL {
        let mut changes = 0;
        let mut total = 0;
        let mut longest = 0;
        let mut sum = 0.;
        for bpm in [120., 128., 150., 174.] {
            let palette = Palette {
                name: "test".into(),
                colors: vec![
                    Color::new(255, 0, 51),
                    Color::new(41, 41, 255),
                    Color::new(255, 102, 0),
                    Color::new(224, 224, 255),
                ],
            };
            let frames = scene_score(&lamps, scene, palette, bpm, &SafetyPolicy::default());
            verify_trace(&frames);
            let mut held = 0;
            for w in frames.windows(2) {
                total += 1;
                if w[0] != w[1] {
                    changes += 1;
                    held = 0;
                } else {
                    held += 20;
                    longest = longest.max(held);
                }
                sum += w[1].channels.iter().flat_map(|c| c.rgb).sum::<f32>();
            }
        }
        assert!(longest <= 160 && changes * 100 >= 85 * total);
        println!("{scene:?} changes={changes}/{total} longest={longest} total={sum:.2}");
    }
}

#[test]
fn dim_steps_and_equal_luma_swaps() {
    for (hi, lo) in [
        ([0., 0., 0.079], [0., 0., 0.0595]),
        ([0., 0., 0.001], [0., 0., 0.000999]),
        ([0.0722, 0., 0.], [0., 0., 0.2126]),
        ([0., 0.2, 1.], [1., 0.2, 0.]),
    ] {
        check(0.1, 25, false, hi, lo)
    }
}
fn verify_trace(frames: &[LightFrame]) {
    for scope in 0..=frames[0].channels.len() {
        let mean = scope == frames[0].channels.len();
        for axis in 0..4 {
            let mut previous = 0.;
            let mut rising = false;
            let mut falls = vec![];
            for (i, f) in frames.iter().enumerate() {
                let rgb = if mean {
                    std::array::from_fn(|j| {
                        f.channels.iter().map(|c| c.rgb[j]).sum::<f32>() / f.channels.len() as f32
                    })
                } else {
                    f.channels[scope].rgb
                };
                let sample = if axis == 3 {
                    rgb.into_iter().fold(0., f32::max)
                } else {
                    rgb[axis]
                };
                if sample > previous + 1e-7 {
                    rising = true;
                }
                if sample < previous - 1e-7 && rising {
                    falls.push(i * 20);
                    rising = false;
                }
                previous = sample;
            }
            assert!(
                falls.windows(4).all(|w| w[3] - w[0] >= 1000),
                "scope={scope} axis={axis} {falls:?}"
            );
        }
    }
}
#[test]
fn stepped_and_offset_flashes_hold_the_last_output_and_forced_black_always_wins() {
    let policy = SafetyPolicy::default();
    for staggered in [false, true] {
        let mut governor = OutputGovernor::default();
        let mut frames = vec![];
        let mut holds = 0;
        for i in 0..200 {
            let mut colors = vec![[0., 0., 0.01]; 8];
            if staggered {
                if i % 2 == 0 {
                    colors[(i / 2) % 8][2] = 0.02;
                }
            } else {
                colors.fill([0., 0., 0.01 + 0.003 * [0., 1., 2., 3., 2., 1.][i % 6]]);
            }
            let mode = if i == 42 || i == 123 {
                FrameMode::ForcedBlack
            } else {
                FrameMode::Standard
            };
            let out = governor.apply((i * 20) as u64, &policy, mode, frame(colors));
            if out.general_limited {
                assert_eq!(frames.last(), Some(&out.frame));
                holds += 1;
            }
            if mode == FrameMode::ForcedBlack {
                assert!(out.frame.channels.iter().all(|c| c.rgb == [0.; 3]));
            }
            frames.push(out.frame);
        }
        assert!(holds > 0);
        verify_trace(&frames);
    }
}
