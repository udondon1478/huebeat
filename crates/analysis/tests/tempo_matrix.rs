//! Opus regression corpus. Run with cargo test --release -p analysis --test tempo_matrix -- --ignored --nocapture
use core_types::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};
#[derive(Clone, Copy, PartialEq)]
enum K {
    Kick,
    Bass,
    Sub,
    Snare,
    Hat,
}
#[derive(Clone, Copy)]
struct Ev {
    t: f64,
    k: K,
    a: f64,
    f: f64,
    d: f64,
}
struct Rng(u64);
impl Rng {
    fn u(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 100_000) as f64 / 100_000.
    }
}
#[derive(Clone, Copy)]
struct Seg {
    start: f64,
    end: f64,
    anchor: f64,
    p: f64,
}
#[derive(Default)]
struct Song {
    ev: Vec<Ev>,
    segs: Vec<Seg>,
    judge: f64,
    end: f64,
}
const SR: f64 = 48000.;
fn synth(song: &Song, seed: u64) -> Vec<f32> {
    let n = (song.end / 1000. * SR) as usize;
    let mut out = vec![0f32; n];
    let mut r = Rng(seed * 77771 + 13);
    for e in &song.ev {
        let t = e.t + (r.u() - 0.5) * 3.;
        let a = e.a * (0.93 + 0.14 * r.u());
        let s = (t / 1000. * SR).max(0.) as usize;
        let len = ((e.d * 5.) / 1000. * SR) as usize;
        let mut ph = 0f64;
        let mut lp = 0f64;
        for i in 0..len {
            let Some(o) = out.get_mut(s + i) else { break };
            let ms = i as f64 / 48.;
            let tail = (1. - i as f64 / len as f64).min(1.);
            *o += (a
                * tail
                * match e.k {
                    K::Kick => {
                        let f = e.f + 110. * (-ms / 18.).exp();
                        ph += f / SR;
                        (ph * std::f64::consts::TAU).sin() * (-ms / e.d).exp()
                    }
                    K::Bass => {
                        ph += e.f / SR;
                        let saw = 2. * (ph % 1.) - 1.;
                        lp += 0.05 * (saw - lp);
                        1.3 * lp * (ms / 4.).min(1.) * (-ms / e.d).exp()
                    }
                    K::Sub => {
                        ph += e.f / SR;
                        (ph * std::f64::consts::TAU).sin() * (ms / 8.).min(1.) * (-ms / e.d).exp()
                    }
                    K::Snare => {
                        ph += e.f / SR;
                        (0.5 * (ph * std::f64::consts::TAU).sin() + 0.5 * (2. * r.u() - 1.))
                            * (-ms / e.d).exp()
                    }
                    K::Hat => {
                        let w = 2. * r.u() - 1.;
                        let h = w - lp;
                        lp = w;
                        0.4 * h * (-ms / e.d).exp()
                    }
                }) as f32;
        }
    }
    for o in &mut out {
        *o = (*o * 0.8).tanh()
    }
    out
}
#[derive(Default, Clone, Copy)]
struct Res {
    fals: usize,
    jumps: usize,
    bad: usize,
    oct: usize,
    none: usize,
    polls: usize,
    dbl: usize,
    end_bad: bool,
    rec: Option<f64>,
}
fn drive(c: &mut dyn BeatClock, pcm: &[f32], song: &Song) -> Res {
    let mut o = Res::default();
    let mut prev: Option<(f64, f64, u8)> = None;
    let mut last: Option<u64> = None;
    let mut good_since: Option<f64> = None;
    let mut tail = (0, 0);
    let last_seg = song.segs.last().unwrap().start;
    for (b, two) in pcm.chunks(960).enumerate() {
        let now = (b as u64 + 1) * 20 + 4;
        let mut cues = vec![];
        for (j, x) in two.chunks(480).enumerate() {
            let u = c.feed(
                AudioRead::Block(AudioBlock {
                    channels: 1,
                    sample_rate: 48000,
                    first_sample: (b * 960 + j * 480) as u64,
                    captured_at_ms: b as u64 * 20 + j as u64 * 10,
                    dropped_blocks: 0,
                    interleaved: x.to_vec(),
                }),
                now,
            );
            cues.extend(u.beats);
        }
        let g = c.snapshot(now);
        let t = now as f64;
        for q in cues {
            if let (Some(l), Some(b)) = (last, g.bpm) {
                if ((q - l) as f64) < 0.72 * 60000. / b as f64 {
                    o.dbl += 1;
                }
            }
            last = Some(q)
        }
        let Some(s) = song.segs.iter().find(|s| t >= s.start && t < s.end) else {
            prev = None;
            continue;
        };
        let st = match (g.bpm, g.next_beat_ms) {
            (Some(bpm), Some(nb)) => {
                let p = 60000. / bpm as f64;
                let ratio = p / s.p;
                let e = |per: f64| {
                    let i = (nb as f64 - s.anchor) / per;
                    (i - i.round()).abs() * per
                };
                let kind = if (ratio - 1.).abs() < 0.02 && e(s.p) < 45. {
                    0
                } else if ((ratio - 2.).abs() < 0.04 && e(s.p) < 45.)
                    || ((ratio - 0.5).abs() < 0.01 && e(s.p / 2.) < 45.)
                {
                    1
                } else {
                    2
                };
                if let Some((pn, pp, pk)) = prev {
                    let i = (nb as f64 - pn) / pp;
                    if (i - i.round()).abs() * pp > 25. || (p / pp - 1.).abs() > 0.03 {
                        if t > song.judge {
                            o.jumps += 1;
                            if pk < 2 && kind == 2 {
                                o.fals += 1
                            }
                        }
                    }
                }
                prev = Some((nb as f64, p, kind));
                kind
            }
            _ => {
                prev = None;
                3
            }
        };
        if t >= last_seg {
            if st < 2 {
                good_since.get_or_insert(t);
                if o.rec.is_none() && t - good_since.unwrap() > 4000. {
                    o.rec = Some((good_since.unwrap() - last_seg) / 1000.)
                }
            } else {
                good_since = None
            }
        }
        if t > song.judge {
            o.polls += 1;
            match st {
                1 => o.oct += 1,
                2 => o.bad += 1,
                3 => o.none += 1,
                _ => {}
            }
        }
        if t > song.end - 5000. {
            tail.1 += 1;
            if st >= 2 {
                tail.0 += 1
            }
        }
    }
    o.end_bad = tail.0 * 2 > tail.1;
    o
}
#[derive(Clone, Copy, PartialEq)]
struct L {
    lvl: f64,
    kd: f64,
    bd: f64,
}
struct B {
    s: Song,
    t: f64,
    p: f64,
    lvl: f64,
    d: L,
}
impl B {
    fn new(bpm: f64, d: L) -> Self {
        B {
            s: Song::default(),
            t: 300.,
            p: 60000. / bpm,
            lvl: d.lvl,
            d,
        }
    }
    fn put(&mut self, at: f64, k: K, a: f64) {
        let (f, d) = match k {
            K::Kick => (50., self.d.kd),
            K::Bass => (55., self.d.bd),
            K::Sub => (49., self.d.bd),
            K::Snare => (190., 60.),
            K::Hat => (0., 25.),
        };
        self.s.ev.push(Ev {
            t: self.t + at * self.p,
            k,
            a,
            f,
            d,
        })
    }
    /// bars of a 4-beat pattern; "k" kick, "b" bass, "u" sub, "s" snare, "h" hat
    fn bars(&mut self, n: usize, pat: &[(char, &[f64])]) -> &mut Self {
        for _ in 0..n {
            for &(c, xs) in pat {
                for &x in xs {
                    let l = self.lvl;
                    let (k, a) = match c {
                        'k' => (K::Kick, 0.8),
                        'b' => (K::Bass, l),
                        'u' => (K::Sub, l),
                        's' => (K::Snare, 0.5),
                        _ => (K::Hat, 0.35),
                    };
                    self.put(x, k, a)
                }
            }
            self.t += 4. * self.p
        }
        self
    }
    fn seg(&mut self, start: f64) {
        let e = self.t;
        self.s.segs.push(Seg {
            start,
            end: e,
            anchor: start,
            p: self.p,
        })
    }
    fn judge(&mut self) -> &mut Self {
        self.s.judge = self.t;
        self
    }
    fn done(mut self) -> Song {
        if self.s.segs.is_empty() {
            self.seg(300.)
        }
        self.s.end = self.t;
        self.s
    }
}
const F4: &[f64] = &[0., 1., 2., 3.];
const OFF: &[f64] = &[0.5, 1.5, 2.5, 3.5];
const H8: &[f64] = &[0., 0.5, 1., 1.5, 2., 2.5, 3., 3.5];
const BB: &[f64] = &[1., 3.];
fn song(name: &str, bpm: f64, d: L) -> Song {
    let lvl = d.lvl;
    let mut b = B::new(bpm, d);
    let base: &[(char, &[f64])] = &[('k', F4), ('h', OFF), ('s', BB)];
    b.bars(8, base).judge();
    match name {
        "offbass+kick" => {
            b.bars(24, &[('k', F4), ('u', OFF), ('h', OFF), ('s', BB)]);
        }
        "offbass solo 8bars then kick+bass" => {
            b.bars(8, &[('k', F4), ('u', OFF), ('h', OFF)])
                .bars(8, &[('u', OFF), ('h', OFF)])
                .bars(16, &[('k', F4), ('u', OFF), ('h', OFF), ('s', BB)]);
        }
        "offbass solo 4bars then kick+bass" => {
            b.bars(8, &[('k', F4), ('u', OFF), ('h', OFF)])
                .bars(4, &[('u', OFF), ('h', OFF)])
                .bars(16, &[('k', F4), ('u', OFF), ('h', OFF), ('s', BB)]);
        }
        "offbass solo 2bars then kick+bass" => {
            b.bars(8, &[('k', F4), ('u', OFF), ('h', OFF)])
                .bars(2, &[('u', OFF), ('h', OFF)])
                .bars(16, &[('k', F4), ('u', OFF), ('h', OFF), ('s', BB)]);
        }
        "offbass solo 8bars then kick only" => {
            b.bars(8, &[('k', F4), ('u', OFF), ('h', OFF)])
                .bars(8, &[('u', OFF), ('h', OFF)])
                .bars(16, base);
        }
        "16th rolling bass+kick" => {
            b.bars(
                24,
                &[
                    ('k', F4),
                    (
                        'b',
                        &[
                            0.25, 0.5, 0.75, 1.25, 1.5, 1.75, 2.25, 2.5, 2.75, 3.25, 3.5, 3.75,
                        ],
                    ),
                    ('h', OFF),
                ],
            );
        }
        "synco bass+kick" => {
            b.bars(
                24,
                &[
                    ('k', F4),
                    ('b', &[0.75, 1.5, 2.25, 2.75, 3.5]),
                    ('h', OFF),
                    ('s', BB),
                ],
            );
        }
        "synco bass solo 8bars" => {
            b.bars(8, &[('b', &[0., 0.75, 1.5, 2.25, 2.75, 3.5]), ('h', OFF)])
                .bars(16, base);
        }
        "3-3-2 bass solo 8bars" => {
            b.bars(8, &[('u', &[0., 1.5, 3.]), ('h', H8)])
                .bars(16, base);
        }
        "3-3-2 kick (2x per bar)" => {
            b.bars(
                24,
                &[('k', &[0., 0.75, 1.5, 2., 2.75, 3.5]), ('h', H8), ('s', BB)],
            );
        }
        "dotted 8th kick run 3bars" => {
            b.bars(3, &[('h', H8)]);
            b.t -= 12. * b.p;
            for i in 0..16 {
                b.put(i as f64 * 0.75, K::Kick, 0.8)
            }
            b.t += 12. * b.p;
            b.bars(16, base);
        }
        "dotted 8th bass over kick" => {
            for _ in 0..8 {
                for i in 0..16 {
                    b.put(i as f64 * 0.75, K::Sub, lvl)
                }
                b.bars(3, base);
            }
        }
        "dotted 8th bass solo 6bars" => {
            for _ in 0..2 {
                for i in 0..16 {
                    b.put(i as f64 * 0.75, K::Sub, lvl)
                }
                b.bars(3, &[('h', OFF)]);
            }
            b.bars(16, base);
        }
        "qtr triplet kick 2bars" => {
            for i in 0..12 {
                b.put(i as f64 * 2. / 3., K::Kick, 0.8)
            }
            b.bars(2, &[('h', F4)]).bars(16, base);
        }
        "8th triplet kick/bass" => {
            b.bars(
                16,
                &[
                    ('k', F4),
                    ('u', &[2. / 3., 5. / 3., 8. / 3., 11. / 3.]),
                    ('h', F4),
                ],
            )
            .bars(8, base);
        }
        "shuffle bass solo 8bars" => {
            b.bars(
                8,
                &[('u', &[2. / 3., 5. / 3., 8. / 3., 11. / 3.]), ('h', F4)],
            )
            .bars(16, base);
        }
        "dnb 2step" => {
            b.bars(32, &[('k', &[0., 2.5]), ('s', BB), ('h', H8)]);
        }
        "dnb 2step+sub" => {
            b.bars(
                32,
                &[
                    ('k', &[0., 2.5]),
                    ('u', &[0., 1.5, 2.5]),
                    ('s', BB),
                    ('h', H8),
                ],
            );
        }
        "amen break" => {
            b.bars(
                32,
                &[
                    ('k', &[0., 0.5, 2.5, 2.75]),
                    ('s', &[1., 1.75, 2.25, 3., 3.75]),
                    ('h', H8),
                ],
            );
        }
        "jungle 2bar kick" => {
            for _ in 0..16 {
                b.bars(1, &[('k', &[0., 2.5]), ('s', BB), ('h', H8)])
                    .bars(1, &[('k', &[0.5, 1.5, 2.5]), ('s', BB), ('h', H8)]);
            }
        }
        "dembow" => {
            b.bars(24, &[('k', F4), ('s', &[0.75, 1.5, 2.75, 3.5]), ('h', H8)]);
        }
        "dembow+tresillo bass" => {
            b.bars(
                24,
                &[
                    ('k', F4),
                    ('u', &[0., 0.75, 1.5, 2., 2.75, 3.5]),
                    ('s', &[0.75, 1.5, 2.75, 3.5]),
                ],
            );
        }
        "dembow tresillo bass only 8bars" => {
            b.bars(8, &[('u', &[0.75, 1.5, 2.75, 3.5]), ('h', H8)])
                .bars(16, base);
        }
        "jersey club kick" => {
            b.bars(24, &[('k', &[0., 1., 2., 2.75, 3.5]), ('h', H8), ('s', BB)]);
        }
        "2step garage" => {
            b.bars(
                24,
                &[
                    ('k', &[0., 2.5]),
                    ('u', &[0.75, 1.5, 3.25]),
                    ('s', BB),
                    ('h', H8),
                ],
            );
        }
        "snare roll build x3" => {
            for _ in 0..3 {
                b.bars(2, &[('s', F4)]).bars(1, &[('s', H8)]);
                for i in 0..16 {
                    b.put(i as f64 * 0.25, K::Snare, 0.5)
                }
                b.bars(1, &[]).bars(6, base);
            }
        }
        "tom fill + kick 16ths x3" => {
            for _ in 0..3 {
                for i in 0..8 {
                    b.put(2. + i as f64 * 0.25, K::Kick, 0.7)
                }
                b.bars(1, &[('k', &[0., 1.])]).bars(7, base);
            }
        }
        "kick in/out offbeat gaps" => {
            for i in 0..6 {
                b.bars(1 + i % 3, &[('h', OFF)])
                    .bars(2, base)
                    .bars(1, &[('k', &[0., 1., 2., 2.5, 3., 3.5]), ('h', OFF)]);
            }
        }
        "offbeat kick 4bars" => {
            b.bars(4, &[('k', OFF), ('h', F4)]).bars(16, base);
        }
        "half-time drop kick+snare 16bars" => {
            b.bars(
                16,
                &[
                    ('k', &[0., 0.75]),
                    ('s', &[2.]),
                    ('u', &[0., 1.5, 2.75]),
                    ('h', H8),
                ],
            )
            .bars(8, base);
        }
        "trap 808" => {
            b.bars(
                24,
                &[
                    ('u', &[0., 1.75, 2.5]),
                    ('k', &[0., 1.75, 2.5]),
                    ('s', &[2.]),
                    ('h', H8),
                ],
            );
        }
        "straight kick control" => {
            b.bars(24, base);
        }
        _ => panic!("{name}"),
    }
    b.done()
}
/// change of track; the true grid of the last segment is the new song
fn mix(name: &str, a: f64, bb: f64, d: L) -> Song {
    let mut x = B::new(a, d);
    let base: &[(char, &[f64])] = &[('k', F4), ('h', OFF), ('s', BB)];
    let bas: &[(char, &[f64])] = &[('k', F4), ('u', OFF), ('h', OFF)];
    let off = match name {
        n if n.contains("+30ms") => 30.,
        n if n.contains("half beat") => 0.5 * 60000. / a,
        _ => 0.,
    };
    x.bars(8, base).judge();
    let (pre, over_a): (usize, usize) = (8, 16);
    x.bars(pre, bas);
    let ov = x.t;
    let mut y = B::new(bb, d);
    y.t = ov + off;
    let swap;
    if name.starts_with("cutK") {
        x.s.ev.retain(|e| e.k != K::Sub);
        swap = x.t;
        y.bars(28, base);
    } else if name.starts_with("cut") {
        swap = x.t;
        y.bars(28, bas);
    } else if name.starts_with("swap") {
        // B enters without lows; lows exchanged at the middle
        x.bars(over_a / 2, bas);
        swap = x.t;
        x.bars(over_a / 2, &[('h', OFF), ('s', BB)]);
        let n = ((swap - y.t) / (4. * y.p)).round() as usize;
        y.bars(n, &[('h', OFF), ('s', BB)]);
        y.bars(24, bas);
    } else {
        // both kicks all the way through the overlap
        x.bars(over_a, base);
        swap = x.t;
        let n = ((swap - y.t) / (4. * y.p)).round() as usize + 20;
        y.bars(n, base);
    }
    let end = y.t;
    let first = ov + off;
    let mut s = x.s;
    s.ev.extend(y.s.ev);
    s.segs = vec![
        Seg {
            start: 300.,
            end: swap,
            anchor: 300.,
            p: 60000. / a,
        },
        Seg {
            start: swap,
            end,
            anchor: first,
            p: 60000. / bb,
        },
    ];
    s.end = end;
    s
}

