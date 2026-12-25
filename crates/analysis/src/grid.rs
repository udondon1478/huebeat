use std::collections::VecDeque;

use core_types::{AnalysisFrame, BandBeatEvent};
use core_types::{
    AudioBlock, AudioRead, BeatClock, BeatControl, BeatUpdate, Grid, GridSource, GridSync,
    PortError,
};

use crate::{Analyzer, AnalyzerConfig, HOP_SIZE};

const MIN_PERIOD: f64 = 300.0;
const MAX_PERIOD: f64 = 1000.0;
const ONSET_HISTORY: usize = 24;
const SWITCH_EVENTS: usize = 7;

#[derive(Debug, Clone)]
pub struct BeatClockConfig {
    pub hold_bars: u32,
    pub silence_free_ms: u64,
    pub latency_offset_ms: i32,
}

impl Default for BeatClockConfig {
    fn default() -> Self {
        Self {
            hold_bars: 32,
            silence_free_ms: 8_000,
            latency_offset_ms: 0,
        }
    }
}

// Bass envelope onset detection on 2 ms windows. The low-pass cascade
// rejects hats before measuring the attack so their offbeat phase does not
// compete with the kick for the grid.
#[derive(Default)]
struct Onset {
    stages: [f64; 4],
    power: f64,
    count: u32,
    envelope: [f64; 12],
    cursor: usize,
    attack_power: f64,
    level: f64,
    last: Option<f64>,
    pending: Option<(f64, f64, f64)>,
}

impl Onset {
    fn push(&mut self, sample: f32, rate: u32, time: f64) -> Option<(f64, f64)> {
        let alpha = 1.0 - (-std::f64::consts::TAU * 150.0 / rate as f64).exp();
        let mut value = sample as f64;
        for stage in &mut self.stages {
            *stage += alpha * (value - *stage);
            value = *stage;
        }
        // The fast component of the attack is stronger for a pitched drum
        // sweep than a sustained sub at the same bass level.
        self.attack_power += (self.stages[0] - value).powi(2) + self.stages[1].powi(2);
        self.power += value * value;
        self.count += 1;
        let window = (rate / 500).max(1);
        if self.count < window {
            return None;
        }
        let level = (self.power / window as f64).sqrt();
        let edge = (self.attack_power / window as f64).sqrt();
        self.attack_power = 0.;
        self.power = 0.0;
        self.count = 0;
        self.level = (self.level * 0.996).max(level);
        // Compare against a full bass cycle, not the trough immediately
        // before this sample. A ringing drum cannot retrigger on every crest.
        let floor = self.envelope.iter().copied().fold(0., f64::max);
        let attack = level > 0.00035_f64.max(self.level * 0.075)
            && level > floor * 1.3
            && self.last.is_none_or(|last| time - last >= 65.0);
        self.envelope[self.cursor] = level;
        self.cursor = (self.cursor + 1) % self.envelope.len();
        if attack {
            let onset = time - 3.0;
            self.last = Some(onset);
            self.pending = Some((onset, level, edge));
        }
        // Measure the bass attack, not just its first threshold crossing.
        let (at, peak, transient) = self.pending.as_mut()?;
        *peak = peak.max(level);
        if time - *at <= 9. {
            *transient = transient.max(edge);
        }
        if time - *at < 25.0 {
            return None;
        }
        // A kick has both an immediate attack in the wider band and a
        // low-frequency body. Slow subs and bright clicks score less.
        self.pending
            .take()
            .map(|(at, body, attack)| (at, (body * attack).sqrt()))
    }
}

#[derive(Clone, Copy)]
struct Lattice {
    anchor: f64,
    period: f64,
}

impl Lattice {
    fn index(self, at: f64) -> f64 {
        (at - self.anchor) / self.period
    }
    fn time(self, index: f64) -> f64 {
        self.anchor + index * self.period
    }
}

