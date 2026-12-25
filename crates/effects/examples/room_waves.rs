//! Export two live bars for one ribbon and 1–4 bulbs at 128 BPM.
//! Rows within each scene run from the room's left side to its right.
use core_types::{
    linear_to_srgb8, BeatUpdate, Color, Grid, GridSource, GridSync, OutputLamp, Palette,
    SafetyPolicy,
};
use effects::{Scene, ShowEngine};
use std::{
    env,
    fs::File,
    io::{self, Write},
};

const WIDTH: usize = 420;
const HEIGHT: usize = 210;
const GAP: usize = 12;
const LEGEND: usize = 26;
const PERIOD_MS: f32 = 60_000.0 / 128.0;

fn positions(bulbs: usize, case: usize) -> Vec<OutputLamp> {
    let (ribbon, bulbs_x) = match case {
        0 => (0.50, &[0.10, 0.91, 0.36, 0.70][..]),
        1 => (0.0, &[0.88, 0.73, 0.69, 0.96][..]),
        _ => (0.65, &[0.20, 0.28, 0.65, 0.82][..]),
    };
    let mut lamps: Vec<_> = std::iter::once(ribbon)
        .chain(bulbs_x.iter().copied().take(bulbs))
        .enumerate()
        .map(|(i, x)| OutputLamp {
            id: i.to_string(),
            name: if i == 0 {
                "Ribbon".into()
            } else {
                format!("Bulb {i}")
            },
            channels: vec![i as u8],
            archetype: None,
            position: Some([x, 0.0, if i == 0 && case == 2 { 0.12 } else { 0.65 }]),
        })
        .collect();
    lamps.sort_by(|a, b| a.position.unwrap()[0].total_cmp(&b.position.unwrap()[0]));
    lamps
}

fn main() -> io::Result<()> {
    let path = env::args_os()
        .nth(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "provide a .ppm output path"))?;
    let policy = SafetyPolicy::default();
    let width = 3 * (WIDTH + GAP) + GAP + LEGEND;
    let height = 4 * (HEIGHT + GAP) + GAP;
    let mut pixels = vec![[16, 17, 22]; width * height];
    for bulbs in 1..=4 {
        for case in 0..3 {
            let lamps = positions(bulbs, case);
            let left = LEGEND + GAP + case * (WIDTH + GAP);
            for (subrow, (scene, color)) in [
                (Scene::Sweep, Color::new(106, 39, 255)),
                (Scene::Afterglow, Color::new(215, 112, 255)),
            ]
            .into_iter()
            .enumerate()
            {
                let mut show = ShowEngine::new(&lamps, scene, |_| Palette {
                    name: "Wave score".into(),
                    colors: vec![color; 4],
                });
                let mut next = 0;
                let samples: Vec<_> = (0..(8.0 * PERIOD_MS) as u64)
                    .step_by(20)
                    .map(|now| {
                        let due = (next as f32 * PERIOD_MS).round() as u64;
                        if next < 8 && now >= due {
                            show.ingest(
                                &BeatUpdate {
                                    grid: Grid {
                                        source: GridSource::Audio,
                                        sync: GridSync::Locked,
                                        bpm: Some(128.0),
                                        confidence: 1.0,
                                        next_beat_ms: None,
                                        next_bar_ms: None,
                                        beat_in_bar: Some((next % 4 + 1) as u8),
                                        phase: None,
                                    },
                                    beats: vec![due],
                                    downbeats: if next % 4 == 0 { vec![due] } else { vec![] },
                                    band_hits: vec![],
                                },
                                now,
                                &policy,
                            );
                            next += 1;
                        }
                        show.tick(now, &policy, false).frame
                    })
                    .collect();
                let top = GAP + (bulbs - 1) * (HEIGHT + GAP) + subrow * (HEIGHT / 2 + 2);
                let lane_height = (HEIGHT / 2 - 5) / lamps.len();
                for (lane, lamp) in lamps.iter().enumerate() {
                    let id = lamp.channels[0];
                    for y in 0..lane_height - 1 {
                        let row = (top + lane * lane_height + y) * width;
                        for i in 0..8 {
                            pixels[row + left - 10 + i] = if id == 0 {
                                [245, 168, 60]
                            } else {
                                [68, 76, 96]
                            };
                        }
                        for x in 0..WIDTH {
                            let frame = &samples[x * samples.len() / WIDTH];
                            let rgb = frame
                                .channels
                                .iter()
                                .find(|ch| ch.channel_id == id)
                                .unwrap()
                                .rgb;
                            let Color { r, g, b } = linear_to_srgb8(rgb);
                            pixels[row + left + x] = [r, g, b];
                        }
                        pixels[row + left + WIDTH / 2] = [61, 65, 78];
                    }
                }
            }
        }
    }
    let mut out = io::BufWriter::new(File::create(path)?);
    write!(out, "P6\n{width} {height}\n255\n")?;
    out.write_all(pixels.as_flattened())
}
