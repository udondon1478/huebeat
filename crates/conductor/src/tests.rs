use super::*;
#[test]
fn clock_contract() {
    let mut c = Conductor::new(&[], 7);
    let mut grids = include_str!("../../../design/v2/contract/clock-grids.csv")
        .lines()
        .skip(1)
        .peekable();
    let mut grid = None;
    let mut at = 0;
    for row in include_str!("../../../design/v2/contract/expected-clock.csv")
        .lines()
        .skip(1)
    {
        let v: Vec<f64> = row.split(',').map(|x| x.parse().unwrap()).collect();
        while at <= v[0] as u64 {
            if let Some(line) =
                grids.next_if(|s| s.split(',').next().unwrap().parse::<u64>().unwrap() == at)
            {
                let p: Vec<_> = line.split(',').collect();
                grid = Some(BeatGrid {
                    period_ms: p[1].parse().unwrap(),
                    anchor_ms: p[2].parse().unwrap(),
                    downbeat: Some(p[3].parse().unwrap()),
                    confidence: p[4].parse().unwrap(),
                });
            }
            c.clock.step(grid, at);
            at += 20;
        }
        assert!(
            (c.clock.k - v[1]).abs() < 0.00001
                && c.clock.half == v[2]
                && (c.clock.bar(grid).unwrap() - v[3]).abs() < 0.00001,
            "{row}"
        );
    }
}