/// Sample-driven beat clock. Poll with the same process-relative timebase
/// used for the capture source. For a new session create a fresh instance.
pub struct AudioBeatClock {
    config: BeatClockConfig,
    analyzer_config: AnalyzerConfig,
    analyzer: Option<Analyzer>,
    frame: Option<AnalysisFrame>,
    onset: Onset,
    history: VecDeque<f64>,
    strong: VecDeque<(f64, f64)>,
    reference_peak: f64,
    matched: VecDeque<(f64, f64)>,
    detected: Option<Lattice>,
    last_match: Option<f64>,
    signal_at: Option<f64>,
    silent_since: Option<u64>,
    rate: u32,
    next_sample: u64,
    audio_until: f64,
    manual: Option<Lattice>,
    bar_index: Option<f64>,
    mark_to_restore: Option<f64>,
    nudge: f64,
    scale: f64,
    last_tap: Option<u64>,
    tap_intervals: VecDeque<u64>,
    last_emission: Option<f64>,
    lost: bool,
    pending_hits: VecDeque<BandBeatEvent>,
}

impl Default for AudioBeatClock {
    fn default() -> Self {
        Self::new(BeatClockConfig::default(), AnalyzerConfig::default())
    }
}

impl AudioBeatClock {
    pub fn new(config: BeatClockConfig, analyzer_config: AnalyzerConfig) -> Self {
        Self {
            config,
            analyzer_config,
            analyzer: None,
            frame: None,
            onset: Onset::default(),
            history: VecDeque::new(),
            strong: VecDeque::new(),
            reference_peak: 0.0,
            matched: VecDeque::new(),
            detected: None,
            last_match: None,
            signal_at: None,
            silent_since: None,
            rate: 0,
            next_sample: 0,
            audio_until: 0.0,
            manual: None,
            bar_index: None,
            mark_to_restore: None,
            nudge: 0.0,
            scale: 1.0,
            last_tap: None,
            tap_intervals: VecDeque::new(),
            last_emission: None,
            lost: false,
            pending_hits: VecDeque::new(),
        }
    }

    pub fn analysis_frame(&self) -> Option<&AnalysisFrame> {
        self.frame.as_ref()
    }

    fn raw_lattice(&self) -> Option<Lattice> {
        self.manual.or(self.detected)
    }

    fn lattice(&self) -> Option<Lattice> {
        self.raw_lattice().map(|grid| Lattice {
            anchor: grid.anchor + self.nudge + self.config.latency_offset_ms as f64,
            period: grid.period / self.scale,
        })
    }

    fn initial_grid(events: &[f64]) -> Option<Lattice> {
        let mut best: Option<(f64, Lattice)> = None;
        for (i, &anchor) in events.iter().enumerate() {
            for &other in &events[i + 1..] {
                // Long pairs refine the period while short pairs identify its octave.
                for beats in 1..=8 {
                    let period = (other - anchor) / f64::from(beats);
                    if !(MIN_PERIOD..=MAX_PERIOD).contains(&period) {
                        continue;
                    }
                    let grid = Lattice { anchor, period };
                    let mut matched = 0;
                    let mut adjacent = 0;
                    let mut residual = 0.0;
                    let mut previous = None;
                    for &event in events {
                        let index = grid.index(event);
                        let rounded = index.round();
                        let error = (index - rounded).abs() * period;
                        if error <= 17.0 && previous != Some(rounded) {
                            matched += 1;
                            adjacent += u32::from(previous == Some(rounded - 1.0));
                            residual += error;
                            previous = Some(rounded);
                        }
                    }
                    if matched >= 5 && adjacent >= 3 {
                        let score = f64::from(matched) + f64::from(adjacent) * 0.45
                            - residual / 80.0
                            - (period / 470.0).ln().abs() * 0.1;
                        if best.is_none_or(|(old, _)| score > old) {
                            best = Some((score, grid));
                        }
                    }
                }
            }
        }
        best.map(|(_, mut grid)| {
            // Use the first matching onset as the beat numbering origin.
            if let Some(&first) = events.iter().find(|&&t| {
                let i = grid.index(t);
                (i - i.round()).abs() * grid.period <= 17.0
            }) {
                grid.anchor = grid.time(grid.index(first).round());
            }
            grid
        })
    }

