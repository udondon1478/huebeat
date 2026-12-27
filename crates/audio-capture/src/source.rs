use super::*;
use core_types::{AudioBlock, AudioRead, AudioSource, Clock, InputSelection, Operation, PortError};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver},
    Arc,
};

static OPEN: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static PEAK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn diagnostics() -> String {
    format!(
        "{} peak={}",
        OPEN.lock().unwrap(),
        f32::from_bits(PEAK.load(Ordering::Relaxed))
    )
}
const PROBE_MS: u64 = 500;
const GAP_MS: u64 = 120;
const QUIET: f32 = 0.001;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputMeter {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub clipped: bool,
    pub dropped_blocks: u64,
}

impl InputMeter {
    pub(super) fn measure(samples: &[f32], dropped_blocks: u64) -> Self {
        Self::from_samples(samples.iter().copied(), dropped_blocks)
    }
    pub(super) fn from_samples(samples: impl Iterator<Item = f32>, dropped_blocks: u64) -> Self {
        let (mut peak, mut power, mut n) = (0_f32, 0., 0_u32);
        for x in samples {
            peak = peak.max(x.abs());
            power += x * x;
            n += 1;
        }
        power /= n.max(1) as f32;
        Self {
            rms_dbfs: 10.0 * power.max(1e-12).log10(),
            peak_dbfs: 20.0 * peak.max(1e-6).log10(),
            // Positive full scale of 16-bit PCM is just below 1.0.
            clipped: peak >= 32_767.0 / 32_768.0,
            dropped_blocks,
        }
    }
}

struct Timeline {
    rate: u32,
    next_sample: u64,
    sample_offset: u64,
    until_ms: u64,
    silent_since: Option<u64>,
    meter: InputMeter,
}

impl Timeline {
    fn new(started_at: u64, rate: u32) -> Self {
        Self {
            rate,
            next_sample: 0,
            sample_offset: 0,
            until_ms: started_at,
            silent_since: None,
            meter: InputMeter::measure(&[], 0),
        }
    }

    fn read(
        &mut self,
        block: Option<AudioBlock>,
        now: u64,
        dropped: u64,
        silence_amplitude: f32,
    ) -> AudioRead {
        if let Some(mut block) = block {
            let frames = (block.interleaved.len() / block.channels as usize) as u64;
            let gap_ms = block.captured_at_ms.saturating_sub(self.until_ms);
            // Callback counts cover dropped packets. Use elapsed time when
            // the endpoint sends no callbacks during a longer gap.
            if gap_ms >= GAP_MS {
                let clock_sample = self.next_sample + gap_ms * u64::from(self.rate) / 1000;
                self.sample_offset = self
                    .sample_offset
                    .max(clock_sample.saturating_sub(block.first_sample));
            }
            block.first_sample = (block.first_sample + self.sample_offset).max(self.next_sample);
            block.dropped_blocks = dropped;
            // Preserve the device timestamp. Clamping it to the previous
            // packet's nominal end hides fast devices and compounds jitter.
            self.next_sample = block.first_sample + frames;
            self.until_ms = block.captured_at_ms + frames * 1000 / self.rate as u64;
            self.meter = InputMeter::measure(&block.interleaved, dropped);
            PEAK.fetch_max(
                10f32.powf(self.meter.peak_dbfs / 20.).to_bits(),
                Ordering::Relaxed,
            );
            if block
                .interleaved
                .iter()
                .any(|s| s.abs() >= silence_amplitude)
            {
                self.silent_since = None;
                return AudioRead::Block(block);
            }
            let since = *self.silent_since.get_or_insert(block.captured_at_ms);
            if now.saturating_sub(since) < GAP_MS {
                return AudioRead::Block(block);
            }
            return AudioRead::Silent {
                since_ms: since,
                next_sample: self.next_sample,
            };
        }
        self.meter.dropped_blocks = dropped;
        if now < self.until_ms.saturating_add(GAP_MS) {
            return AudioRead::Pending;
        }
        let since = *self.silent_since.get_or_insert(self.until_ms);
        let next_sample =
            self.next_sample + (now - self.until_ms - GAP_MS) * u64::from(self.rate) / 1000;
        self.meter = InputMeter::measure(&[], dropped);
        AudioRead::Silent {
            since_ms: since,
            next_sample,
        }
    }
}

