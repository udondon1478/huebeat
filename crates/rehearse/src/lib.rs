//! Offline replay. The host can supply Heard from a file or a listener and
//! pass a closure around Conductor::step and view. No output device is used.
use core_types::{linear_to_srgb8, Heard};
use guard::{Counts, Guard, Light, Policy};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::BufWriter,
    path::Path,
};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub struct Frame {
    pub at_ms: u64,
    pub kind: String,
    pub look: String,
    pub palette: String,
    pub light: Light,
    pub signal: Option<bool>,
    pub event: String,
    pub genre: String,
    pub track: String,
    pub beat_wrong: Option<bool>,
}

pub fn replay(
    input: impl IntoIterator<Item = Heard>,
    lead: u64,
    policy: Policy,
    mut step: impl FnMut(&Heard, u64) -> Frame,
    run: &mut Run,
) -> Result<()> {
    for mut h in input {
        if policy.low_stimulation {
            h.grid = None
        }
        let mut f = step(&h, h.at_ms.saturating_add(lead));
        f.at_ms = h.at_ms;
        f.signal = Some(h.signal);
        run.push(f, &policy)?;
    }
    Ok(())
}
#[derive(Default)]
struct Beats {
    used: u64,
    wrong: u64,
    tracks: BTreeSet<String>,
}
impl Beats {
    fn add(&mut self, f: &Frame, wrong: bool) {
        self.used += 1;
        self.wrong += u64::from(wrong);
        if !f.track.is_empty() {
            self.tracks.insert(f.track.clone());
        }
    }
}
struct Event {
    name: String,
    start: u64,
    entered: bool,
    elapsed: Option<u64>,
}
impl Event {
    fn observe(&mut self, f: &Frame) {
        if self.elapsed.is_some() {
            return;
        }
        let wait = self.name.starts_with("noise") || self.name.starts_with("hum");
        if wait {
            if f.kind == "idle" {
                self.elapsed = Some(f.at_ms - self.start)
            }
        } else if matches!(f.kind.as_str(), "quiet" | "break") {
            self.entered = true
        } else if self.entered && matches!(f.kind.as_str(), "drive" | "groove" | "peak") {
            self.elapsed = Some(f.at_ms - self.start)
        }
    }
}
pub struct Run {
    guard: Guard,
    n: usize,
    dt: u64,
    start: Option<u64>,
    frames: u64,
    held: u64,
    streak: u64,
    longest: u64,
    counts: Counts,
    dark: u64,
    black: u64,
    dark_after_intro: u64,
    signal_known: u64,
    looks: BTreeSet<String>,
    palettes: BTreeSet<String>,
    last_look: String,
    since: u64,
    dwell: Vec<u64>,
    last_palette: String,
    changes: u64,
    kinds: BTreeMap<String, (u64, f64)>,
    ten: Vec<f64>,
    sum: f64,
    events: Vec<Event>,
    beats: BTreeMap<String, Beats>,
    pixels: Vec<Vec<u8>>,
}
impl Run {
    pub fn new(n: usize, dt: u64) -> Self {
        assert!(n > 0 && dt > 0 && 10000 % dt == 0);
        Self {
            guard: Guard::new(n),
            n,
            dt,
            start: None,
            frames: 0,
            held: 0,
            streak: 0,
            longest: 0,
            counts: Counts {
                lamps: vec![0; n],
                ..Default::default()
            },
            dark: 0,
            black: 0,
            dark_after_intro: 0,
            signal_known: 0,
            looks: Default::default(),
            palettes: Default::default(),
            last_look: String::new(),
            since: 0,
            dwell: vec![],
            last_palette: String::new(),
            changes: 0,
            kinds: Default::default(),
            ten: vec![],
            sum: 0.,
            events: vec![],
            beats: Default::default(),
            pixels: vec![],
        }
    }
    pub fn push(&mut self, f: Frame, p: &Policy) -> Result<()> {
        let t = f.at_ms;
        let elapsed = t
            .checked_sub(*self.start.get_or_insert(t))
            .ok_or("time reversed")?;
        if elapsed != self.frames * self.dt || f.light.len() != self.n {
            return Err(format!("unexpected time or lamp count at {t}").into());
        }
        if !f.event.is_empty() {
            self.events.push(Event {
                name: f.event.clone(),
                start: t,
                entered: false,
                elapsed: None,
            })
        }
        if let Some(event) = self.events.last_mut() {
            event.observe(&f)
        }
        if let Some(wrong) = f.beat_wrong {
            self.beats.entry("all".into()).or_default().add(&f, wrong);
            if !f.genre.is_empty() && f.genre != "all" {
                self.beats
                    .entry(f.genre.clone())
                    .or_default()
                    .add(&f, wrong)
            }
        }
        if f.look != self.last_look {
            if self.frames > 0 {
                self.dwell.push(elapsed - self.since)
            }
            self.since = elapsed;
            self.looks.insert(f.look.clone());
            self.last_look = f.look;
        }
        if f.palette != self.last_palette {
            self.changes += u64::from(self.frames > 0);
            self.palettes.insert(f.palette.clone());
            self.last_palette = f.palette;
        }
        let ticket = self.guard.shape(t, f.light, p);
        self.held += u64::from(ticket.held);
        self.streak = if ticket.held {
            self.streak + self.dt
        } else {
            0
        };
        self.longest = self.longest.max(self.streak);
        let out = ticket.out();
        let mut bright = 0.;
        let mut max = 0f64;
        for c in out {
            let v = c.iter().copied().fold(0., f64::max);
            bright += v;
            max = max.max(v)
        }
        bright /= self.n as f64;
        self.signal_known += u64::from(f.signal.is_some());
        self.dark += u64::from(f.signal == Some(true) && max < 0.02);
        self.black += u64::from(f.signal == Some(true) && max == 0.);
        self.dark_after_intro += u64::from(elapsed > 30000 && f.signal == Some(true) && max < 0.02);
        if elapsed / 100 >= self.pixels.len() as u64 {
            let gray = match f.kind.as_str() {
                "idle" => 20,
                "quiet" => 50,
                "break" => 80,
                "build" => 130,
                "groove" => 150,
                "drive" => 200,
                _ => 255,
            };
            let mut column = vec![gray; 3];
            for c in out {
                let rgb = linear_to_srgb8(c.map(|x| x as f32));
                column.extend([rgb.r, rgb.g, rgb.b])
            }
            self.pixels.push(column);
        }
        self.guard.sent(ticket, t);
        let c = self.guard.counts();
        let m = &mut self.counts;
        for (a, b) in m.lamps.iter_mut().zip(c.lamps) {
            *a = (*a).max(b)
        }
        m.mean = m.mean.max(c.mean);
        m.marks = m.marks.max(c.marks);
        m.jumps = m.jumps.max(c.jumps);
        let k = self.kinds.entry(f.kind).or_default();
        k.0 += 1;
        k.1 += bright;
        self.frames += 1;
        self.sum += bright;
        if (elapsed + self.dt).is_multiple_of(10000) {
            self.ten.push(self.sum * self.dt as f64 / 10000.);
            self.sum = 0.
        }
        Ok(())
    }
    pub fn table(&self) -> String {
        let mut rows = String::from("metric\tvalue\n");
        let mut add = |key: &str, x: Option<f64>| {
            rows.push_str(&format!(
                "{key}\t{}\n",
                x.map_or_else(|| "NA".into(), |v| format!("{v:.4}"))
            ))
        };
        let n = self.frames as f64;
        add("duration_s", Some(n * self.dt as f64 / 1000.));
        for (i, &v) in self.counts.lamps.iter().enumerate() {
            add(&format!("lamp_{i}_max_hz"), Some(v as f64))
        }
        for (name, v) in [
            ("mean_max_hz", self.counts.mean),
            ("marks_max_hz", self.counts.marks),
            ("jumps_max_hz", self.counts.jumps),
            ("looks", self.looks.len()),
            ("palettes", self.palettes.len()),
        ] {
            add(name, Some(v as f64))
        }
        add("held_pct", Some(100. * self.held as f64 / n));
        add("longest_hold_ms", Some(self.longest as f64));
        for (key, count) in [
            ("black_with_signal_s", self.black),
            ("dark_after_30s_s", self.dark_after_intro),
        ] {
            add(
                key,
                (self.signal_known == self.frames
                    && (key == "black_with_signal_s" || self.frames * self.dt > 30000))
                    .then_some((count * self.dt) as f64 / 1000.),
            );
        }
        add(
            "dark_with_signal_s",
            (self.signal_known == self.frames).then_some((self.dark * self.dt) as f64 / 1000.),
        );
        let mut d = self.dwell.clone();
        d.sort_unstable();
        add(
            "median_look_s",
            d.get(d.len() / 2).map(|&v| v as f64 / 1000.),
        );
        add("palette_changes", Some(self.changes as f64));
        let avg = |k: &str| self.kinds.get(k).map(|(n, s)| s / *n as f64);
        add(
            "peak_over_groove",
            avg("groove")
                .filter(|&v| v > 0.)
                .and_then(|v| avg("peak").map(|x| x / v)),
        );
        add(
            "peak_pct",
            Some(100. * self.kinds.get("peak").map_or(0, |k| k.0) as f64 / n),
        );
        for k in self.kinds.keys() {
            add(&format!("brightness_{k}"), avg(k))
        }
        add(
            "longest_flat_s",
            (!self.ten.is_empty()).then(|| flat(&self.ten) as f64 * 10.),
        );
        for prefix in [
            "minus6", "minus12", "thin", "noise70", "noise60", "noise50", "hum70", "hum60", "hum50",
        ] {
            let mut matches = self.events.iter().filter(|v| v.name == prefix).peekable();
            let observed = matches.peek().is_some();
            let values: Option<Vec<_>> = matches
                .map(|v| {
                    if !v.entered && !prefix.starts_with("noise") && !prefix.starts_with("hum") {
                        Some(0)
                    } else {
                        v.elapsed
                    }
                })
                .collect();
            add(
                &format!("{prefix}_s"),
                if observed {
                    values
                        .and_then(|v| v.into_iter().max())
                        .map(|v| v as f64 / 1000.)
                } else {
                    None
                },
            );
        }
        if self.beats.is_empty() {
            add("beat_error_pct_all", None)
        }
        for (k, b) in &self.beats {
            add(
                &format!("beat_error_pct_{k}"),
                Some(100. * b.wrong as f64 / b.used as f64),
            );
            add(
                &format!("beat_used_s_{k}"),
                Some((b.used * self.dt) as f64 / 1000.),
            );
            add(&format!("beat_tracks_{k}"), Some(b.tracks.len() as f64));
        }
        rows
    }
    pub fn png(&self, path: &Path) -> Result<()> {
        let width = self.pixels.len().min(1800);
        if width == 0 {
            return Err("empty replay".into());
        }
        let row = 8 + 16 * self.n;
        let height = self.pixels.len().div_ceil(width) * row;
        let mut data = vec![30; 3 * width * height];
        for (i, col) in self.pixels.iter().enumerate() {
            for (j, c) in col.chunks_exact(3).enumerate() {
                let top = if j == 0 { 0 } else { 8 + 16 * (j - 1) };
                for y in top..top + if j == 0 { 6 } else { 15 } {
                    let offset = 3 * ((i / width * row + y) * width + i % width);
                    data[offset..offset + 3].copy_from_slice(c)
                }
            }
        }
        let mut enc = png::Encoder::new(
            BufWriter::new(File::create(path)?),
            width as u32,
            height as u32,
        );
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(&data)?;
        writer.finish()?;
        Ok(())
    }
}
fn flat(samples: &[f64]) -> usize {
    let mut longest = 0;
    for (i, &x) in samples.iter().enumerate() {
        let (mut lo, mut hi) = (x, x);
        for (j, &v) in samples[i..].iter().enumerate() {
            lo = lo.min(v);
            hi = hi.max(v);
            if hi * 0.85 > lo * 1.15 {
                break;
            }
            longest = longest.max(j + 1)
        }
    }
    longest
}
mod heard;
pub use heard::read_heard;