    fn observe_onset(&mut self, at: f64, peak: f64) {
        self.history.push_back(at);
        if self.history.len() > ONSET_HISTORY {
            self.history.pop_front();
        }
        // Keep the reference through a break. Weak offbeats must not become
        // the new kick merely because the kick has been absent for a while.
        let strong = peak >= self.reference_peak * 0.76;
        if strong {
            // A competing stream must not gradually lower its own threshold.
            if self
                .detected
                .is_none_or(|g| (g.time(g.index(at).round()) - at).abs() <= 17.)
            {
                self.reference_peak = if self.reference_peak == 0. {
                    peak
                } else {
                    self.reference_peak * 0.9 + 0.1 * peak.min(self.reference_peak * 1.25)
                };
            }
            self.strong.push_back((at, peak));
            if self.strong.len() > ONSET_HISTORY {
                self.strong.pop_front();
            }
        }
        let Some(grid) = self.detected else {
            if let Some(grid) = Self::initial_grid(self.history.make_contiguous()) {
                self.detected = Some(grid);
                let events = self.history.clone();
                for event in events {
                    self.match_onset(grid, event);
                }
                self.fit(grid);
                self.restore_mark();
            }
            return;
        };
        // Two strong attacks closer than a playable beat suggest overlapping
        // tracks. Don't pull the fit towards a near miss from the other deck.
        if !strong {
            return;
        }
        let overlap = self
            .strong
            .iter()
            .zip(self.strong.iter().skip(1))
            .rev()
            .take(SWITCH_EVENTS - 1)
            .any(|(a, b)| b.0 - a.0 < MIN_PERIOD - 17.0);
        let residual = (grid.time(grid.index(at).round()) - at).abs();
        if (!overlap || residual <= 15.0) && self.match_onset(grid, at) {
            self.fit(grid);
        }
        if self.strong.len() >= SWITCH_EVENTS {
            self.try_switch(grid);
        }
    }

    fn try_switch(&mut self, old: Lattice) {
        let history = self.strong.make_contiguous();
        let recent = &history[history.len() - SWITCH_EVENTS..];
        let times: [f64; SWITCH_EVENTS] = std::array::from_fn(|i| recent[i].0);
        let events = &times;
        let near = |grid: Lattice, t: f64, tolerance: f64| {
            (grid.time(grid.index(t).round()) - t).abs() <= tolerance
        };
        // Prefer the incumbent in a mix, including occasional coincidences.
        if events.iter().filter(|&&t| near(old, t, 45.0)).count() > 2 {
            return;
        }
        let Some(next) = Self::initial_grid(events) else {
            return;
        };
        // Require a single recent train, allowing weak/missing kicks, but
        // neither a competing second train nor a pair spanning a long break.
        if !events.iter().all(|&t| near(next, t, 17.0))
            || events
                .windows(2)
                .any(|w| !(0.9..=2.1).contains(&((w[1] - w[0]) / next.period)))
        {
            return;
        }
        // A displaced kick pattern, dotted rhythm or triplet can be a
        // temporary fill. Demand more than four bars of consistent evidence
        // before treating a metrical subdivision as a new song.
        let ratio = next.period / old.period;
        if [1., 0.75, 2. / 3., 1.5, 4. / 3.]
            .iter()
            .any(|r| (ratio - r).abs() < 0.012)
        {
            // The bass left in a breakdown can play these patterns too.
            // Require a majority of attacks comparable to the previous kick.
            if recent
                .iter()
                .filter(|(_, peak)| *peak >= self.reference_peak * 0.9)
                .count()
                <= SWITCH_EVENTS / 2
            {
                return;
            }
            let mut first = events[0];
            for &(t, _) in history.iter().rev().skip(SWITCH_EVENTS) {
                if !near(next, t, 25.) || first - t > next.period * 2.1 {
                    break;
                }
                first = t;
            }
            if events[SWITCH_EVENTS - 1] - first < 16.5 * next.period {
                return;
            }
        }
        self.matched.clear();
        self.detected = Some(next);
        if self.manual.is_none() {
            // Y may have already aligned the audible beat with this song.
            // Compare at the latest attack, not at a potentially distant
            // mark. Latency compensation applies equally to both lattices.
            self.bar_index = self.bar_index.and_then(|bar| {
                let corrected = Lattice {
                    anchor: old.anchor + self.nudge,
                    period: old.period / self.scale,
                };
                let at = times[SWITCH_EVENTS - 1];
                let i = corrected.index(at).round();
                let j = next.index(at).round();
                let aligned = (corrected.period / next.period - 1.).abs() < 0.012
                    && (corrected.time(i) - next.time(j)).abs() <= 45.;
                aligned.then(|| j - (i - bar).rem_euclid(4.))
            });
            self.nudge = 0.0;
            self.scale = 1.0;
        }
        for event in times {
            self.match_onset(next, event);
        }
        self.fit(next);
    }

