pub mod audio;
pub mod features;
pub mod hue;
pub mod osc;
pub mod show;
pub mod sim;

use crate::session::{SessionAdapters, SessionPorts};
use core_types::{
    FrameGovernor, FrameMode, GovernedFrame, InputSelection, LightFrame, OutputTarget, SafetyPolicy,
};
use std::sync::{Arc, Mutex};

pub fn production(hue: Arc<hue::Service>) -> SessionAdapters {
    let output = hue.clone();
    let retry = hue.clone();
    let pending = hue.clone();
    let history = Arc::new(Mutex::new(Vec::<EffectHistory>::new()));
    SessionAdapters {
        open: Box::new(move |clock, selected, target, analyzer| {
            let mut ports = SessionPorts::simulation(clock.clone());
            if let Some(selected) = selected {
                ports.input = audio::source(clock, selected, analyzer);
                ports.beat = Box::new(audio::beat_clock(analyzer));
            }
            if let OutputTarget::Hue { bridge_id, area_id } = target {
                if matches!(selected, Some(InputSelection::Synthetic { .. }))
                    && !output.accepts_fixture_input()
                {
                    return Err(crate::session::fault(
                        crate::ipc::types::FaultCode::InvalidArgument,
                        crate::ipc::types::FaultSource::Input,
                        "Select a real audio input or a test pattern for Hue",
                    ));
                }
                ports.sink = Box::new(hue::HueSink::new(
                    output.clone(),
                    bridge_id.clone(),
                    area_id.clone(),
                ));
            }
            let now = output.clock.now_ms();
            let mut recent = history.lock().unwrap();
            recent.retain(|entry| now.saturating_sub(entry.last_used_ms) <= 1_000);
            let governor =
                if let Some(entry) = recent.iter_mut().find(|entry| &entry.target == target) {
                    entry.last_used_ms = now;
                    entry.governor.clone()
                } else {
                    let governor = Arc::new(Mutex::new(effects::OutputGovernor::default()));
                    recent.push(EffectHistory {
                        target: target.clone(),
                        governor: governor.clone(),
                        last_used_ms: now,
                    });
                    governor
                };
            ports.governor = Box::new(SharedGovernor {
                clock: output.clock.clone(),
                history: history.clone(),
                target: target.clone(),
                governor,
                candidate: None,
            });
            ports.renderer = Box::<show::Renderer>::default();
            Ok(ports)
        }),
        retry_restore: Box::new(move |restore, operation| {
            let service = retry.clone();
            Box::pin(async move { service.retry(restore, operation).await })
        }),
        dismiss_restore: Some(Box::new(move |restore| hue.dismiss(restore))),
        pending_restore: Some(Box::new(move || pending.pending())),
        reconnect: Some(Box::new(|sink, target, operation| {
            sink.recover(target, operation)
        })),
    }
}

struct EffectHistory {
    target: OutputTarget,
    governor: Arc<Mutex<effects::OutputGovernor>>,
    last_used_ms: u64,
}

struct SharedGovernor {
    clock: Arc<dyn core_types::Clock>,
    history: Arc<Mutex<Vec<EffectHistory>>>,
    target: OutputTarget,
    governor: Arc<Mutex<effects::OutputGovernor>>,
    candidate: Option<effects::OutputGovernor>,
}

impl FrameGovernor for SharedGovernor {
    fn apply(
        &mut self,
        now: u64,
        policy: &SafetyPolicy,
        mode: FrameMode,
        frame: LightFrame,
    ) -> GovernedFrame {
        let mut next = self.governor.lock().unwrap().clone();
        let frame = next.apply(now, policy, mode, frame);
        self.candidate = Some(next);
        frame
    }

    fn finish_submission(&mut self, sent: bool) {
        let Some(mut next) = self.candidate.take().filter(|_| sent) else {
            return;
        };
        let now = self.clock.now_ms();
        next.confirm_submission(now);
        if let Some(entry) = self
            .history
            .lock()
            .unwrap()
            .iter_mut()
            .find(|entry| entry.target == self.target)
        {
            entry.last_used_ms = now;
        }
        *self.governor.lock().unwrap() = next;
    }

    fn reset(&mut self) {
        self.candidate = None;
        self.governor.lock().unwrap().reset();
    }
}

#[test]
fn unsent_blue_pulses_do_not_consume_the_budget_or_replace_the_last_frame() {
    use core_types::{sim::ManualClock, Clock, LightChannel};
    let clock = Arc::new(ManualClock::default());
    let mut shared = SharedGovernor {
        clock: clock.clone(),
        history: Default::default(),
        target: OutputTarget::Sim,
        governor: Default::default(),
        candidate: None,
    };
    let mut submit = |value: f32, sent: bool| {
        let frame = LightFrame {
            channels: vec![LightChannel {
                lamp_id: "fixture".into(),
                channel_id: 0,
                rgb: [0., 0., value],
            }],
        };
        let result = shared.apply(
            clock.now_ms(),
            &SafetyPolicy::default(),
            FrameMode::Standard,
            frame,
        );
        shared.finish_submission(sent);
        clock.advance(20);
        result
    };
    for _ in 0..8 {
        submit(1., false);
        submit(0.05, false);
    }
    for _ in 0..3 {
        assert!(!submit(1., true).general_limited);
        submit(0.05, true);
    }
    let held = submit(1., true);
    assert!(held.general_limited);
    assert_eq!(held.frame.channels[0].rgb[2], 0.05 * 0.30);
    clock.advance(1000);
    assert!(!submit(1., true).general_limited);
}