struct Running {
    _stream: CaptureHandle,
    kind: DeviceKind,
    id: cpal::DeviceId,
    blocks: Receiver<AudioBlock>,
    errors: Receiver<String>,
    dropped: Arc<AtomicU64>,
    timeline: Timeline,
    endpoint: EndpointStatus,
}

/// Open and poll this source during preparation for the input meter.
/// Keep the resolved endpoint ID when reopening for a show or after a loss.
pub struct CpalAudioSource {
    clock: Arc<dyn Clock>,
    silence_amplitude: f32,
    running: Option<Running>,
}

impl CpalAudioSource {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            silence_amplitude: QUIET,
            running: None,
        }
    }

    pub fn set_silence_dbfs(&mut self, dbfs: f32) {
        if dbfs.is_finite() {
            self.silence_amplitude = 10.0_f32.powf(dbfs.clamp(-120.0, 0.0) / 20.0);
        }
    }

    pub fn meter(&self) -> Option<InputMeter> {
        self.running.as_ref().map(|r| r.timeline.meter)
    }

    pub fn endpoint_id(&self) -> Option<String> {
        self.running.as_ref().map(|r| stable_id(r.kind, &r.id))
    }

    pub fn sample_rate(&self) -> Option<u32> {
        self.running.as_ref().map(|r| r.timeline.rate)
    }

    /// Whether the last observed default differs from the default at open.
    pub fn default_changed(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|r| r.endpoint.default_changed)
    }

    /// Resolve a persisted ID, including unambiguous legacy names.
    pub fn resolve_id(kind: DeviceKind, id: Option<&str>) -> Result<String> {
        if kind == DeviceKind::Input && id.is_none() {
            return Err(CaptureError::DeviceNotFound("select a line input".into()));
        }
        let (_, id) = resolve(&cpal::default_host(), kind, id)?;
        Ok(stable_id(kind, &id))
    }
}

fn port_error(message: impl ToString, retryable: bool) -> PortError {
    PortError {
        kind: core_types::PortErrorKind::InputLost,
        message: message.to_string(),
        retryable,
    }
}

struct EndpointStatus {
    initial_default: Option<cpal::DeviceId>,
    last_probe: u64,
    default_changed: bool,
    lost: Option<(u64, String)>,
}

impl EndpointStatus {
    fn new(initial_default: Option<cpal::DeviceId>, now: u64) -> Self {
        Self {
            initial_default,
            last_probe: now,
            default_changed: false,
            lost: None,
        }
    }

    fn probe(
        &mut self,
        now: u64,
        pinned: &cpal::DeviceId,
        default: Option<cpal::DeviceId>,
        mut devices: impl Iterator<Item = cpal::DeviceId>,
    ) {
        self.default_changed = default != self.initial_default;
        if !devices.any(|id| &id == pinned) {
            self.fail(now, "selected audio endpoint is unavailable".into());
        }
    }

    fn fail(&mut self, now: u64, reason: String) {
        self.lost.get_or_insert((now, reason));
    }

    fn notification(&self) -> Option<AudioRead> {
        let (at_ms, reason) = self.lost.as_ref()?;
        Some(AudioRead::Lost {
            at_ms: *at_ms,
            reason: reason.clone(),
        })
    }
}

