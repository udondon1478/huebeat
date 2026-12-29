use super::*;
mod performance;
mod receiver;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Instant,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tokio_rustls::TlsAcceptor;
use webrtc_dtls::{config::Config, conn::DTLSConn};
use webrtc_util::conn::Conn;

const AREA: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";

impl Fixture {
    async fn performance(&self) -> Arc<crate::stage::Stage> {
        self.with_signal("pulse").await
    }
    async fn with_signal(&self, signal: &str) -> Arc<crate::stage::Stage> {
        let mut old = crate::settings::defaults().settings;
        old.target = Some(Target::Hue {
            bridge_id: self.register_legacy().await,
            area_id: AREA.into(),
        });
        old.input = Input::Synthetic {
            fixture: signal.into(),
        };
        let model = std::env::var_os("HUEBEAT_MODEL")
            .map(PathBuf::from)
            .unwrap_or_default();
        let build = || {
            crate::stage::Stage::new(
                self.clock.clone(),
                self.service.clone(),
                self.dir.clone(),
                model.clone(),
                &old,
            )
        };
        let first = build();
        assert_eq!(first.view().screen, "setup-bright");
        first.confirm_fixture();
        let stage = build();
        assert_eq!(stage.view().screen, "resume");
        assert!(stage.start());
        stage
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "unattended loopback DTLS performance"]
async fn stage3_soak() {
    let seconds = std::env::var("HUEBEAT_SOAK_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(7200u64);
    let f = Fixture::new().await;
    let stage = f.with_signal("slow100").await;
    let (first, _) = f.frame_after(0, Some(false)).await;
    assert!(first < 10000);
    println!("first={first} rss={}", rss());
    let mut gaps = Vec::new();
    let mut last = None;
    let mut black = 0;
    let mut peak = 0;
    let mut flashes: BTreeMap<(u8, usize), WireFlash> = BTreeMap::new();
    let mut area: [WireFlash; 4] = Default::default();
    let mut trace = VecDeque::new();
    let mut violation = None;
    for i in 1..=seconds {
        sleep(Duration::from_secs(1)).await;
        let mut frames = f.frames.lock().unwrap();
        for (at, packet) in frames.drain(..) {
            if let Some(prev) = last.replace(at) {
                gaps.push(at - prev);
            }
            if dark(&packet) {
                black += 1
            }
            let mut mean = [0f32; 3];
            let channels = packet[52..].chunks_exact(7);
            let count = channels.len() as f32;
            for channel in channels {
                for (j, rgb) in channel[1..].chunks_exact(2).enumerate() {
                    let track = flashes.entry((channel[0], j)).or_default();
                    let value = linear(u16::from_be_bytes([rgb[0], rgb[1]]));
                    track.record(at, value, 1e-6);
                    mean[j] += value / count;
                    if violation.is_none() && track.peak > 3 {
                        violation = Some((at, channel[0], j, track.cycles.clone()));
                    }
                    peak = peak.max(track.peak);
                }
            }
            let [r, g, b] = mean;
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            for (track, value) in area.iter_mut().zip([r, g, b, y]) {
                track.record(at, value, 0.004);
            }
            // Keep only anonymous mock channel numbers and RGB16 samples.
            if violation.is_none() {
                while trace.front().is_some_and(|(t, _)| at - *t > 1500) {
                    trace.pop_front();
                }
            }
            if violation.as_ref().is_none_or(|(t, ..)| at - *t <= 1500) {
                trace.push_back((at, packet[52..].to_vec()));
            }
        }
        drop(frames);
        if i % 60 == 0 || i == seconds {
            println!(
                "seconds={i} frames={} black={black} peak={peak} rss={} trouble={:?}",
                gaps.len() + 1,
                rss(),
                stage.view().trouble
            );
        }
    }
    stage.stop().await;
    // CSV timestamps are taken immediately after successful submission.
    let csv = fs::read_dir(f.dir.join("performances")).unwrap()
        .map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|e| e == "csv")).unwrap();
    let sent: Vec<u64> = fs::read_to_string(csv).unwrap().lines().skip(1)
        .map(|row| row.split_once(',').unwrap().0.parse().unwrap()).collect();
    let mut intervals: Vec<_> = sent.windows(2).map(|w| w[1] - w[0]).collect();
    println!("sent={} max_gap={:?} percentiles={:?}", sent.len(), intervals.iter().max().copied(), summarize(&mut intervals));
    let peaks = area.map(|track| track.peak);
    println!("area RGB and luminance at 0.004: {peaks:?}");
    println!(
        "max_gap={:?} percentiles={:?}",
        gaps.iter().max().copied(),
        summarize(&mut gaps)
    );
    assert!(f.service.pending().unwrap().is_none());
    assert!(gaps.len() > seconds as usize * 25);
    assert_eq!(black, 0);
    if let Some((at, lamp, component, cycles)) = violation {
        eprintln!("at={at} lamp={lamp} component={component} cycles={cycles:?}");
        for (time, frame) in trace {
            for c in frame.chunks_exact(7).filter(|c| c[0] == lamp) {
                let k = 1 + 2 * component;
                eprintln!("{time},{}", u16::from_be_bytes([c[k], c[k + 1]]));
            }
        }
    }
    assert!(peak <= 3);
    assert!(peaks.iter().all(|&n| n <= 3));
}
const LAMPS: [&str; 3] = [
    "11111111-1111-1111-1111-111111111111",
    "22222222-2222-2222-2222-222222222222",
    "33333333-3333-3333-3333-333333333333",
];
const OWNER: &str = "fixture-application";
const BRIDGE_ID: &str = "001788fffeabcdef";
const APP_KEY: &str = "fixture-secret-application-key";
const CLIENT_KEY: &str = "000102030405060708090a0b0c0d0e0f";

