use audio_capture::{CpalAudioSource, DeviceKind as CaptureKind};
use core_types::{AudioRead, AudioSource, BeatClock, Clock, InputSelection};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{watch, Mutex},
    task::JoinHandle,
};

use crate::{
    ipc::{types::*, Constant},
    session::{dbfs, fault, float, input::Capture, input_selection, number, wire_grid, Session},
};

pub fn devices() -> Vec<Device> {
    audio_capture::list_devices()
        .into_iter()
        .map(|device| Device {
            id: device.id,
            label: device.name,
            kind: match device.kind {
                CaptureKind::Loopback => DeviceKind::Loopback,
                CaptureKind::Input => DeviceKind::Line,
            },
            is_default: device.is_default,
            channels: (0..device.channels)
                .map(|index| DeviceChannelsItem {
                    index: index.into(),
                    label: format!("Channel {}", index + 1),
                })
                .collect(),
        })
        .collect()
}

pub fn source(
    clock: Arc<dyn Clock>,
    input: &InputSelection,
    settings: &AnalyzerSettings,
) -> Box<dyn AudioSource> {
    if matches!(input, InputSelection::Synthetic { .. }) {
        return Box::<core_types::sim::ClickSource>::default();
    }
    let mut source = CpalAudioSource::new(clock);
    source.set_silence_dbfs(float(&settings.silence_dbfs));
    Box::new(source)
}

pub fn beat_clock(settings: &AnalyzerSettings) -> analysis::AudioBeatClock {
    let config = analysis::BeatClockConfig {
        hold_bars: float(&settings.hold_bars) as u32,
        silence_free_ms: float(&settings.silence_free_ms) as u64,
        latency_offset_ms: float(&settings.latency_offset_ms) as i32,
    };
    let analyzer = analysis::AnalyzerConfig {
        sensitivity: settings.sensitivity.each_ref().map(float),
        min_interval_ms: settings.min_interval_ms.each_ref().map(float),
        manual_threshold: settings.manual_threshold.each_ref().map(float),
        low_only: settings.low_only,
        threshold_mode: match settings.threshold_mode {
            AnalyzerSettingsThresholdMode::Auto => core_types::ThresholdMode::Auto,
            AnalyzerSettingsThresholdMode::Manual => core_types::ThresholdMode::Manual,
        },
        ..Default::default()
    };
    analysis::AudioBeatClock::new(config, analyzer)
}

#[derive(Default)]
pub struct MonitorControl {
    pub gate: Mutex<MonitorSlot>,
}

#[derive(Default)]
pub struct MonitorSlot {
    task: Option<(watch::Sender<bool>, JoinHandle<()>)>,
    next: u64,
}

impl MonitorSlot {
    pub async fn stop(&mut self) {
        if let Some((stop, task)) = self.task.take() {
            stop.send_replace(true);
            let _ = task.await;
        }
    }

    pub async fn set(
        &mut self,
        session: Session,
        clock: Arc<dyn Clock>,
        input: Option<Input>,
        analyzer: AnalyzerSettings,
    ) -> Result<Option<Monitor>, Fault> {
        self.stop().await;
        let Some(input) = input else { return Ok(None) };
        if session.snapshot().session_id.is_some() {
            return Err(fault(
                FaultCode::Busy,
                FaultSource::Input,
                "Stop the session before monitoring input",
            ));
        }
        self.next += 1;
        let monitor = Monitor {
            id: format!("monitor-{}", self.next),
            input: input.clone(),
        };
        let selection = input_selection(input);
        let source = source(clock.clone(), &selection, &analyzer);
        let (mut capture, opened) = Capture::launch(source, selection, clock.clone());
        tokio::time::timeout(Duration::from_secs(2), opened)
            .await
            .ok()
            .and_then(Result::ok)
            .and_then(Result::ok)
            .ok_or_else(|| {
                fault(
                    FaultCode::InputLost,
                    FaultSource::Input,
                    "Unable to open the selected input",
                )
            })?;
        let mut beat = beat_clock(&analyzer);
        let (stop, mut stopped) = watch::channel(false);
        let id = monitor.id.clone();
        let task = tokio::spawn(async move {
            let mut input_state = AudioState::Opening;
            let mut ticks = tokio::time::interval(Duration::from_millis(40));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    _ = stopped.changed() => break,
                    _ = ticks.tick() => {}
                }
                let now = clock.now_ms();
                let (mut peak, mut square, mut samples, mut drops) = (0.0_f32, 0.0_f32, 0, 0);
                for _ in 0..8 {
                    let read = capture.read(now);
                    if matches!(read, AudioRead::Pending) {
                        break;
                    }
                    let lost = matches!(read, AudioRead::Lost { .. });
                    match &read {
                        AudioRead::Block(block) => {
                            input_state = AudioState::Signal;
                            drops = block.dropped_blocks;
                            for &value in &block.interleaved {
                                peak = peak.max(value.abs());
                                square += value * value;
                                samples += 1;
                            }
                        }
                        AudioRead::Silent { .. } => input_state = AudioState::Silent,
                        AudioRead::Lost { .. } => input_state = AudioState::Lost,
                        AudioRead::Pending => {}
                    }
                    beat.feed(read, now);
                    if lost {
                        break;
                    }
                }
                let frame = beat.analysis_frame();
                session.publish_monitor(
                    Telemetry {
                        version: Constant,
                        seq: 0.into(),
                        t_ms: now.into(),
                        session_id: None,
                        monitor_id: Some(id.clone()),
                        grid: wire_grid(beat.snapshot(now)),
                        meter: Meter {
                            input_state: input_state.clone(),
                            rms_dbfs: dbfs((square / samples.max(1) as f32).sqrt()),
                            peak_dbfs: dbfs(peak),
                            clipping: peak >= 1.0,
                            energy: frame.map_or_else(
                                || [0.into(), 0.into(), 0.into(), 0.into()],
                                |frame| frame.band_energy.map(number),
                            ),
                            audio_drops: drops.into(),
                        },
                        lamps: Vec::new(),
                        frame_drops: 0.into(),
                        pacing_skips: 0.into(),
                        scheduler_late_ms: 0.into(),
                        limited: false,
                        section: TelemetrySection::Unknown,
                        section_confidence: 0.into(),
                    },
                    frame,
                );
            }
        });
        self.task = Some((stop, task));
        Ok(Some(monitor))
    }
}
