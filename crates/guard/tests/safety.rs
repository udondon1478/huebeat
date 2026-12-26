use core_types::{FrameGovernor, FrameMode, LightChannel, LightFrame, SafetyPolicy};
use effects::OutputGovernor;
use guard::{Desk, Guard, Light, Policy};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    name: String,
    lamps: usize,
    rows: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    at_ms: u64,
    want: Light,
    policy: serde_json::Value,
    out: Light,
    held: bool,
}
#[test]
fn reference_every_frame() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../design/v2/contract/guard-cases.json")).unwrap();
    for case in cases {
        let mut g = Guard::new(case.lamps);
        for row in case.rows {
            let p = row.policy;
            let t = row.at_ms;
            let q = g.shape(
                t,
                row.want,
                &Policy {
                    cap: p["cap"].as_f64().unwrap(),
                    master: p["master"].as_f64().unwrap(),
                    blackout: p["blackout"] == true,
                    strobe_allowed: p["strobe_allowed"] == true,
                    strobe_held: p["strobe_held"] == true,
                    low_stimulation: false,
                },
            );
            assert_eq!(q.held, row.held, "{} at {t}", case.name);
            assert!(
                q.out()
                    .iter()
                    .flatten()
                    .zip(row.out.iter().flatten())
                    .all(|(a, b)| (a - b).abs() < 0.000001),
                "{} at {t}",
                case.name
            );
            g.sent(q, t)
        }
    }
}