#[tokio::test]
async fn forgetting_unmigrated_bridge_survives_restart_without_editing_toml() {
    let f = Fixture::new().await;
    let path = crate::config::config_path(&f.dir);
    let original =
        format!("[bridge]\nip = '127.0.0.1'\napp_key = 'revoked'\nclient_key = '{CLIENT_KEY}'\n");
    fs::write(&path, &original).unwrap();
    let id = f.service.list().unwrap()[0].bridge.id.clone();
    f.service.forget(&id).await.unwrap();
    assert!(Service::new(f.dir.clone(), f.clock.clone())
        .list()
        .unwrap()
        .is_empty());
    assert_eq!(fs::read_to_string(path).unwrap(), original);
    assert_eq!(f.clip.requests.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn revoked_legacy_key_can_be_replaced_without_editing_toml() {
    let f = Fixture::new().await;
    let mut config = crate::config::AppConfig::default();
    config.bridge = Some(hue_client::PairedBridge {
        ip: f.endpoint.ip().to_string(),
        app_key: "revoked-key".into(),
        client_key: CLIENT_KEY.into(),
    });
    let path = crate::config::config_path(&f.dir);
    let original = toml::to_string(&config).unwrap();
    fs::write(&path, &original).unwrap();
    let id = f.service.list().unwrap()[0].bridge.id.clone();
    let t = f.service.probe_endpoint(f.endpoint).await.unwrap();
    assert_eq!(
        f.service
            .confirm(&id, &t.probe_id, &t.fingerprint_sha256)
            .await
            .unwrap_err()
            .code,
        FaultCode::Authentication
    );
    for selected in [None, Some("different")] {
        assert_eq!(
            f.service
                .pair(&t.probe_id, &t.fingerprint_sha256, selected)
                .await
                .unwrap_err()
                .code,
            FaultCode::TrustRequired
        );
    }
    f.clip.pair_button_required.store(true, Ordering::Relaxed);
    assert_eq!(
        f.service
            .pair(&t.probe_id, &t.fingerprint_sha256, Some(&id))
            .await
            .unwrap_err()
            .code,
        FaultCode::LinkButton
    );
    assert!(!f.service.registry_path().exists());
    f.clip.pair_button_required.store(false, Ordering::Relaxed);
    let bridge = f
        .service
        .pair(&t.probe_id, &t.fingerprint_sha256, Some(&id))
        .await
        .unwrap();
    assert_eq!(bridge.id, id);
    let mut reopened = Service::new(f.dir.clone(), f.clock.clone());
    reopened.fixture_keys = f.service.fixture_keys.clone();
    assert_eq!(reopened.list().unwrap().len(), 1);
    assert_eq!(
        reopened.check(&id).await.unwrap().health,
        BridgeHealth::Reachable
    );
    let probe = reopened.probe_endpoint(f.endpoint).await.unwrap();
    reopened
        .confirm(&id, &probe.probe_id, &probe.fingerprint_sha256)
        .await
        .unwrap();
    reopened.forget(&id).await.unwrap();
    assert!(Service::new(f.dir.clone(), f.clock.clone())
        .list()
        .unwrap()
        .is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[tokio::test]
async fn pairing_replaces_orphaned_fixture_key_with_corrupt_legacy_file() {
    let fixture = Fixture::new().await;
    let id = fixture.register_legacy().await;
    fs::write(fixture.service.registry_path(), b"{broken").unwrap();
    let legacy = crate::config::config_path(&fixture.dir);
    fs::write(&legacy, b"bridge = [broken").unwrap();
    let mut reopened = Service::new(fixture.dir.clone(), fixture.clock.clone());
    reopened.fixture_keys = fixture.service.fixture_keys.clone();
    reopened.repair_registry(|| Ok(())).unwrap();
    let trust = reopened.probe_endpoint(fixture.endpoint).await.unwrap();
    fixture
        .clip
        .pair_button_required
        .store(true, Ordering::Relaxed);
    assert!(reopened
        .pair(&trust.probe_id, &trust.fingerprint_sha256, None)
        .await
        .is_err());
    assert_eq!(
        reopened
            .vault()
            .unwrap()
            .get(&id)
            .unwrap()
            .unwrap()
            .application_key,
        APP_KEY
    );
    fixture
        .clip
        .pair_button_required
        .store(false, Ordering::Relaxed);
    assert_eq!(
        reopened
            .pair(&trust.probe_id, &trust.fingerprint_sha256, None)
            .await
            .unwrap()
            .id,
        id
    );
    assert_eq!(
        reopened
            .vault()
            .unwrap()
            .get(&id)
            .unwrap()
            .unwrap()
            .application_key,
        "replacement-fixture-key"
    );
    assert_eq!(fs::read(legacy).unwrap(), b"bridge = [broken");
    let trust = reopened.probe_endpoint(fixture.endpoint).await.unwrap();
    assert_eq!(
        reopened
            .pair(&trust.probe_id, &trust.fingerprint_sha256, None)
            .await
            .unwrap()
            .id,
        id
    );
    for file in fs::read_dir(&fixture.dir).unwrap().flatten() {
        if file.file_name().to_string_lossy().contains(".corrupt-") {
            fs::remove_file(file.path()).unwrap();
        }
    }
}

struct FixtureClock {
    start: Instant,
    offset: AtomicU64,
}

impl Default for FixtureClock {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            offset: AtomicU64::new(0),
        }
    }
}

impl Clock for FixtureClock {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64 + self.offset.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
struct MockClip {
    desktop: AtomicBool,
    auth_status: AtomicU64,
    broken: AtomicBool,
    pair_button_required: AtomicBool,
    offline: AtomicBool,
    area_missing: AtomicBool,
    different_cert: AtomicBool,
    different_lamps: AtomicBool,
    removed_first: AtomicBool,
    reject_old_key: AtomicBool,
    snapshots: AtomicU64,
    refuse_restore: AtomicBool,
    refuse_first: AtomicBool,
    warn_restore: AtomicBool,
    request_delay_ms: AtomicU64,
    transition_delay_ms: AtomicU64,
    initial_start_delay_ms: AtomicU64,
    next_start_status: AtomicU64,
    drop_dtls: AtomicBool,
    owner: Mutex<Option<String>>,
    requests: AtomicU64,
    authenticated: AtomicU64,
    starts: AtomicU64,
    stops: AtomicU64,
    restored: Mutex<BTreeMap<String, Value>>,
}

struct Fixture {
    dir: PathBuf,
    clip: Arc<MockClip>,
    clock: Arc<FixtureClock>,
    service: Arc<Service>,
    endpoint: SocketAddr,
    frames: Arc<Mutex<VecDeque<(u64, Vec<u8>)>>>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        for name in [
            "bridges-v1.json",
            "forgotten-legacy-v1.json",
            "hue-restore-v1.json",
            "hue-session.lock",
            "config.toml",
            "settings-v1.json",
            "performance.json",
            "blackout.pending",
        ] {
            let _ = fs::remove_file(self.dir.join(name));
        }
        let _ = fs::remove_dir_all(self.dir.join("performances"));
        let _ = fs::remove_dir(&self.dir);
    }
}

impl Fixture {
    async fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "huebeat-stage2-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let clock = Arc::new(FixtureClock::default());
        let clip = Arc::new(MockClip::default());
        let (endpoint, rest) = https_fixture(clip.clone()).await;
        let frames = Arc::new(Mutex::new(VecDeque::with_capacity(512)));
        let (dtls_port, stream) = dtls_fixture(clock.clone(), frames.clone(), clip.clone()).await;
        let mut service = Service::new(dir.clone(), clock.clone());
        service.dtls_port = dtls_port;
        service.fixture_endpoint = Some(endpoint);
        service.fixture_keys = Some(Arc::new(Mutex::new(
            credentials::MemoryCredentials::default(),
        )));
        service.fixture_discovery = Some(vec![Discovery {
            id: Some("fixture".into()),
            ip: "127.0.0.1".into(),
            label: "Loopback Hue".into(),
        }]);
        Self {
            dir,
            clip,
            clock,
            service: Arc::new(service),
            endpoint,
            frames,
            tasks: vec![rest, stream],
        }
    }

    async fn register_legacy(&self) -> Id {
        let mut legacy = crate::config::AppConfig::default();
        legacy.bridge = Some(hue_client::PairedBridge {
            ip: self.endpoint.ip().to_string(),
            app_key: APP_KEY.into(),
            client_key: CLIENT_KEY.into(),
        });
        let legacy_path = crate::config::config_path(&self.dir);
        fs::write(&legacy_path, toml::to_string(&legacy).unwrap()).unwrap();
        let listed = self.service.list().unwrap();
        let id = listed[0].bridge.id.clone();
        assert_eq!(
            self.service.discover().await.unwrap()[0].label,
            "Loopback Hue"
        );
        assert_eq!(
            self.clip.requests.load(Ordering::Relaxed),
            0,
            "startup/list/discovery must stay offline"
        );
        let trust = self.service.probe_endpoint(self.endpoint).await.unwrap();
        assert_eq!(self.clip.authenticated.load(Ordering::Relaxed), 0);
        assert!(self
            .service
            .confirm(&id, &trust.probe_id, &"00".repeat(32))
            .await
            .is_err());
        assert_eq!(self.clip.authenticated.load(Ordering::Relaxed), 0);
        let bridge = self
            .service
            .confirm(&id, &trust.probe_id, &trust.fingerprint_sha256)
            .await
            .unwrap();
        assert_eq!(bridge.id, format!("hue-{BRIDGE_ID}"));
        let id = bridge.id;
        for path in [legacy_path, self.service.registry_path()] {
            let text = fs::read_to_string(path).unwrap();
            assert!(!text.contains(APP_KEY));
            assert!(!text.contains(CLIENT_KEY));
        }
        assert_eq!(
            self.service.check(&id).await.unwrap().health,
            BridgeHealth::Reachable
        );
        let areas = self.service.areas(&id).await.unwrap();
        assert_eq!(areas[0].lamps.len(), 3);
        assert_eq!(areas[0].lamps[0].name, "Shelf");
        assert_eq!(
            areas[0].lamps[0].archetype.as_deref(),
            Some("hue_lightstrip")
        );
        assert!(areas[0].lamps[2].archetype.is_none());
        assert_eq!(areas[0].lamps[0].channels, vec![4.into()]);
        id
    }

    async fn frame_after(&self, since: u64, mode: Option<bool>) -> (u64, Vec<u8>) {
        wait(|| {
            self.frames
                .lock()
                .unwrap()
                .iter()
                .find(|(when, packet)| {
                    *when >= since && mode.is_none_or(|black| dark(packet) == black)
                })
                .cloned()
        })
        .await
    }
}

#[derive(Default)]
struct WireFlash {
    edges: VecDeque<u64>,
    peak_edges: usize,
    low: f32,
    high: f32,
    direction: Option<bool>,
    paired: bool,
    cycles: VecDeque<u64>,
    peak: usize,
}

impl WireFlash {
    fn record(&mut self, now: u64, value: f32, threshold: f32) {
        while self
            .cycles
            .front()
            .is_some_and(|&at| now.saturating_sub(at) >= 1_000)
        {
            self.cycles.pop_front();
        }
        let edge = if self.direction != Some(true) && value - self.low >= threshold {
            Some(true)
        } else if self.direction != Some(false) && self.high - value >= threshold {
            Some(false)
        } else {
            None
        };
        if let Some(rising) = edge {
            while self
                .edges
                .front()
                .is_some_and(|&at| now.saturating_sub(at) >= 1000)
            {
                self.edges.pop_front();
            }
            self.edges.push_back(now);
            self.peak_edges = self.peak_edges.max(self.edges.len());
            if self.paired {
                self.cycles.push_back(now);
            }
            self.paired = !self.paired;
            self.direction = Some(rising);
            self.low = value;
            self.high = value;
        } else {
            self.low = self.low.min(value);
            self.high = self.high.max(value);
        }
        self.peak = self.peak.max(self.cycles.len());
    }
}

fn linear(value: u16) -> f32 {
    let srgb = f32::from(value) / 65535.0;
    if srgb <= 0.04045 {
        srgb / 12.92
    } else {
        ((srgb + 0.055) / 1.055).powf(2.4)
    }
}

// Keep the receiver independent of the sender's history. The first
// descent can be invisible on the wire or can arrive a few ms late.
fn check_wire_boundary(sub_code: bool, lag: u64) {
    let mut g = guard::Guard::new(1);
    let mut wire = WireFlash::default();
    let mut trace = Vec::new();
    for (time, value) in [
        (0, 0.5),
        (20, if sub_code { 0.499999 } else { 0.4 }),
        (80, 0.4),
        (340, 0.5),
        (400, 0.4),
        (680, 0.5),
        (740, 0.4),
        (1020, 0.5),
        (1021, 0.),
    ] {
        let q = g.shape(
            time,
            vec![[value; 3]],
            &guard::Policy {
                cap: 1.,
                blackout: time == 1021,
                ..Default::default()
            },
        );
        let out = q.out()[0][0];
        let code = u16::from_be_bytes(hue_stream::unverified::linear_rgb_component(out as f32));
        let received = time + if time == 20 { lag } else { 0 };
        wire.record(received, linear(code), 1e-6);
        g.sent(q, time);
        trace.push((
            time,
            received,
            out,
            code,
            wire.cycles.clone(),
            g.counts().lamps[0],
        ));
        if time == 1021 {
            assert_eq!(code, 0);
        }
    }
    assert!(wire.peak <= 3, "{trace:?}");
}

#[test]
fn wire_boundary_receiver_jitter() {
    check_wire_boundary(false, 4)
}
#[test]
fn wire_boundary_quantization() {
    check_wire_boundary(true, 0)
}

fn summarize(samples: &mut [u64]) -> [u64; 3] {
    assert!(!samples.is_empty());
    samples.sort_unstable();
    [50, 95, 99].map(|percent| samples[(samples.len() * percent).div_ceil(100) - 1])
}

#[cfg(windows)]
fn rss() -> usize {
    use windows::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) }
        .expect("read fixture RSS");
    counters.WorkingSetSize
}

