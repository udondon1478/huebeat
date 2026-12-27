//! Provisional wire settings inherited from the legacy implementation.
//! Hue's primary specification and target firmware still need to confirm
//! the DTLS settings, frame cadence, RGB transfer, and PSK identity.

use std::time::Duration;

use webrtc_dtls::cipher_suite::CipherSuiteId;

pub const PORT: u16 = 2100;
pub const FRAME_INTERVAL: Duration = Duration::from_millis(20);
pub const CIPHER_SUITE: CipherSuiteId = CipherSuiteId::Tls_Psk_With_Aes_128_Gcm_Sha256;

/// The application ID from authenticated CLIP is the sole candidate.
pub fn psk_identity(application_id: &str) -> Vec<u8> {
    application_id.as_bytes().to_vec()
}

pub fn linear_rgb_component(component: f32) -> [u8; 2] {
    let linear = component.clamp(0.0, 1.0);
    let srgb = if linear <= 0.0031308 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    ((srgb * f32::from(u16::MAX)).round() as u16).to_be_bytes()
}

pub fn rgb_component(component: u8) -> [u8; 2] {
    (u16::from(component) * 257).to_be_bytes()
}
