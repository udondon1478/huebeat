use super::*;
fn single(noise: Option<f32>) -> Conductor {
    Conductor::new(
        &[LampPlace {
            lamp: String::new(),
            kind: LampKind::Ribbon,
            x: 0.,
        }],
        7,
        noise,
    )
}

#[test]
fn noise_and_first_frame() {
    for (db, floor) in [(-70., None), (-60., None), (-50., None), (-42., Some(-42.))] {
        let mut c = single(floor);
        for i in 0..1500 {
            let light = c.step(&audition_heard(i * 20), i * 20);
            assert!(light[0].iter().any(|v| *v >= 0.02));
        }
        assert_ne!(c.view().kind, Idle);
        for i in 1500..=2050 {
            let f = Heard {
                hits: [None; 3],
                at_ms: i * 20,
                loud: db,
                low: db,
                mid: db - 8.,
                high: db - 12.,
                signal: db > -60.,
                grid: None,
            };
            c.step(&f, f.at_ms);
        }
        assert_eq!(c.view().kind, Idle, "{db}");
    }
}
#[test]
fn forecast_is_pure_and_uses_lead_for_phase_only() {
    let mut c = single(None);
    let mut h = audition_heard(0);
    c.step(&h, 80);
    c.hand(Hand::Look(Heart));
    let before = c.view();
    let forecast = c.ahead(&h, 2.);
    assert_eq!(before, c.view());
    assert_eq!(forecast.len(), 100);
    let mut expected = c.clone();
    expected.foresee();
    for frame in forecast {
        h.at_ms += 20;
        assert_eq!(frame, expected.step(&h, h.at_ms + 80))
    }
    c.hand(Hand::Palette(PaletteId::Ice));
    assert_eq!(c.view().remaining_s, 120.);
    c.hand(Hand::Auto);
    assert_eq!(c.view().remaining_s, 0.);
}
#[test]
fn calm_disallows_beats_even_on_manual_changes_or_peaks() {
    let mut c = single(None);
    c.hand(Hand::Look(Heart));
    c.set_low_stimulation(true);
    for id in LOOKS {
        c.hand(Hand::Look(id));
        assert!(!c.view().look.uses_beat());
        c.hand(Hand::Next);
        assert!(!c.view().look.uses_beat());
    }
    c.choose(Peak, 0.14);
    assert_eq!(c.view().look, Tide);
    let mut other = c.clone();
    for i in 0..1000 {
        let mut h = audition_heard(i * 20);
        let a = c.step(&h, h.at_ms);
        h.grid = None;
        assert_eq!(a, other.step(&h, h.at_ms));
        assert_eq!(c.view().src, Source::Free);
        assert!(!c.view().look.uses_beat());
    }
    c.set_low_stimulation(false);
    c.hand(Hand::Look(Full));
    assert_eq!(c.view().look, Full);
}

#[test]
fn seed_range_and_first_palette() {
    let mut colors = Vec::new();
    for seed in [0, 1, 7, 20261226, 2147483646, 2147483647, u64::MAX] {
        let mut c = Conductor::new(&[], seed, None);
        let mut expected = (seed % 2147483647).max(1);
        for _ in 0..3 {
            expected = expected * 16807 % 2147483647;
        }
        assert_eq!(c.seed, expected);
        assert!((1..=2147483646).contains(&c.seed));
        for i in 0..50 {
            c.step(&audition_heard(i * 20), i * 20);
        }
        assert_ne!(c.view().palette, PaletteId::Candle);
        colors.push(c.view().palette);
    }
    assert_eq!(colors[0], colors[1]);
    assert!(colors[1..5].windows(2).any(|p| p[0] != p[1]));
}

#[test]
fn free_running_looks_are_excluded_in_calm_mode() {
    let mut c = single(None);
    c.set_low_stimulation(true);
    for _ in 0..20 {
        c.choose(Drive, 2.);
        assert_eq!(c.view().look, Tide);
    }
    c.set_low_stimulation(false);
    c.choose(Drive, 2.);
    assert!(matches!(c.view().look, Tide | Pass | Swap | Heart | Call));
}

