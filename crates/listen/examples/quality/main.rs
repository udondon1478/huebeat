include!("synth.rs");
use std::{fs, path::Path};
fn save(dir: &Path, name: &str, pcm: &[f32], truth: String) {
    let mut data = Vec::new();
    for f in listen::features(48000, pcm) {
        for v in f.mel.into_iter().chain(f.rise) {
            data.extend(v.to_le_bytes())
        }
    }
    fs::write(dir.join(format!("{name}.txt")), truth).unwrap();
    fs::write(dir.join(format!("{name}.tmp")), data).unwrap();
    fs::rename(
        dir.join(format!("{name}.tmp")),
        dir.join(format!("{name}.mel")),
    )
    .unwrap();
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let dir = Path::new(&args[1]);
    fs::create_dir_all(dir).unwrap();
    if args.len() > 2 {
        for file in &args[2..] {
            let pcm: Vec<_> = fs::read(file)
                .unwrap()
                .chunks_exact(4)
                .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
                .collect();
            let name = Path::new(file).file_stem().unwrap().to_str().unwrap();
            save(
                dir,
                name,
                &pcm,
                format!("{name}\t8300\t{}\n", pcm.len() / 48),
            );
        }
        return;
    }
    std::thread::scope(|scope| {
        for worker in 0..4 {
            scope.spawn(move || {
                for group in (worker..42).step_by(4) {
                    for j in 0..11 {
                        let id = if group < 6 {
                            group * 25 + (j * 7) % 25
                        } else {
                            150 + (group - 6) * 12 + j
                        };
                        let name =
                            format!("{}-{group:02}-{j:02}", if j == 0 { "dev" } else { "test" });
                        if dir.join(format!("{name}.mel")).exists() {
                            continue;
                        }
                        for c in make(id, if j == 0 { 0x7a91_1720 } else { 0xc321_f37b }) {
                            let mut t = format!("{}\t{}\t{}\t{}\n", c.group, c.judge, c.end, c.tag);
                            for (start, beats) in c.truth {
                                t += &format!(
                                    "{}\t{}\n",
                                    start,
                                    beats
                                        .iter()
                                        .map(|x| format!("{x:.1}"))
                                        .collect::<Vec<_>>()
                                        .join(",")
                                )
                            }
                            save(dir, &name, &c.pcm, t);
                        }
                    }
                }
            });
        }
    });
}