impl AudioSource for CpalAudioSource {
    fn selected_device_id(&self) -> Option<String> {
        self.endpoint_id()
    }
    fn open(
        &mut self,
        input: &InputSelection,
        operation: &Operation,
    ) -> std::result::Result<(), PortError> {
        let started_at = self.clock.now_ms();
        if operation.is_finished(started_at) {
            return Err(port_error("capture open cancelled or expired", true));
        }
        let (kind, id, pair) = match input {
            InputSelection::Loopback {
                device_id,
                channels,
            } => (DeviceKind::Loopback, device_id.as_deref(), *channels),
            InputSelection::Line {
                device_id,
                channels,
            } => {
                let (Some(device_id), Some(channels)) = (device_id.as_deref(), *channels) else {
                    return Err(port_error(
                        "select a line input device and channel pair",
                        false,
                    ));
                };
                (DeviceKind::Input, Some(device_id), Some(channels))
            }
            InputSelection::Synthetic { .. } => {
                return Err(port_error("use the synthetic source for this input", false))
            }
        };
        let host = cpal::default_host();
        PEAK.store(0, Ordering::Relaxed);
        *OPEN.lock().unwrap() = format!("input={kind:?} stage=resolve");
        let (device, id) = resolve(&host, kind, id).map_err(|e| port_error(e, true))?;
        let initial_default = default_endpoint(&host, kind).and_then(|d| d.id().ok());
        OPEN.lock().unwrap().push_str(" stage=format");
        let config = configuration(&device, kind).map_err(|e| port_error(e, true))?;
        OPEN.lock().unwrap().push_str(&format!(
            " channels={} hz={} format={:?} stage=selection",
            config.channels(),
            config.sample_rate(),
            config.sample_format()
        ));
        let selection =
            selected_channels(config.channels(), pair).map_err(|e| port_error(e, false))?;
        let channels = selection.len() as u16;
        let sample_rate = config.sample_rate();
        let (send, blocks) = mpsc::sync_channel(32);
        let (send_error, errors) = mpsc::sync_channel(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let dropped_callback = dropped.clone();
        let dropped_error = dropped.clone();
        let clock = self.clock.clone();
        let mut first_sample = 0;
        OPEN.lock().unwrap().push_str(" stage=open");
        let stream = build_stream(
            &device,
            config,
            selection,
            move |samples, info| {
                if samples.is_empty() {
                    return;
                }
                let stamp = info.timestamp();
                let age = stamp.callback.duration_since(stamp.capture).as_millis() as u64;
                let captured_at_ms = clock.now_ms().saturating_sub(age);
                let block = AudioBlock {
                    captured_at_ms,
                    first_sample,
                    sample_rate,
                    channels,
                    interleaved: samples.to_vec(),
                    dropped_blocks: dropped_callback.load(Ordering::Relaxed),
                };
                first_sample += (samples.len() / channels as usize) as u64;
                if send.try_send(block).is_err() {
                    dropped_callback.fetch_add(1, Ordering::Relaxed);
                }
            },
            move |error| match error.kind() {
                cpal::ErrorKind::Xrun => {
                    dropped_error.fetch_add(1, Ordering::Relaxed);
                }
                cpal::ErrorKind::RealtimeDenied => {}
                _ => {
                    let _ = send_error.try_send(error.to_string());
                }
            },
        )
        .map_err(|e| port_error(e, true))?;
        if operation.is_finished(self.clock.now_ms()) {
            return Err(port_error("capture open cancelled or expired", true));
        }
        OPEN.lock().unwrap().push_str(" ok=true");
        self.running = Some(Running {
            _stream: stream,
            kind,
            id,
            blocks,
            errors,
            dropped,
            timeline: Timeline::new(started_at, sample_rate),
            endpoint: EndpointStatus::new(initial_default, started_at),
        });
        Ok(())
    }

    fn read(&mut self, now_ms: u64) -> std::result::Result<AudioRead, PortError> {
        let r = self
            .running
            .as_mut()
            .ok_or_else(|| port_error("capture is closed", false))?;
        if r.endpoint.lost.is_none() {
            if let Ok(reason) = r.errors.try_recv() {
                r.endpoint.fail(now_ms, reason);
            } else if now_ms.saturating_sub(r.endpoint.last_probe) >= PROBE_MS {
                r.endpoint.last_probe = now_ms;
                let host = cpal::default_host();
                if let Ok(devices) = endpoints(&host, r.kind) {
                    let default = default_endpoint(&host, r.kind).and_then(|d| d.id().ok());
                    r.endpoint
                        .probe(now_ms, &r.id, default, devices.filter_map(|d| d.id().ok()));
                }
            }
        }
        if let Some(lost) = r.endpoint.notification() {
            r.timeline.meter = InputMeter::measure(&[], r.dropped.load(Ordering::Relaxed));
            return Ok(lost);
        }
        let block = r.blocks.try_recv().ok();
        // A line endpoint should still deliver samples during silence.
        // WASAPI loopback legitimately stops callbacks when playback stops.
        if matches!(r.kind, DeviceKind::Input)
            && block.is_none()
            && now_ms.saturating_sub(r.timeline.until_ms) >= 2000
        {
            return Ok(AudioRead::Lost {
                at_ms: now_ms,
                reason: "No input callbacks".into(),
            });
        }
        Ok(r.timeline.read(
            block,
            now_ms,
            r.dropped.load(Ordering::Relaxed),
            self.silence_amplitude,
        ))
    }

    fn close(&mut self) -> std::result::Result<(), PortError> {
        self.running = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(at: u64, first: u64, amplitude: f32) -> AudioBlock {
        AudioBlock {
            captured_at_ms: at,
            first_sample: first,
            sample_rate: 48_000,
            channels: 2,
            interleaved: vec![amplitude; 960],
            dropped_blocks: 0,
        }
    }

    #[test]
    fn fake_packets_stop_and_resume_with_consistent_sample_positions() {
        let mut timeline = Timeline::new(1000, 48_000);
        assert!(matches!(
            timeline.read(Some(block(1000, 0, 0.5)), 1010, 0, QUIET),
            AudioRead::Block(AudioBlock {
                first_sample: 0,
                captured_at_ms: 1000,
                ..
            })
        ));
        assert!((timeline.meter.rms_dbfs + 6.0206).abs() < 0.01);
        assert!((timeline.meter.peak_dbfs + 6.0206).abs() < 0.01);
        assert!(!timeline.meter.clipped);
        assert_eq!(timeline.read(None, 1040, 0, QUIET), AudioRead::Pending);
        assert_eq!(
            timeline.read(None, 2000, 2, QUIET),
            AudioRead::Silent {
                since_ms: 1010,
                next_sample: 42_240,
            }
        );
        assert_eq!(timeline.meter, InputMeter::measure(&[], 2));
        let resumed = timeline.read(Some(block(2000, 480, 1.0)), 2010, 2, QUIET);
        assert!(matches!(
            resumed,
            AudioRead::Block(AudioBlock {
                captured_at_ms: 2000,
                first_sample: 48_000,
                dropped_blocks: 2,
                ..
            })
        ));
        assert!(timeline.meter.clipped);
        assert_eq!(timeline.meter.peak_dbfs, 0.0);
        let after_drop = timeline.read(Some(block(2020, 1440, 0.5)), 2030, 3, QUIET);
        assert!(matches!(
            after_drop,
            AudioRead::Block(AudioBlock {
                captured_at_ms: 2020,
                first_sample: 48_960,
                dropped_blocks: 3,
                ..
            })
        ));
    }

    #[test]
    fn silent_callbacks_and_no_callbacks_share_the_silent_timeline() {
        let mut timeline = Timeline::new(0, 48_000);
        for time in (0..140).step_by(10) {
            let quiet = timeline.read(Some(block(time, time * 48, 0.0)), time + 10, 0, QUIET);
            if time >= 110 {
                assert_eq!(
                    quiet,
                    AudioRead::Silent {
                        since_ms: 0,
                        next_sample: (time + 10) * 48
                    }
                );
            }
        }
        assert_eq!(
            timeline.read(None, 500, 0, QUIET),
            AudioRead::Silent {
                since_ms: 0,
                next_sample: 18_240,
            }
        );
    }

    #[test]
    fn fake_default_change_keeps_pinned_endpoint_until_disconnection() {
        let host = cpal::default_host().id();
        let pinned = cpal::DeviceId::new(host, "original");
        let other = cpal::DeviceId::new(host, "different");
        let encoded = stable_id(DeviceKind::Loopback, &pinned);
        assert_eq!(
            encoded
                .strip_prefix("loopback:id:")
                .unwrap()
                .parse::<cpal::DeviceId>()
                .unwrap(),
            pinned
        );
        let mut status = EndpointStatus::new(Some(pinned.clone()), 0);
        status.probe(
            500,
            &pinned,
            Some(other.clone()),
            [pinned.clone(), other.clone()].into_iter(),
        );
        assert!(status.default_changed);
        assert!(status.notification().is_none());
        status.probe(1000, &pinned, Some(other.clone()), [other].into_iter());
        let lost = status.notification().unwrap();
        assert_eq!(
            lost,
            AudioRead::Lost {
                at_ms: 1000,
                reason: "selected audio endpoint is unavailable".into()
            }
        );
        status.fail(1020, "stream invalidated".into());
        assert_eq!(status.notification(), Some(lost));
    }

    #[test]
    fn multichannel_line_meter_reads_only_the_pair_at_supported_rates() {
        for rate in [44_100, 48_000, 96_000] {
            let mut timeline = Timeline::new(0, rate);
            let selection = selected_channels(8, Some([4, 6])).unwrap();
            let mut selected = Vec::new();
            let frames = rate / 100;
            for (i, amplitude) in [0.01_f32, 0.8, 1.0].into_iter().enumerate() {
                let input = [1.0, -1.0, 0.2, 0.3, amplitude, -1.0, -amplitude, 0.9];
                select_samples(&input.repeat(frames as usize), 8, &selection, &mut selected);
                let at = i as u64 * 10;
                let packet = AudioBlock {
                    captured_at_ms: at,
                    first_sample: i as u64 * u64::from(frames),
                    sample_rate: rate,
                    channels: 2,
                    interleaved: selected.clone(),
                    dropped_blocks: 0,
                };
                assert!(matches!(timeline.read(Some(packet), at + 10, 0, QUIET),
                    AudioRead::Block(AudioBlock { sample_rate, channels: 2, .. }) if sample_rate == rate));
                let expected_dbfs = 20.0 * amplitude.log10();
                assert!((timeline.meter.rms_dbfs - expected_dbfs).abs() < 0.01);
                assert!((timeline.meter.peak_dbfs - expected_dbfs).abs() < 0.01);
                assert_eq!(timeline.meter.clipped, amplitude == 1.0);
            }
        }
    }

    #[test]
    fn incomplete_line_selection_is_rejected_before_opening_an_endpoint() {
        let clock = Arc::new(core_types::sim::ManualClock::default());
        let mut source = CpalAudioSource::new(clock);
        let operation = Operation {
            deadline_ms: 1000,
            cancellation: core_types::Cancellation::default(),
        };
        for (device_id, channels) in [
            (None, None),
            (None, Some([0, 1])),
            (Some("input:some-device".to_owned()), None),
        ] {
            let result = source.open(
                &InputSelection::Line {
                    device_id,
                    channels,
                },
                &operation,
            );
            assert_eq!(
                result,
                Err(port_error(
                    "select a line input device and channel pair",
                    false
                ))
            );
            assert!(source.endpoint_id().is_none());
        }
        assert!(CpalAudioSource::resolve_id(DeviceKind::Input, None).is_err());
    }

    #[test]
    fn review_two_hours_of_drift_is_never_reanchored() {
        for ppm in [-100i64, -50, -20, 20, 50, 100] {
            let mut timeline = Timeline::new(0, 48_000);
            let mut expected = None;
            let mut breaks = 0;
            let blocks = 2 * 3600 * 100u64;
            let mut last = 0;
            for i in 0..blocks {
                // Each 10 ms device packet takes 10 ms * (1 - ppm/1e6) of real time.
                let at = (i as i64 * 10 * (1_000_000 - ppm) / 1_000_000) as u64;
                let AudioRead::Block(b) =
                    timeline.read(Some(block(at, i * 480, 0.5)), at + 10, 0, QUIET)
                else {
                    panic!()
                };
                if expected.is_some_and(|e| e != b.first_sample) {
                    breaks += 1;
                }
                expected = Some(b.first_sample + 480);
                assert_eq!(b.captured_at_ms, at);
                last = at;
            }
            assert_eq!(breaks, 0);
            println!(
                "ppm={ppm} breaks={breaks} listener_minus_real_ms={}",
                (blocks as i64 - 1) * 10 - last as i64
            );
        }
    }
}
