const TAU: f64 = std::f64::consts::TAU;
const SR: f64 = 48000.;
#[derive(Clone)]
struct R(u64);
impl R {
    fn u(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 1_000_003) as f64 / 1_000_003.
    }
    fn g(&mut self) -> f64 {
        (0..6).map(|_| self.u()).sum::<f64>() / 3. - 1.
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.u() * n as f64) as usize % n
    }
}
const KN: [&str; 5] = ["909", "808glide", "distorted", "acoustic", "deep"];
const BN: [&str; 6] = [
    "offbeat pluck",
    "sidechain saw",
    "held sub",
    "rolling16",
    "reese noduck",
    "none",
];
#[derive(Clone, Copy)]
struct Bar {
    k: &'static [f64],
    b: bool,
    h: bool,
    s: &'static [f64],
    pad: f64,
    only_off: bool,
}
const F4: &[f64] = &[0., 1., 2., 3.];
const BB: &[f64] = &[1., 3.];
const NO: &[f64] = &[];
#[derive(Clone)]
struct Trk {
    start: f64,
    bpm: f64,
    kick: usize,
    bass: usize,
    bl: f64,
    kl: f64,
    bars: Vec<Bar>,
    swing: f64,
    human: f64,
    drift: f64,
    gain: f64,
    root: f64,
}
struct Out {
    buf: [Vec<f64>; 3],
    beats: Vec<f64>,
    end: f64,
} // kick, bass, rest
fn tight() -> f64 {
    static T: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *T.get_or_init(|| {
        std::env::var("TIGHT")
            .ok()
            .and_then(|x| x.parse().ok())
            .unwrap_or(1.)
    })
}
fn kick(kind: usize, a0: f64, ph: &mut f64, n: f64) -> f64 {
    let a = a0 * tight();
    let (f, amp, drive) = match kind {
        0 => (
            49. + 180. * (-a0 / 9.).exp() + 45. * (-a0 / 45.).exp(),
            if a < 35. {
                1.
            } else {
                (-(a - 35.) / 95.).exp()
            },
            1.6,
        ),
        1 => (38. + 62. * (-a0 / 110.).exp(), (-a / 230.).exp(), 1.2),
        2 => (
            52. + 260. * (-a0 / 14.).exp() + 30. * (-a0 / 80.).exp(),
            if a < 120. {
                1.
            } else {
                (-(a - 120.) / 70.).exp()
            },
            7.,
        ),
        3 => (66. + 70. * (-a0 / 7.).exp(), (-a / 48.).exp(), 1.),
        _ => (
            43. + 90. * (-a0 / 22.).exp(),
            (1. - (-a0 / 3.).exp()) * (-a / 160.).exp(),
            1.,
        ),
    };
    *ph += f / SR;
    ((ph.fract() * TAU).sin() * amp * drive + n * 0.35 * (-a0 / 3.5).exp()).tanh()
}
fn render(t: &Trk, len: usize, r: &mut R) -> Out {
    let mut o = Out {
        buf: [vec![0.; len], vec![0.; len], vec![0.; len]],
        beats: vec![],
        end: 0.,
    };
    let p0 = 60000. / t.bpm;
    let nb = t.bars.len() * 4;
    let mut x = t.start;
    for i in 0..=nb {
        o.beats.push(x);
        x += p0 * (1. + t.drift * (i as f64 / 23.).sin());
    }
    let bt = o.beats.clone();
    o.end = bt[nb];
    let at = |b: usize, pos: f64, r: &mut R| {
        let q = b as f64 * 4. + pos;
        let i = q.floor() as usize;
        let fr = q - i as f64;
        let sw = if ((fr * 4.).round() as i64) % 2 == 1 {
            t.swing
        } else {
            0.
        };
        let p = bt.get(i + 1).copied().unwrap_or(bt[i] + p0) - bt[i];
        bt[i] + (fr + sw) * p + t.human * r.g()
    };
    let mut kicks = vec![];
    for (b, bar) in t.bars.iter().enumerate() {
        for &k in bar.k {
            let s = at(b, k, r);
            kicks.push(s);
            let v = t.kl * (0.94 + 0.12 * r.u());
            let (mut ph, i0) = (0., (s * 48.) as usize);
            for i in 0..(48 * 700) {
                if let Some(z) = o.buf[0].get_mut(i0 + i) {
                    *z += v * kick(t.kick, i as f64 / 48., &mut ph, r.g())
                }
            }
        }
        for &s0 in bar.s {
            let s = at(b, s0, r);
            let i0 = (s * 48.) as usize;
            let mut ph = 0.;
            for i in 0..48 * 200 {
                let a = i as f64 / 48.;
                ph += (185. + 60. * (-a / 10.).exp()) / SR;
                if let Some(z) = o.buf[2].get_mut(i0 + i) {
                    *z += 0.38
                        * (0.6 * (ph * TAU).sin() * (-a / 45.).exp() + r.g() * (-a / 70.).exp())
                }
            }
        }
        if bar.h {
            for j in 0..16 {
                let s = at(b, j as f64 / 4., r);
                let v = if j % 4 == 2 { 0.3 } else { 0.1 };
                let i0 = (s * 48.) as usize;
                let mut l = 0.;
                for i in 0..48 * 60 {
                    let w = r.g();
                    let h = w - l;
                    l = w;
                    if let Some(z) = o.buf[2].get_mut(i0 + i) {
                        *z += v * h * (-(i as f64) / 48. / 22.).exp()
                    }
                }
            }
        }
    }
    kicks.sort_by(f64::total_cmp);
    // continuous bass and pads
    let (mut ph, mut ph2, mut l1, mut l2, mut env) = (0., 0., 0., 0., 0.);
    let mut ki = 0;
    let mut bi = 0;
    let roots = [1., 1., 1.189, 0.891];
    for i in (t.start * 48.) as usize..((o.end * 48.) as usize).min(len) {
        let ms = i as f64 / 48.;
        while bi + 1 < bt.len() && bt[bi + 1] <= ms {
            bi += 1
        }
        if bi >= nb {
            break;
        }
        while ki < kicks.len() && kicks[ki] <= ms {
            ki += 1
        }
        let bar = &t.bars[bi / 4];
        let fr = (ms - bt[bi]) / (bt[bi + 1] - bt[bi]);
        let p = bt[bi + 1] - bt[bi];
        let since = if ki > 0 { ms - kicks[ki - 1] } else { 1e9 };
        let root = t.root * roots[(bi / 8) % 4];
        let kind = if bar.only_off { 0 } else { t.bass };
        let (gate, duck, _reese) = match kind {
            0 => ((fr - 0.5 - 0.0) * p, 0., false),
            1 => ((fr * 2.).fract() * p / 2., 0.85, false),
            2 => (((bi % 4) as f64 + fr) * p, 0.6, false),
            3 => {
                let q = fr * 4.;
                if q < 1. {
                    (-1., 0., false)
                } else {
                    (q.fract() * p / 4., 0.3, false)
                }
            }
            4 => (((bi % 8) as f64 + fr) * p, 0., true),
            _ => (-1., 0., false),
        };
        let target = if !bar.b || gate < 0. {
            0.
        } else {
            match kind {
                0 => (-gate / 110.).exp(),
                1 => 0.8,
                2 | 4 => 0.75,
                _ => (-gate / 60.).exp(),
            }
        };
        env += (target - env) * if target > env { 0.006 } else { 0.002 };
        ph += root / SR;
        ph2 += root * 1.011 / SR;
        let saw = |x: f64| 2. * x.fract() - 1.;
        let raw = match kind {
            2 => (ph * TAU).sin(),
            4 => 0.5 * (saw(ph) + saw(ph2)),
            0 => 0.6 * (ph * TAU).sin() + 0.4 * saw(ph),
            _ => 0.4 * (ph * TAU).sin() + 0.6 * saw(ph),
        };
        l1 += 0.07 * (raw - l1);
        l2 += 0.07 * (l1 - l2);
        o.buf[1][i] += t.bl * env * l2 * 1.2 * (1. - duck * (-since / 95.).exp());
        if bar.pad > 0. {
            let q = i as f64 / SR;
            let c: f64 = [2., 2.4, 3., 4.]
                .iter()
                .map(|m| (q * root * m * 2. * TAU).sin())
                .sum();
            o.buf[2][i] += bar.pad * 0.11 * c * (1. - 0.5 * (-since / 120.).exp())
        }
    }
    for b in &mut o.buf {
        for z in b.iter_mut() {
            *z *= t.gain
        }
    }
    o
}
fn master(x: &mut [f64], squash: usize, r: &mut R, noise: f64) -> Vec<f32> {
    let (mut env, mut hum, mut pk) = (0f64, 0f64, 1e-9f64);
    let drive = [0.7, 3.0, 7.0][squash];
    for v in x.iter_mut() {
        hum += 0.004 * (r.g() - hum);
        let mut y = *v * drive + noise * (r.g() + 12. * hum);
        if squash > 0 {
            env = (env * 0.99985).max(y.abs());
            if env > 0.8 {
                y *= 0.8 / env
            }
            y = (1.4 * y).tanh()
        }
        *v = y;
        pk = pk.max(y.abs());
    }
    let _ = pk;
    x.iter().map(|v| (*v * 0.6).clamp(-1., 1.) as f32).collect()
}
fn hp(x: &mut [f64], f: f64, from: f64, to: f64) {
    let a = 1. - (-TAU * f / SR).exp();
    let (mut l, mut m) = (0., 0.);
    for (i, v) in x.iter_mut().enumerate() {
        l += a * (*v - l);
        let h = *v - l;
        m += a * (h - m);
        let ms = i as f64 / 48.;
        if ms >= from && ms < to {
            *v = h - m
        }
    }
}
struct Case {
    group: String,
    pcm: Vec<f32>,
    truth: Vec<(f64, Vec<f64>)>,
    judge: f64,
    end: f64,
    tag: String,
}
fn bars(v: &[(usize, Bar)]) -> Vec<Bar> {
    v.iter()
        .flat_map(|(n, b)| std::iter::repeat_n(*b, *n))
        .collect()
}
const X: Bar = Bar {
    k: F4,
    b: false,
    h: true,
    s: BB,
    pad: 0.,
    only_off: false,
};
fn trk(r: &mut R, bpm: f64) -> Trk {
    Trk {
        start: 400.,
        bpm,
        kick: r.pick(5),
        bass: r.pick(5),
        bl: (0.35 + 0.35 * r.u()) / tight(),
        kl: 0.8,
        bars: vec![],
        swing: 0.,
        human: 1.5,
        drift: 0.,
        gain: 1.,
        root: [41.2, 43.65, 49., 55.][r.pick(4)],
    }
}
fn single(
    group: &str,
    t: &Trk,
    sq: usize,
    noise: f64,
    r: &mut R,
    judge_bar: usize,
    fx: &dyn Fn(&mut Out, &[f64]),
) -> Case {
    let end = t.start + t.bars.len() as f64 * 4. * 60000. / t.bpm * 1.01 + 300.;
    let len = (end * 48.) as usize;
    let mut o = render(t, len, r);
    let bt = o.beats.clone();
    fx(&mut o, &bt);
    let mut m: Vec<f64> = (0..len)
        .map(|i| o.buf[0][i] + o.buf[1][i] + o.buf[2][i])
        .collect();
    let post = group.starts_with("level") || group.starts_with("quiet");
    let _ = post;
    let pcm = master(&mut m, sq, r, noise);
    Case {
        group: group.into(),
        pcm,
        truth: vec![(0., bt.clone())],
        judge: bt[judge_bar * 4],
        end: o.end,
        tag: format!(
            "{:.1}bpm {} / {} bl{:.2} sq{sq}",
            t.bpm, KN[t.kick], BN[t.bass], t.bl
        ),
    }
}
fn gainramp(c: &mut Case, bar: usize, db: f64) {
    let at = c.truth[0].1[bar * 4];
    let g = 10f64.powf(db / 20.) as f32;
    for (i, v) in c.pcm.iter_mut().enumerate() {
        let q = ((i as f64 / 48. - at) / 400.).clamp(0., 1.) as f32;
        *v *= 1. + (g - 1.) * q
    }
}
fn make(id: usize, seed: u64) -> Vec<Case> {
    // 0..NJ ; deterministic
    let mut r = R(seed + (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) % 0xFFFF_FFFF_FFFF);
    for _ in 0..9 {
        r.u();
    }
    let full = Bar { b: true, ..X };
    let pad = Bar {
        k: NO,
        s: NO,
        h: false,
        pad: 1.,
        ..X
    };
    let bpm = 118. + 24. * r.u();
    let pops = bars(&[(4, X), (28, full)]);
    let no: &dyn Fn(&mut Out, &[f64]) = &|_, _| {};
    if id < 150 {
        let (k, b, br) = (id % 5, (id / 5) % 5, id / 25 % 6);
        let mut t = trk(&mut r, bpm);
        t.kick = k;
        t.bass = b;
        let sq = br % 3;
        let brk = if br < 3 {
            Bar {
                k: NO,
                b: true,
                s: NO,
                ..X
            }
        } else {
            pad
        };
        t.bars = bars(&[(4, X), (12, full), (8, brk), (12, full)]);
        return vec![single(
            &format!(
                "song {}, break: {}",
                ["clean", "loud", "crushed"][sq],
                if br < 3 { "bass+hat" } else { "pad" }
            ),
            &t,
            sq,
            0.,
            &mut r,
            4,
            no,
        )];
    }
    let k = (id - 150) / 12;
    let mut t = trk(&mut r, bpm);
    let sq = r.pick(3);
    t.bars = pops.clone();
    match k {
        0..=3 => {
            let db = [-3., -6., -12., 6.][k];
            let mut c = single(
                &format!("level {db:+} dB from bar 12"),
                &t,
                sq,
                0.,
                &mut r,
                4,
                no,
            );
            gainramp(&mut c, 12, db);
            vec![c]
        }
        4..=6 => {
            let db = [-20., -34., -46.][k - 4];
            let mut c = single(&format!("quiet input {db} dB"), &t, sq, 0., &mut r, 4, no);
            let g = 10f64.powf(db / 20.) as f32;
            c.pcm.iter_mut().for_each(|v| *v *= g);
            vec![c]
        }
        7 => vec![single(
            "bass EQ cut 8 bars",
            &t,
            sq,
            0.,
            &mut r,
            4,
            &|o, bt| {
                for b in &mut o.buf[..2] {
                    hp(b, 250., bt[48], bt[80])
                }
            },
        )],
        8 => vec![single(
            "thin mix, no lows (HP 110Hz)",
            &t,
            sq,
            0.,
            &mut r,
            4,
            &|o, _| {
                for b in &mut o.buf {
                    hp(b, 110., 0., 1e12)
                }
            },
        )],
        9 => {
            t.kl = 0.35;
            vec![single("kick buried under bass", &t, sq, 0., &mut r, 4, no)]
        }
        10 => vec![single("noise and rumble", &t, sq, 0.06, &mut r, 4, no)],
        11 => {
            t.swing = 0.09;
            t.human = 9.;
            vec![single(
                "swing + loose timing 9ms",
                &t,
                sq,
                0.,
                &mut r,
                4,
                no,
            )]
        }
        12 => {
            t.drift = 0.006;
            t.human = 7.;
            t.kick = 3;
            vec![single("live drummer drift", &t, sq, 0., &mut r, 4, no)]
        }
        13 => vec![single(
            "loud impact, then song",
            &t,
            0,
            0.,
            &mut r,
            4,
            &|o, bt| {
                let i0 = (bt[0] * 48.) as usize - 14000;
                let mut ph = 0.;
                for i in 0..48 * 900 {
                    ph += (45. + 60. * (-(i as f64) / 9000.).exp()) / SR;
                    if let Some(z) = o.buf[0].get_mut(i0 + i) {
                        *z += 2.2 * (ph * TAU).sin() * (-(i as f64) / 14000.).exp()
                    }
                }
            },
        )],
        14 => vec![single(
            "filter fade-in intro",
            &t,
            sq,
            0.,
            &mut r,
            8,
            &|o, bt| {
                for b in &mut o.buf {
                    for (i, z) in b.iter_mut().enumerate() {
                        *z *= ((i as f64 / 48. - bt[0]) / (bt[32] - bt[0])).clamp(0.03, 1.)
                    }
                }
            },
        )],
        15 => {
            let v = Bar {
                k: &[0., 1., 2., 3., 3.75],
                b: true,
                ..X
            };
            t.bars = (0..32).map(|i| if i % 4 == 3 { v } else { full }).collect();
            vec![single("4-floor + ghost kicks", &t, sq, 0., &mut r, 4, no)]
        }
        16 => {
            t.bpm = 168. + 10. * r.u();
            let a = Bar {
                k: &[0., 2.5],
                ..full
            };
            let b = Bar {
                k: &[0., 1.75, 2.5],
                ..full
            };
            t.bars = (0..40).map(|i| if i % 2 == 0 { a } else { b }).collect();
            vec![single("dnb roller", &t, sq, 0., &mut r, 6, no)]
        }
        17 => {
            t.bpm = 160. + 12. * r.u();
            t.kick = 3;
            let a = Bar {
                k: &[0., 0.5, 2.5],
                s: &[1., 1.75, 2.25, 3., 3.75],
                ..full
            };
            let b = Bar {
                k: &[0.5, 2.5, 2.75],
                s: &[1., 1.75, 2.25, 3.5],
                ..full
            };
            t.bars = (0..40).map(|i| if i % 4 == 3 { b } else { a }).collect();
            vec![single("breakbeat acoustic", &t, sq, 0., &mut r, 6, no)]
        }
        18 => {
            t.bpm = 88. + 14. * r.u();
            let a = Bar {
                s: &[0.75, 1.5, 2.75, 3.5],
                ..full
            };
            t.bars = bars(&[(28, a)]);
            vec![single("dembow", &t, sq, 0., &mut r, 4, no)]
        }
        19 => {
            t.bpm = 84. + 14. * r.u();
            t.swing = 0.07;
            t.human = 5.;
            let a = Bar {
                k: &[0., 0.75, 2.5],
                ..full
            };
            let b = Bar {
                k: &[0., 1.75, 2.25],
                ..full
            };
            t.bars = (0..28).map(|i| if i % 2 == 0 { a } else { b }).collect();
            vec![single("hip hop swing", &t, sq, 0., &mut r, 6, no)]
        }
        20 => {
            t.kick = 3;
            t.human = 6.;
            let a = Bar {
                k: &[0., 2., 2.5],
                ..full
            };
            t.bars = bars(&[(32, a)]);
            vec![single("rock/pop acoustic", &t, sq, 0., &mut r, 6, no)]
        }
        21 => {
            t.bpm = 128. + 8. * r.u();
            t.swing = 0.06;
            let a = Bar {
                k: &[0., 2.5],
                ..full
            };
            let b = Bar {
                k: &[0., 1.75, 2.5],
                ..full
            };
            t.bars = (0..32).map(|i| if i % 2 == 0 { a } else { b }).collect();
            vec![single("2step garage", &t, sq, 0., &mut r, 6, no)]
        }
        22 => {
            t.bpm = 140.;
            let a = Bar {
                k: &[0., 0.75, 3.5],
                s: &[2.],
                ..full
            };
            t.bars = bars(&[(36, a)]);
            vec![single("dubstep/half-time", &t, sq, 0., &mut r, 6, no)]
        }
        23 => {
            t.bpm = 150. + 10. * r.u();
            t.kick = 2;
            let of = Bar {
                only_off: true,
                ..full
            };
            t.bars = bars(&[(8, of), (4, Bar { k: NO, ..of }), (24, of)]);
            t.bl = 0.8;
            vec![single("hardstyle reverse bass", &t, sq, 0., &mut r, 4, no)]
        }
        _ => {
            // transitions: k 24.. groups of 12
            let g = k - 24;
            let kinds = [
                "cut",
                "cut",
                "cut",
                "eq swap",
                "eq swap",
                "blend",
                "blend",
                "cut quiet -4dB",
                "cut quiet -8dB",
                "cut loud +4dB",
                "beatmatched swap",
                "beatmatched blend",
            ];
            let kind = kinds[g % 12];
            let a = bpm;
            let ratio = if kind.starts_with("beat") {
                1.
            } else {
                let d = [
                    0.03, 0.06, 0.1, 0.03, 0.06, 0.03, 0.06, 0.06, 0.06, 0.06, 0., 0.,
                ][g % 12]
                    + 0.01 * r.u();
                if r.u() < 0.5 {
                    1. + d
                } else {
                    1. - d
                }
            };
            let mut b = trk(&mut r, a * ratio);
            if t.bass == 5 {
                t.bass = 0
            }
            t.bars = bars(&[(4, X), (20, full)]);
            let p = 60000. / a;
            let cut = kind.starts_with("cut");
            let ov = if cut { 24 } else { 16 };
            b.start = t.start
                + ov as f64 * 4. * p
                + if kind.starts_with("beat") {
                    12. * r.g()
                } else if cut {
                    300. * r.u()
                } else {
                    0.
                };
            b.bars = bars(&[(if cut { 28 } else { 32 }, full)]);
            if kind.contains("quiet -4") {
                b.gain = 0.63
            }
            if kind.contains("quiet -8") {
                b.gain = 0.4
            }
            if kind.contains("loud") {
                b.gain = 1.58
            }
            let end = b.start + b.bars.len() as f64 * 4. * 60000. / b.bpm;
            let len = (end * 48.) as usize;
            let mut oa = render(&t, len, &mut r);
            let mut ob = render(&b, len, &mut r);
            let mid = t.start + 20. * 4. * p;
            let enda = t.start + 24. * 4. * p;
            if kind.contains("swap") {
                for x in &mut ob.buf[..2] {
                    hp(x, 250., 0., mid)
                }
                for x in &mut oa.buf[..2] {
                    hp(x, 250., mid, 1e12)
                }
            }
            let from = if cut {
                b.start
            } else if kind.contains("swap") {
                mid
            } else {
                enda
            };
            let mut m: Vec<f64> = (0..len)
                .map(|i| (0..3).map(|j| oa.buf[j][i] + ob.buf[j][i]).sum())
                .collect();
            let pcm = master(&mut m, sq.min(1), &mut r, 0.);
            let j = oa.beats[16];
            vec![Case {
                group: format!(
                    "mix {kind}{}",
                    if kind.starts_with("beat") || kind.contains("dB") {
                        String::new()
                    } else {
                        format!(" ~{}%", [3, 6, 10, 3, 6, 3, 6][g % 12])
                    }
                ),
                pcm,
                truth: vec![(0., oa.beats.clone()), (from, ob.beats.clone())],
                judge: j,
                end,
                tag: format!(
                    "{:.1}->{:.1} {}/{} -> {}/{} sq{}",
                    t.bpm,
                    b.bpm,
                    KN[t.kick],
                    BN[t.bass],
                    KN[b.kick],
                    BN[b.bass],
                    sq.min(1)
                ),
            }]
        }
    }
}
