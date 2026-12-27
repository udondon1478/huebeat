//! CPAL capture for line inputs and WASAPI loopback.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample};
use serde::Serialize;

mod probe;
mod source;
pub use probe::{monitor_all, OpenReason, Probe};
pub use source::{diagnostics, CpalAudioSource, InputMeter};

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("device not found or ambiguous: {0}")]
    DeviceNotFound(String),
    #[error("no supported config for device {0}")]
    NoConfig(String),
    #[error("invalid selection for {0} input channels")]
    InvalidChannels(u16),
    #[error("cpal error: {0}")]
    Cpal(String),
    #[error("capture open {0:?}: {1}")]
    Open(OpenReason, String),
}

pub type Result<T> = std::result::Result<T, CaptureError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Loopback,
    Input,
}

impl DeviceKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Loopback => "loopback:",
            Self::Input => "input:",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub is_default: bool,
    pub channels: u16,
}

pub fn list_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let mut out = Vec::new();
    for kind in [DeviceKind::Loopback, DeviceKind::Input] {
        let default = default_endpoint(&host, kind).and_then(|d| d.id().ok());
        if let Ok(devices) = endpoints(&host, kind) {
            for device in devices {
                let (Ok(id), Ok(config)) = (device.id(), configuration(&device, kind)) else {
                    continue;
                };
                out.push(AudioDeviceInfo {
                    id: stable_id(kind, &id),
                    name: device.to_string(),
                    kind,
                    is_default: default.as_ref() == Some(&id),
                    channels: config.channels(),
                });
            }
        }
    }
    out
}

fn stable_id(kind: DeviceKind, id: &cpal::DeviceId) -> String {
    format!("{}id:{id}", kind.prefix())
}

fn default_endpoint(host: &cpal::Host, kind: DeviceKind) -> Option<cpal::Device> {
    match kind {
        DeviceKind::Loopback => host.default_output_device(),
        DeviceKind::Input => host.default_input_device(),
    }
}

fn endpoints(host: &cpal::Host, kind: DeviceKind) -> Result<impl Iterator<Item = cpal::Device>> {
    match kind {
        DeviceKind::Loopback => host.output_devices(),
        DeviceKind::Input => host.input_devices(),
    }
    .map_err(probe::classify)
}

fn resolve(
    host: &cpal::Host,
    kind: DeviceKind,
    selector: Option<&str>,
) -> Result<(cpal::Device, cpal::DeviceId)> {
    let missing = || CaptureError::DeviceNotFound(selector.unwrap_or("default").into());
    let device = match selector {
        None => {
            // WASAPI's default handle resolves dynamically. Reopen the ID
            // as a concrete endpoint before querying the format or starting.
            let id = default_endpoint(host, kind)
                .and_then(|device| device.id().ok())
                .ok_or_else(missing)?;
            let device = host.device_by_id(&id).ok_or_else(missing)?;
            return Ok((device, id));
        }
        Some(selector) => {
            let name = selector.strip_prefix(kind.prefix()).unwrap_or(selector);
            if let Some(raw) = name.strip_prefix("id:") {
                let id = raw.parse().map_err(|_| missing())?;
                let device = host.device_by_id(&id).ok_or_else(missing)?;
                let supports_direction = match kind {
                    DeviceKind::Loopback => device.supports_output(),
                    DeviceKind::Input => device.supports_input(),
                };
                if !supports_direction {
                    return Err(missing());
                }
                return Ok((device, id));
            }
            let mut matches = endpoints(host, kind)?.filter(|d| d.to_string() == name);
            let device = matches.next().ok_or_else(missing)?;
            if matches.next().is_some() {
                return Err(missing());
            }
            device
        }
    };
    let id = device.id().map_err(probe::classify)?;
    Ok((device, id))
}

fn configuration(device: &cpal::Device, kind: DeviceKind) -> Result<cpal::SupportedStreamConfig> {
    match kind {
        DeviceKind::Loopback => device.default_output_config(),
        DeviceKind::Input => device.default_input_config(),
    }
    .map_err(probe::classify)
}

