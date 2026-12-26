use conductor::{Conductor, Hand, LookId, PaletteId, LOOKS};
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
            (v - x.parse::<f64>().unwrap()).abs() < 0.01,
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
    let input = rehearse::read_heard(
        &include_bytes!("../../../design/v2/contract/heard.csv")[..],
        &include_bytes!("../../../design/v2/contract/grids.csv")[..],
    )
    .unwrap();
    let mut ops = include_str!("../../../design/v2/contract/ops.csv")
        .lines()
        .skip(1)
        .peekable();
    let mut before = include_str!("../../../design/v2/contract/expected-conductor.csv")
        .lines()
        .skip(1);
    let mut after = include_str!("../../../design/v2/contract/expected-guard.csv")
        .lines()
        .skip(1);
    let mut c = new();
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
                "look" if a[2] == "call" => c.hand(Hand::Look(LookId::Call)),
                "bias" => c.hand(Hand::Strength(a[2].parse().unwrap())),
                "master" => d.policy.master = a[2].parse().unwrap(),
                "blackout" => {
                    d.black(t);
                }
                "strobe" => d.policy.strobe_held = a[2] == "1",
                _ => panic!("{op}"),
            }
        }
        let out = c.step(&h, t);
        if t % 100 == 0 {
            let row = before.next().unwrap();
            let a: Vec<_> = row.split(',').collect();
            let v = c.view();
            assert_eq!(
                format!("{t},{:?},{:?},{:?}", v.kind, v.look, v.palette).to_lowercase(),
                a[..4].join(",")
            );
            check(
                [v.k, v.w].into_iter().chain(out.iter().flatten().copied()),
                &a[4..],
                t,
            );
        }
        let ticket = g.shape(t, out, &d.policy);
        if t % 100 == 0 {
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
}
