use conductor::{Conductor, Cue, Hand, PaletteId, LOOKS};
use core_types::{LampKind, LampPlace};
use guard::{Desk, Guard};
fn new() -> Conductor {
    let places = [0., -0.8, 0.2, 0.8]
        .into_iter()
        .enumerate()
        .map(|(i, x)| LampPlace {
            lamp: i.to_string(),
            kind: if i == 0 {
                LampKind::Ribbon
            } else {
                LampKind::Bulb
            },
            x,
        })
        .collect::<Vec<_>>();
    Conductor::new(&places, 7, None)
}
fn check(values: impl IntoIterator<Item = f64>, expected: &[&str], at: u64) {
    let values: Vec<_> = values.into_iter().collect();
    assert_eq!(values.len(), expected.len());
    for (v, x) in values.iter().zip(expected) {
        assert!(
            (v - x.parse::<f64>().unwrap()).abs() < 0.0005,
            "{at} {v} expected {x}"
        )
    }
}
#[test]
fn audition() {
    let mut count = 0;
    for id in LOOKS {
        let mut c = new();
        c.audition(id, 0.56, PaletteId::Embers);
        let mut t = 0;
        for row in include_str!("../../../design/v2/contract/expected-audition.csv")
            .lines()
            .skip(1)
            .filter(|s| s.starts_with(&format!("{id:?},").to_lowercase()))
        {
            let p: Vec<_> = row.split(',').collect();
            let at = p[1].parse().unwrap();
            while t < at {
                c.step(&conductor::audition_heard(t), t);
                t += 20;
            }
            check(
                c.step(&conductor::audition_heard(t), t)
                    .into_iter()
                    .flatten(),
                &p[2..],
                t,
            );
            t += 20;
            count += 1;
        }
    }
    assert_eq!(count, 1800);
}
#[test]
fn ten_minutes() {
    compare(None, "000")
}
#[test]
#[ignore = "requires Node.js"]
fn ten_minutes_every_frame() {
    let mut failures = Vec::new();
    for bits in ["000", "111", "100", "010", "001", "121", "131"] {
        if std::panic::catch_unwind(|| {
            let js = std::process::Command::new("node")
                .arg("../guard/tests/contract.cjs")
                .arg(bits)
                .output()
                .unwrap();
            assert!(js.status.success());
            compare(Some(std::str::from_utf8(&js.stdout).unwrap()), bits);
        })
        .is_err()
        {
            failures.push(bits);
        }
    }
    assert!(failures.is_empty(), "failed styles: {failures:?}");
}
fn compare(all: Option<&str>, bits: &str) {
    let mut frames = all.map(str::lines);
    let mut max = [0.0_f64; 2];
    let mut count = 0;
    let input = rehearse::read_heard(
        &include_bytes!("../../../design/v2/contract/heard.csv")[..],
        &include_bytes!("../../../design/v2/contract/grids.csv")[..],
        &include_bytes!("../../../design/v2/contract/hits.csv")[..],
    )
    .unwrap();
    let mut ops = include_str!("../../../design/v2/contract/ops.csv")
        .lines()
        .skip(1)
        .peekable();
    let mut before = include_str!("../../../design/v2/contract/expected-conductor.csv")
        .lines()
        .skip(1)
        .peekable();
    let mut after = include_str!("../../../design/v2/contract/expected-guard.csv")
        .lines()
        .skip(1)
        .peekable();
    let mut c = new();
    c.hand(Hand::Style(style(bits)));
    if bits != "000" {
        before.by_ref().for_each(drop);
        after.by_ref().for_each(drop);
    }
    let mut g = Guard::new(4);
    let mut d = Desk::default();
    d.policy.strobe_allowed = true;
    for h in input {
        let t = h.at_ms;
        while let Some(op) =
            ops.next_if(|s| s.split(',').next().unwrap().parse::<u64>().unwrap() == t)
        {
            let a: Vec<_> = op.split(',').collect();
            match a[1] {
                "next" => c.hand(Hand::Next),
                "keep" => c.hand(Hand::Keep(a[2] == "1")),
                "look" => c.hand(Hand::Look(
                    *LOOKS
                        .iter()
                        .find(|id| format!("{id:?}").to_lowercase() == a[2])
                        .unwrap(),
                )),
                "cue" => c.hand(Hand::Cue(match a[2] {
                    "sound" => Cue::Sound,
                    "beat" => Cue::Beat,
                    _ => panic!("{op}"),
                })),
                "low" => {
                    d.policy.low_stimulation = a[2] == "1";
                    c.set_low_stimulation(d.policy.low_stimulation);
                }
                "bias" => c.hand(Hand::Strength(a[2].parse().unwrap())),
                "master" => d.policy.master = a[2].parse().unwrap(),
                "blackout" => {
                    d.black(t);
                }
                "strobe" => d.policy.strobe_held = a[2] == "1",
                _ => panic!("{op}"),
            }
        }
        let out = c.step(&h, t + 50);
        if before
            .peek()
            .is_some_and(|r| r.starts_with(&format!("{t},")))
        {
            let row = before.next().unwrap();
            let a: Vec<_> = row.split(',').collect();
            let v = c.view();
            assert_eq!(
                format!("{t},{:?},{:?},{:?}", v.kind, v.look, v.palette).to_lowercase(),
                a[..4].join(",")
            );
            assert!(
                (v.k - a[4].parse::<f64>().unwrap()).abs() < 0.00001,
                "{t} {} vs {}",
                v.k,
                a[4]
            );
            assert_eq!(
                format!("{:?},{:?}", v.src, v.why).to_lowercase(),
                a[5..7].join(","),
                "{t}"
            );
            assert_eq!(v.every, a[20].parse::<f64>().unwrap(), "{t}");
            assert_eq!(v.span, a[21].parse::<f64>().unwrap(), "{t}");
            assert!(
                (v.run - a[22].parse::<f64>().unwrap()).abs() < 0.00001,
                "{t} {} {}",
                v.run,
                a[22]
            );
            assert!((v.air - a[7].parse::<f64>().unwrap()).abs() < 0.00001);
            check(out.iter().flatten().copied(), &a[8..20], t);
        }
        let frame = frames.as_mut().map(|lines| {
            let row: Vec<_> = lines.next().unwrap().split(',').collect();
            assert_eq!(row.len(), 32);
            assert_eq!(row[0].parse::<u64>().unwrap(), t);
            for (v, x) in out.iter().flatten().zip(&row[7..19]) {
                let delta = (v - x.parse::<f64>().unwrap()).abs();
                assert!(delta < 0.0005, "conductor {t}: {delta}");
                max[0] = max[0].max(delta);
            }
            count += 1;
            row
        });
        let ticket = g.shape(t, out, &d.policy);
        if let Some(row) = frame {
            assert_eq!(ticket.held as u8, row[5].parse::<u8>().unwrap());
            assert_eq!(ticket.strobe as u8, row[6].parse::<u8>().unwrap());
            for (v, x) in ticket.out().iter().flatten().zip(&row[19..]) {
                let delta = (v - x.parse::<f64>().unwrap()).abs();
                assert!(delta < 0.0005, "guard {t}: {delta}");
                max[1] = max[1].max(delta);
            }
        }
        if after
            .peek()
            .is_some_and(|r| r.starts_with(&format!("{t},")))
        {
            let a: Vec<_> = after.next().unwrap().split(',').collect();
            assert_eq!(
                format!("{t},{},{}", ticket.held as u8, ticket.strobe as u8),
                a[..3].join(",")
            );
            check(ticket.out().iter().flatten().copied(), &a[3..], t);
        }
        g.sent(ticket, t);
    }
    assert!(ops.next().is_none() && before.next().is_none() && after.next().is_none());
    if let Some(mut lines) = frames {
        assert!(lines.next().is_none());
        assert_eq!(count, 30_000);
        eprintln!("{bits} frames={count}, max errors={max:?}");
    }
}

