//! Philips Hue bridge client: mDNS discovery, pairing (CLIP v1 endpoint),
//! and CLIP v2 REST for lights / entertainment configurations.

use std::collections::HashSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum HueError {
    #[error("bridge request failed (transport, TLS, or response decoding)")]
    Transport,
    #[error("timeout")]
    Timeout,
    #[error("GET /auth/v1 failed")]
    Identity(Option<u16>),
    #[error("invalid membership")]
    Membership,
    #[error("owner-approved bridge certificate required")]
    TrustRequired,

    #[error("mdns error: {0}")]
    Mdns(String),
    #[error("bridge error: {0}")]
    Bridge(String),
    #[error("CLIP rejected request")]
    Rejected,
    #[error("bridge returned HTTP {0}")]
    HttpStatus(reqwest::StatusCode),
    #[error("link button not pressed")]
    LinkButtonNotPressed,
    #[error("unexpected response: {0}")]
    Unexpected(String),
}

impl From<reqwest::Error> for HueError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            return Self::Timeout;
        }
        if let Some(status) = e.status() {
            return Self::HttpStatus(status);
        }
        Self::Transport
    }
}

pub mod diag;
pub mod pin;
use pin::TrustedBridge;

pub type Result<T> = std::result::Result<T, HueError>;

impl HueError {
    fn retry_status(&self) -> bool {
        matches!(self, Self::HttpStatus(status) if matches!(status.as_u16(), 429 | 503))
    }

    fn start_rejected(&self) -> bool {
        matches!(self, Self::Rejected)
            || matches!(self, Self::HttpStatus(status) if status.is_client_error() && status.as_u16() != 408)
    }
}

const RETRY_INTERVAL: Duration = Duration::from_millis(500);
const HTTP_ATTEMPTS: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredBridge {
    pub ip: String,
    pub name: String,
    /// Bridge id from mDNS TXT record (lowercase hex), if present.
    pub bridge_id: Option<String>,
}

/// Browse `_hue._tcp.local.` for the given duration.
pub fn discover_bridges(timeout: Duration) -> Result<Vec<DiscoveredBridge>> {
    let daemon = mdns_sd::ServiceDaemon::new().map_err(|e| HueError::Mdns(e.to_string()))?;
    let receiver = daemon
        .browse("_hue._tcp.local.")
        .map_err(|e| HueError::Mdns(e.to_string()))?;

    let mut found = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let Ok(event) = receiver.recv_timeout(remaining) else {
            break;
        };
        if let mdns_sd::ServiceEvent::ServiceResolved(info) = event {
            for addr in info.get_addresses() {
                let ip = addr.to_string();
                // Prefer IPv4; Hue entertainment streaming is IPv4-only in practice.
                if ip.contains(':') {
                    continue;
                }
                if seen.insert(ip.clone()) {
                    found.push(DiscoveredBridge {
                        ip,
                        name: info.get_fullname().to_string(),
                        bridge_id: info.get_property_val_str("bridgeid").map(|s| s.to_string()),
                    });
                }
            }
        }
    }
    let _ = daemon.shutdown();
    Ok(found)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PairedBridge {
    pub ip: String,
    /// `hue-application-key` header value (a.k.a. username).
    pub app_key: String,
    /// 32-hex-char PSK for entertainment streaming.
    pub client_key: String,
}

impl std::fmt::Debug for PairedBridge {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PairedBridge")
            .field("ip", &self.ip)
            .finish_non_exhaustive()
    }
}

/// Compatibility entry point for the legacy IPC. Owner approval is required.
pub async fn pair(_: &str, _: &str) -> Result<PairedBridge> {
    Err(HueError::TrustRequired)
}