fn cases(which: usize) -> Vec<(String, bool, f64, f64, L, u64)> {
    let one = [
        "straight kick control",
        "offbass+kick",
        "offbass solo 2bars then kick+bass",
        "offbass solo 4bars then kick+bass",
        "offbass solo 8bars then kick+bass",
        "offbass solo 8bars then kick only",
        "16th rolling bass+kick",
        "synco bass+kick",
        "synco bass solo 8bars",
        "3-3-2 bass solo 8bars",
        "3-3-2 kick (2x per bar)",
        "dotted 8th kick run 3bars",
        "dotted 8th bass over kick",
        "dotted 8th bass solo 6bars",
        "qtr triplet kick 2bars",
        "8th triplet kick/bass",
        "shuffle bass solo 8bars",
        "dnb 2step",
        "dnb 2step+sub",
        "amen break",
        "jungle 2bar kick",
        "dembow",
        "dembow+tresillo bass",
        "dembow tresillo bass only 8bars",
        "jersey club kick",
        "2step garage",
        "snare roll build x3",
        "tom fill + kick 16ths x3",
        "kick in/out offbeat gaps",
        "offbeat kick 4bars",
        "half-time drop kick+snare 16bars",
        "trap 808",
    ];
    let mut jobs: Vec<(String, bool, f64, f64, L, u64)> = vec![];
    let ls: Vec<L> = [28., 60., 120.]
        .into_iter()
        .flat_map(|kd| [(0.12, 30.), (0.45, 30.), (0.45, 120.)].map(|(lvl, bd)| L { lvl, kd, bd }))
        .collect();
    if which < 2 {
        for (i, n) in one.iter().enumerate() {
            if i % 2 != which {
                continue;
            }
            let bpms: &[f64] =
                if n.starts_with("dnb") || n.starts_with("amen") || n.starts_with("jungle") {
                    &[170., 174.]
                } else if n.starts_with("dembow") {
                    &[92., 100.]
                } else if n.starts_with("trap") {
                    &[140., 150.]
                } else {
                    &[124., 138.]
                };
            for &l in &ls {
                for &b in bpms {
                    jobs.push((n.to_string(), false, b, 0., l, 1))
                }
            }
        }
    } else {
        for (i, (n, a, b)) in [
            ("cutK", 120., 128.),
            ("cutK", 126., 140.),
            ("cutK", 120., 174.),
            ("cutK half beat", 126., 126.),
            ("cutK", 87., 174.),
            ("cutK", 174., 87.),
            ("cutK", 140., 70.),
            ("cut", 120., 128.),
            ("cut", 126., 140.),
            ("cut half beat", 126., 126.),
            ("swap", 124., 124.),
            ("swap +30ms", 124., 124.),
            ("swap half beat", 124., 124.),
            ("swap", 122., 126.),
            ("swap", 120., 128.),
            ("both", 124., 124.),
            ("both +30ms", 124., 124.),
            ("both half beat", 124., 124.),
            ("both", 122., 126.),
            ("both", 120., 128.),
        ]
        .into_iter()
        .enumerate()
        {
            if i % 2 + 2 != which {
                continue;
            }
            for &l in &ls {
                for s in 1..=2 {
                    jobs.push((n.into(), true, a, b, l, s))
                }
            }
        }
    }
    jobs
}