fn style(bits: &str) -> conductor::Style {
    let b = bits.as_bytes();
    conductor::Style {
        color: b[0] == b'1',
        duck: [
            conductor::Duck::Off,
            conductor::Duck::Bulb,
            conductor::Duck::Ribbon,
            conductor::Duck::Both,
        ][(b[1] - b'0') as usize],
        looks: b[2] == b'1',
    }
}

#[test]
fn wipe_rooms() {
    for (name, xs, ribbons) in [
        ("bulbs", &[-0.7, 0., 0.7][..], 0),
        ("ribbons", &[-0.4, 0.5, -0.9, 0.9], 2),
        ("ribbon", &[0.], 1),
        ("many", &[0., -0.9, -0.5, -0.1, 0.3, 0.7], 1),
        ("wipe", &[0., -0.8, 0.2, 0.8], 1),
    ] {
        let places = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| LampPlace {
                lamp: i.to_string(),
                kind: if i < ribbons {
                    LampKind::Ribbon
                } else {
                    LampKind::Bulb
                },
                x,
            })
            .collect::<Vec<_>>();
        let mut c = Conductor::new(&places, 7, None);
        c.audition(conductor::LookId::Wipe, 0.56, PaletteId::Embers);
        let mut t = 0;
        let mut count = 0;
        for row in include_str!("../../../design/v2/contract/expected-wipe.csv")
            .lines()
            .chain(include_str!("../../../design/v2/contract/expected-wipe-rooms.csv").lines())
            .filter(|r| r.split(',').next() == Some(name))
        {
            let a: Vec<_> = row.split(',').collect();
            let at = a[1].parse().unwrap();
            while t < at {
                c.step(&conductor::audition_heard(t), t);
                t += 20;
            }
            let values = if name == "wipe" {
                a[2..].to_vec()
            } else {
                assert_eq!(a[2], "wipe");
                a[3].split_whitespace().collect()
            };
            check(
                c.step(&conductor::audition_heard(t), t)
                    .into_iter()
                    .flatten(),
                &values,
                t,
            );
            t += 20;
            count += 1;
        }
        assert_eq!(count, if name == "wipe" { 200 } else { 100 });
    }
}