pub async fn pair_trusted(
    bridge: TrustedBridge,
    device_name: &str,
) -> Result<credentials::Credentials> {
    let ip = bridge.endpoint;
    #[derive(Serialize)]
    struct PairReq<'a> {
        devicetype: &'a str,
        generateclientkey: bool,
    }
    let client = bridge.client()?;
    let resp = client
        .post(format!("https://{ip}/api"))
        .json(&PairReq {
            devicetype: device_name,
            generateclientkey: true,
        })
        .send()
        .await?;
    let resp = diag::body(resp, "POST", "pair").await?;

    let first = resp
        .as_array()
        .and_then(|a| a.first())
        .ok_or_else(|| HueError::Unexpected("malformed pairing response".into()))?;
    if let Some(err) = first.get("error") {
        let code = err.get("type").and_then(|v| v.as_i64()).unwrap_or(0);
        if code == 101 {
            return Err(HueError::LinkButtonNotPressed);
        }
        return Err(HueError::Bridge("pairing rejected".into()));
    }
    let success = first
        .get("success")
        .ok_or_else(|| HueError::Unexpected("malformed pairing response".into()))?;
    Ok(credentials::Credentials {
        application_key: success
            .get("username")
            .and_then(|v| v.as_str())
            .ok_or_else(|| HueError::Unexpected("missing username".into()))?
            .to_string(),
        client_key: success
            .get("clientkey")
            .and_then(|v| v.as_str())
            .ok_or_else(|| HueError::Unexpected("missing clientkey".into()))?
            .to_string(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightInfo {
    pub id: String,
    pub name: String,
    pub on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntertainmentChannel {
    pub channel_id: u8,
    /// Position in the entertainment area, -1..1 per axis.
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntertainmentConfig {
    pub id: String,
    pub name: String,
    pub channels: Vec<EntertainmentChannel>,
}

pub struct HueClient {
    ip: String,
    app_key: reqwest::header::HeaderValue,
    http: reqwest::Client,
}

impl HueClient {
    /// Legacy configuration carries no approved certificate.
    pub fn new(_: &PairedBridge) -> Result<Self> {
        Err(HueError::TrustRequired)
    }

    pub fn with_trust(
        bridge: TrustedBridge,
        credentials: &credentials::Credentials,
    ) -> Result<Self> {
        let mut app_key = reqwest::header::HeaderValue::from_str(&credentials.application_key)
            .map_err(|_| HueError::Unexpected("invalid application key".into()))?;
        app_key.set_sensitive(true);
        Ok(Self {
            ip: bridge.endpoint.to_string(),
            app_key,
            http: bridge.client()?,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("https://{}/clip/v2/{}", self.ip, path)
    }

    async fn get(&self, path: &str) -> Result<serde_json::Value> {
        for attempt in 1..=HTTP_ATTEMPTS {
            let resp = self
                .http
                .get(self.url(path))
                .header("hue-application-key", self.app_key.clone())
                .send()
                .await?;
            let error = match diag::body(resp, "GET", diag::resource(path)).await {
                Ok(v) => return validate_clip(v),
                Err(e) => e,
            };
            if !error.retry_status() || attempt >= HTTP_ATTEMPTS {
                return Err(error);
            }
            tokio::time::sleep(RETRY_INTERVAL).await;
        }
        unreachable!()
    }

    async fn put(&self, path: &str, body: serde_json::Value) -> Result<serde_json::Value> {
        validate_clip(self.put_envelope(path, &body).await?)
    }

    async fn put_envelope(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let resp = self
            .http
            .put(self.url(path))
            .header("hue-application-key", self.app_key.clone())
            .json(body)
            .send()
            .await?;
        diag::body(resp, "PUT", diag::resource(path)).await
    }

    /// The application identity from authenticated CLIP, used to check
    /// stream ownership and as the provisional DTLS identity.
    pub async fn application_id(&self) -> Result<String> {
        diag::timed("identity", self.fetch_identity()).await
    }
    async fn fetch_identity(&self) -> Result<String> {
        let resp = self
            .http
            .get(format!("https://{}/auth/v1", self.ip))
            .header("hue-application-key", self.app_key.clone())
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    diag::record("auth/v1 timeout".into());
                    HueError::Timeout
                } else {
                    diag::record("auth/v1 transport".into());
                    HueError::Identity(None)
                }
            })?;
        let status = resp.status();
        let id = resp
            .headers()
            .get("hue-application-id")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned);
        diag::record(format!(
            "auth/v1 http={} bytes={:?} id_present={}",
            status.as_u16(),
            resp.content_length(),
            id.is_some()
        ));
        if matches!(status.as_u16(), 401 | 403) {
            return Err(HueError::HttpStatus(status));
        }
        if !status.is_success() {
            return Err(HueError::Identity(Some(status.as_u16())));
        }
        id.ok_or(HueError::Identity(Some(status.as_u16())))
    }

    pub async fn lights(&self) -> Result<Vec<LightInfo>> {
        let body = self.get("resource/light").await?;
        let mut out = Vec::new();
        for item in body
            .get("data")
            .and_then(|d| d.as_array())
            .into_iter()
            .flatten()
        {
            out.push(LightInfo {
                id: item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                name: item
                    .pointer("/metadata/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("light")
                    .to_string(),
                on: item
                    .pointer("/on/on")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            });
        }
        Ok(out)
    }

    pub async fn entertainment_configs(&self) -> Result<Vec<EntertainmentConfig>> {
        let body = self.get("resource/entertainment_configuration").await?;
        let mut out = Vec::new();
        for item in body
            .get("data")
            .and_then(|d| d.as_array())
            .into_iter()
            .flatten()
        {
            let mut channels = Vec::new();
            for ch in item
                .get("channels")
                .and_then(|c| c.as_array())
                .into_iter()
                .flatten()
            {
                channels.push(EntertainmentChannel {
                    channel_id: ch.get("channel_id").and_then(|v| v.as_u64()).unwrap_or(0) as u8,
                    x: ch
                        .pointer("/position/x")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                    y: ch
                        .pointer("/position/y")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                    z: ch
                        .pointer("/position/z")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0),
                });
            }
            out.push(EntertainmentConfig {
                id: item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                name: item
                    .pointer("/metadata/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("area")
                    .to_string(),
                channels,
            });
        }
        Ok(out)
    }

    /// Tell the bridge to open the entertainment UDP/DTLS port for us.
    /// Must be followed by a DTLS handshake within a few seconds.
    pub async fn start_streaming(&self, config_id: &str) -> Result<()> {
        self.action(config_id, true).await
    }

    pub async fn stop_streaming(&self, config_id: &str) -> Result<()> {
        self.action(config_id, false).await
    }
}
pub mod credentials;

fn validate_clip(body: serde_json::Value) -> Result<serde_json::Value> {
    match body.get("errors").and_then(|errors| errors.as_array()) {
        Some(errors) if !errors.is_empty() => Err(HueError::Rejected),
        Some(_) if body.get("data").is_some_and(|data| data.is_array()) => Ok(body),
        _ => Err(HueError::Unexpected("invalid CLIP envelope".into())),
    }
}

mod lifecycle;
pub use lifecycle::*;
