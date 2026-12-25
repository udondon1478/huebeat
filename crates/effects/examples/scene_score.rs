//! Export one bar of live effect samples, with one row lane per lamp.
//! Usage: cargo run -p effects --example scene_score -- path/to/score.ppm
use core_types::{linear_to_srgb8, Color, OutputLamp, Palette, SafetyPolicy};
use effects::{scene_score, Scene};
use std::{
    env,
    fs::{self, File},
    io::{self, BufWriter, Write},
};

const PANEL_WIDTH: usize = 400;
const PANEL_HEIGHT: usize = 100;
const GAP: usize = 12;

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let Some(path) = args.next() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "provide a .ppm output path",
        ));
    };
    let defaults = args.next().map(fs::read_to_string).transpose()?;
    let palette = Palette {
        name: "Shared score colors".into(),
        colors: vec![
            Color::new(255, 159, 28),
            Color::new(225, 88, 60),
            Color::new(46, 196, 182),
            Color::new(255, 243, 176),
        ],
    };
    let width = 2 * PANEL_WIDTH + 3 * GAP;
    let height = Scene::ALL.len() * (PANEL_HEIGHT + GAP) + GAP;
    let mut pixels = vec![[15, 16, 20]; width * height];

    for (column, count) in [4, 10].into_iter().enumerate() {
        let lamps: Vec<_> = (0..count)
            .map(|id| {
                let z = id as f32 / f32::from(count - 1);
                let x = ((id * 3 + 1) % count) as f32 / f32::from(count - 1);
                OutputLamp {
                    id: id.to_string(),
                    name: format!("Lamp {}", id + 1),
                    archetype: None,
                    channels: vec![id],
                    position: Some([x, 0.0, z]),
                }
            })
            .collect();
        for (row, scene) in Scene::ALL.into_iter().enumerate() {
            let palette = if let Some(defaults) = &defaults {
                let genre = scene.default_genre().as_str();
                let colors: Vec<_> = defaults
                    .lines()
                    .find_map(|line| {
                        let mut fields = line.split_whitespace();
                        (fields.next() == Some(genre))
                            .then(|| fields.filter_map(Color::from_hex).collect())
                    })
                    .filter(|colors: &Vec<Color>| colors.len() == 4)
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("missing four colors for {genre}"),
                        )
                    })?;
                Palette {
                    name: genre.into(),
                    colors,
                }
            } else {
                palette.clone()
            };
            let frames = scene_score(&lamps, scene, palette, 128.0, &SafetyPolicy::default());
            let left = GAP + column * (PANEL_WIDTH + GAP);
            let top = GAP + row * (PANEL_HEIGHT + GAP);
            let lane_height = PANEL_HEIGHT / count as usize;
            for x in 0..PANEL_WIDTH {
                let frame = &frames[x * frames.len() / PANEL_WIDTH];
                for (lane, lamp) in frame.channels.iter().rev().enumerate() {
                    let Color { r, g, b } = linear_to_srgb8(lamp.rgb);
                    for y in 0..lane_height - 1 {
                        pixels[(top + lane * lane_height + y) * width + left + x] = [r, g, b];
                    }
                }
            }
        }
    }
    let mut file = BufWriter::new(File::create(path)?);
    write!(file, "P6\n{width} {height}\n255\n")?;
    for row in pixels.chunks_exact(width) {
        file.write_all(row.as_flattened())?;
    }
    file.flush()
}
