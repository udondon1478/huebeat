//! Export the real default palettes for the scene-score example.
use core_types::Genre;
use std::{
    env,
    fs::File,
    io::{self, Write},
};

fn main() -> io::Result<()> {
    let path = env::args_os().nth(1).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "provide a palette output path")
    })?;
    let mut file = File::create(path)?;
    for &genre in Genre::ALL {
        write!(file, "{}", genre.as_str())?;
        for color in palette::default_palette(genre).colors {
            write!(file, " {}", color.to_hex())?;
        }
        writeln!(file)?;
    }
    Ok(())
}
