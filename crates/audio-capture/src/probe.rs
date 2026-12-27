//! Setup only. Drop the probes before opening the selected performance stream.
use super::*;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenReason {
    Busy,
    Format,
    Missing,
    Permission,
    Other,
}
impl OpenReason {
    fn from_kind(kind: cpal::ErrorKind) -> Self {
        use cpal::ErrorKind::*;
        match kind {
            DeviceBusy => Self::Busy,
            UnsupportedConfig | InvalidInput => Self::Format,
            DeviceNotAvailable | DeviceChanged | StreamInvalidated => Self::Missing,
            PermissionDenied => Self::Permission,
            _ => Self::Other,
        }
    }
}
pub(super) fn classify(e: cpal::Error) -> CaptureError {
    CaptureError::Open(OpenReason::from_kind(e.kind()), e.to_string())
}
impl CaptureError {
    pub fn reason(&self) -> OpenReason {
        match self {
            Self::DeviceNotFound(_) => OpenReason::Missing,
            Self::NoConfig(_) | Self::InvalidChannels(_) => OpenReason::Format,
            Self::Open(r, _) => *r,
            Self::Cpal(_) => OpenReason::Other,
        }
    }
}
type Reading = std::result::Result<Vec<InputMeter>, OpenReason>;
pub struct Probe {
    pub device: AudioDeviceInfo,
    updated: Arc<Mutex<Option<std::time::Instant>>>,
    reading: Arc<Mutex<Reading>>,
    _stream: Option<CaptureHandle>,
}
impl Probe {
    pub fn fresh(&self) -> bool {
        self.updated
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250))
    }
    /// Per-channel meters, in hardware order. No PCM is retained.
    pub fn read(&self) -> Reading {
        self.reading.lock().unwrap().clone()
    }
}
pub fn monitor_all() -> Result<Vec<Probe>> {
    monitor(None)
}

impl Probe {
    /// Retry only this device, leaving healthy streams and their meters intact.
    pub fn retry(&mut self) {
        if self.read().is_ok() || self.device.id.is_empty() {
            return;
        }
        if let Ok(mut reopened) = monitor(Some(&self.device.id)) {
            if let Some(p) = reopened
                .pop()
                .filter(|p| p.device.channels == self.device.channels)
            {
                *self = p;
            }
        }
    }
}

fn monitor(only: Option<&str>) -> Result<Vec<Probe>> {
    let host = cpal::default_host();
    let mut probes = Vec::new();
    for kind in [DeviceKind::Loopback, DeviceKind::Input] {
        let default = default_endpoint(&host, kind).and_then(|d| d.id().ok());
        for device in endpoints(&host, kind)? {
            let id = device.id().ok();
            let mut info = AudioDeviceInfo {
                name: device.to_string(),
                kind,
                id: id.as_ref().map(|i| stable_id(kind, i)).unwrap_or_default(),
                is_default: id.is_some() && id == default,
                channels: 0,
            };
            if only.is_some_and(|id| id != info.id) {
                continue;
            }
            let reading = Arc::new(Mutex::new(Err(OpenReason::Missing)));
            let updated = Arc::new(Mutex::new(None));
            let callback = updated.clone();
            let data = reading.clone();
            let fail = reading.clone();
            let stream = (|| {
                if id.is_none() {
                    return Err(CaptureError::DeviceNotFound(String::new()));
                }
                let config = configuration(&device, kind)?;
                info.channels = config.channels();
                let n = info.channels as usize;
                if n == 0 {
                    return Err(CaptureError::InvalidChannels(0));
                }
                *reading.lock().unwrap() = Ok(vec![InputMeter::measure(&[], 0); n]);
                build_stream(
                    &device,
                    config,
                    (0..n).collect(),
                    move |samples, _| {
                        if let Ok(mut t) = callback.try_lock() {
                            *t = Some(std::time::Instant::now());
                        }
                        if let Ok(mut lock) = data.try_lock() {
                            if let Ok(meters) = lock.as_mut() {
                                for (i, meter) in meters.iter_mut().enumerate() {
                                    *meter = InputMeter::from_samples(
                                        samples.iter().skip(i).step_by(n).copied(),
                                        0,
                                    );
                                }
                            }
                        }
                    },
                    move |e| {
                        if !matches!(
                            e.kind(),
                            cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied
                        ) {
                            *fail.lock().unwrap() = Err(OpenReason::from_kind(e.kind()));
                        }
                    },
                )
            })();
            if let Err(e) = &stream {
                *reading.lock().unwrap() = Err(e.reason())
            }
            probes.push(Probe {
                device: info,
                updated,
                reading,
                _stream: stream.ok(),
            });
        }
    }
    Ok(probes)
}
#[test]
fn distinguishes_open_failures() {
    use cpal::ErrorKind::*;
    for (k, r) in [
        (DeviceBusy, OpenReason::Busy),
        (UnsupportedConfig, OpenReason::Format),
        (DeviceNotAvailable, OpenReason::Missing),
    ] {
        assert_eq!(classify(cpal::Error::new(k)).reason(), r);
    }
}