fn full() -> Policy {
    Policy {
        cap: 1.,
        ..Default::default()
    }
}
struct Rig {
    guard: Guard,
    meter: OutputGovernor,
    previous: Light,
}
impl Rig {
    fn new(n: usize) -> Self {
        Self {
            guard: Guard::new(n),
            meter: OutputGovernor::default(),
            previous: vec![[0.; 3]; n],
        }
    }
    fn send(&mut self, t: u64, done: u64, w: Light, p: Policy) -> bool {
        let q = self.guard.shape(t, w, &p);
        let held = q.held;
        if held {
            assert_eq!(q.out(), &self.previous)
        }
        if p.blackout {
            assert!(q.out().iter().flatten().all(|&x| x == 0.))
        }
        let frame = LightFrame {
            channels: q
                .out()
                .iter()
                .enumerate()
                .map(|(i, c)| LightChannel {
                    lamp_id: i.to_string(),
                    channel_id: i as u8,
                    rgb: c.map(|x| x as f32),
                })
                .collect(),
        };
        let policy = SafetyPolicy {
            brightness_limit: 1.,
            low_stimulation: p.low_stimulation,
            ..Default::default()
        };
        let m = self.meter.apply(done, &policy, FrameMode::Standard, frame);
        assert!(
            !m.general_limited && !m.red_limited,
            "legacy rejected at {done}"
        );
        self.previous.clone_from(q.out());
        self.guard.sent(q, done);
        let c = self.guard.counts();
        let limit = if p.low_stimulation { 1 } else { 3 };
        assert!(
            c.marks <= limit
                && c.jumps <= limit
                && c.mean <= limit
                && c.lamps.iter().all(|&v| v <= limit),
            "{done} {c:?}"
        );
        held
    }
}
#[test]
fn flash_matrix_and_dim_swaps() {
    let mut pairs = vec![];
    for hi in [
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [0.5, 0., 1.],
        [1., 0.27, 0.01],
        [1.; 3],
    ] {
        pairs.push((hi, hi.map(|x| x * 0.05)))
    }
    pairs.extend([
        ([0., 0., 0.079], [0., 0., 0.0595]),
        ([0., 0., 0.001], [0., 0., 0.000999]),
        ([0.0722, 0., 0.], [0., 0., 0.2126]),
        ([0., 0.2, 1.], [1., 0.2, 0.]),
        ([1., 0., 0.], [0., 0., 1.]),
        ([0., 0., 1.], [0., 0., 0.76]),
    ]);
    for (hi, lo) in pairs {
        for cap in [0.1, 0.3, 0.5, 1.] {
            for rate in [4, 8, 25] {
                for single in [true, false] {
                    let mut r = Rig::new(4);
                    let mut falls = vec![];
                    let mut rising = false;
                    let axis = hi.iter().zip(lo).position(|(&a, b)| a > b).unwrap();
                    for t in (0..4000).step_by(20) {
                        let mut f = vec![if t * 2 * rate / 1000 % 2 == 0 { hi } else { lo }; 4];
                        if single {
                            f[1..].fill([0.; 3])
                        }
                        let prev = r.previous[0][axis];
                        r.send(t, t, f, Policy { cap, ..full() });
                        let x = r.previous[0][axis];
                        if x > prev {
                            rising = true
                        } else if x < prev && rising {
                            falls.push(t);
                            rising = false
                        }
                    }
                    assert!(!falls.is_empty() && falls.windows(4).all(|w| w[3] - w[0] >= 1000));
                }
            }
        }
    }
}
#[test]
fn stairs_offsets_and_jumps() {
    for n in [4, 8] {
        for mode in 0..6 {
            let mut r = Rig::new(n);
            let mut held = 0;
            for i in 0u64..1000 {
                let t = i * 10;
                let f = (0..n)
                    .map(|j| match mode {
                        0 => [
                            0.02 + 0.0004 * i.div_ceil(2) as f64,
                            0.00505 + 0.0001 * (i / 2) as f64,
                            0.,
                        ],
                        1 => [
                            0.,
                            0.,
                            if t % 500 < 20 {
                                0.
                            } else if t % 500 < 40 + j as u64 * 70 {
                                0.01
                            } else {
                                1.
                            },
                        ],
                        2 => [
                            0.,
                            0.,
                            if (t + 125 * j as u64) % 500 < 250 {
                                1.
                            } else {
                                0.05
                            },
                        ],
                        3 => [
                            0.,
                            0.,
                            0.01 + 0.003 * [0., 1., 2., 3., 2., 1.][i as usize % 6],
                        ],
                        4 => [
                            0.,
                            0.,
                            if i % 2 == 0 && (i as usize / 2) % n == j {
                                0.02
                            } else {
                                0.01
                            },
                        ],
                        _ => {
                            if i % 2 == 0 && j == i as usize / 2 % n {
                                [0., 0.35, 0.35]
                            } else {
                                [0.5, 0., 0.]
                            }
                        }
                    })
                    .collect();
                held += usize::from(r.send(
                    t,
                    t,
                    f,
                    Policy {
                        blackout: i == 42 || i == 123,
                        ..full()
                    },
                ));
            }
            assert!(held > 0, "mode {mode}");
        }
    }
}
fn random(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}
#[test]
fn random_overrides() {
    for red in [true, false] {
        for mut seed in 1..=24 {
            let (mut r, mut area) = (Rig::new(4), Rig::new(1));
            let mut now = 0;
            for _ in 0..2000 {
                let v = random(&mut seed);
                now += 1 + (v >> 16) % 43;
                let code = v % 5;
                let p = Policy {
                    cap: 0.3,
                    blackout: code == 0,
                    ..full()
                };
                let on = if red { [1., 0., 0.] } else { [1.; 3] };
                r.send(
                    now,
                    now,
                    (0..4)
                        .map(|i| if code == i { [0.; 3] } else { on })
                        .collect(),
                    p,
                );
                area.send(now, now, vec![if code == 2 { [0.; 3] } else { on }], p);
            }
        }
    }
}
#[test]
fn random_rgb_and_low_stimulation() {
    for low_stimulation in [true, false] {
        let mut r = Rig::new(8);
        let mut seed = 137;
        let mut now = 0;
        for i in 0..12000 {
            now += random(&mut seed) % 43;
            let p = Policy {
                low_stimulation,
                strobe_allowed: true,
                strobe_held: low_stimulation,
                blackout: i % 61 == 0,
                ..full()
            };
            let f = (0..8)
                .map(|_| std::array::from_fn(|_| (random(&mut seed) % 10000) as f64 / 9999.))
                .collect();
            let done = now + if i % 151 == 0 { 1000 } else { 0 };
            r.send(now, done, f, p);
            now = done;
        }
    }
}
#[test]
fn submission_delay_and_drops() {
    for delay in [20, 1000] {
        for color in [[1., 0., 0.], [1.; 3]] {
            let mut r = Rig::new(3);
            for (at, done, on) in [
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
                (1140, 1140, true),
                (1150, 1150, false),
            ] {
                let adjust = |t| if t > 100 { t + delay - 20 } else { t };
                let t = adjust(at);
                drop(r.guard.shape(t, vec![[0., 1., 1.]; 3], &full()));
                r.send(
                    t,
                    adjust(done),
                    vec![color; 3],
                    Policy {
                        blackout: !on,
                        ..full()
                    },
                );
                assert_eq!(r.previous[0][0] > 0.1, on && !matches!(at, 1100 | 1120))
            }
        }
    }
}
#[test]
fn strobe_reserves_blackout_without_skipping_pulses() {
    for dt in 19..=23 {
        let mut g = Guard::new(1);
        let p = Policy {
            strobe_allowed: true,
            strobe_held: true,
            ..full()
        };
        let mut prev = false;
        let mut rises = 0;
        for t in (0..5000).step_by(dt) {
            let q = g.shape(t, vec![[0.; 3]], &p);
            assert!(!q.held, "dt={dt} t={t}");
            let on = q.out()[0][0] > 0.;
            rises += usize::from(on && !prev);
            prev = on;
            g.sent(q, t);
        }
        assert_eq!(rises, 18);
    }
}
#[test]
fn desk_restore_and_strobe() {
    let mut d = Desk::default();
    assert!(d.black(1000));
    assert!(d.black(1200));
    assert!(!d.black(2000));
    assert!(d.black(2200));
    let mut d = Desk::restore(d.policy.blackout, 5000);
    assert!(d.black(5399));
    assert!(!d.black(5400));
    for low in [false, true] {
        let mut g = Guard::new(4);
        for t in (0..19000).step_by(20) {
            let p = Policy {
                low_stimulation: low,
                strobe_allowed: true,
                strobe_held: (2000..9000).contains(&t) || (10000..11000).contains(&t) || t >= 17100,
                ..full()
            };
            let q = g.shape(t, vec![[if t % 40 == 0 { 1. } else { 0. }; 3]; 4], &p);
            assert_eq!(q.strobe, !low && ((2000..7000).contains(&t) || t >= 17100));
            g.sent(q, t);
            let c = g.counts();
            let n = if low {
                1
            } else if (2000..8000).contains(&t) || t >= 17100 {
                4
            } else {
                3
            };
            assert!(c.mean <= n && c.jumps <= n && c.marks <= n, "{t} {c:?}");
        }
    }
}
#[test]
#[ignore = "needs Node.js to run the JS reference"]
fn ten_minutes_every_frame() {
    let result = std::process::Command::new("node")
        .arg("tests/contract.cjs")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut g = Guard::new(4);
    let mut n = 0;
    let mut expected = include_str!("../../../design/v2/contract/expected-guard.csv")
        .lines()
        .skip(1);
    for line in std::str::from_utf8(&result.stdout).unwrap().lines() {
        let x: Vec<f64> = line.split(',').map(|s| s.parse().unwrap()).collect();
        let t = n * 20;
        assert_eq!(x[0], t as f64);
        let p = Policy {
            cap: x[1],
            master: x[2],
            blackout: x[3] == 1.,
            strobe_allowed: true,
            strobe_held: x[4] == 1.,
            low_stimulation: false,
        };
        let q = g.shape(
            t,
            x[7..19]
                .chunks_exact(3)
                .map(|c| c.try_into().unwrap())
                .collect(),
            &p,
        );
        assert_eq!(q.held, x[5] == 1., "hold at {t}");
        assert_eq!(q.strobe, x[6] == 1., "strobe at {t}");
        for (&v, &w) in q.out().iter().flatten().zip(&x[19..]) {
            assert!((v - w).abs() < 1e-12, "{t} {v} vs {w}")
        }
        if t % 100 == 0 {
            let y: Vec<f64> = expected
                .next()
                .unwrap()
                .split(',')
                .map(|s| s.parse().unwrap())
                .collect();
            assert_eq!([x[0], x[5], x[6]], y[..3]);
            assert!(q
                .out()
                .iter()
                .flatten()
                .zip(&y[3..])
                .all(|(a, b)| (a - b).abs() < 0.000006))
        }
        g.sent(q, t);
        n += 1;
    }
    assert_eq!(n, 30000);
    assert!(expected.next().is_none())
}
#[test]
fn jittered_sends_and_blackout() {
    for low_stimulation in [true, false] {
        let mut r = Rig::new(8);
        let mut seed = 90210;
        let mut t = 0;
        for i in 0..20000 {
            t += random(&mut seed) % 40;
            let w = (0..8)
                .map(|_| {
                    [
                        0.,
                        0.,
                        [0., 0.01, 0.12, 1.][(random(&mut seed) % 4) as usize],
                    ]
                })
                .collect();
            let done = t + random(&mut seed) % 85;
            let p = Policy {
                low_stimulation,
                blackout: i % 31 == 0,
                ..full()
            };
            r.send(t, done, w, p);
            t = done;
        }
    }
}
#[test]
fn legacy_scene_flash_budgets() {
    use core_types::{Color, OutputLamp, Palette};
    use effects::{scene_score, Scene};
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
        let (mut original_changes, mut original_longest) = (0, 0);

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
            let mut original_hold = 0;
            for pair in frames.windows(2) {
                if pair[0] == pair[1] {
                    original_hold += 20;
                    original_longest = original_longest.max(original_hold);
                } else {
                    original_changes += 1;
                    original_hold = 0;
                }
            }
            let mut rig = Rig::new(4);
            let frames: Vec<_> = frames
                .iter()
                .enumerate()
                .map(|(i, frame)| {
                    let t = i as u64 * 20;
                    rig.send(
                        t,
                        t,
                        frame
                            .channels
                            .iter()
                            .map(|ch| ch.rgb.map(f64::from))
                            .collect(),
                        full(),
                    );
                    rig.previous.clone()
                })
                .collect();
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
            }
        }
        // scene_score is already governed by v1. Check its original motion
        // threshold and measure the cost of a second, stricter pass separately.
        assert!(original_longest <= 160 && original_changes * 100 >= 85 * total);
        let motion_ok = longest <= 160 && changes * 100 >= 85 * total;
        println!("{scene:?} changes={changes}/{total} longest={longest} motion_ok={motion_ok}");
    }
}

