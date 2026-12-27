//! Extract the three synchronized CSV streams for rehearse.
use listen::{wav_csv, Error, Final0, Neural};
use std::{fs::File, io::BufWriter, path::Path};
fn main() -> Result<(), Error> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [model, wav, output] = args.as_slice() else {
        return Err("extract MODEL_DIR INPUT.wav OUTPUT_DIR".into());
    };
    let source = Neural::offline(Final0::load(Path::new(model))?);
    std::fs::create_dir_all(output)?;
    let file = |name: &str| File::create(Path::new(output).join(name)).map(BufWriter::new);
    wav_csv(
        Path::new(wav),
        source,
        file("heard.csv")?,
        file("grids.csv")?,
        file("hits.csv")?,
    )
}
