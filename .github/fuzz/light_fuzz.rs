//! crates/rehearse/tests/ に置いて、FUZZ_DIR=<csv の場所> cargo test --locked -p rehearse --test light_fuzz -- --nocapture
use conductor::{Conductor, Cue, Hand, PaletteId, LOOKS};
use core_types::{BeatGrid, Heard, Hit, LampKind, LampPlace};
use PaletteId::*;
const PAL: [PaletteId; 12] = [Embers, Dusk, Deepsea, Wisteria, Moss, Ice, Garnet, Amber, Mist, Neon, Citrus, Candle];
fn run(path: &std::path::Path) -> (usize, f64) {
    let text = std::fs::read_to_string(path).unwrap();
    let mut c: Option<Conductor> = None;
    let (mut n, mut max) = (0, 0_f64);
    for line in text.lines() {
        let a: Vec<&str> = line.split(',').collect();
        match a[0] {
            "L" => {
                let places: Vec<_> = a[2..].chunks(2).enumerate().map(|(i, p)| LampPlace {
                    lamp: i.to_string(),
                    kind: if p[0] == "1" { LampKind::Ribbon } else { LampKind::Bulb },
                    x: p[1].parse().unwrap(),
                }).collect();
                c = Some(Conductor::new(&places, a[1].parse().unwrap(), None));
            }
            "O" => {
                let c = c.as_mut().unwrap();
                let v = a[2];
                match a[1] {
                    "style" => { let b = v.as_bytes(); c.hand(Hand::Style(conductor::Style { color: b[0] == b'1', duck: b[1] == b'1', looks: b[2] == b'1' })) }
                    "look" => { c.hand(Hand::Keep(false)); c.hand(Hand::Look(*LOOKS.iter().find(|l| format!("{l:?}").to_lowercase() == v).unwrap())) }
                    "pal" => { c.hand(Hand::Keep(false)); c.hand(Hand::Palette(*PAL.iter().find(|l| format!("{l:?}").to_lowercase() == v).unwrap())) }
                    "next" => c.hand(Hand::Next),
                    "keep" => c.hand(Hand::Keep(v == "1")),
                    "auto" => c.hand(Hand::Auto),
                    "bias" => c.hand(Hand::Strength(v.parse().unwrap())),
                    "cue" => c.hand(Hand::Cue(if v == "beat" { Cue::Beat } else { Cue::Sound })),
                    "low" => c.set_low_stimulation(v == "1"),
                    _ => panic!("{line}"),
                }
            }
            _ => {
                let c = c.as_mut().unwrap();
                let at: u64 = a[1].parse().unwrap();
                let f = |i: usize| a[i].parse::<f32>().unwrap();
                let h = Heard {
                    at_ms: at, low: f(2), mid: f(3), high: f(4), loud: f(5), signal: a[6] == "1",
                    hits: std::array::from_fn(|i| (!a[7 + 2 * i].is_empty()).then(|| Hit { at_ms: a[7 + 2 * i].parse().unwrap(), strength: f(8 + 2 * i) })),
                    grid: (!a[13].is_empty()).then(|| BeatGrid { period_ms: a[13].parse().unwrap(), anchor_ms: a[14].parse().unwrap(), downbeat: a[15].parse().ok(), confidence: f(16) }),
                };
                let out = c.step(&h, at + 50);
                let v = c.view();
                assert_eq!(format!("{:?},{:?},{:?},{},{},{}", v.kind, v.look, v.palette, v.flip as u8, v.returning as u8, v.pulled as u8).to_lowercase(), a[17..23].join(","), "{path:?} {at}");
                for (x, y) in [v.duck, v.fade].into_iter().chain(out.into_iter().flatten()).zip(&a[23..]) {
                    let d = (x - y.parse::<f64>().unwrap()).abs();
                    assert!(d < 0.0005, "{path:?} {at} {x} {y}");
                    max = max.max(d);
                }
                n += 1;
            }
        }
    }
    (n, max)
}
#[test]
fn light_fuzz() {
    let mut files: Vec<_> = std::fs::read_dir(std::env::var("FUZZ_DIR").unwrap()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "csv")).collect();
    files.sort();
    assert!(!files.is_empty());
    for p in files { let (n, d) = run(&p); eprintln!("{:?} {n} max {d:e}", p.file_name().unwrap()); }
}