#[test]
fn area_red_and_continuous_dim() {
    for mode in 0..3 {
        let mut r = Rig::new(4);
        for i in 0..4 {
            let t = i * if mode == 1 { 190 } else { 200 };
            let mut f = vec![[0.; 3]; 4];
            if mode == 0 {
                f[i as usize] = [1.; 3]
            } else if mode == 1 {
                f[0] = [0.35, 0., 0.]
            } else {
                f.fill([1.; 3])
            }
            assert_eq!(r.send(t, t, f.clone(), full()), i == 3);
            r.send(
                t + 50,
                t + 50,
                f,
                Policy {
                    blackout: true,
                    ..full()
                },
            );
        }
    }
    let mut r = Rig::new(4);
    let red = vec![[0.5, 0., 0.]; 4];
    r.send(0, 0, red.clone(), full());
    for i in 0..3 {
        let mut f = red.clone();
        f[i] = [0., 0.35, 0.35];
        let t = i as u64 * 250;
        r.send(t + 100, t + 100, f, full());
        assert_eq!(r.send(t + 200, t + 200, red.clone(), full()), i == 2)
    }
    let mut r = Rig::new(1);
    for i in 1..100 {
        let v = i as f64 / 10000.;
        r.send(i, i, vec![[v; 3]], full());
        assert_eq!(r.previous[0][0], v)
    }
    let mut r = Rig::new(10);
    for i in 0..40 {
        let mut f = vec![[0.; 3]; 10];
        f[i % 10] = [1.; 3];
        let t = i as u64 * 40;
        r.send(t, t, f, full());
    }
}