#[cfg(not(windows))]
fn rss() -> usize {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))
                .and_then(|value| value.split_whitespace().next())
                .and_then(|kb| kb.parse::<usize>().ok())
        })
        .map_or(0, |kb| kb * 1024)
}

async fn wait<T>(mut find: impl FnMut() -> Option<T>) -> T {
    timeout(Duration::from_secs(15), async {
        loop {
            if let Some(value) = find() {
                return value;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("fixture transition timed out")
}

fn dark(packet: &[u8]) -> bool {
    packet[52..]
        .chunks_exact(7)
        .all(|channel| channel[1..].iter().all(|&value| value == 0))
}

async fn https_fixture(state: Arc<MockClip>) -> (SocketAddr, JoinHandle<()>) {
    let make_acceptor = || {
        let cert = rcgen::generate_simple_self_signed(vec!["fixture.invalid".into()]).unwrap();
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(cert.key_pair.serialize_der().into());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key)
        .unwrap();
        TlsAcceptor::from(Arc::new(config))
    };
    let acceptor = make_acceptor();
    let other = make_acceptor();
    let socket = TcpListener::bind((
        "127.0.0.1",
        if state.desktop.load(Ordering::Relaxed) {
            443
        } else {
            0
        },
    ))
    .await
    .unwrap();
    let endpoint = socket.local_addr().unwrap();
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = socket.accept().await {
            let acceptor = if state.different_cert.load(Ordering::Relaxed) {
                other.clone()
            } else {
                acceptor.clone()
            };
            let fixture = state.clone();
            tokio::spawn(async move {
                let _ = timeout(Duration::from_secs(30), request(fixture, acceptor, stream)).await;
            });
        }
    });
    (endpoint, task)
}

async fn request(
    fixture: Arc<MockClip>,
    acceptor: TlsAcceptor,
    stream: TcpStream,
) -> io::Result<()> {
    if fixture.offline.load(Ordering::Relaxed)
        || (fixture.desktop.load(Ordering::Relaxed) && desktop_condition("offline"))
    {
        return Ok(());
    }
    let mut tls = acceptor.accept(stream).await?;
    loop {
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            if header.len() >= 8_192 {
                return Err(io::Error::other("fixture header too large"));
            }
            header.push(tls.read_u8().await?);
        }
        if fixture.offline.load(Ordering::Relaxed)
            || (fixture.desktop.load(Ordering::Relaxed) && desktop_condition("offline"))
        {
            return Ok(());
        }
        let header = String::from_utf8(header).map_err(io::Error::other)?;
        let mut request = header.lines().next().unwrap_or("").split_whitespace();
        let method = request.next().unwrap_or("");
        let path = request.next().unwrap_or("");
        fixture.requests.fetch_add(1, Ordering::Relaxed);
        let protected = path == "/auth/v1" || path.starts_with("/clip/v2/");
        let mut forbidden = false;
        if protected {
            if !header.lines().any(|line| {
                (!fixture.reject_old_key.load(Ordering::Relaxed)
                    && line.eq_ignore_ascii_case(&format!("hue-application-key: {APP_KEY}")))
                    || line.eq_ignore_ascii_case("hue-application-key: replacement-fixture-key")
            }) {
                forbidden = true;
            }
            if !forbidden {
                fixture.authenticated.fetch_add(1, Ordering::Relaxed);
            }
        }
        let length = header
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .and_then(|length| length.parse::<usize>().ok())
            .unwrap_or(0)
            .min(8192);
        let mut body = vec![0; length];
        tls.read_exact(&mut body).await?;
        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        sleep(Duration::from_millis(
            fixture.request_delay_ms.load(Ordering::Relaxed),
        ))
        .await;
        let four = fixture.desktop.load(Ordering::Relaxed) && std::env::var_os("HUEBEAT_FOUR_LAMPS").is_some();
        let mut lamps = LAMPS.to_vec();
        if four {
            lamps.push("44444444-4444-4444-4444-444444444444");
        }
        let mut status = 200;
        let response = match (method, path) {
            _ if forbidden => {
                status = 403;
                json!({})
            }
            ("GET", "/auth/v1") => {
                let code = fixture.auth_status.load(Ordering::Relaxed);
                if code == 408 {
                    sleep(Duration::from_secs(5)).await;
                }
                if code > 0 {
                    status = code;
                }
                json!({})
            }
            ("GET", "/") => json!({}),
            ("POST", "/api")
                if (fixture.desktop.load(Ordering::Relaxed) && desktop_condition("wait"))
                    || fixture.pair_button_required.swap(false, Ordering::Relaxed) =>
            {
                json!([{"error":{"type":101,"description":"link button not pressed"}}])
            }
            ("POST", "/api") => {
                json!([{"success":{"username":"replacement-fixture-key","clientkey":CLIENT_KEY}}])
            }
            ("GET", "/api/config") => {
                assert!(
                    !header.contains(APP_KEY),
                    "hardware identity must be requested without credentials"
                );
                json!({"bridgeid": BRIDGE_ID,"modelid":"BSB002","swversion":"12345678"})
            }
            ("GET", "/clip/v2/resource/entertainment_configuration")
                if fixture.area_missing.load(Ordering::Relaxed)
                    || (fixture.desktop.load(Ordering::Relaxed) && desktop_condition("empty")) =>
            {
                json!({"errors":[],"data":[]})
            }
            ("GET", "/clip/v2/resource/entertainment_configuration") => {
                let owner = fixture.owner.lock().unwrap().clone();
                let channels: Vec<_> = (0..lamps.len())
                .filter(|&i| i != 0 || !fixture.removed_first.load(Ordering::Relaxed))
                .map(|i| {
                    json!({"channel_id":4+i,"position":{"x":if four { [0.0,-0.8,0.2,0.8][i] } else { i as f32-1.0 },"y":0,"z":0},
                "members":[{"index":0,"service":{"rtype":"entertainment","rid":format!("service-{i}")}}]})
                })
                .collect();
                let mut result = json!({"errors":[],"data":[{"stream_proxy":{"mode":"auto"},"locations":{"service_locations":[]},"id":AREA,"metadata":{"name":"Fixture room"},
                "status":if owner.is_some() {"active"} else {"inactive"},
                "active_streamer":{"rid":owner,"rtype":"auth_v1"},"channels":channels}]});
                if fixture.different_lamps.load(Ordering::Relaxed) {
                    result["data"][0]["channels"][0]["channel_id"] = json!(20);
                }
                if fixture.broken.load(Ordering::Relaxed) {
                    let mut bad = result["data"][0].clone();
                    bad["id"] = json!("bbbbbbbb-bbbb-cccc-dddd-eeeeeeeeeeee");
                    bad["channels"][0]["members"][0]["service"]["rid"] = json!("missing");
                    result["data"].as_array_mut().unwrap().insert(0, bad);
                }
                if owner.is_none() {
                    for entry in result["data"].as_array_mut().unwrap() {
                        entry.as_object_mut().unwrap().remove("active_streamer");
                    }
                }
                result
            }
            ("GET", "/clip/v2/resource/entertainment") => {
                let mut data: Vec<_> = (0..lamps.len())
                .map(|i| json!({"id":format!("service-{i}"),"renderer_reference":{"rid":lamps[i],"rtype":"light"},"owner":{"rid":format!("device-{i}")}}))
                .collect();
                data.push(json!({"id":"proxy","renderer":false}));
                json!({"errors":[],"data":data})
            }
            ("GET", "/clip/v2/resource/light") => {
                fixture.snapshots.fetch_add(1, Ordering::Relaxed);
                let mut data: Vec<_> = lamps
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    json!({"id":id,"owner":{"rid":format!("device-{i}")},
                "metadata":{"name":if i == 0 {"Shelf"} else {"Hue bulb"},
                    "archetype":match i { 0 => Some("hue_lightstrip"), 1 => Some("classic_bulb"), _ if four => Some("classic_bulb"), _ => None }},
                "on":{"on":false},"dimming":{"brightness":37}})
                })
                .collect();
                if fixture.broken.load(Ordering::Relaxed) {
                    let mut twin = data[0].clone();
                    twin["id"] = json!("cccccccc-bbbb-cccc-dddd-eeeeeeeeeeee");
                    data.push(twin);
                }
                json!({"errors":[],"data":data})
            }
            ("GET", path) if path.starts_with("/clip/v2/resource/light/") => {
                let id = path.rsplit('/').next().unwrap();
                let restored = fixture.restored.lock().unwrap();
                if let Some(update) = restored.get(id) {
                    let mut light = update.clone();
                    light["id"] = id.into();
                    json!({"errors":[],"data":[light]})
                } else {
                    json!({"errors":[],"data":[]})
                }
            }
            ("PUT", path)
                if path == format!("/clip/v2/resource/entertainment_configuration/{AREA}") =>
            {
                let mut owner = fixture.owner.lock().unwrap();
                let delay = if fixture.desktop.load(Ordering::Relaxed) && desktop_condition("slow")
                {
                    850
                } else {
                    0
                } + fixture.transition_delay_ms.load(Ordering::Relaxed)
                    + if body["action"] == "start" {
                        fixture.initial_start_delay_ms.swap(0, Ordering::Relaxed)
                    } else {
                        0
                    };
                let authorize = |desired: Option<String>| {
                    let fixture = fixture.clone();
                    tokio::spawn(async move {
                        sleep(Duration::from_millis(delay)).await;
                        *fixture.owner.lock().unwrap() = desired;
                    });
                };
                let forced_status = if body["action"] == "start" {
                    fixture.next_start_status.swap(0, Ordering::Relaxed)
                } else {
                    0
                };
                if forced_status != 0 {
                    status = forced_status;
                    json!({"errors":[{"description":"fixture refused start"}],"data":[]})
                } else if body["action"] == "start" && owner.is_none() {
                    if delay == 0 {
                        *owner = Some(OWNER.into());
                    } else {
                        authorize(Some(OWNER.into()));
                    }
                    fixture.starts.fetch_add(1, Ordering::Relaxed);
                    json!({"errors":[],"data":[]})
                } else if body["action"] == "stop" && owner.as_deref() == Some(OWNER) {
                    if delay == 0 {
                        *owner = None;
                    } else {
                        authorize(None);
                    }
                    fixture.stops.fetch_add(1, Ordering::Relaxed);
                    json!({"errors":[],"data":[]})
                } else {
                    json!({"errors":[{"description":"occupied"}],"data":[]})
                }
            }
            ("PUT", path) if path.starts_with("/clip/v2/resource/light/") => {
                if fixture.removed_first.load(Ordering::Relaxed) && path.ends_with(LAMPS[0]) {
                    status = 404;
                    json!({"errors":[],"data":[]})
                } else if fixture.refuse_restore.load(Ordering::Relaxed)
                    || (fixture.desktop.load(Ordering::Relaxed)
                        && desktop_condition("fail")
                        && path.ends_with(LAMPS[0]))
                    || (path.ends_with(LAMPS[0]) && fixture.refuse_first.load(Ordering::Relaxed))
                {
                    json!({"errors":[{"description":"fixture restore failure"}],"data":[]})
                } else {
                    fixture
                        .restored
                        .lock()
                        .unwrap()
                        .insert(path.rsplit('/').next().unwrap().into(), body);
                    if fixture.warn_restore.load(Ordering::Relaxed) {
                        json!({"errors":[{"description":"may not have effect"}],"data":[]})
                    } else {
                        json!({"errors":[],"data":[]})
                    }
                }
            }
            _ => {
                status = 404;
                json!({})
            }
        };
        let response = response.to_string();
        let auth = if path == "/auth/v1" && status == 200 {
            format!("hue-application-id: {OWNER}\r\n")
        } else {
            String::new()
        };
        let reply = format!("HTTP/1.1 {status} Response\r\nContent-Length: {}\r\nContent-Type: application/json\r\n{auth}Connection: keep-alive\r\n\r\n{response}", response.len());
        tls.write_all(reply.as_bytes()).await?;
    }
}