#[test]
#[ignore = "936 full-length audio simulations, use release mode"]
fn opus_matrix() {
    let jobs: Vec<_> = (0..4).flat_map(cases).collect();
    assert_eq!(jobs.len(), 936);
    let next = AtomicUsize::new(0);
    let all = Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..4 {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((name, m, a, b, l, seed)) = jobs.get(i) else {
                    break;
                };
                let sg = if *m {
                    mix(name, *a, *b, *l)
                } else {
                    song(name, *a, *l)
                };
                let r = drive(
                    &mut analysis::AudioBeatClock::default(),
                    &synth(&sg, *seed),
                    &sg,
                );
                let label = if *m {
                    format!("{name} {a}->{b}")
                } else {
                    name.clone()
                };
                println!(
                    "RESULT,{label},{a},{},{},{},{seed},{},{},{},{}",
                    l.lvl,
                    l.kd,
                    l.bd,
                    r.fals,
                    r.end_bad as u8,
                    r.rec.unwrap_or(-1.),
                    r.dbl
                );
                all.lock().unwrap().push((label, r));
            });
        }
    });
    let all = all.into_inner().unwrap();
    // Opus measured both previous revisions with the same generator and
    // judgement above. Compare per scenario so gains cannot hide regressions.
    let mut regressions = Vec::new();
    for row in include_str!("tempo_baseline.csv").lines().skip(1) {
        let mut fields = row.split(',');
        let name = fields.next().unwrap();
        let baseline: usize = fields.next().unwrap().parse().unwrap();
        let group: Vec<_> = all.iter().filter(|(label, _)| label == name).collect();
        assert_eq!(group.len(), 18);
        let flips = group.iter().filter(|(_, r)| r.fals > 0).count();
        let bad = group.iter().filter(|(_, r)| r.end_bad).count();
        println!("SUMMARY,{row},{bad},{flips}");
        if bad > baseline || (!name.contains("->") && flips > 0) {
            regressions.push(name);
        }
    }
    assert!(regressions.is_empty(), "{regressions:?}");
}

