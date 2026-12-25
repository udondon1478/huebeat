//! Provisional wire settings inherited from the legacy implementation.
//! Hue's primary specification and target firmware still need to confirm
//! the DTLS settings, frame cadence, RGB transfer, and PSK identity.

use std::time::Duration;

use core_types::{legacy_preview, LegacyLightFrame, LightFrame};
use webrtc_dtls::cipher_suite::CipherSuiteId;

pub const PORT: u16 = 2100;
pub const FRAME_INTERVAL: Duration = Duration::from_millis(20);
pub const CIPHER_SUITE: CipherSuiteId = CipherSuiteId::Tls_Psk_With_Aes_128_Gcm_Sha256;

/// The application ID from authenticated CLIP is the sole candidate.
pub fn psk_identity(application_id: &str) -> Vec<u8> {
    application_id.as_bytes().to_vec()
}

pub fn rgb_frame(frame: &LightFrame) -> LegacyLightFrame {
    legacy_preview(frame)
}

pub fn rgb_component(component: u8) -> [u8; 2] {
    (u16::from(component) * 257).to_be_bytes()
}
