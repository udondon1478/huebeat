use std::{
    fmt,
    net::SocketAddr,
    sync::{Arc, OnceLock},
    time::Duration,
};

use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{verify_tls12_signature, verify_tls13_signature, WebPkiSupportedAlgorithms},
    pki_types::{CertificateDer, ServerName, UnixTime},
    DigitallySignedStruct, SignatureScheme,
};
use sha2::{Digest, Sha256};

use crate::{HueError, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fingerprint(pub [u8; 32]);

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl std::str::FromStr for Fingerprint {
    type Err = HueError;

    fn from_str(text: &str) -> Result<Self> {
        if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(HueError::Unexpected("invalid SHA-256 fingerprint".into()));
        }
        let mut bytes = [0; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            let start = 2 * index;
            *byte = u8::from_str_radix(&text[start..start + 2], 16)
                .map_err(|_| HueError::Unexpected("invalid SHA-256 fingerprint".into()))?;
        }
        Ok(Self(bytes))
    }
}

#[derive(Debug)]
enum Verification {
    Observe(Arc<OnceLock<Fingerprint>>),
    Require(Fingerprint),
}

#[derive(Debug)]
struct Verifier {
    verification: Verification,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let fingerprint = Fingerprint(Sha256::digest(cert.as_ref()).into());
        match &self.verification {
            Verification::Observe(seen) => {
                let _ = seen.set(fingerprint);
            }
            Verification::Require(expected) if *expected != fingerprint => {
                return Err(rustls::Error::General("bridge certificate changed".into()));
            }
            Verification::Require(_) => {}
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, signed, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, signed, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

fn http(verification: Verification) -> Result<reqwest::Client> {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let verifier = Verifier {
        verification,
        algorithms: provider.signature_verification_algorithms,
    };
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|_| HueError::Transport)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4))
        .build()?)
}

/// Probe sends a credential-free request. Its fingerprint is an observation,
/// which must be compared with an independently confirmed fingerprint.
pub async fn probe(endpoint: SocketAddr) -> Result<Fingerprint> {
    let seen = Arc::new(OnceLock::new());
    let response = http(Verification::Observe(seen.clone()))?
        .get(format!("https://{endpoint}/"))
        .send()
        .await?;
    crate::diag::record(format!(
        "GET probe http={} bytes={:?}",
        response.status().as_u16(),
        response.content_length()
    ));
    seen.get().copied().ok_or(HueError::TrustRequired)
}

/// A numeric endpoint and an owner-approved certificate fingerprint.
#[derive(Debug, Clone, Copy)]
pub struct TrustedBridge {
    pub endpoint: SocketAddr,
    pub fingerprint: Fingerprint,
}

impl TrustedBridge {
    pub(crate) fn client(self) -> Result<reqwest::Client> {
        http(Verification::Require(self.fingerprint))
    }