    fn match_onset(&mut self, grid: Lattice, at: f64) -> bool {
        let index = grid.index(at).round();
        if (grid.time(index) - at).abs() > 45.0
            || self
                .matched
                .back()
                .is_some_and(|&(previous, _)| index <= previous)
        {
            return false;
        }
        // Old pairs across a break should not dominate the tempo fit.
        if self
            .matched
            .back()
            .is_some_and(|&(previous, _)| index - previous > 8.0)
        {
            self.matched.clear();
        }
        self.matched.push_back((index, at));
        // Bound the fit by elapsed beats as well as event count so skipped
        // weak kicks don't increase lag on a gradual tempo ramp.
        while self.matched.len() > 5 && index - self.matched[0].0 >= 10. {
            self.matched.pop_front();
        }
        self.last_match = Some(at);
        true
    }

    fn fit(&mut self, old: Lattice) {
        if self.matched.len() < 5 {
            return;
        }
        let n = self.matched.len() as f64;
        let mean_index = self.matched.iter().map(|&(i, _)| i).sum::<f64>() / n;
        let mean_time = self.matched.iter().map(|&(_, t)| t).sum::<f64>() / n;
        let numerator = self
            .matched
            .iter()
            .map(|&(i, t)| (i - mean_index) * (t - mean_time))
            .sum::<f64>();
        let denominator = self
            .matched
            .iter()
            .map(|&(i, _)| (i - mean_index).powi(2))
            .sum::<f64>();
        let period = (numerator / denominator).clamp(MIN_PERIOD, MAX_PERIOD);
        if (period - old.period).abs() < old.period * 0.035 {
            let anchor = if self.manual.is_none() && self.bar_index.is_some() {
                let i = self.bar_index.unwrap_or(0.0);
                old.time(i) - i * period
            } else {
                mean_time - mean_index * period
            };
            self.detected = Some(Lattice { anchor, period });
        }
    }

    fn remember_mark(&mut self) {
        if let (Some(grid), Some(bar)) = (self.lattice(), self.bar_index.take()) {
            self.mark_to_restore = Some(grid.time(bar) - f64::from(self.config.latency_offset_ms));
        }
    }

    fn restore_mark(&mut self) {
        if let (Some(grid), Some(mark)) = (self.lattice(), self.mark_to_restore.take()) {
            let at = mark + f64::from(self.config.latency_offset_ms);
            let index = grid.index(at).round();
            self.nudge += at - grid.time(index);
            self.bar_index = Some(index);
        }
    }

    fn clear_detection(&mut self) {
        if self.manual.is_none() {
            self.remember_mark();
        }
        self.detected = None;
        self.history.clear();
        self.strong.clear();
        self.reference_peak = 0.0;
        self.matched.clear();
        self.last_match = None;
        self.onset = Onset::default();
    }

