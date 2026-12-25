//! Stage 0 adapters. All output stays in memory.
use core_types::*;
use std::sync::Arc;
use std::time::Instant;

pub struct AppClock(Instant);

impl Default for AppClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for AppClock {
    fn now_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
}

pub struct SimSink {
    clock: Arc<dyn Clock>,
    ready: bool,
    pub last_frame: Option<LightFrame>,
}

pub fn lamps() -> Vec<OutputLamp> {
    [
        (
            "sim-1",
            "ライトリボン",
            "hue_lightstrip",
            [0.36, 0.0, -0.62],
        ),
        ("sim-2", "床の電球", "classic_bulb", [-0.58, 0.0, -0.74]),
        ("sim-3", "左上の電球", "classic_bulb", [-0.68, 0.0, 0.63]),
        ("sim-4", "右上の電球", "classic_bulb", [0.61, 0.0, 0.63]),
    ]
    .into_iter()
    .enumerate()
    .map(|(channel, (id, name, archetype, position))| OutputLamp {
        id: id.into(),
        name: name.into(),
        archetype: Some(archetype.into()),
        channels: vec![channel as u8],
        position: Some(position),
    })
    .collect()
}

impl SimSink {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            ready: false,
            last_frame: None,
        }
    }
}

impl LightSink for SimSink {
    fn prepare<'a>(
        &'a mut self,
        target: &'a OutputTarget,
        operation: &'a Operation,
    ) -> PortFuture<'a, Vec<OutputLamp>> {
        Box::pin(async move {
            if *target != OutputTarget::Sim || operation.is_finished(self.clock.now_ms()) {
                return Err(error("simulated output unavailable"));
            }
            self.ready = true;
            Ok(lamps())
        })
    }

    fn submit<'a>(
        &'a mut self,
        frame: &'a LightFrame,
        operation: &'a Operation,
    ) -> PortFuture<'a, Submission> {
        Box::pin(async move {
            let now = self.clock.now_ms();
            if !self.ready || operation.is_finished(now) {
                return Err(error("simulated output stopped"));
            }
            self.last_frame = Some(frame.clone());
            Ok(Submission {
                delivery: Delivery::Simulated,
                last_sent_at_ms: Some(now),
            })
        })
    }

    fn health<'a>(&'a mut self, _operation: &'a Operation) -> PortFuture<'a, SinkHealth> {
        Box::pin(async {
            Ok(if self.ready {
                SinkHealth::Ready
            } else {
                SinkHealth::Off
            })
        })
    }

    fn stop_restore<'a>(
        &'a mut self,
        _operation: &'a Operation,
    ) -> PortFuture<'a, Vec<RestoreFailure>> {
        Box::pin(async {
            self.ready = false;
            self.last_frame = None;
            Ok(Vec::new())
        })
    }
}

pub struct SimGovernor;

impl FrameGovernor for SimGovernor {
    fn apply(
        &mut self,
        _now_ms: u64,
        policy: &SafetyPolicy,
        mode: FrameMode,
        mut frame: LightFrame,
    ) -> GovernedFrame {
        if mode == FrameMode::ForcedBlack {
            frame = frame.black();
        } else {
            for channel in &mut frame.channels {
                channel.rgb = channel
                    .rgb
                    .map(|value| value.clamp(0.0, 1.0) * policy.brightness_limit);
            }
        }
        GovernedFrame {
            frame,
            general_limited: false,
            red_limited: false,
        }
    }

    fn reset(&mut self) {}
}

fn error(message: &str) -> PortError {
    PortError {
        kind: core_types::PortErrorKind::Stream,
        message: message.into(),
        retryable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::sim::{ClickGrid, ClickSource, ManualClock};

    #[tokio::test]
    async fn clock_click_color_and_black_stay_in_memory() {
        let clock = Arc::new(ManualClock::default());
        let operation = Operation {
            deadline_ms: 2_000,
            cancellation: Cancellation::default(),
        };
        let mut source = ClickSource::default();
        source
            .open(
                &InputSelection::Synthetic {
                    fixture: "click".into(),
                },
                &operation,
            )
            .unwrap();
        let mut beat = ClickGrid::default();
        let mut sink = SimSink::new(clock.clone());
        assert!(sink
            .prepare(
                &OutputTarget::Hue {
                    bridge_id: "missing".into(),
                    area_id: "missing".into()
                },
                &operation
            )
            .await
            .is_err());
        sink.prepare(&OutputTarget::Sim, &operation).await.unwrap();
        for block_index in 0..=25 {
            let now = clock.now_ms();
            let update = beat.feed(source.read(now).unwrap(), now);
            assert_eq!(update.grid.bpm, Some(120.0));
            assert_eq!(update.beats.len(), usize::from(block_index % 25 == 0));
            clock.advance(20);
        }
        let mut governor = SimGovernor;
        let frame = LightFrame {
            channels: vec![LightChannel {
                lamp_id: "sim-1".into(),
                channel_id: 0,
                rgb: [0.0, 0.4, 1.0],
            }],
        };
        let lit = governor.apply(
            clock.now_ms(),
            &SafetyPolicy::default(),
            FrameMode::Standard,
            frame.clone(),
        );
        assert_eq!(
            sink.submit(&lit.frame, &operation).await.unwrap().delivery,
            Delivery::Simulated
        );
        assert!(sink.last_frame.as_ref().unwrap().channels[0].rgb[2] > 0.0);
        let black = governor.apply(
            clock.now_ms(),
            &SafetyPolicy::default(),
            FrameMode::ForcedBlack,
            frame,
        );
        sink.submit(&black.frame, &operation).await.unwrap();
        assert_eq!(sink.last_frame.as_ref().unwrap().channels[0].rgb, [0.0; 3]);
        sink.stop_restore(&operation).await.unwrap();
        assert_eq!(sink.health(&operation).await.unwrap(), SinkHealth::Off);
    }
}