#[test]
fn measure_known_sequence() {
    let mut run = Run::new(1, 100);
    for i in 0..400 {
        let peak = i >= 200;
        let f = Frame {
            at_ms: i * 100,
            kind: match i {
                0..=9 => "quiet",
                10..=199 => "groove",
                _ => "peak",
            }
            .into(),
            look: if peak { "call" } else { "pass" }.into(),
            palette: if peak { "a" } else { "b" }.into(),
            light: vec![[if peak { 0.6 } else { 0.2 }; 3]],
            signal: Some(true),
            event: if i == 0 { "minus6" } else { "" }.into(),
            genre: "dance".into(),
            track: "1".into(),
            beat_wrong: Some(i % 10 == 0),
        };
        run.push(
            f,
            &Policy {
                cap: 1.,
                ..Default::default()
            },
        )
        .unwrap()
    }
    let table = run.table();
    for row in [
        "median_look_s\t20.0000",
        "minus6_s\t1.0000",
        "peak_over_groove\t3.0000",
        "peak_pct\t50.0000",
        "beat_error_pct_dance\t10.0000",
        "beat_error_pct_all\t10.0000",
        "longest_flat_s\t20.0000",
        "noise70_s\tNA",
        "palette_changes\t1.0000",
    ] {
        assert!(table.lines().any(|x| x == row), "{row}: {table}")
    }
}