fn rows(csv: &str) -> impl Iterator<Item = Vec<&str>> {
    csv.lines().skip(1).map(|s| s.split(',').collect())
}
fn contract_input() -> Vec<Heard> {
    let mut grids = rows(include_str!("../../../design/v2/contract/grids.csv")).peekable();
    let mut hits = rows(include_str!("../../../design/v2/contract/hits.csv")).peekable();
    let mut f = audition_heard(0);
    f.grid = None;
    rows(include_str!("../../../design/v2/contract/heard.csv"))
        .map(|p| {
            f.at_ms = p[0].parse().unwrap();
            let due = |r: &Vec<&str>| r[0].parse::<u64>().unwrap() <= f.at_ms;
            while let Some(r) = grids.next_if(due) {
                f.grid = if r[1].is_empty() {
                    None
                } else {
                    Some(BeatGrid {
                        period_ms: r[1].parse().unwrap(),
                        anchor_ms: r[2].parse().unwrap(),
                        downbeat: r[3].parse().ok(),
                        confidence: r[4].parse().unwrap(),
                    })
                };
            }
            while let Some(r) = hits.next_if(due) {
                f.hits[r[1].parse::<usize>().unwrap()] = Some(core_types::Hit {
                    at_ms: r[2].parse().unwrap(),
                    strength: r[3].parse().unwrap(),
                });
            }
            [f.low, f.mid, f.high, f.loud] = [1, 2, 3, 4].map(|i| p[i].parse().unwrap());
            f.signal = p[5] == "1";
            f
        })
        .collect()
}
fn room(strips: usize, positions: &[f32]) -> Conductor {
    let lamps = positions
        .iter()
        .enumerate()
        .map(|(i, &x)| LampPlace {
            lamp: i.to_string(),
            x,
            kind: if i < strips {
                LampKind::Ribbon
            } else {
                LampKind::Bulb
            },
        })
        .collect::<Vec<_>>();
    Conductor::new(&lamps, 7, None)
}
fn rgb<'a>(out: &Light, expected: impl Iterator<Item = &'a str>, at: u64) {
    let mut e = expected;
    for v in out.iter().flatten() {
        let x = e.next().unwrap().parse::<f64>().unwrap();
        assert!((x - v).abs() < 0.0005, "{at} {v} != {x}");
    }
    assert!(e.next().is_none());
}
#[test]
fn rooms_contract() {
    let input = contract_input();
    let mut expected = rows(include_str!(
        "../../../design/v2/contract/expected-rooms.csv"
    ));
    for (name, mut c) in [
        ("bulbs", room(0, &[-0.7, 0., 0.7])),
        ("ribbons", room(2, &[-0.4, 0.5, -0.9, 0.9])),
        ("ribbon", room(1, &[0.])),
        ("many", room(1, &[0., -0.9, -0.5, -0.1, 0.3, 0.7])),
    ] {
        for h in &input[1300..4450] {
            let t = h.at_ms;
            if (t - 26000) % 7000 == 0 {
                c.hand(Hand::Look(ORDER[((t - 26000) / 7000) as usize]));
            }
            let out = c.step(h, t + 50);
            if t % 100 == 0 {
                let p = expected.next().unwrap();
                assert_eq!(p[0], name);
                assert_eq!(p[1], t.to_string());
                assert_eq!(p[2], format!("{:?}", c.look).to_lowercase());
                rgb(&out, p[3].split_whitespace(), t);
            }
        }
    }
    assert!(expected.next().is_none());
}
#[test]
fn ahead_contract() {
    let input = contract_input();
    let mut expected = rows(include_str!(
        "../../../design/v2/contract/expected-ahead.csv"
    ));
    for (name, from) in [
        ("beat", 80000),
        ("calm", 110000),
        ("gap", 520200),
        ("hold", 188000),
    ] {
        let mut c = room(1, &[0., -0.8, 0.2, 0.8]);
        for h in &input[..=from / 20] {
            c.step(h, h.at_ms + 50);
        }
        let mut h = input[from / 20];
        let frames = c.ahead(&h, 10.4);
        assert_eq!(frames.len(), 520);
        if name == "beat" {
            let range = |slice: &[Light]| {
                let values = slice.iter().map(|x| x[0].into_iter().fold(0., f64::max));
                values.clone().fold(0., f64::max) - values.fold(1., f64::min)
            };
            assert!(range(&frames[150..250]) >= 0.7 * range(&frames[..75]));
        }
        c.foresee();
        for (i, out) in frames.iter().enumerate() {
            h.at_ms += 20;
            assert_eq!(&c.step(&h, h.at_ms + 50), out);
            if i % 5 == 4 {
                let p = expected.next().unwrap();
                assert_eq!(p[0], name);
                assert_eq!(p[1], h.at_ms.to_string());
                assert!(
                    (c.clock.k - p[2].parse::<f64>().unwrap()).abs() < 0.00001,
                    "{} {} {}",
                    h.at_ms,
                    c.clock.k,
                    p[2]
                );
                assert_eq!(p[3], format!("{:?}", c.clock.src).to_lowercase());
                rgb(out, p[4..16].iter().copied(), h.at_ms);
                assert_eq!(c.clock.every, p[16].parse::<f64>().unwrap());
                assert!((c.clock.run - p[17].parse::<f64>().unwrap()).abs() < 0.00001);
            }
        }
    }
    assert!(expected.next().is_none());
}
#[test]
fn short_pause_preserves_build() {
    let mut c = single(None);
    for h in contract_input().iter().take_while(|h| h.at_ms <= 146500) {
        c.step(h, h.at_ms + 50);
        if h.at_ms == 139980 {
            assert_eq!(c.view().kind, Build);
        }
        if h.at_ms == 141880 {
            assert!(!c.view().open);
        }
        // The return strikes at once; the peak is decided a few seconds later.
        if h.at_ms == 142500 {
            assert_eq!(c.view().kind, Drive);
            assert!(c.t - c.drop_at < 1.);
        }
    }
    assert_eq!(c.view().kind, Peak);
}