    fn consume(&mut self, block: AudioBlock, hits: &mut Vec<BandBeatEvent>) {
        if block.channels == 0 || block.sample_rate == 0 {
            return;
        }
        if self.rate != block.sample_rate || self.analyzer.is_none() {
            self.rate = block.sample_rate;
            self.analyzer = Some(Analyzer::new(self.rate, self.analyzer_config.clone()));
            self.next_sample = block.first_sample;
            self.audio_until = block.captured_at_ms as f64;
            self.onset = Onset::default();
        }
        let channels = block.channels as usize;
        let start = block.captured_at_ms as f64;
        let sample_ms = 1000.0 / self.rate as f64;
        if block.first_sample > self.next_sample {
            let gap = block.first_sample - self.next_sample;
            self.fill_gap(gap);
        }

        let mut mono = Vec::with_capacity(block.interleaved.len() / channels);
        for (index, frame) in block.interleaved.chunks_exact(channels).enumerate() {
            let time = start + index as f64 * sample_ms;
            if frame.iter().any(|s| s.abs() >= 0.0001) {
                self.signal_at = Some(time);
            }
            // Choose the strongest channel for attack detection so opposite
            // polarity stereo material retains bass energy.
            let attack_sample = frame
                .iter()
                .copied()
                .max_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap_or(0.0);
            if let Some((onset, peak)) = self.onset.push(attack_sample, self.rate, time) {
                self.observe_onset(onset, peak);
            }
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
        self.next_sample = block.first_sample + mono.len() as u64;
        self.audio_until = start + mono.len() as f64 * sample_ms;
        let analyzer = self.analyzer.as_mut().unwrap();
        // Analyzer timestamps are local to its sample stream. Translate to
        // the process clock, accounting for a partial hop from the last block.
        let mut hop_end = start - analyzer.pending.len() as f64 * sample_ms;
        for mut hop in analyzer.feed(&mono) {
            hop_end += HOP_SIZE as f64 * sample_ms;
            hop.frame.timestamp_ms = timestamp(hop_end);
            for mut hit in hop.beats {
                let due = hop_end + f64::from(self.config.latency_offset_ms.max(0));
                hit.timestamp_ms = timestamp(due);
                hits.push(hit);
            }
            self.frame = Some(hop.frame);
        }
    }

    fn fill_gap(&mut self, frames: u64) {
        if frames == 0 || self.rate == 0 {
            return;
        }
        self.next_sample += frames;
        self.audio_until += frames as f64 * 1000.0 / self.rate as f64;
        if frames >= u64::from(self.rate) / 10 {
            self.onset = Onset::default();
        }
        if let Some(analyzer) = &mut self.analyzer {
            // After five seconds of zeros the display is effectively at rest.
            // Bound work when a caller resumes after a long suspend.
            let count = frames.min(u64::from(self.rate) * 5) as usize;
            let zeros = [0.0; HOP_SIZE];
            for offset in (0..count).step_by(HOP_SIZE) {
                for mut hop in analyzer.feed(&zeros[..(count - offset).min(HOP_SIZE)]) {
                    hop.frame.timestamp_ms = timestamp(self.audio_until);
                    self.frame = Some(hop.frame);
                }
            }
        }
    }

    fn sync_at(&self, now: f64) -> GridSync {
        if self.lost
            || self
                .silent_since
                .is_some_and(|since| now - since as f64 >= self.config.silence_free_ms as f64)
        {
            return GridSync::Free;
        }
        if self.manual.is_some() {
            return GridSync::Locked;
        }
        let (Some(grid), Some(last), Some(signal)) =
            (self.detected, self.last_match, self.signal_at)
        else {
            return GridSync::Free;
        };
        if now - signal >= self.config.silence_free_ms as f64
            || now - last > grid.period * (4.0 * f64::from(self.config.hold_bars) + 2.0)
        {
            GridSync::Free
        } else if now - last > grid.period * 1.5 {
            GridSync::Holding
        } else {
            GridSync::Locked
        }
    }
}

fn timestamp(at: f64) -> u64 {
    at.round() as u64
}

impl BeatClock for AudioBeatClock {
    fn analysis_frame(&self) -> Option<&AnalysisFrame> {
        AudioBeatClock::analysis_frame(self)
    }
    fn feed(&mut self, input: AudioRead, now_ms: u64) -> BeatUpdate {
        let now = now_ms as f64;
        let mut band_hits = Vec::new();
        match input {
            AudioRead::Block(block) => {
                if self.lost
                    || (self.detected.is_some()
                        && self.sync_at(block.captured_at_ms as f64) == GridSync::Free)
                {
                    self.clear_detection();
                }
                self.lost = false;
                self.silent_since = None;
                self.consume(block, &mut band_hits);
            }
            AudioRead::Silent {
                since_ms,
                next_sample,
            } => {
                self.silent_since = Some(since_ms);
                self.fill_gap(next_sample.saturating_sub(self.next_sample));
            }
            AudioRead::Lost { .. } => {
                self.lost = true;
                self.pending_hits.clear();
            }
            AudioRead::Pending => {}
        }

        self.pending_hits.extend(band_hits.drain(..));
        while self
            .pending_hits
            .front()
            .is_some_and(|hit| hit.timestamp_ms <= now_ms)
        {
            band_hits.push(self.pending_hits.pop_front().unwrap());
        }
        let grid = self.snapshot(now_ms);
        let mut beats = Vec::new();
        let mut downbeats = Vec::new();
        if grid.sync != GridSync::Free {
            if let Some(lattice) = self.lattice() {
                let last = self.last_emission.unwrap_or(now - lattice.period);
                let index = lattice.index(now + 0.5).floor();
                let at = lattice.time(index);
                // Emit at most one cue per poll. Ignore stale beats after the
                // caller stalls and suppress duplicate cues after phase fits.
                if at > last + lattice.period * 0.5 && now - at < 100.0 {
                    beats.push(timestamp(at));
                    if self
                        .bar_index
                        .is_some_and(|bar| (index - bar).rem_euclid(4.0) == 0.0)
                    {
                        downbeats.push(timestamp(at));
                    }
                    self.last_emission = Some(at);
                }
            }
        }
        BeatUpdate {
            grid,
            beats,
            downbeats,
            band_hits,
        }
    }