async fn dtls_fixture(
    clock: Arc<FixtureClock>,
    frames: Arc<Mutex<VecDeque<(u64, Vec<u8>)>>>,
    fixture: Arc<MockClip>,
) -> (u16, JoinHandle<()>) {
    async fn bind(endpoint: SocketAddr) -> tokio::net::UdpSocket {
        timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(socket) = tokio::net::UdpSocket::bind(endpoint).await {
                    return socket;
                }
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("rebind fixture DTLS port")
    }
    let mut socket = tokio::net::UdpSocket::bind((
        "127.0.0.1",
        if fixture.desktop.load(Ordering::Relaxed) {
            2100
        } else {
            0
        },
    ))
    .await
    .unwrap();
    let endpoint = socket.local_addr().unwrap();
    let task = tokio::spawn(async move {
        loop {
            let mut probe = [0; 2048];
            let (_, peer) = socket.peek_from(&mut probe).await.unwrap();
            socket.connect(peer).await.unwrap();
            let config = Config {
                psk: Some(Arc::new(|identity| {
                    assert_eq!(identity, OWNER.as_bytes());
                    Ok((0..16).collect())
                })),
                psk_identity_hint: Some(b"huebeat-loopback".to_vec()),
                cipher_suites: vec![hue_stream::unverified::CIPHER_SUITE],
                ..Default::default()
            };
            if let Ok(Ok(connection)) = timeout(
                Duration::from_secs(2),
                DTLSConn::new(Arc::new(socket), config, false, None),
            )
            .await
            {
                let mut packet = [0; 512];
                while let Ok(Ok(size)) =
                    timeout(Duration::from_secs(2), connection.recv(&mut packet)).await
                {
                    if fixture.drop_dtls.swap(false, Ordering::Relaxed)
                        || (fixture.desktop.load(Ordering::Relaxed) && desktop_condition("offline"))
                    {
                        break;
                    }
                    if size >= 52 {
                        if fixture.desktop.load(Ordering::Relaxed)
                            && std::env::var_os("HUEBEAT_WIRE_TRACE").is_some()
                        {
                            println!(
                                "wire {} {} {:?}",
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap()
                                    .as_millis(),
                                dark(&packet[..size]),
                                &packet[52..size]
                            );
                        }
                        let mut frames = frames.lock().unwrap();
                        if frames.len() == 512 {
                            frames.pop_front();
                        }
                        frames.push_back((clock.now_ms(), packet[..size].to_vec()));
                    }
                }
                let _ = connection.close().await;
            }
            socket = bind(endpoint).await;
        }
    });
    (endpoint.port(), task)
}