fn style_input() -> Vec<core_types::Heard> {
    read_input(include_str!("../../../design/v2/contract/style-heard.csv"))
}
fn sink_input() -> Vec<core_types::Heard> {
    read_input(include_str!("../../../design/v2/contract/sink-heard.csv"))
}
fn read_input(csv: &str) -> Vec<core_types::Heard> {
    let mut hits = [None; 3];
    csv.lines()
        .skip(1)
        .map(|line| {
            let p: Vec<_> = line.split(',').collect();
            if !p[10].is_empty() {
                hits[0] = Some(core_types::Hit {
                    at_ms: p[10].parse().unwrap(),
                    strength: p[11].parse().unwrap(),
                });
            }
            core_types::Heard {
                at_ms: p[0].parse().unwrap(),
                low: p[1].parse().unwrap(),
                mid: p[2].parse().unwrap(),
                high: p[3].parse().unwrap(),
                loud: p[4].parse().unwrap(),
                signal: p[5] == "1",
                hits,
                grid: (!p[6].is_empty()).then(|| core_types::BeatGrid {
                    period_ms: p[6].parse().unwrap(),
                    anchor_ms: p[7].parse().unwrap(),
                    downbeat: p[8].parse().ok(),
                    confidence: p[9].parse().unwrap(),
                }),
            }
        })
        .collect()
}

fn state(c: &Conductor, light: &guard::Light, a: &[&str]) {
    let v = c.view();
    let t = a[0].parse().unwrap();
    assert_eq!(
        format!("{:?},{:?},{:?}", v.kind, v.look, v.palette).to_lowercase(),
        a[1..4].join(","),
        "{t}"
    );
    assert_eq!(
        [v.flip, v.returning, v.pulled],
        [a[4] == "1", a[5] == "1", a[8] == "1"],
        "{t}"
    );
    check([v.fade, v.duck], &a[6..8], t);
    check(light.iter().flatten().copied(), &a[9..21], t);
}

#[test]
fn style_states() {
    let input = style_input();
    for bits in ["000", "100", "010", "001", "111"] {
        let mut c = new();
        c.hand(Hand::Style(style(bits)));
        let mut rows = include_str!("../../../design/v2/contract/expected-style.csv")
            .lines()
            .filter_map(|l| l.split_once(',').filter(|p| p.0 == bits).map(|p| p.1))
            .peekable();
        let mut count = 0;
        for h in &input {
            let out = c.step(h, h.at_ms + 50);
            if let Some(row) =
                rows.next_if(|r| r.split(',').next().unwrap().parse::<u64>().unwrap() == h.at_ms)
            {
                state(&c, &out, &row.split(',').collect::<Vec<_>>());
                count += 1;
            }
        }
        assert!(rows.next().is_none() && count > 1600);
    }
}

