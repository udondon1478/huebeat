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
    for bits in ["000", "111", "100", "010", "001"] {
        let js = std::process::Command::new("node")
            .arg("../guard/tests/contract.cjs")
            .arg(bits)
            .output()
            .unwrap();
        assert!(js.status.success());
        compare(Some(std::str::from_utf8(&js.stdout).unwrap()), bits);
    }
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
        duck: b[1] == b'1',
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
