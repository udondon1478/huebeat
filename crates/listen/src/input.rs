use crate::{
    dsp::{Levels, Resampler},
    Error,
};
use core_types::{BeatSource, Heard};
use std::{io::Write, path::Path};

/// One continuous capture epoch. Recreate with a fresh BeatSource on a gap,
/// format change or seek. Inputs must contain complete interleaved frames.
pub struct Listener<B> {
    source: B,
    rate: usize,
    channels: usize,
    at: u64,
    mono: Vec<f32>,
    levels: Levels,
    onset: crate::onset::Onset,
    resampler: Resampler,
}
impl<B: BeatSource> Listener<B> {
    pub fn new(rate: u32, channels: u16, first_ms: u64, source: B) -> Result<Self, Error> {
        if !(22050..=192000).contains(&rate) || rate % 50 != 0 || channels == 0 {
            return Err("unsupported audio format".into());
        }
        let rate = rate as usize;
        Ok(Self {
            source,
            rate,
            channels: channels as usize,
            at: first_ms,
            mono: Vec::with_capacity(rate / 50),
            levels: Levels::new(rate),
            onset: crate::onset::Onset::new(rate, first_ms),
            resampler: Resampler::new(rate),
        })
    }
    pub fn source(&self) -> &B {
        &self.source
    }
    pub fn push(&mut self, x: &[f32], mut emit: impl FnMut(Heard)) -> Result<(), Error> {
        if x.len() % self.channels != 0 {
            return Err("partial interleaved frame".into());
        }
        for frame in x.chunks_exact(self.channels) {
            let v = frame.iter().filter(|v| v.is_finite()).sum::<f32>() / self.channels as f32;
            self.mono.push(v.clamp(-1., 1.));
            if self.mono.len() == self.rate / 50 {
                let [low, mid, high, loud, _] = self.levels.push(&self.mono);
                let hits = self.onset.push(&self.mono);
                self.source.push(
                    &self.resampler.convert(&self.mono),
                    self.at as f64 - 48000. / self.rate as f64,
                );
                self.at += 20;
                emit(Heard {
                    at_ms: self.at,
                    hits,
                    low,
                    mid,
                    high,
                    loud,
                    signal: loud > -60.,
                    grid: self.source.latest(),
                });
                self.mono.clear();
            }
        }
        Ok(())
    }
}
/// PCM or float WAV, decoded incrementally. Pass Neural::offline for replay.
pub fn wav(
    path: &Path,
    source: impl BeatSource,
    mut emit: impl FnMut(Heard) -> std::io::Result<()>,
) -> Result<(), Error> {
    let mut reader = hound::WavReader::open(path)?;
    let fmt = reader.spec();
    let mut listener = Listener::new(fmt.sample_rate, fmt.channels, 0, source)?;
    let n = fmt.channels as usize * fmt.sample_rate as usize / 50;
    let scale = 2_f32.powi(fmt.bits_per_sample as i32 - 1);
    let samples: Box<dyn Iterator<Item = Result<f32, hound::Error>> + '_> = match fmt.sample_format
    {
        hound::SampleFormat::Int => Box::new(
            reader
                .samples::<i32>()
                .map(move |v| v.map(|a| a as f32 / scale)),
        ),
        hound::SampleFormat::Float => Box::new(reader.samples::<f32>()),
    };
    let mut buf = Vec::with_capacity(n);
    for v in samples {
        buf.push(v?);
        if buf.len() == n {
            let mut result = Ok(());
            listener.push(&buf, |h| result = emit(h))?;
            result?;
            buf.clear();
        }
    }
    Ok(())
}
pub fn wav_csv(
    path: &Path,
    source: impl BeatSource,
    mut heard: impl Write,
    mut grids: impl Write,
    mut hits: impl Write,
) -> Result<(), Error> {
    writeln!(heard, "at_ms,low,mid,high,loud,signal")?;
    writeln!(grids, "at_ms,period_ms,anchor_ms,downbeat,confidence")?;
    writeln!(hits, "at_ms,band,hit_ms,strength")?;
    let mut last = [None; 3];
    wav(path, source, |h| {
        for (i, hit) in h.hits.iter().enumerate() {
            if let Some(hit) = hit.filter(|hit| Some(*hit) != last[i]) {
                writeln!(hits, "{},{},{},{}", h.at_ms, i, hit.at_ms, hit.strength)?;
            }
        }
        last = h.hits;
        writeln!(
            heard,
            "{},{},{},{},{},{}",
            h.at_ms, h.low, h.mid, h.high, h.loud, h.signal as u8
        )?;
        if h.at_ms % 1000 == 0 {
            if let Some(g) = h.grid {
                writeln!(
                    grids,
                    "{},{},{},{},{}",
                    h.at_ms,
                    g.period_ms,
                    g.anchor_ms,
                    g.downbeat.map(|d| d.to_string()).unwrap_or_default(),
                    g.confidence
                )?;
            } else {
                writeln!(grids, "{},,,,0", h.at_ms)?
            }
        }
        Ok(())
    })?;
    heard.flush()?;
    grids.flush()?;
    hits.flush()?;
    Ok(())
}
