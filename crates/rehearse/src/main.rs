use guard::Policy;
use rehearse::{Frame, Result, Run};
use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::Path,
};

fn flag(v: &str) -> Result<Option<bool>> {
    match v {
        "" => Ok(None),
        "1" => Ok(Some(true)),
        "0" => Ok(Some(false)),
        _ => Err("expected 0, 1 or empty".into()),
    }
}
fn run(input: impl BufRead, path: &Path) -> Result<()> {
    let mut lines = input.lines();
    let header = lines.next().ok_or("missing header")??;
    let cols: Vec<_> = header.split(',').collect();
    let idx = |key: &str| cols.iter().position(|&s| s == key);
    let required = |k: &str| idx(k).ok_or_else(|| format!("missing {k}"));
    let (at, kind, look, palette) = (
        required("at_ms")?,
        required("kind")?,
        required("look")?,
        required("palette")?,
    );
    let mut rgb = vec![];
    for i in 0..cols.len() {
        if idx(&format!("r{i}")).is_none() {
            break;
        }
        rgb.push([
            required(&format!("r{i}"))?,
            required(&format!("g{i}"))?,
            required(&format!("b{i}"))?,
        ]);
    }
    if rgb.is_empty() {
        return Err("missing lamp values".into());
    }
    let parse = |line: String| -> Result<Frame> {
        let x: Vec<_> = line.split(',').collect();
        if x.len() != cols.len() {
            return Err("column count changed".into());
        }
        let get = |name: &str| idx(name).map_or("", |i| x[i]);
        let mut light = Vec::new();
        for &[r, g, b] in &rgb {
            let c: [f64; 3] = [x[r].parse()?, x[g].parse()?, x[b].parse()?];
            if !c.iter().all(|v| v.is_finite()) {
                return Err("non-finite RGB".into());
            }
            light.push(c)
        }
        Ok(Frame {
            at_ms: x[at].parse()?,
            kind: x[kind].into(),
            look: x[look].into(),
            palette: x[palette].into(),
            light,
            signal: flag(get("signal"))?,
            event: get("event").into(),
            genre: get("genre").into(),
            track: get("track").into(),
            beat_wrong: flag(get("beat_wrong"))?,
        })
    };
    let first = parse(lines.next().ok_or("missing first frame")??)?;
    let second = parse(lines.next().ok_or("need two frames")??)?;
    let dt = second.at_ms.saturating_sub(first.at_ms);
    if !matches!(dt, 20 | 100) {
        return Err("expected 20 or 100 ms steps".into());
    }
    let mut run = Run::new(rgb.len(), dt);
    let p = Policy {
        cap: 1.,
        ..Default::default()
    };
    run.push(first, &p)?;
    run.push(second, &p)?;
    for line in lines {
        run.push(parse(line?)?, &p)?
    }
    run.png(&path.with_extension("png"))?;
    let table = run.table();
    fs::write(path.with_extension("tsv"), &table)?;
    print!("{table}");
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 {
        return Err("usage: rehearse <lights.csv|-> <output-stem>".into());
    }
    let path = Path::new(&args[2]);
    if args[1] == "-" {
        run(io::stdin().lock(), path)
    } else {
        run(BufReader::new(File::open(&args[1])?), path)
    }
}