    /// Read the hardware ID without an application key. The endpoint must
    /// present the approved certificate, including after an IP change.
    pub async fn bridge_id(self) -> Result<String> {
        let response = self
            .client()?
            .get(format!("https://{}/api/config", self.endpoint))
            .send()
            .await?;
        let body = crate::diag::body(response, "GET", "config").await?;
        body["bridgeid"]
            .as_str()
            .filter(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase)
            .ok_or_else(|| HueError::Unexpected("missing or invalid bridge hardware ID".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{credentials::Credentials, HueClient};
    use rcgen::generate_simple_self_signed;
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        task::JoinHandle,
    };
    use tokio_rustls::TlsAcceptor;

    #[tokio::test]
    async fn restore_reads_back_light_warning() {
        use crate::{ClipControl, LampSnapshot};
        let id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
        let lamp: LampSnapshot = serde_json::from_value(serde_json::json!({
            "lamp_id":id,"update":{"on":{"on":false}}
        }))
        .unwrap();
        let (bridge, server) = scripted_fixture(vec![
            r#"{"errors":[{"description":"Update may not have effect"}],"data":[]}"#.into(),
            format!(r#"{{"errors":[],"data":[{{"id":"{id}","on":{{"on":false}}}}]}}"#),
        ])
        .await;
        let client = HueClient::with_trust(bridge, &credentials()).unwrap();
        client.restore(&lamp).await.unwrap();
        assert_eq!(server.await.unwrap().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn restore_rejects_unapplied_warning_and_mixed_errors() {
        use crate::{ClipControl, LampSnapshot};
        let id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
        let lamp: LampSnapshot = serde_json::from_value(serde_json::json!({
            "lamp_id":id,"update":{"on":{"on":false},"dimming":{"brightness":44}}
        }))
        .unwrap();
        let scripts = [
            vec![r#"{"errors":[{"description":"Update may not have effect"}],"data":[]}"#.into(),
                 format!(r#"{{"errors":[],"data":[{{"id":"{id}","on":{{"on":true}}}}]}}"#)],
            vec![r#"{"errors":[{"description":"Update may not have effect"},{"description":"invalid parameter"}],"data":[]}"#.into()],
        ];
        for script in scripts {
            let (bridge, server) = scripted_fixture(script).await;
            let client = HueClient::with_trust(bridge, &credentials()).unwrap();
            assert!(matches!(
                client.restore(&lamp).await,
                Err(HueError::Rejected)
            ));
            assert!(server.await.unwrap().unwrap()[0].ends_with(r#"{"on":{"on":false}}"#));
        }
    }

    #[tokio::test]
    async fn start_retries_429_and_503_after_a_delay_but_does_not_retry_403() {
        use crate::ClipControl;
        let id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
        let inactive = format!(r#"{{"errors":[],"data":[{{"id":"{id}","status":"inactive"}}]}}"#);
        let (bridge, server) = response_fixture(vec![
            (200, inactive.clone()),
            (429, "unparseable".into()),
            (200, inactive.clone()),
            (503, "unparseable".into()),
            (200, inactive.clone()),
            (200, r#"{"errors":[],"data":[]}"#.into()),
            (200, inactive),
            (403, "unparseable".into()),
        ])
        .await;
        let client = HueClient::with_trust(bridge, &credentials()).unwrap();
        let began = tokio::time::Instant::now();
        client.action(id, true).await.unwrap();
        assert!(began.elapsed() >= 2 * crate::RETRY_INTERVAL);
        let error = client.action(id, true).await.unwrap_err();
        assert!(
            matches!(error, HueError::HttpStatus(status) if status == reqwest::StatusCode::FORBIDDEN)
        );
        assert!(error.start_rejected());
        let requests = server.await.unwrap().unwrap();
        assert_eq!(requests.iter().filter(|r| r.starts_with("PUT ")).count(), 4);
    }

    #[tokio::test]
    async fn hardware_id_uses_the_pinned_unauthenticated_config_endpoint() {
        let (bridge, server) = fixture(r#"{"bridgeid":"001788FFFE2009D2"}"#).await;
        assert_eq!(bridge.bridge_id().await.unwrap(), "001788fffe2009d2");
        let request = server.await.unwrap().unwrap();
        assert!(request.starts_with("GET /api/config "));
        assert!(!request.contains("hue-application-key"));

        let (mut bridge, server) = fixture(r#"{"bridgeid":"001788FFFE2009D2"}"#).await;
        bridge.fingerprint.0[0] ^= 1;
        assert!(bridge.bridge_id().await.is_err());
        assert!(server.await.unwrap().is_none());
    }

    async fn fixture(body: &'static str) -> (TrustedBridge, JoinHandle<Option<String>>) {
        let (bridge, script) = scripted_fixture(vec![body.into()]).await;
        let request = tokio::spawn(async move { script.await.unwrap()?.into_iter().next() });
        (bridge, request)
    }

    async fn scripted_fixture(
        bodies: Vec<String>,
    ) -> (TrustedBridge, JoinHandle<Option<Vec<String>>>) {
        response_fixture(bodies.into_iter().map(|body| (200, body)).collect()).await
    }

    async fn response_fixture(
        responses: Vec<(u16, String)>,
    ) -> (TrustedBridge, JoinHandle<Option<Vec<String>>>) {
        let certificate = generate_simple_self_signed(vec!["mock.invalid".into()]).unwrap();
        let der = certificate.cert.der().clone();
        let fingerprint = Fingerprint(Sha256::digest(&der).into());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            certificate.key_pair.serialize_der(),
        ));
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let acceptor = TlsAcceptor::from(Arc::new(config));
            let mut requests = Vec::new();
            for (status, body) in responses {
                let (socket, _) = listener.accept().await.ok()?;
                let mut tls = acceptor.accept(socket).await.ok()?;
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(tls.read_u8().await.ok()?);
                }
                let mut request = String::from_utf8(request).ok()?;
                if let Some(length) = request
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                {
                    let mut payload = vec![0; length.parse().ok()?];
                    tls.read_exact(&mut payload).await.ok()?;
                    request.push_str(std::str::from_utf8(&payload).ok()?);
                }
                let response = format!(
                    "HTTP/1.1 {status} Mock\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                tls.write_all(response.as_bytes()).await.ok()?;
                tls.shutdown().await.ok()?;
                requests.push(request);
            }
            Some(requests)
        });
        (
            TrustedBridge {
                endpoint,
                fingerprint,
            },
            task,
        )
    }

    fn credentials() -> Credentials {
        Credentials {
            application_key: "mock-secret-value".into(),
            client_key: "mock-client-key".into(),
        }
    }

    #[test]
    fn legacy_bridge_debug_excludes_keys() {
        let fixture = crate::PairedBridge {
            ip: "127.0.0.1".into(),
            app_key: "fixture-secret-application".into(),
            client_key: "fixture-secret-client".into(),
        };
        assert!(!format!("{fixture:?}").contains("fixture-secret"));
    }

    #[tokio::test]
    async fn certificate_probe_is_unauthenticated() {
        let (bridge, server) = fixture("{}").await;
        assert_eq!(probe(bridge.endpoint).await.unwrap(), bridge.fingerprint);
        let request = server.await.unwrap().unwrap();
        assert!(!request.contains("hue-application-key"));
        assert_eq!(
            bridge
                .fingerprint
                .to_string()
                .parse::<Fingerprint>()
                .unwrap(),
            bridge.fingerprint
        );
    }

    #[tokio::test]
    async fn changed_pin_blocks_request_before_sending_saved_key() {
        let (mut bridge, server) = fixture("{}").await;
        bridge.fingerprint.0[0] ^= 1;
        let client = HueClient::with_trust(bridge, &credentials()).unwrap();
        assert!(client.lights().await.is_err());
        assert!(server.await.unwrap().is_none());
    }

    #[tokio::test]
    async fn migration_cannot_write_credentials_or_settings_on_pin_failure() {
        use crate::credentials::{
            migrate_legacy, CredentialStore, MemoryCredentials, MigrationError,
        };
        let (mut bridge, server) = fixture("{}").await;
        bridge.fingerprint.0[0] ^= 1;
        let mut store = MemoryCredentials::default();
        let result = migrate_legacy(bridge, "fixture", &credentials(), &mut store, || {
            panic!("settings replacement requires an authenticated bridge")
        })
        .await;
        assert!(matches!(
            result,
            Err(MigrationError::Bridge(HueError::Identity(None)))
        ));
        assert!(store.get("fixture").unwrap().is_none());
        assert!(server.await.unwrap().is_none());
    }

    #[tokio::test]
    async fn valid_pin_sends_key_but_http_success_with_clip_error_is_redacted() {
        let (bridge, server) =
            fixture(r#"{"errors":[{"description":"mock-secret-value"}],"data":[]}"#).await;
        let client = HueClient::with_trust(bridge, &credentials()).unwrap();
        let error = client.lights().await.unwrap_err();
        assert!(matches!(error, HueError::Rejected));
        assert!(!error.to_string().contains("mock-secret-value"));
        assert!(!crate::diag::export().contains("mock-secret-value"));
        assert!(server
            .await
            .unwrap()
            .unwrap()
            .contains("hue-application-key: mock-secret-value"));
    }

    #[tokio::test]
    async fn identify_only_writes_the_selected_participating_lamp() {
        use serde_json::json;
        let area = "12345678-1234-1234-1234-123456789abc";
        let lamp = "87654321-1234-1234-1234-123456789abc";
        let other = "98765432-1234-1234-1234-123456789abc";
        let envelope = |data| json!({"errors":[],"data":data}).to_string();
        let config = envelope(json!([{
            "id": area, "status": "inactive",
            "channels": [
                {"channel_id":3,"members":[{"service":{"rid":"entertainment-a"}}]},
                {"channel_id":4,"members":[{"service":{"rid":"entertainment-b"}}]}
            ]
        }]));
        let (bridge, server) = scripted_fixture(vec![
            config.clone(),
            envelope(json!([
                {"id":"entertainment-a","owner":{"rid":"device-a"}},
                {"id":"entertainment-b","owner":{"rid":"device-b"}}
            ])),
            envelope(json!([
                {"id":lamp,"owner":{"rid":"device-a"}},
                {"id":other,"owner":{"rid":"device-b"}}
            ])),
            config,
            envelope(json!([{"rid":lamp,"rtype":"light"}])),
        ])
        .await;
        let client = HueClient::with_trust(bridge, &credentials()).unwrap();
        client.identify_lamp(area, lamp).await.unwrap();
        let requests = server.await.unwrap().unwrap();
        let writes: Vec<_> = requests
            .iter()
            .filter(|request| request.starts_with("PUT "))
            .collect();
        assert_eq!(writes.len(), 1);
        assert!(writes[0].starts_with(&format!("PUT /clip/v2/resource/light/{lamp} ")));
        assert!(writes[0].ends_with(r#"{"identify":{"action":"identify"}}"#));
    }
}