#[test]
fn flash_limits_and_calm_equivalence() {
    let input = style_input();
    for low in [false, true] {
        for bits in [
            "000", "100", "010", "001", "110", "101", "011", "111", "020", "030", "121", "131",
        ] {
            let mut c = new();
            let mut plain = new();
            let mut g = Guard::new(4);
            let mut peak = 0;
            c.hand(Hand::Style(style(bits)));
            c.set_low_stimulation(low);
            plain.set_low_stimulation(low);
            let p = guard::Policy {
                cap: 0.78,
                low_stimulation: low,
                ..Default::default()
            };
            for h in &input {
                let t = h.at_ms;
                let out = c.step(h, t + 50);
                if low {
                    assert_eq!(out, plain.step(h, t + 50), "at {t}");
                }
                let ticket = g.shape(t, out, &p);
                g.sent(ticket, t);
                let counts = g.counts();
                peak = peak.max(
                    counts
                        .lamps
                        .into_iter()
                        .chain([counts.mean, counts.marks, counts.jumps])
                        .max()
                        .unwrap(),
                );
            }
            eprintln!("style={bits} low={low} peak={peak}");
            assert!(peak <= if low { 1 } else { 3 });
        }
    }
}

#[test]
fn style_ops() {
    check_ops(
        include_str!("../../../design/v2/contract/style-ops.csv"),
        include_str!("../../../design/v2/contract/expected-style-ops.csv"),
        state,
    );
}
#[test]
fn sink_ops() {
    check_ops(
        include_str!("../../../design/v2/contract/sink-ops.csv"),
        include_str!("../../../design/v2/contract/expected-sink-ops.csv"),
        sink_state,
    );
}
fn check_ops(operations: &str, expected: &str, verify: fn(&Conductor, &guard::Light, &[&str])) {
    let mut c = new();
    let mut g = Guard::new(4);
    let mut policy = guard::Policy::default();
    let mut ops = operations
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect::<Vec<_>>())
        .peekable();
    let mut rows = expected.lines().skip(1);
    for h in style_input() {
        let t = h.at_ms;
        while let Some(op) = ops.next_if(|p| p[0].parse::<u64>().unwrap() <= t) {
            match op[1] {
                "style" => c.hand(Hand::Style(style(&op[2][1..]))),
                "low" => {
                    policy.low_stimulation = op[2] == "1";
                    c.set_low_stimulation(policy.low_stimulation);
                }
                "next" => c.hand(Hand::Next),
                "cue" => c.hand(Hand::Cue(if op[2] == "beat" {
                    Cue::Beat
                } else {
                    Cue::Sound
                })),
                "look" => {
                    assert_eq!(op[2], "wipe");
                    c.hand(Hand::Look(conductor::LookId::Wipe));
                }
                "keep" => c.hand(Hand::Keep(op[2] == "1")),
                _ => panic!("{op:?}"),
            }
        }
        let out = c.step(&h, t + 50);
        let ticket = g.shape(t, out.clone(), &policy);
        if t % 100 == 0 {
            let a: Vec<_> = rows.next().unwrap().split(',').collect();
            assert_eq!(a[0].parse::<u64>().unwrap(), t);
            verify(&c, &out, &a);
            assert_eq!(ticket.held, a[a.len() - 1] == "1", "{t}");
        }
        g.sent(ticket, t);
    }
    assert!(rows.next().is_none() && ops.next().is_none());
}

