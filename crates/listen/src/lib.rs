mod dsp;
pub use dsp::{Frame, Frontend};
pub fn features(rate: usize, mono: &[f32]) -> Vec<Frame> {
    let mut r = dsp::Resampler::new(rate);
    let mut m = Frontend::default();
    mono.chunks_exact(rate / 50)
        .chain(std::iter::once(vec![0.; rate / 50].as_slice()))
        .map(|x| m.push(&r.convert(x)))
        .skip(1)
        .collect()
}
mod grid;
mod model;
pub use grid::{peaks, Output, Tracker};
pub use model::{Error, Final0, Model, Neural, Stats};
mod input;
mod onset;
pub use input::{wav, wav_csv, Listener};
#[cfg(windows)]
mod scheduling;
#[cfg(test)]
mod tests;
#[cfg(windows)]
pub use scheduling::AudioThread;
