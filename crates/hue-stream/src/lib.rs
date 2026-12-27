//! Hue Entertainment API streaming: DTLS 1.2 with PSK
//! (TLS_PSK_WITH_AES_128_GCM_SHA256) over UDP port 2100,
//! sending HueStream v2 binary frames. See the provisional wire settings.

use std::sync::Arc;
use std::{
    future::Future,
    net::{IpAddr, SocketAddr},
};

use core_types::{Delivery, LegacyLightFrame, LightFrame, MonotonicMs, Submission};
use webrtc_dtls::config::Config;
use webrtc_dtls::conn::DTLSConn;
use webrtc_util::Conn;

#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    #[error("DTLS timeout")]
    Timeout,
    #[error("unknown PSK identity")]
    Identity,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("DTLS handshake or send failed")]
    Dtls,
    #[error("invalid bridge address or missing application identity")]
    BadEndpoint,
    #[error("invalid client key (expected 32 hex chars)")]
    BadClientKey,
    #[error("entertainment configuration id must be 36 chars, got {0}")]
    BadConfigId(usize),
}

pub type Result<T> = std::result::Result<T, StreamError>;

pub mod unverified;
const PROTOCOL_NAME: &[u8; 9] = b"HueStream";
/// Max channels per HueStream v2 frame.
pub const MAX_CHANNELS: usize = 20;

fn decode_hex(s: &str) -> Result<Vec<u8>> {
    if s.len() != 32 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(StreamError::BadClientKey);
    }
    Ok((0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect())
}

/// Build one HueStream v2 packet (RGB color space, 16-bit per component).
pub fn encode_frame(config_id: &str, sequence: u8, frame: &LegacyLightFrame) -> Result<Vec<u8>> {
    let mut buf = packet_header(config_id, sequence)?;
    for (channel_id, color) in frame.channels.iter().take(MAX_CHANNELS) {
        buf.push(*channel_id);
        for c in [color.r, color.g, color.b] {
            buf.extend_from_slice(&unverified::rgb_component(c));
        }
    }
    Ok(buf)
}

fn packet_header(config_id: &str, sequence: u8) -> Result<Vec<u8>> {
    if config_id.len() != 36 {
        return Err(StreamError::BadConfigId(config_id.len()));
    }
    let mut buf = Vec::with_capacity(52 + 7 * MAX_CHANNELS);
    buf.extend_from_slice(PROTOCOL_NAME);
    buf.extend_from_slice(&[0x02, 0x00]); // version 2.0
    buf.push(sequence);
    buf.extend_from_slice(&[0x00, 0x00]); // reserved
    buf.push(0x00); // color space: RGB
    buf.push(0x00); // reserved
    buf.extend_from_slice(config_id.as_bytes());
    Ok(buf)
}

/// An open DTLS entertainment stream to a bridge.
///
/// Lifecycle: caller must first PUT `action: start` on the entertainment
/// configuration (see `hue-client`), then `HueStreamer::connect` within a
/// few seconds, then send frames continuously while CLIP confirms the
/// session, then `close` before the guarded CLIP stop and restoration.
pub struct HueStreamer {
    conn: Arc<DTLSConn>,
    config_id: String,
    sequence: u8,
    last_sent_at_ms: Option<MonotonicMs>,
}

impl HueStreamer {
    /// `application_id` is the value of the `hue-application-id` header
    /// (DTLS PSK identity); `client_key` is the 32-hex-char key from pairing.
    pub async fn connect(
        bridge_ip: &str,
        application_id: &str,
        client_key: &str,
        config_id: &str,
    ) -> Result<Self> {
        let ip: IpAddr = bridge_ip.parse().map_err(|_| StreamError::BadEndpoint)?;
        Self::connect_endpoint(
            SocketAddr::new(ip, unverified::PORT),
            application_id,
            client_key,
            config_id,
        )
        .await
    }