#[test]
fn style_ahead() {
    check_ahead(
        style_input(),
        "111",
        &["pull", "wipe", "hit"],
        include_str!("../../../design/v2/contract/expected-style-ahead.csv"),
        10,
    );
}
#[test]
fn sink_ahead() {
    check_ahead(
        sink_input(),
        "121",
        &["sunk", "pass"],
        include_str!("../../../design/v2/contract/expected-sink-ahead.csv"),
        11,
    );
}
fn check_ahead(
    input: Vec<core_types::Heard>,
    bits: &str,
    names: &[&str],
    expected: &str,
    rgb: usize,
) {
    for &name in names {
        let rows: Vec<_> = expected
            .lines()
            .filter(|l| l.split(',').next() == Some(name))
            .map(|l| l.split(',').collect::<Vec<_>>())
            .collect();
        assert_eq!(rows.len(), 52);
        let at = rows[0][1].parse::<u64>().unwrap() - 200;
        let mut c = new();
        c.hand(Hand::Style(style(bits)));
        for h in input.iter().take_while(|h| h.at_ms <= at) {
            c.step(h, h.at_ms + 50);
        }
        let frames = c.ahead(input.iter().find(|h| h.at_ms == at).unwrap(), 10.4);
        assert_eq!(frames.len(), 520);
        for (i, row) in rows.iter().enumerate() {
            let t = at + 200 * (i as u64 + 1);
            assert_eq!(row[1].parse::<u64>().unwrap(), t);
            check(frames[i * 10 + 9].iter().flatten().copied(), &row[rgb..], t);
        }
    }
}
fn sink_state(c: &Conductor, light: &guard::Light, a: &[&str]) {
    let v = c.view();
    let t = a[0].parse().unwrap();
    assert_eq!(
        format!("{:?},{:?},{:?}", v.kind, v.look, v.palette).to_lowercase(),
        a[1..4].join(","),
        "{t}"
    );
    check([v.duck], &a[4..5], t);
    assert_eq!(v.pulled, a[5] == "1", "{t}");
    check([v.gap], &a[6..7], t);
    assert_eq!(v.gaps, a[7].parse::<usize>().unwrap(), "{t}");
    assert_eq!(v.pass, a[8] == "1", "{t}");
    check([v.sunk], &a[9..10], t);
    check(light.iter().flatten().copied(), &a[10..22], t);
}

#[test]
fn sink_states() {
    let mut rows = include_str!("../../../design/v2/contract/expected-sink.csv")
        .lines()
        .skip(1);
    for (name, input) in [("style", style_input()), ("sink", sink_input())] {
        for bits in ["020", "030", "121", "131"] {
            let mut c = new();
            c.hand(Hand::Style(style(bits)));
            let mut was = false;
            for h in &input {
                let t = h.at_ms;
                let light = c.step(h, t + 50);
                let v = c.view();
                assert_eq!(
                    (v.changes.pull, v.changes.release),
                    (!was && v.pulled, was && !v.pulled),
                    "{t}"
                );
                if t % 400 == 0 || was != v.pulled || (v.pulled && t % 100 == 0) {
                    let a: Vec<_> = rows.next().unwrap().split(',').collect();
                    assert_eq!(&a[..2], [name, bits]);
                    assert_eq!(a[2].parse::<u64>().unwrap(), t);
                    sink_state(&c, &light, &a[2..]);
                }
                was = v.pulled;
            }
        }
    }
    assert!(rows.next().is_none());
}

#[test]
fn sink_rooms() {
    let input = sink_input();
    let mut rows = include_str!("../../../design/v2/contract/expected-sink-rooms.csv")
        .lines()
        .skip(1);
    for (name, xs, ribbons) in [
        ("bulbs", &[-0.7, 0., 0.7][..], 0),
        ("ribbons", &[-0.4, 0.5, -0.9], 2),
        ("ribbon", &[0.], 1),
    ] {
        let places = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| LampPlace {
                lamp: i.to_string(),
                kind: if i < ribbons {
                    LampKind::Ribbon
                } else {
                    LampKind::Bulb
                },
                x,
            })
            .collect::<Vec<_>>();
        for bits in ["020", "030"] {
            let mut c = Conductor::new(&places, 7, None);
            c.hand(Hand::Style(style(bits)));
            for h in &input {
                let t = h.at_ms;
                let out = c.step(h, t + 50);
                if t % 200 == 0 {
                    let a: Vec<_> = rows.next().unwrap().split(',').collect();
                    assert_eq!(&a[..2], [name, bits]);
                    assert_eq!(a[2].parse::<u64>().unwrap(), t);
                    check([c.view().duck], &a[3..4], t);
                    check(
                        out.into_iter().flatten(),
                        &a[4].split_whitespace().collect::<Vec<_>>(),
                        t,
                    );
                }
            }
        }
    }
    assert!(rows.next().is_none());
}