#[test]
#[ignore = "independent combinations reserved for final evaluation"]
fn holdout() {
    for (i, name) in [
        "shuffle bass solo 8bars",
        "dnb 2step+sub",
        "offbass solo 4bars then kick+bass",
        "trap 808",
        "16th rolling bass+kick",
        "dembow+tresillo bass",
        "offbeat kick 4bars",
        "synco bass solo 8bars",
        "cut",
        "cut half beat",
        "swap",
        "both",
    ]
    .iter()
    .enumerate()
    {
        for seed in [47, 193] {
            for (kd, lvl, bd) in [(39., 0.27, 80.), (87., 0.39, 67.), (111., 0.48, 94.)] {
                let l = L { kd, lvl, bd };
                let a = [
                    133., 167., 117., 149., 129., 98., 131., 116., 119., 132., 113., 127.,
                ][i];
                let sg = if i < 8 {
                    song(name, a, l)
                } else {
                    mix(name, a, [155., 132., 121., 136.][i - 8], l)
                };
                let r = drive(
                    &mut analysis::AudioBeatClock::default(),
                    &synth(&sg, seed),
                    &sg,
                );
                println!(
                    "HOLD,{name},{a},{kd},{lvl},{seed},{},{},{}",
                    r.fals,
                    r.end_bad as u8,
                    r.rec.unwrap_or(-1.)
                );
            }
        }
    }
}
