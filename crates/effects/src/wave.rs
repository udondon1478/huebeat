//! Continuous travel along the occupied horizontal axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Head {
    At(f32),
    Return { from: f32, to: f32, progress: f32 },
}

/// The distance of every intermediate lamp determines its arrival time.
/// The lower bound keeps the handoff visible even in a clustered layout.
pub(crate) fn travel_fraction(span: f32) -> f32 {
    0.58 + 0.30 * (span / 2.0).clamp(0.0, 1.0)
}

pub(crate) fn head(
    beat: usize,
    elapsed_beats: f32,
    leg_beats: u8,
    span: f32,
    start_from_right: bool,
    reflect_at_bar: bool,
) -> Head {
    let leg = usize::from(leg_beats);
    let time = (beat % 8) as f32 + elapsed_beats;
    let bar = (time / 4.0).floor() as usize;
    let in_bar = time.rem_euclid(4.0);
    let phase = (in_bar / leg as f32).fract();
    let reverse = start_from_right ^ (reflect_at_bar && bar % 2 == 1);
    let from = if reverse { 1.0 } else { 0.0 };
    let to = 1.0 - from;
    let fraction = travel_fraction(span);
    if phase < fraction {
        return Head::At(from + (to - from) * phase / fraction);
    }
    let last_leg = in_bar >= (4 - leg) as f32;
    if phase >= 0.90 && !(reflect_at_bar && last_leg) {
        Head::Return {
            from: to,
            to: from,
            progress: (phase - 0.90) / 0.10,
        }
    } else {
        Head::At(to)
    }
}

/// Only the two adjacent horizontal groups participate. Their crossfade
/// always leaves one group at full spatial weight, so there is no dark gap
/// between lamps, even across the largest unoccupied stretch of the room.
pub(crate) fn weights(positions: &[f32], head: Head, softness: f32) -> Vec<f32> {
    if positions.iter().all(|&position| position == 0.0) {
        return vec![1.0; positions.len()];
    }
    let (from, to, progress) = match head {
        Head::At(x) => {
            let left = positions
                .iter()
                .copied()
                .filter(|&p| p <= x)
                .fold(0.0, f32::max);
            let right = positions
                .iter()
                .copied()
                .filter(|&p| p >= x)
                .fold(1.0, f32::min);
            if left == right {
                return positions
                    .iter()
                    .map(|&p| if p == left { 1.0 } else { 0.0 })
                    .collect();
            }
            (left, right, (x - left) / (right - left))
        }
        Head::Return { from, to, progress } => (from, to, progress),
    };
    let progress = progress.clamp(0.0, 1.0);
    let left = (1.0 - progress).powf(softness);
    let right = progress.powf(softness);
    let peak = left.max(right);
    positions
        .iter()
        .map(|&p| {
            if p == from {
                left / peak
            } else if p == to {
                right / peak
            } else {
                0.0
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_times_follow_uneven_horizontal_distances_for_each_candidate_speed() {
        let positions = [0.0, 0.10, 0.70, 1.0];
        let span = 1.6;
        for speed in [1, 2, 4] {
            let duration = f32::from(speed) * travel_fraction(span);
            for x in positions {
                let Head::At(actual) = head(0, x * duration, speed, span, false, true) else {
                    panic!("arrived at a fixture during the return");
                };
                assert!((actual - x).abs() < 1e-6, "{speed} beats, {x}: {actual}");
            }
        }
        assert!(travel_fraction(0.10) < travel_fraction(1.8));
    }

    #[test]
    fn carries_into_adjacent_fixtures_and_turns_at_small_room_bar_boundaries() {
        let positions = [0.0, 0.09, 0.55, 0.55, 1.0];
        for speed in [1, 2, 4] {
            for i in 0..400 {
                let time = i as f32 / 100.0;
                let gains = weights(&positions, head(0, time, speed, 1.5, false, true), 1.0);
                assert_eq!(gains[2], gains[3], "co-located fixtures move together");
                assert_eq!(gains.iter().copied().fold(0.0, f32::max), 1.0);
                assert!(gains.iter().filter(|&&gain| gain > 0.0).count() <= 3);
            }
            assert_eq!(head(3, 0.99, speed, 1.5, false, true), Head::At(1.0));
            assert_eq!(head(4, 0.0, speed, 1.5, false, true), Head::At(1.0));
            let Head::At(next) = head(4, 0.25, speed, 1.5, false, true) else {
                panic!("reflection must start at the end of the occupied space");
            };
            assert!(next < 1.0);
        }
        let handoff = weights(&positions, Head::At(0.40), 1.0);
        assert!(handoff[1] > 0.0 && handoff[2] > 0.0);
        assert_eq!(handoff[0], 0.0);
        assert_eq!(handoff[4], 0.0);
    }
}