    fn control(&mut self, command: BeatControl, now_ms: u64) -> Result<(), PortError> {
        let now = now_ms as f64;
        let invalid = |message: &str| PortError {
            kind: core_types::PortErrorKind::InputLost,
            message: message.into(),
            retryable: false,
        };
        match command {
            BeatControl::Tap => {
                if let Some(previous) = self.last_tap {
                    let interval = now_ms.saturating_sub(previous);
                    if (250..=2000).contains(&interval) {
                        self.tap_intervals.push_back(interval);
                        if self.tap_intervals.len() > 8 {
                            self.tap_intervals.pop_front();
                        }
                        let period = self.tap_intervals.iter().sum::<u64>() as f64
                            / self.tap_intervals.len() as f64;
                        let effective_index = self.lattice().map_or(0.0, |g| g.index(now).round());
                        self.manual = Some(Lattice {
                            anchor: now - effective_index * period,
                            period,
                        });
                        self.scale = 1.0;
                        self.nudge = 0.0;
                    } else {
                        self.tap_intervals.clear();
                    }
                }
                self.last_tap = Some(now_ms);
            }
            BeatControl::MarkDownbeat => {
                let Some(grid) = self.lattice() else {
                    return Err(invalid("set a tempo before marking the downbeat"));
                };
                let adjusted = now + f64::from(self.config.latency_offset_ms);
                let i = grid.index(adjusted).round();
                self.nudge += adjusted - grid.time(i);
                self.bar_index = Some(i);
                self.mark_to_restore = None;
            }
            BeatControl::Override(Some(bpm))
                if bpm.is_finite() && (20.0..=400.0).contains(&bpm) =>
            {
                let period = 60_000.0 / f64::from(bpm);
                let index = self.lattice().map_or(0.0, |grid| grid.index(now));
                self.manual = Some(Lattice {
                    anchor: now
                        - self.nudge
                        - f64::from(self.config.latency_offset_ms)
                        - index * period,
                    period,
                });
                self.scale = 1.0;
            }
            BeatControl::Override(Some(_)) => {
                return Err(invalid("tempo must be between 20 and 400 BPM"))
            }
            BeatControl::Override(None) => {
                if self.manual.is_some() {
                    self.remember_mark();
                    self.manual = None;
                    self.scale = 1.0;
                    self.nudge = 0.0;
                    // Keep the nearest bar number, but don't move the audio
                    // phase to the timing of an earlier manual tap.
                    if let Some(grid) = self.detected {
                        self.bar_index =
                            self.mark_to_restore.take().map(|at| grid.index(at).round());
                    }
                }
                self.last_tap = None;
                self.tap_intervals.clear();
            }
            BeatControl::Scale(factor) if factor == 0.5 || factor == 2.0 => {
                let Some(grid) = self.lattice() else {
                    return Err(invalid("set a tempo before scaling"));
                };
                let scaled_bpm = 60_000.0 * f64::from(factor) / grid.period;
                if !(20.0..=400.0).contains(&scaled_bpm) {
                    return Err(invalid("scaled tempo must be between 20 and 400 BPM"));
                }
                let i = self.bar_index.unwrap_or_else(|| grid.index(now).round());
                self.nudge += i * grid.period * (1.0 - f64::from(factor).recip());
                self.scale *= f64::from(factor);
            }
            BeatControl::Scale(_) => return Err(invalid("scale must be 0.5 or 2")),
            BeatControl::Nudge(ms) => {
                self.nudge += f64::from(ms);
                if let Some(mark) = &mut self.mark_to_restore {
                    *mark += f64::from(ms);
                }
            }
            BeatControl::LatencyOffset(ms) => {
                let delta = i64::from(ms.max(0)) - i64::from(self.config.latency_offset_ms.max(0));
                for hit in &mut self.pending_hits {
                    hit.timestamp_ms = hit.timestamp_ms.saturating_add_signed(delta);
                }
                self.config.latency_offset_ms = ms;
            }
            BeatControl::Reset => {
                *self = Self::new(self.config.clone(), self.analyzer_config.clone())
            }
        }
        Ok(())
    }

