use listen::{Final0, Model, Tracker};
use std::{fs, path::Path};
fn read(p: &Path) -> Vec<f32> {
    fs::read(p)
        .unwrap()
        .chunks_exact(4)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
        .collect()
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let mut model = args.get(2).map(|d| Final0::load(Path::new(d)).unwrap());
    let mut max = 0_f32;
    for f in fs::read_dir(&args[1]).unwrap() {
        let p = f.unwrap().path();
        if !p.extension().is_some_and(|v| v == "act") {
            continue;
        }
        let m = read(&p.with_extension("mel"));
        let rise: Vec<[f32; 3]> = m
            .chunks_exact(131)
            .map(|x| x[128..].try_into().unwrap())
            .collect();
        let mut tracker = Tracker::default();
        let mut result = String::new();
        for (i, y) in read(&p).chunks_exact(600).enumerate() {
            let end = 300 + i * 50;
            if i == 0 {
                if let Some(mdl) = &mut model {
                    let mel: Vec<_> = m
                        .chunks_exact(131)
                        .take(300)
                        .flat_map(|x| x[..128].iter().copied())
                        .collect();
                    let pred = mdl.predict(&mel).unwrap();
                    for (a, b) in pred.iter().flatten().zip(y) {
                        max = max.max((a - b).abs())
                    }
                }
            }
            let g = tracker.update(
                end as u64,
                [y[..300].try_into().unwrap(), y[300..].try_into().unwrap()],
                &rise[end.saturating_sub(400)..end],
            );
            if let Some(g) = g {
                result += &format!(
                    "{},{},{},{}\n",
                    g.period_ms,
                    g.anchor_ms,
                    g.downbeat.map(i32::from).unwrap_or(-1),
                    g.confidence
                );
            } else {
                result += "0,0,-1,0\n"
            }
        }
        fs::write(p.with_extension("csv"), result).unwrap();
    }
    if model.is_some() {
        println!("max absolute CPU vs GPU logit difference {max}");
        assert!(max < 0.001);
    }
}