#[test]
fn every_contract() {
    let mut c = single(None);
    for row in include_str!("../../../design/v2/contract/expected-every.csv")
        .lines()
        .skip(1)
    {
        let a: Vec<_> = row.split(',').collect();
        let kind = [Idle, Quiet, Break, Build, Groove, Drive, Peak]
            .into_iter()
            .find(|k| format!("{k:?}").eq_ignore_ascii_case(a[1]))
            .unwrap();
        c.sec.kind = kind;
        c.sec.heat = a[2].parse().unwrap();
        c.sec.tension = a[3].parse().unwrap();
        c.look = LOOKS
            .into_iter()
            .find(|id| format!("{id:?}").eq_ignore_ascii_case(a[4]))
            .unwrap();
        c.bias = a[5].parse().unwrap();
        if a[6] == "1" && c.fixed.is_none() {
            c.audition(c.look, 0.56, PaletteId::Embers);
        }
        c.clock.every = c.every(kind, 0.1);
        assert_eq!(c.clock.every, a[7].parse::<f64>().unwrap(), "{row}");
        c.t += 0.1;
    }
}

#[test]
fn entering_drive_uses_the_previous_spacing() {
    let mut c = single(None);
    c.sec.kind = Drive;
    c.clock.every = 1.;
    assert!(!c.entering_drive(true));
    c.clock.every = 4.;
    assert_eq!(c.every(Drive, 0.02), 1.);
    assert!(c.entering_drive(true));
    assert!(!c.entering_drive(false));
}

#[test]
fn audition_does_not_rush_the_next_drive_beat() {
    let mut c = single(None);
    c.audition(Drift, 0.56, PaletteId::Embers);
    c.sec.kind = Drive;
    c.clock.every = 4.;
    assert!(!c.entering_drive(true));
}

#[test]
fn dim_contract() {
    for (csv, expected) in [
        (include_str!("../../../design/v2/contract/dim.csv"), 14880),
        (
            include_str!("../../../design/v2/contract/dim-start.csv"),
            2148,
        ),
    ] {
        let mut c = room(1, &[0., -0.8, 0.2, 0.8]);
        let mut count = 0;
        for p in rows(csv) {
            let at = p[0].parse().unwrap();
            let [low, mid, high, loud] = [1, 2, 3, 4].map(|i| p[i].parse().unwrap());
            let f = Heard {
                hits: [None; 3],
                at_ms: at,
                low,
                mid,
                high,
                loud,
                signal: p[5] == "1",
                grid: None,
            };
            let out = c.step(&f, at + 50);
            assert_eq!(p[6], format!("{:?}", c.sec.kind).to_lowercase(), "{at}");
            let lit = out.iter().flatten().copied().fold(0., f64::max);
            for (name, v, x) in [
                ("env", Some(c.sec.env), p[7]),
                ("top", c.sec.top, p[8]),
                ("base", c.sec.base, p[9]),
                ("still", Some(c.sec.still_for), p[10]),
                ("want", Some(c.sec.dim), p[11]),
                ("dim", Some(c.dim), p[12]),
                ("lit", Some(lit), p[13]),
            ] {
                let x = x.parse::<f64>().ok();
                assert_eq!(v.is_some(), x.is_some(), "{at} {name}");
                if let (Some(v), Some(x)) = (v, x) {
                    assert!((v - x).abs() < 0.0002, "{at} {name} {v} != {x}");
                }
            }
            count += 1;
        }
        assert_eq!(count, expected);
    }
}

