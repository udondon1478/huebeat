use super::{linear, WireFlash};
use conductor::Conductor;
use core_types::{LampKind, LampPlace};
use guard::{Guard, Policy};

fn decode(x: f64) -> f32 {
    linear(u16::from_be_bytes(
        hue_stream::unverified::linear_rgb_component(x as f32),
    ))
}

#[test]
fn receiver_budgets_and_area_mean() {
    let places: Vec<_> = [0., -0.8, 0.2, 0.8]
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
        .collect();
    let heard = rehearse::read_heard(
        &include_bytes!("../../../../../../design/v2/contract/heard.csv")[..],
        &include_bytes!("../../../../../../design/v2/contract/grids.csv")[..],
        &include_bytes!("../../../../../../design/v2/contract/hits.csv")[..],
    )
    .unwrap();
    for (low, strobe, limit) in [(false, false, 3), (true, false, 1), (false, true, 4)] {
        for (jitter, switch) in [(0, false), (5, false), (0, true), (5, true)] {
            let mut c = Conductor::new(&places, 7, None);
            c.set_low_stimulation(low);
            let mut guard = Guard::new(4);
            let mut lamps: [[WireFlash; 3]; 4] = Default::default();
            let thresholds = [1e-6, 0.0001, 0.004, 0.05];
            let mut means: [[WireFlash; 5]; 4] = Default::default();
            let mut seed = 77u64;
            let mut active = 0;
            let mut spans = std::collections::BTreeSet::new();
            for mut h in heard.iter().copied() {
                let t = h.at_ms;
                if switch && t % 10000 == 0 {
                    c.hand(conductor::Hand::Cue(if t % 20000 == 0 {
                        conductor::Cue::Beat
                    } else {
                        conductor::Cue::Sound
                    }));
                }
                if low {
                    h.grid = None;
                }
                let q = guard.shape(
                    t,
                    c.step(&h, t + 40),
                    &Policy {
                        cap: 1.,
                        low_stimulation: low,
                        strobe_allowed: strobe,
                        strobe_held: strobe && t % 20000 < 5000,
                        ..Default::default()
                    },
                );
                let view = c.view();
                if view.cued {
                    spans.insert(view.span as u8);
                }
                active += usize::from(q.strobe);
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let at = t + (seed >> 32) % (jitter + 1);
                let mut mean = [0f32; 3];
                for (rgb, tracks) in q.out().iter().zip(&mut lamps) {
                    for ((value, track), sum) in
                        rgb.map(decode).into_iter().zip(tracks).zip(&mut mean)
                    {
                        track.record(at, value, 1e-6);
                        *sum += value / 4.;
                    }
                }
                let [r, g, b] = mean;
                for (row, threshold) in means.iter_mut().zip(thresholds) {
                    for (track, value) in row.iter_mut().zip([
                        r,
                        g,
                        b,
                        r.max(g).max(b),
                        0.2126 * r + 0.7152 * g + 0.0722 * b,
                    ]) {
                        track.record(at, value, threshold);
                    }
                }
                guard.sent(q, t);
            }
            let peak = lamps.iter().flatten().map(|w| w.peak).max().unwrap();
            let edges = means[3].each_ref().map(|w| w.peak_edges);
            let area = means.map(|row| row.map(|w| w.peak));
            println!(
                "switch={switch} limit={limit} jitter={jitter} frames={} active={active} lamp={peak} mean={area:?} edges_05={edges:?}",
                heard.len()
            );
            if !low {
                assert_eq!(spans, [1, 2, 4].into());
            }
            assert_eq!(active > 0, strobe);
            assert!(peak > 0 && peak <= limit);
            // Also report sub-quantization changes above. Keep the existing
            // receiver threshold on every individual lamp.
            for (row, threshold) in area[2..].iter().zip(&thresholds[2..]) {
                assert!(
                    row.iter().all(|&n| n <= limit),
                    "limit={limit}, jitter={jitter}, threshold={threshold}, peaks={row:?}"
                );
            }
        }
    }
}
