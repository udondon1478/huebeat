use super::*;
#[test]
fn clock_contract() {
    let mut c = Conductor::new(&[], 7, None);
    let mut grids = include_str!("../../../design/v2/contract/clock-grids.csv")
        .lines()
        .skip(1)
        .peekable();
    let mut grid = None;
    let mut at = 0;
    for row in include_str!("../../../design/v2/contract/expected-clock.csv")
        .lines()
        .skip(1)
    {
        let v: Vec<f64> = row.split(',').map(|x| x.parse().unwrap()).collect();
        while at <= v[0] as u64 {
            if let Some(line) =
                grids.next_if(|s| s.split(',').next().unwrap().parse::<u64>().unwrap() == at)
            {
                let p: Vec<_> = line.split(',').collect();
                grid = Some(BeatGrid {
                    period_ms: p[1].parse().unwrap(),
                    anchor_ms: p[2].parse().unwrap(),
                    downbeat: Some(p[3].parse().unwrap()),
                    confidence: p[4].parse().unwrap(),
                });
            }
            c.clock.step(grid, at);
            at += 20;
        }
        assert!(
            (c.clock.k - v[1]).abs() < 0.00001
                && c.clock.half == v[2]
                && (c.clock.bar(grid).unwrap() - v[3]).abs() < 0.00001,
            "{row}"
        );
    }
}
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
    for frame in forecast {
        h.at_ms += 20;
        assert_eq!(frame, c.step(&h, h.at_ms + 80))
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
        assert_eq!(c.view().w, 0.);
        assert!(!c.view().look.uses_beat());
    }
    c.set_low_stimulation(false);
    c.hand(Hand::Look(Full));
    assert_eq!(c.view().look, Full);
}
