use audio_capture::CpalAudioSource;
use core_types::{AudioSource, Clock, InputSelection};
use std::sync::Arc;

pub fn source(clock: Arc<dyn Clock>, input: &InputSelection) -> Box<dyn AudioSource> {
    if matches!(input, InputSelection::Synthetic { .. }) {
        return Box::<core_types::sim::ClickSource>::default();
    }
    let mut source = CpalAudioSource::new(clock);
    source.set_silence_dbfs(-60.0);
    Box::new(source)
}