fn selected_channels(channels: u16, pair: Option<[u16; 2]>) -> Result<Vec<usize>> {
    match pair {
        Some([a, b]) if a < channels && b < channels => Ok(vec![a as usize, b as usize]),
        None if channels > 0 => Ok((0..channels.min(2) as usize).collect()),
        _ => Err(CaptureError::InvalidChannels(channels)),
    }
}

fn select_samples<T: Sample>(data: &[T], channels: usize, selection: &[usize], out: &mut Vec<f32>)
where
    f32: FromSample<T>,
{
    out.clear();
    for frame in data.chunks_exact(channels) {
        out.extend(selection.iter().map(|&channel| {
            let value = f32::from_sample(frame[channel]);
            if value.is_finite() {
                value
            } else {
                0.0
            }
        }));
    }
}

/// Running capture stream. Dropping the handle stops capture.
pub struct CaptureHandle {
    _stream: cpal::Stream,
    pub sample_rate: u32,
}

fn build_stream(
    device: &cpal::Device,
    config: cpal::SupportedStreamConfig,
    selection: Vec<usize>,
    mut on_samples: impl FnMut(&[f32], &cpal::InputCallbackInfo) + Send + 'static,
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<CaptureHandle> {
    let sample_rate = config.sample_rate();
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let stream_config = config.into();
    let mut selected = Vec::with_capacity(8192);
    macro_rules! build {
        ($sample:ty) => {
            device.build_input_stream(
                stream_config,
                move |data: &[$sample], info| {
                    select_samples(data, channels, &selection, &mut selected);
                    on_samples(&selected, info);
                },
                on_error,
                None,
            )
        };
    }
    let stream = match format {
        cpal::SampleFormat::F32 => build!(f32),
        cpal::SampleFormat::F64 => build!(f64),
        cpal::SampleFormat::I8 => build!(i8),
        cpal::SampleFormat::I16 => build!(i16),
        cpal::SampleFormat::I24 => build!(cpal::I24),
        cpal::SampleFormat::I32 => build!(i32),
        cpal::SampleFormat::U8 => build!(u8),
        cpal::SampleFormat::U16 => build!(u16),
        cpal::SampleFormat::U24 => build!(cpal::U24),
        cpal::SampleFormat::U32 => build!(u32),
        cpal::SampleFormat::I64 => build!(i64),
        cpal::SampleFormat::U64 => build!(u64),
        _ => {
            return Err(CaptureError::Open(
                OpenReason::Format,
                format!("unsupported sample format {format:?}"),
            ))
        }
    }
    .map_err(probe::classify)?;
    stream.play().map_err(probe::classify)?;
    Ok(CaptureHandle {
        _stream: stream,
        sample_rate,
    })
}

/// Legacy mono callback used by the original engine.
pub fn start_capture(
    device_id: Option<&str>,
    mut on_samples: impl FnMut(&[f32]) + Send + 'static,
) -> Result<CaptureHandle> {
    let host = cpal::default_host();
    let kind = if device_id.is_some_and(|id| id.starts_with(DeviceKind::Input.prefix())) {
        DeviceKind::Input
    } else {
        DeviceKind::Loopback
    };
    let (device, _) = resolve(&host, kind, device_id)?;
    let config = configuration(&device, kind)?;
    let channels = config.channels() as usize;
    let mut mono = Vec::with_capacity(4096);
    build_stream(
        &device,
        config,
        (0..channels).collect(),
        move |samples, _| {
            mono.clear();
            mono.extend(
                samples
                    .chunks_exact(channels)
                    .map(|frame| frame.iter().sum::<f32>() / channels as f32),
            );
            on_samples(&mono);
        },
        |e| tracing::error!("audio stream error: {e}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meters_and_analysis_only_see_selected_channels() {
        let data = [0.1, 0.2, 1.0, -0.4, 0.2, 0.1, 1.0, 0.4];
        let mut output = Vec::new();
        let selection = selected_channels(4, Some([3, 0])).unwrap();
        select_samples(&data, 4, &selection, &mut output);
        assert_eq!(output, [-0.4, 0.1, 0.4, 0.2]);
        assert_eq!(selected_channels(4, None).unwrap(), [0, 1]);
        assert_eq!(selected_channels(1, None).unwrap(), [0]);
        assert!(selected_channels(4, Some([1, 4])).is_err());
    }
}