    pub async fn connect_endpoint(
        endpoint: SocketAddr,
        application_id: &str,
        client_key: &str,
        config_id: &str,
    ) -> Result<Self> {
        if config_id.len() != 36 {
            return Err(StreamError::BadConfigId(config_id.len()));
        }
        if application_id.is_empty() {
            return Err(StreamError::BadEndpoint);
        }
        // webrtc-dtls uses rustls internally; a process-level crypto
        // provider must be installed once or the handshake panics.
        static CRYPTO: std::sync::Once = std::sync::Once::new();
        CRYPTO.call_once(|| {
            let _ = rustls::crypto::ring::default_provider().install_default();
        });

        let psk = decode_hex(client_key)?;
        let bind_address = if endpoint.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let socket = tokio::net::UdpSocket::bind(bind_address).await?;
        socket.connect(endpoint).await?;

        let config = Config {
            psk: Some(Arc::new(move |_hint: &[u8]| Ok(psk.clone()))),
            psk_identity_hint: Some(unverified::psk_identity(application_id)),
            cipher_suites: vec![unverified::CIPHER_SUITE],
            server_name: endpoint.ip().to_string(),
            ..Default::default()
        };
        let conn = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            DTLSConn::new(Arc::new(socket), config, true, None),
        )
        .await
        .map_err(|_| StreamError::Timeout)?
        .map_err(|e| {
            let msg = e.to_string().to_ascii_lowercase();
            if msg.contains("unknown psk identity") || msg.contains("unknown_psk_identity") {
                StreamError::Identity
            } else if msg.contains("bad record mac") || msg.contains("bad_record_mac") {
                StreamError::BadClientKey
            } else {
                StreamError::Dtls
            }
        })?;
        Ok(Self {
            conn: Arc::new(conn),
            config_id: config_id.to_string(),
            sequence: 0,
            last_sent_at_ms: None,
        })
    }

    /// Resolves if the peer closes the DTLS connection or the receive path fails.
    /// A silent peer that sends no alert is still checked independently via CLIP.
    pub fn transport_closed(&self) -> impl Future<Output = ()> + Send + 'static {
        let conn = self.conn.clone();
        async move {
            let mut ignored = [0; 2048];
            while conn.read(&mut ignored, None).await.is_ok() {}
        }
    }

    pub async fn send(&mut self, frame: &LegacyLightFrame) -> Result<()> {
        let packet = encode_frame(&self.config_id, self.sequence, frame)?;
        self.sequence = self.sequence.wrapping_add(1);
        self.conn
            .send(&packet)
            .await
            .map_err(|_| StreamError::Dtls)?;
        Ok(())
    }

    /// Check pacing before computing or committing a frame to the governor.
    pub fn can_submit(&self, now_ms: MonotonicMs) -> bool {
        self.last_sent_at_ms.is_none_or(|last| {
            u128::from(now_ms.saturating_sub(last)) >= unverified::FRAME_INTERVAL.as_millis()
        })
    }

    /// DTLS acceptance is not physical delivery. Poll CLIP independently.
    pub async fn submit(&mut self, frame: &LightFrame, now_ms: MonotonicMs) -> Result<Submission> {
        if !self.can_submit(now_ms) {
            return Ok(Submission {
                delivery: Delivery::NotSent,
                last_sent_at_ms: self.last_sent_at_ms,
            });
        }
        self.submit_packet(frame, now_ms, false).await
    }

    /// Send black immediately for the channel IDs in the supplied frame.
    /// RGB values are ignored, so this path cannot bypass pacing for colors.
    pub async fn submit_forced_black(
        &mut self,
        frame: &LightFrame,
        now_ms: MonotonicMs,
    ) -> Result<Submission> {
        self.submit_packet(frame, now_ms, true).await
    }

    async fn submit_packet(
        &mut self,
        frame: &LightFrame,
        now_ms: MonotonicMs,
        black: bool,
    ) -> Result<Submission> {
        let mut packet = packet_header(&self.config_id, self.sequence)?;
        for channel in frame.channels.iter().take(MAX_CHANNELS) {
            packet.push(channel.channel_id);
            if black {
                packet.extend_from_slice(&[0; 6]);
            } else {
                for component in channel.rgb {
                    packet.extend_from_slice(&unverified::linear_rgb_component(component));
                }
            }
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.conn
            .send(&packet)
            .await
            .map_err(|_| StreamError::Dtls)?;
        self.last_sent_at_ms = Some(now_ms);
        Ok(Submission {
            delivery: Delivery::SentUnconfirmed,
            last_sent_at_ms: Some(now_ms),
        })
    }

    pub async fn close(self) {
        let _ = self.conn.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::Color;

    const CFG_ID: &str = "01234567-89ab-cdef-0123-456789abcdef";

    #[test]
    fn frame_layout() {
        let frame = LegacyLightFrame {
            channels: vec![(0, Color::new(255, 0, 128))],
        };
        let buf = encode_frame(CFG_ID, 7, &frame).unwrap();
        assert_eq!(&buf[0..9], b"HueStream");
        assert_eq!(&buf[9..11], &[0x02, 0x00]);
        assert_eq!(buf[11], 7); // sequence
        assert_eq!(buf[14], 0x00); // RGB color space
        assert_eq!(&buf[16..52], CFG_ID.as_bytes());
        assert_eq!(buf[52], 0); // channel id
        assert_eq!(&buf[53..55], &0xffffu16.to_be_bytes());
        assert_eq!(&buf[55..57], &0x0000u16.to_be_bytes());
        assert_eq!(&buf[57..59], &(128u16 * 257).to_be_bytes());
        assert_eq!(buf.len(), 52 + 7);
    }

    #[test]
    fn hex_decoding() {
        assert!(decode_hex("00ff").is_err());
        assert_eq!(
            decode_hex("000102030405060708090a0b0c0d0e0f").unwrap(),
            (0..16).collect::<Vec<u8>>()
        );
    }

    #[tokio::test]
    async fn loopback_dtls_sends_multiple_gradient_channels_without_confirming_delivery() {
        use core_types::LightChannel;
        use std::time::Duration;
        use tokio::{net::UdpSocket, time::timeout};

        let key = "000102030405060708090a0b0c0d0e0f";
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let endpoint = socket.local_addr().unwrap();
        // DTLSConn expects both UDP sockets to have a fixed peer. The
        // listener fixture learns the client peer without consuming a packet.
        let server = tokio::spawn(async move {
            let mut probe = [0; 2048];
            let (_, peer) = socket.peek_from(&mut probe).await.unwrap();
            socket.connect(peer).await.unwrap();
            let config = Config {
                psk: Some(Arc::new(move |identity| {
                    assert_eq!(identity, b"fixture-app");
                    Ok(decode_hex(key).unwrap())
                })),
                psk_identity_hint: Some(b"fixture-server".to_vec()),
                cipher_suites: vec![unverified::CIPHER_SUITE],
                ..Default::default()
            };
            let conn = DTLSConn::new(Arc::new(socket), config, false, None)
                .await
                .unwrap();
            let mut packet = [0; 128];
            let size = conn.recv(&mut packet).await.unwrap();
            let first = packet[..size].to_vec();
            let size = conn.recv(&mut packet).await.unwrap();
            (first, packet[..size].to_vec())
        });
        let mut client = timeout(
            Duration::from_secs(3),
            HueStreamer::connect_endpoint(endpoint, "fixture-app", key, CFG_ID),
        )
        .await
        .unwrap()
        .unwrap();
        let frame = LightFrame {
            channels: vec![
                LightChannel {
                    lamp_id: "gradient".into(),
                    channel_id: 4,
                    rgb: [1.0, 0.5, 0.0],
                },
                LightChannel {
                    lamp_id: "gradient".into(),
                    channel_id: 8,
                    rgb: [0.0, 0.0, 1.0],
                },
            ],
        };
        let sent = client.submit(&frame, 100).await.unwrap();
        assert_eq!(sent.delivery, Delivery::SentUnconfirmed);
        assert_eq!(sent.last_sent_at_ms, Some(100));
        assert_eq!(
            client.submit(&frame, 105).await.unwrap().delivery,
            Delivery::NotSent
        );
        assert!(!client.can_submit(119));
        assert!(client.can_submit(120));
        assert_eq!(
            client
                .submit_forced_black(&frame, 106)
                .await
                .unwrap()
                .delivery,
            Delivery::SentUnconfirmed
        );
        assert!(!client.can_submit(125));
        assert!(client.can_submit(126));
        let (packet, black) = timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            &packet[52..],
            &[4, 255, 255, 188, 64, 0, 0, 8, 0, 0, 0, 0, 255, 255]
        );
        assert_eq!(&black[52..], &[4, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0]);
    }
}
