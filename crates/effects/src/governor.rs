use core_types::{
    FrameGovernor, FrameMode, GovernedFrame, LightFrame, LinearRgb, MonotonicMs, SafetyPolicy,
};
use std::collections::{BTreeMap, VecDeque};

fn unit(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(crate) fn luminance([r, g, b]: LinearRgb) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(crate) fn saturated_red([r, g, b]: LinearRgb) -> bool {
    r > 0.0 && r >= 0.8 * (r + g + b)
}

#[derive(Clone, Copy)]
enum Metric {
    Luma,
    Red,
    Component,
}

#[derive(Clone, Default)]
struct Cycles {
    low: f32,
    high: f32,
    last_direction: Option<bool>,
    paired_edge: bool,
    completed: VecDeque<u64>,
}

impl Cycles {
    fn advance(&mut self, now: u64, next: f32, metric: Metric) {
        while self.completed.front().is_some_and(|&t| now - t >= 1000) {
            self.completed.pop_front();
        }
        let significant = |low: f32, high: f32| match metric {
            Metric::Luma => high - low >= 0.10 && low < 0.80,
            Metric::Red => high - low > 0.5,
            // Count reversals at every level. Only ignore rounding noise in
            // RGB means, relative to the signal, never a fixed dark floor.
            Metric::Component => high - low > f32::EPSILON * high * 8.,
        };
        let rising = if self.last_direction != Some(true) && significant(self.low, next) {
            Some(true)
        } else if self.last_direction != Some(false) && significant(next, self.high) {
            Some(false)
        } else {
            None
        };
        if let Some(direction) = rising {
            if self.paired_edge {
                self.completed.push_back(now);
            }
            self.paired_edge = !self.paired_edge;
            self.last_direction = Some(direction);
            self.low = next;
            self.high = next;
        } else {
            // Keep slow excursions visible to the detector across many small steps.
            if next <= self.low {
                self.low = next;
            }
            if next >= self.high {
                self.high = next;
            }
        }
    }

    fn projected_count(&self, now: u64, metric: Metric) -> usize {
        let mut black = self.clone();
        black.advance(now, 0., metric);
        black.completed.len()
    }
}

#[derive(Clone, Default)]
struct History {
    general: Cycles,
    red: Cycles,
    // Separate axes detect equal-peak colour swaps. The fourth catches
    // successive pulses that alternate primaries.
    components: [Cycles; 4],
}

impl History {
    fn advance(&mut self, now: u64, rgb: LinearRgb) {
        self.general.advance(now, luminance(rgb), Metric::Luma);
        self.red
            .advance(now, f32::from(saturated_red(rgb)), Metric::Red);
        let peak = rgb.into_iter().fold(0., f32::max);
        for (cycles, value) in self
            .components
            .iter_mut()
            .zip(rgb.into_iter().chain([peak]))
        {
            cycles.advance(now, value, Metric::Component);
        }
    }
}

/// Keep one instance for the output area, including during blackout and recovery.
/// Submit its returned frame unchanged. Reset only after output has been dark for
/// at least one second or when selecting a different output area.
#[derive(Clone, Default)]
pub struct OutputGovernor {
    previous: LightFrame,
    lamps: BTreeMap<String, History>,
    area: History,
    now: u64,
}

impl OutputGovernor {
    /// A completed cycle cannot expire until a full second after submission.
    /// Only the newest edge can belong to this frame. Using the completion
    /// time is conservative even if the sink blocked after sending.
    pub fn confirm_submission(&mut self, sent_ms: u64) {
        let sent_ms = sent_ms.max(self.now);
        for history in self.lamps.values_mut().chain([&mut self.area]) {
            for cycles in [&mut history.general, &mut history.red]
                .into_iter()
                .chain(&mut history.components)
            {
                if let Some(last) = cycles.completed.back_mut() {
                    if *last == self.now {
                        *last = sent_ms;
                    }
                }
            }
        }
        self.now = sent_ms;
    }

    fn limits(policy: &SafetyPolicy) -> [usize; 2] {
        [
            policy.general_flashes_per_second,
            policy.red_flashes_per_second,
        ]
        .map(|limit| {
            usize::from(if policy.low_stimulation {
                limit.min(1)
            } else {
                limit
            })
        })
    }
}

impl FrameGovernor for OutputGovernor {
    fn apply(
        &mut self,
        now_ms: MonotonicMs,
        policy: &SafetyPolicy,
        mode: FrameMode,
        mut frame: LightFrame,
    ) -> GovernedFrame {
        let now = now_ms.max(self.now);
        self.now = now;
        let forced = mode == FrameMode::ForcedBlack;
        let cap = unit(policy.brightness_limit);
        for channel in &mut frame.channels {
            channel.rgb = if forced {
                [0.0; 3]
            } else {
                channel.rgb.map(|x| unit(x) * cap)
            };
        }

        // Align histories by output identity even if the next frame reorders channels.
        let previous_indices: Vec<_> = frame
            .channels
            .iter()
            .map(|channel| {
                self.previous.channels.iter().position(|old| {
                    old.lamp_id == channel.lamp_id && old.channel_id == channel.channel_id
                })
            })
            .collect();
        let mut lamp_sums = BTreeMap::<&str, (LinearRgb, usize)>::new();
        for channel in &frame.channels {
            let (sum, count) = lamp_sums.entry(&channel.lamp_id).or_default();
            *count += 1;
            for (sum, value) in sum.iter_mut().zip(channel.rgb) {
                *sum += value;
            }
        }
        let mut lamps = self.lamps.clone();
        let mut mean = [0.0; 3];
        for (id, (sum, count)) in &lamp_sums {
            let rgb = sum.map(|value| value / *count as f32);
            if let Some(history) = lamps.get_mut(*id) {
                history.advance(now, rgb);
            } else {
                let mut history = History::default();
                history.advance(now, rgb);
                lamps.insert((*id).to_owned(), history);
            }
            for (sum, value) in mean.iter_mut().zip(rgb) {
                *sum += value;
            }
        }
        let mut area = self.area.clone();
        area.advance(now, mean.map(|sum| sum / lamp_sums.len().max(1) as f32));
        let [general_budget, red_budget] = Self::limits(policy);
        let mut general_limited = false;
        let mut red_limited = false;
        let mut component_limited = false;
        if !forced {
            // Reserve a completion for immediate forced black in every scope.
            for history in lamps.values().chain([&area]) {
                general_limited |=
                    history.general.projected_count(now, Metric::Luma) > general_budget;
                red_limited |= history.red.projected_count(now, Metric::Red) > red_budget;
                component_limited |= history
                    .components
                    .iter()
                    .any(|c| c.projected_count(now, Metric::Component) > general_budget.min(3));
            }
        }
        general_limited |= component_limited && !red_limited;
        if general_limited || red_limited {
            for (channel, index) in frame.channels.iter_mut().zip(previous_indices) {
                channel.rgb = index
                    .map(|i| self.previous.channels[i].rgb)
                    .unwrap_or_default();
            }
        } else {
            self.previous = frame.clone();
            self.lamps = lamps;
            self.area = area;
        }
        GovernedFrame {
            frame,
            general_limited,
            red_limited,
        }
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Minimum time between the starts of accepted pulses. The first three
/// equally spaced starts at 174 BPM fit inside any one-second window.
pub(crate) fn spacing_ms(policy: &SafetyPolicy) -> Option<f32> {
    let [general, red] = OutputGovernor::limits(policy);
    let budget = general.min(red);
    (budget > 0).then(|| 1000.0 / budget as f32)
}