#[tokio::test]
async fn identity_failures_and_partial_inventory() {
    let f = Fixture::new().await;
    let id = f.register_legacy().await;
    f.clip.broken.store(true, Ordering::Relaxed);
    let areas = f.service.areas(&id).await.unwrap();
    assert_eq!(areas.len(), 1);
    assert_eq!(areas[0].id, AREA);
    let log = diag::export();
    for secret in [
        APP_KEY,
        CLIENT_KEY,
        OWNER,
        BRIDGE_ID,
        AREA,
        LAMPS[0],
        "Fixture room",
        "Shelf",
        "127.0.0.1",
    ] {
        assert!(!log.contains(secret));
    }
    for code in [404, 403, 408] {
        f.clip.auth_status.store(code, Ordering::Relaxed);
        let fault = f.service.check(&id).await.unwrap_err();
        assert_eq!(
            fault.code,
            if code == 403 {
                FaultCode::Authentication
            } else {
                FaultCode::BridgeUnavailable
            }
        );
        if code == 404 {
            assert!(fault.message.contains("HTTP 404"))
        }
        if code == 408 {
            assert!(fault.message.contains("時間切れ"))
        }
    }
}

#[tokio::test]
#[ignore = "Manual isolated desktop test on loopback HTTPS and DTLS ports"]
async fn desktop_loopback_bridge() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let clip = Arc::new(MockClip::default());
    clip.desktop.store(true, Ordering::Relaxed);
    clip.pair_button_required.store(true, Ordering::Relaxed);
    clip.broken.store(true, Ordering::Relaxed);
    let (_, rest) = https_fixture(clip.clone()).await;
    let frames = Arc::new(Mutex::new(VecDeque::new()));
    let (_, stream) = dtls_fixture(
        Arc::new(FixtureClock::default()),
        frames.clone(),
        clip.clone(),
    )
    .await;
    println!("fixture ready");
    let count = if std::env::var_os("HUEBEAT_FOUR_LAMPS").is_some() { 4 } else { 3 };
    for _ in 0..2100 {
        sleep(Duration::from_secs(1)).await;
        let stops = clip.stops.load(Ordering::Relaxed);
        if stops >= 3
            && (std::env::var_os("HUEBEAT_SETUP_MOCK").is_none() || desktop_condition("done"))
            && clip.restored.lock().unwrap().len() == count
        {
            assert!(!frames.lock().unwrap().is_empty());
            sleep(Duration::from_secs(5)).await;
            println!(
                "starts={} stops={stops} frames={} restored={count}",
                clip.starts.load(Ordering::Relaxed),
                frames.lock().unwrap().len()
            );
            rest.abort();
            stream.abort();
            return;
        }
    }
    panic!("desktop test expired")
}

fn desktop_condition(name: &str) -> bool {
    std::env::var_os("HUEBEAT_SETUP_MOCK")
        .is_some_and(|dir| PathBuf::from(dir).join(name).is_file())
}
