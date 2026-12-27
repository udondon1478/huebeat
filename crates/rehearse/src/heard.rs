use crate::Result;
use core_types::{BeatGrid, Heard, Hit};
use std::io::BufRead;

/// Read the unquoted contract CSVs. A row with an empty period clears the grid.
pub fn read_heard(
    input: impl BufRead,
    grids: impl BufRead,
    hits: impl BufRead,
) -> Result<Vec<Heard>> {
    let mut updates = grids.lines();
    if updates.next().transpose()?.as_deref()
        != Some("at_ms,period_ms,anchor_ms,downbeat,confidence")
    {
        return Err("bad grids header".into());
    }
    let mut clocks = Vec::new();
    for line in updates {
        let line = line?;
        let parts: Vec<_> = line.split(',').collect();
        let [at, period, anchor, downbeat, confidence] = parts.as_slice() else {
            return Err("bad grid".into());
        };
        let grid = if period.is_empty() {
            None
        } else {
            Some(BeatGrid {
                period_ms: period.parse()?,
                anchor_ms: anchor.parse()?,
                downbeat: if downbeat.is_empty() {
                    None
                } else {
                    Some(downbeat.parse()?)
                },
                confidence: confidence.parse()?,
            })
        };
        clocks.push((at.parse::<u64>()?, grid))
    }
    if !clocks.windows(2).all(|w| w[0].0 <= w[1].0) {
        return Err("grid time reversed".into());
    }
    let mut updates = clocks.into_iter().peekable();
    let mut lines = input.lines();
    if lines.next().transpose()?.as_deref() != Some("at_ms,low,mid,high,loud,signal") {
        return Err("bad heard header".into());
    }
    let mut events = hits.lines();
    if events.next().transpose()?.as_deref() != Some("at_ms,band,hit_ms,strength") {
        return Err("bad hits header".into());
    }
    let mut changes = Vec::new();
    for row in events {
        let line = row?;
        let fields: Vec<_> = line.split(',').collect();
        let [at, band, time, strength] = fields.as_slice() else {
            return Err("bad hit".into());
        };
        let band = band.parse::<usize>()?;
        if band >= 3 {
            return Err("bad band".into());
        }
        changes.push((
            at.parse::<u64>()?,
            band,
            Hit {
                at_ms: time.parse()?,
                strength: strength.parse()?,
            },
        ));
    }
    if !changes.windows(2).all(|w| w[0].0 <= w[1].0) {
        return Err("hit time reversed".into());
    }
    let mut changes = changes.into_iter().peekable();
    let mut latest = [None; 3];
    let mut grid = None;
    let mut frames = Vec::new();
    for line in lines {
        let line = line?;
        let parts: Vec<_> = line.split(',').collect();
        let [at, low, mid, high, loud, signal] = parts.as_slice() else {
            return Err("bad audio snapshot".into());
        };
        let at_ms = at.parse()?;
        while let Some((_, update)) = updates.next_if(|&(t, _)| t <= at_ms) {
            grid = update
        }
        while let Some((_, band, hit)) = changes.next_if(|x| x.0 <= at_ms) {
            latest[band] = Some(hit);
        }
        frames.push(Heard {
            hits: latest,
            at_ms,
            low: low.parse()?,
            mid: mid.parse()?,
            high: high.parse()?,
            loud: loud.parse()?,
            signal: match *signal {
                "0" => false,
                "1" => true,
                _ => return Err("bad signal flag".into()),
            },
            grid,
        })
    }
    Ok(frames)
}
#[test]
fn load_contract() {
    let frames = read_heard(
        &include_bytes!("../../../design/v2/contract/heard.csv")[..],
        &include_bytes!("../../../design/v2/contract/grids.csv")[..],
        &include_bytes!("../../../design/v2/contract/hits.csv")[..],
    )
    .unwrap();
    assert_eq!(frames.len(), 30000);
    assert!(frames[0].grid.is_none());
    assert!(frames.iter().any(|x| x.grid.is_some()));
    assert!(frames.last().unwrap().grid.is_none())
}