    fn snapshot(&self, now_ms: u64) -> Grid {
        let now = now_ms as f64;
        let sync = self.sync_at(now);
        let mut result = Grid {
            source: if self.manual.is_some() {
                GridSource::Manual
            } else {
                GridSource::Audio
            },
            sync,
            bpm: None,
            confidence: 0.0,
            next_beat_ms: None,
            next_bar_ms: None,
            beat_in_bar: None,
            phase: None,
        };
        if sync == GridSync::Free {
            result.bpm = self
                .manual
                .map(|grid| (60_000.0 * self.scale / grid.period) as f32);
            return result;
        }
        if let Some(grid) = self.lattice() {
            let index = grid.index(now + 0.5);
            let beat = index.floor();
            result.bpm = Some((60_000.0 / grid.period) as f32);
            result.confidence = if sync == GridSync::Holding { 0.5 } else { 1.0 };
            result.phase = Some(grid.index(now).rem_euclid(1.0) as f32);
            result.next_beat_ms = Some(timestamp(grid.time(beat + 1.0)));
            if let Some(bar) = self.bar_index {
                let beat_in_bar = (beat - bar).rem_euclid(4.0);
                result.beat_in_bar = Some(beat_in_bar as u8 + 1);
                result.next_bar_ms = Some(timestamp(grid.time(beat + 4.0 - beat_in_bar)));
            }
        }
        result
    }
}