// The peak contract runs on one steady grid without a known downbeat.
fn beat() -> Option<BeatGrid> {
    Some(BeatGrid {
        period_ms: 470.,
        anchor_ms: 0.,
        downbeat: None,
        confidence: 0.95,
    })
}
#[test]
fn peak_contract() {
    let mut drops = 0;
    for csv in [
        include_str!("../../../design/v2/contract/peak.csv"),
        include_str!("../../../design/v2/contract/peak-low.csv"),
        include_str!("../../../design/v2/contract/peak-cut.csv"),
        include_str!("../../../design/v2/contract/peak-mix.csv"),
        include_str!("../../../design/v2/contract/peak-step.csv"),
    ] {
        let mut c = room(1, &[0., -0.8, 0.2, 0.8]);
        let mut was = None;
        for p in rows(csv) {
            let at = p[0].parse().unwrap();
            let [low, mid, high, loud] = [1, 2, 3, 4].map(|i| p[i].parse().unwrap());
            let f = Heard {
                hits: [None; 3],
                at_ms: at,
                low,
                mid,
                high,
                loud,
                signal: p[5] == "1",
                grid: beat(),
            };
            let (lit, drop) = (c.sec.last_lit, c.sec.last_drop);
            c.step(&f, at + 50);
            let s = &c.sec;
            assert_eq!(p[6], format!("{:?}", s.kind).to_lowercase(), "{at}");
            let hit = s.last_lit != lit && s.trial.as_ref().is_some_and(|x| x.on && x.lit);
            assert_eq!(p[7], if hit { "1" } else { "0" }, "{at} hit");
            assert_eq!(
                p[8],
                if s.last_drop != drop { "1" } else { "0" },
                "{at} drop"
            );
            drops += usize::from(s.last_drop != drop);
            assert_eq!(p[22], format!("{:?}", c.look).to_lowercase(), "{at}");
            let clock = [c.clock.every, c.clock.span, f64::from(c.clock.cued)];
            assert_eq!(clock.map(|x| x.to_string())[..], p[23..26], "{at}");
            let mut all = vec![
                (s.hole, p[9]),
                (c.level, p[19]),
                (c.tier, p[20]),
                (s.dim, p[21]),
                (c.aim.firm, p[26]),
            ];
            // Two verdicts are never equal: each one keeps its own time.
            let new = s.verdict.filter(|v| Some(*v) != was);
            was = s.verdict;
            assert_eq!(new.is_some(), !p[10].is_empty(), "{at} verdict");
            if let Some(v) = new {
                all.extend(
                    [
                        v.at, v.hole, v.lev, v.rise, v.same, v.rest, v.going, v.age, v.since,
                    ]
                    .into_iter()
                    .zip(p[10..19].iter().copied()),
                );
            }
            for (i, (v, x)) in all.into_iter().enumerate() {
                let x = x.parse::<f64>().unwrap();
                assert!((v - x).abs() < 0.0005, "{at} {i} {v} != {x}");
            }
        }
    }
    assert!(drops > 12, "{drops}");
}

#[test]
fn a_strike_beats_every_time_even_when_restrained() {
    let mut c = single(None);
    c.bias = 0.7;
    let mut struck = 0;
    for p in rows(include_str!("../../../design/v2/contract/peak.csv")).take(1200) {
        let mut f = audition_heard(0);
        f.at_ms = p[0].parse().unwrap();
        [f.low, f.mid, f.high, f.loud] = [1, 2, 3, 4].map(|i| p[i].parse().unwrap());
        (f.hits, f.grid, f.signal) = ([None; 3], beat(), p[5] == "1");
        c.step(&f, f.at_ms);
        if c.sec.power >= 0.5 {
            assert_eq!(c.clock.every, 1., "{}", f.at_ms);
            struck += 1;
        }
    }
    assert!(struck > 100);
}

#[test]
fn a_strike_in_calm_mode_uses_a_flowing_look() {
    let mut c = single(None);
    c.set_low_stimulation(true);
    c.choose_strike();
    assert_eq!(c.view().look, Tide);
    c.set_low_stimulation(false);
    for _ in 0..20 {
        c.choose_strike();
        assert!(matches!(c.view().look, Heart | Call));
    }
}

#[test]
fn audition_ignores_quiet_music() {
    let mut c = single(None);
    for i in 0..3000 {
        let mut f = audition_heard(i * 20);
        if i > 1500 {
            f.low -= 40.;
            f.mid -= 20.;
            f.high -= 20.;
            f.loud -= 20.;
        }
        c.step(&f, f.at_ms);
    }
    assert!(c.dim < 0.5);
    c.audition(Full, 0.56, PaletteId::Embers);
    c.step(&audition_heard(60000), 60000);
    assert_eq!(c.dim, 1.);
}
