use core_types::{AnalysisFrame, Band, BandBeatEvent, TempoEstimate};
use genre::Features;
use std::collections::VecDeque;

const FEATURE_WINDOW_S: f32 = 8.0;

/// Rolling window used to build `genre::Features`.
pub(crate) struct FeatureAggregator {
    frames: VecDeque<AnalysisFrame>,
    beats: VecDeque<BandBeatEvent>,
    last_tempo: Option<TempoEstimate>,
}

impl FeatureAggregator {
    pub(crate) fn new() -> Self {
        Self {
            frames: VecDeque::new(),
            beats: VecDeque::new(),
            last_tempo: None,
        }
    }

    pub(crate) fn push_frame(&mut self, f: AnalysisFrame) {
        let cutoff = f
            .timestamp_ms
            .saturating_sub((FEATURE_WINDOW_S * 1000.0) as u64);
        self.frames.push_back(f);
        if self.frames.len() > 1024 {
            self.frames.pop_front();
        }
        while self
            .frames
            .front()
            .map(|x| x.timestamp_ms < cutoff)
            .unwrap_or(false)
        {
            self.frames.pop_front();
        }
        while self
            .beats
            .front()
            .map(|x| x.timestamp_ms < cutoff)
            .unwrap_or(false)
        {
            self.beats.pop_front();
        }
    }

    pub(crate) fn push_beat(&mut self, b: BandBeatEvent) {
        if self.beats.len() >= 1024 {
            self.beats.pop_front();
        }
        self.beats.push_back(b);
    }

    pub(crate) fn set_tempo(&mut self, tempo: Option<TempoEstimate>) {
        self.last_tempo = tempo;
    }

    pub(crate) fn features(&self) -> Option<Features> {
        if self.frames.len() < 50 {
            return None;
        }
        let n = self.frames.len() as f32;
        let mut band_energy = [0.0f32; 4];
        let mut centroid = 0.0f32;
        let mut intensity = 0.0f32;
        for f in &self.frames {
            for i in 0..4 {
                band_energy[i] += f.band_energy[i];
            }
            centroid += f.spectral_centroid;
            intensity += f.intensity;
        }
        for e in &mut band_energy {
            *e /= n;
        }
        let span_ms = self
            .frames
            .back()
            .map(|b| b.timestamp_ms - self.frames.front().unwrap().timestamp_ms)
            .unwrap_or(1)
            .max(1) as f32;
        let per_sec = |count: usize| count as f32 * 1000.0 / span_ms;
        let kicks = self.beats.iter().filter(|b| b.band == Band::Low).count();
        let snares = self
            .beats
            .iter()
            .filter(|b| b.band == Band::HighMid)
            .count();
        let hats = self.beats.iter().filter(|b| b.band == Band::High).count();

        // Inter-kick intervals: implied kick-grid BPM + how regular the
        // grid is (used for four-on-floor vs breakbeat and half-tempo
        // octave correction in the classifier).
        let mut low_ibis: Vec<f32> = Vec::new();
        let mut prev: Option<u64> = None;
        for b in self.beats.iter().filter(|b| b.band == Band::Low) {
            if let Some(p) = prev {
                let d = (b.timestamp_ms - p) as f32;
                if (120.0..2000.0).contains(&d) {
                    low_ibis.push(d);
                }
            }
            prev = Some(b.timestamp_ms);
        }
        let (kick_ibi_bpm, kick_regularity) = if low_ibis.len() >= 4 {
            low_ibis.sort_by(|a, b| a.total_cmp(b));
            let median = low_ibis[low_ibis.len() / 2];
            let close = low_ibis
                .iter()
                .filter(|d| (**d - median).abs() <= median * 0.12)
                .count();
            (60000.0 / median, close as f32 / low_ibis.len() as f32)
        } else {
            (0.0, 0.0)
        };

        Some(Features {
            bpm: self.last_tempo.map(|t| t.bpm).unwrap_or(0.0),
            bpm_confidence: self.last_tempo.map(|t| t.confidence).unwrap_or(0.0),
            band_energy,
            kick_density: per_sec(kicks),
            snare_density: per_sec(snares),
            hat_density: per_sec(hats),
            kick_ibi_bpm,
            kick_regularity,
            centroid: centroid / n,
            intensity: intensity / n,
        })
    }
}
