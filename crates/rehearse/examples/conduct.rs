//! Replay a listen CSVs through the production conductor and guard.
use conductor::Conductor;
use core_types::{LampKind, LampPlace};
use guard::Policy;
use rehearse::{read_heard, replay, Frame, Result, Run};
use std::{
    env,
    fs::{self, File},
    io::BufReader,
    path::Path,
};

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [heard, grids, hits, prefix, opts @ ..] = args.as_slice() else {
        return Err(
            "heard.csv grids.csv hits.csv output_prefix [beat|sound] [calm] [event@ms]".into(),
        );
    };
    let input = read_heard(
        BufReader::new(File::open(heard)?),
        BufReader::new(File::open(grids)?),
        BufReader::new(File::open(hits)?),
    )?;
    let policy = Policy {
        cap: 1.,
        low_stimulation: opts.iter().any(|s| s == "calm"),
        ..Policy::default()
    };
    let mut event = None;
    for arg in opts {
        if let Some((name, at)) = arg.split_once('@') {
            event = Some((name, at.parse::<u64>()?))
        }
    }
    for (name, xs) in [
        ("4", &[0., -0.8, 0.2, 0.8][..]),
        ("1", &[0.]),
        ("2", &[-0.5, 0.6]),
        ("8", &[0., -0.9, -0.6, -0.3, 0.1, 0.4, 0.7, 0.95]),
        ("b3", &[-0.7, 0., 0.7]),
    ] {
        let lamps: Vec<_> = xs
            .iter()
            .enumerate()
            .map(|(i, &x)| LampPlace {
                lamp: i.to_string(),
                kind: if i == 0 && name != "b3" {
                    LampKind::Ribbon
                } else {
                    LampKind::Bulb
                },
                x,
            })
            .collect();
        let mut c = Conductor::new(&lamps, 7, None);
        if opts.iter().any(|x| x == "sound") {
            c.hand(conductor::Hand::Cue(conductor::Cue::Sound));
        }
        c.set_low_stimulation(policy.low_stimulation);
        let mut run = Run::new(lamps.len(), 20);
        replay(
            input.iter().copied(),
            0,
            policy,
            |h, t| {
                let light = c.step(h, t);
                let v = c.view();
                Frame {
                    at_ms: h.at_ms,
                    kind: format!("{:?}", v.kind).to_lowercase(),
                    look: format!("{:?}", v.look).to_lowercase(),
                    palette: format!("{:?}", v.palette).to_lowercase(),
                    signal: Some(h.signal),
                    event: event
                        .filter(|(_, at)| *at == h.at_ms)
                        .map_or_else(String::new, |(s, _)| s.to_owned()),
                    genre: String::new(),
                    track: String::new(),
                    beat_wrong: None,
                    light,
                }
            },
            &mut run,
        )?;
        fs::write(format!("{prefix}-{name}.tsv"), run.table())?;
        if name == "4" {
            run.png(Path::new(&format!("{prefix}.png")))?
        }
    }
    Ok(())
}
