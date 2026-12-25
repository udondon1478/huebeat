//! Compare one-, two-, and four-beat travel at 128 BPM, with no kick overlay.
#[path = "../src/wave.rs"]
mod wave;

use std::{
    env,
    fs::File,
    io::{self, Write},
};

fn main() -> io::Result<()> {
    let path = env::args_os()
        .nth(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "provide a .ppm output path"))?;
    let panel = 360;
    let lane = 32;
    let gap = 12;
    let stride = panel + gap;
    let width = 3 * stride + gap;
    let height = lane * 5 + gap * 3;
    let mut pixels = vec![[16_u8, 17, 22]; width * height];
    for (column, leg) in [1, 2, 4].into_iter().enumerate() {
        let left = gap + column * stride;
        for (top, span, positions) in [
            (gap, 0.88, &[0.0, 1.0][..]),
            (2 * gap + lane * 2, 0.88, &[0.0, 0.83, 1.0][..]),
        ] {
            for x in 0..panel {
                let beat = 8.0 * x as f32 / panel as f32;
                let head = wave::head(0, beat, leg, span, false, true);
                let weights = wave::weights(positions, head, 1.0);
                for (row, weight) in weights.into_iter().enumerate() {
                    let color = [
                        18 + (78.0 * weight) as u8,
                        20 + (130.0 * weight) as u8,
                        35 + (210.0 * weight) as u8,
                    ];
                    for y in 0..lane - 2 {
                        pixels[(top + row * lane + y) * width + left + x] =
                            if x == panel / 2 { [65, 68, 78] } else { color };
                    }
                }
            }
        }
    }
    let mut out = io::BufWriter::new(File::create(path)?);
    write!(out, "P6\n{width} {height}\n255\n")?;
    out.write_all(pixels.as_flattened())
}
