use super::*;
mod performance;
use crate::session::Event;
use crate::{adapters, session::Session};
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
                self.session(),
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
            for channel in packet[52..].chunks_exact(7) {
                for (j, rgb) in channel[1..].chunks_exact(2).enumerate() {
                    let track = flashes.entry((channel[0], j)).or_default();
                    track.record(at, linear(u16::from_be_bytes([rgb[0], rgb[1]])), 1e-6);
                    if violation.is_none() && track.peak > 3 {
                        violation = Some((at, channel[0], j, track.cycles.clone()));
                    }
                    peak = peak.max(track.peak);
                }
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
    reopened.repair_registry().unwrap();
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

#[tokio::test]
async fn initial_server_error_restores_after_continuous_inactivity() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    fixture.clip.next_start_status.store(502, Ordering::Relaxed);
    start(&session, &bridge);
    let after = state(&session, SessionState::Faulted).await;
    assert!(after.restore.is_none(), "{after:?}");
    assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), 0);
    assert_eq!(fixture.clip.stops.load(Ordering::Relaxed), 0);
    assert_eq!(fixture.clip.restored.lock().unwrap().len(), 3);
    start(&session, &bridge);
    state(&session, SessionState::Running).await;
    session.stop().await;
}

#[tokio::test]
async fn late_initial_start_is_stopped_before_restoration() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    fixture
        .clip
        .initial_start_delay_ms
        .store(2_600, Ordering::Relaxed);
    start(&session, &bridge);
    let after = state(&session, SessionState::Faulted).await;
    assert!(after.restore.is_none(), "{after:?}");
    assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.clip.stops.load(Ordering::Relaxed), 1);
    assert_eq!(fixture.clip.restored.lock().unwrap().len(), 3);
}

#[derive(Default)]
struct WirePulses {
    low: Option<f32>,
    high: f32,
    rising: bool,
    count: u64,
    last_rise_ms: Option<u64>,
    shortest_gap_ms: Option<u64>,
    longest_gap_ms: u64,
}

impl WirePulses {
    fn observe(&mut self, at: u64, packet: &[u8]) {
        let level = packet[53..59]
            .chunks_exact(2)
            .map(|value| linear(u16::from_be_bytes([value[0], value[1]])))
            .fold(0.0, f32::max);
        if self.rising {
            self.high = self.high.max(level);
            if level < self.high - 0.04 {
                self.rising = false;
                self.low = Some(level);
            }
        } else {
            let low = self.low.map_or(level, |low| low.min(level));
            self.low = Some(low);
            if level > low + 0.04 {
                self.rising = true;
                self.high = level;
                self.count += 1;
                if let Some(last) = self.last_rise_ms.replace(at) {
                    let gap = at - last;
                    self.shortest_gap_ms = Some(
                        self.shortest_gap_ms
                            .map_or(gap, |previous| previous.min(gap)),
                    );
                    self.longest_gap_ms = self.longest_gap_ms.max(gap);
                }
            }
        }
    }
}

#[tokio::test]
async fn unison_sends_sixty_pulses_in_thirty_seconds() {
    assert_eq!(count_wire_pulses(None, 30_000).await, 60);
}

#[tokio::test]
async fn unison_keeps_manual_tempo_and_limits_fast_pulses() {
    assert_eq!(count_wire_pulses(Some(100), 12_000).await, 20);
    let limited = count_wire_pulses(Some(240), 12_000).await;
    assert!((1..=36).contains(&limited), "received {limited} pulses");
}

async fn count_wire_pulses(bpm: Option<u64>, window_ms: u64) -> u64 {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    let id = start(&session, &bridge);
    state(&session, SessionState::Running).await;
    if let Some(bpm) = bpm {
        session
            .live(LiveArgs {
                session_id: id.clone(),
                action: LiveAction::TempoOverride {
                    bpm: Some(bpm.into()),
                },
            })
            .unwrap();
    }
    session
        .live(LiveArgs {
            session_id: id,
            action: LiveAction::Cue {
                scene_id: effects::Scene::Unison.id().into(),
                when: CueWhen::Now,
            },
        })
        .unwrap();
    sleep(Duration::from_secs(8)).await;
    let from = fixture.clock.now_ms();
    let until = from + window_ms;
    let mut pulses = WirePulses::default();
    while fixture.clock.now_ms() < until + 60 {
        sleep(Duration::from_millis(200)).await;
        for (at, packet) in fixture.frames.lock().unwrap().drain(..) {
            if at >= from.saturating_sub(400) && at < until {
                pulses.observe(at, &packet);
            }
            if at < from {
                pulses.count = 0;
            }
        }
    }
    session.stop().await;
    pulses.count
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
        ] {
            let _ = fs::remove_file(self.dir.join(name));
        }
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

    fn session(&self) -> Session {
        self.session_with(|_| {})
    }

    fn session_with(&self, emit: impl Fn(Event) + Send + Sync + 'static) -> Session {
        let session = Session::with_adapters(
            self.clock.clone(),
            emit,
            adapters::production(self.service.clone()),
            None,
        );
        session.load_restoration(self.service.pending());
        session.apply_settings(&crate::settings::Store::open(&self.dir).state());
        session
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

#[tokio::test]
async fn wire_flash_budget_and_blackout_latency() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    let id = start(&session, &bridge);
    state(&session, SessionState::Running).await;
    session
        .live(LiveArgs {
            session_id: id.clone(),
            action: LiveAction::Cue {
                scene_id: "all_in".into(),
                when: CueWhen::Now,
            },
        })
        .unwrap();
    session
        .live(LiveArgs {
            session_id: id.clone(),
            action: LiveAction::TempoOverride {
                bpm: Some(174.into()),
            },
        })
        .unwrap();
    sleep(Duration::from_millis(1_400)).await;
    let start = fixture.clock.now_ms();
    for i in 0..44 {
        let action = LiveAction::Master {
            value: if i % 2 == 0 { 0.into() } else { 1.into() },
        };
        session
            .live(LiveArgs {
                session_id: id.clone(),
                action,
            })
            .unwrap();
        sleep(Duration::from_millis(100)).await;
    }
    let samples = fixture.frames.lock().unwrap().clone();
    let mut flashes: [WireFlash; 4] = std::array::from_fn(|_| WireFlash::default());
    let mut red: [WireFlash; 4] = std::array::from_fn(|_| WireFlash::default());
    let mut wire_frames = 0;
    for (when, frame) in samples.into_iter().filter(|(when, _)| *when >= start) {
        let mut area = [0.0; 3];
        for (index, channel) in frame[52..].chunks_exact(7).enumerate() {
            let [r, g, b] =
                [1, 3, 5].map(|i| linear(u16::from_be_bytes([channel[i], channel[i + 1]])));
            flashes[index].record(when, 0.2126 * r + 0.7152 * g + 0.0722 * b, 0.10);
            red[index].record(
                when,
                if r > 0.0 && r >= 0.8 * (r + g + b) {
                    1.0
                } else {
                    0.0
                },
                0.5,
            );
            for (sum, sample) in area.iter_mut().zip([r, g, b]) {
                *sum += sample / 3.0;
            }
        }
        let [r, g, b] = area;
        flashes[3].record(when, 0.2126 * r + 0.7152 * g + 0.0722 * b, 0.10);
        red[3].record(
            when,
            if r > 0.0 && r >= 0.8 * (r + g + b) {
                1.0
            } else {
                0.0
            },
            0.5,
        );
        wire_frames += 1;
    }
    assert!(wire_frames >= 100);
    assert!(flashes.iter().chain(&red).all(|counter| counter.peak <= 3));
    let mut latencies = Vec::new();
    for iteration in 0..20 {
        fixture
            .frame_after(fixture.clock.now_ms(), Some(false))
            .await;
        let before = fixture.clock.now_ms();
        session
            .blackout(BlackoutArgs {
                enabled: true,
                session_id: Some("old-session".into()),
            })
            .unwrap();
        let (after, _) = fixture.frame_after(before, Some(true)).await;
        latencies.push(after - before);
        session
            .blackout(BlackoutArgs {
                enabled: false,
                session_id: Some(id.clone()),
            })
            .unwrap();
        if iteration % 4 == 0 {
            sleep(Duration::from_millis(200)).await;
        }
    }
    let latency = summarize(&mut latencies);
    println!("wire_frames={wire_frames} general_max={:?} red_max={:?} blackout_p50_p95_p99_ms={latency:?}",
        flashes.map(|counter| counter.peak), red.map(|counter| counter.peak));
    assert!(latency[1] <= 50);
    assert_eq!(session.stop().await.state, SessionState::Idle);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "30 minutes of synthetic tempo changes through loopback DTLS"]
async fn tempo_change_soak() {
    use core_types::{AudioRead, AudioSource, InputSelection};
    const TRACKS: [u64; 6] = [120, 128, 126, 140, 120, 174];
    const TRACK_MS: u64 = 300_000;
    struct Tracks(core_types::sim::ClickSource, Arc<AtomicU64>);
    impl AudioSource for Tracks {
        fn open(&mut self, input: &InputSelection, operation: &Operation) -> Result<(), PortError> {
            self.0.open(input, operation)
        }
        fn read(&mut self, now: u64) -> Result<AudioRead, PortError> {
            let mut read = self.0.read(now)?;
            if let AudioRead::Block(block) = &mut read {
                self.1.fetch_min(block.captured_at_ms, Ordering::Relaxed);
                let track = (block.first_sample / (TRACK_MS * 48)) as usize % TRACKS.len();
                let bpm = TRACKS[track];
                for (i, sample) in block.interleaved.iter_mut().enumerate() {
                    let n = (block.first_sample + i as u64) % (TRACK_MS * 48);
                    let age = ((n * bpm) % 2_880_000) as f32 / (48 * bpm) as f32;
                    let offbeat = age - 30_000. / bpm as f32;
                    let tone = |ms: f32, hz: f32, decay: f32| {
                        if ms < 0. {
                            return 0.;
                        }
                        (ms / 2.).min(1.)
                            * (ms * hz * 0.001 * std::f32::consts::TAU).sin()
                            * (-ms / decay).exp()
                    };
                    *sample = 0.7 * tone(age, 57., 120.) + 0.4 * tone(offbeat, 82., 45.);
                }
            }
            Ok(read)
        }
        fn close(&mut self) -> Result<(), PortError> {
            self.0.close()
        }
    }
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let mut adapters = adapters::production(fixture.service.clone());
    let open = adapters.open;
    let origin = Arc::new(AtomicU64::new(u64::MAX));
    let marker = origin.clone();
    adapters.open = Box::new(move |clock, selected, target, analyzer| {
        let mut ports = open(clock, selected, target, analyzer)?;
        ports.input = Box::new(Tracks(Default::default(), marker.clone()));
        Ok(ports)
    });
    let (tx, mut rx) = tokio::sync::mpsc::channel(256);
    let session = Session::with_adapters(
        fixture.clock.clone(),
        move |event| {
            if let Event::Telemetry(t) = event {
                tx.try_send(t).unwrap();
            }
        },
        adapters,
        None,
    );
    session.apply_settings(&crate::settings::Store::open(&fixture.dir).state());
    let id = start(&session, &bridge);
    state(&session, SessionState::Running).await;
    session
        .live(LiveArgs {
            session_id: id,
            action: LiveAction::Cue {
                scene_id: effects::Scene::Unison.id().into(),
                when: CueWhen::Now,
            },
        })
        .unwrap();
    let start = wait(|| {
        let at = origin.load(Ordering::Relaxed);
        (at != u64::MAX).then_some(at)
    })
    .await;
    let mut locked = [None; TRACKS.len()];
    let mut frames = 0;
    let mut wrong = 0;
    let mut report = 60_000;
    let mut late = 0;
    let mut peak_rss = 0;
    loop {
        let t = timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let elapsed = t.t_ms.as_u64().unwrap().saturating_sub(start);
        let i = (elapsed / TRACK_MS) as usize;
        if i >= TRACKS.len() {
            break;
        }
        let age = elapsed % TRACK_MS;
        let bpm = t.grid.bpm.and_then(|n| n.as_f64()).unwrap_or_default();
        if (bpm - TRACKS[i] as f64).abs() <= 0.3 {
            locked[i].get_or_insert(age);
        } else if age > 8000 {
            wrong += 1;
        }
        late = late.max(t.scheduler_late_ms.as_u64().unwrap());
        frames += fixture.frames.lock().unwrap().drain(..).count();
        if elapsed >= report {
            peak_rss = peak_rss.max(rss());
            println!("ms={elapsed} bpm={bpm:.2} lock_ms={locked:?} wrong={wrong} wire={frames} peak_rss={peak_rss} late={late} audio_drops={} frame_drops={}",t.meter.audio_drops,t.frame_drops);
            report += 60_000;
        }
    }
    assert_eq!(session.stop().await.state, SessionState::Idle);
    println!("lock_ms={locked:?} wrong={wrong} frames={frames} peak_rss={peak_rss} late={late}");
    assert!(locked.iter().all(|t| t.is_some_and(|ms| ms <= 8000)));
    assert_eq!(wrong, 0);
    assert!(frames > 1800 * 25);
}

// Millisecond histogram keeps the soak independent of the number of frames.
#[derive(Default)]
struct Latencies(BTreeMap<u64, usize>);

impl Latencies {
    fn push(&mut self, ms: u64) {
        *self.0.entry(ms).or_default() += 1;
    }

    fn percentiles(&self) -> [u64; 3] {
        let n = self.0.values().sum::<usize>();
        assert!(n > 0);
        [50, 95, 99].map(|p| {
            let mut rank = (n * p).div_ceil(100);
            for (&ms, &count) in &self.0 {
                if rank <= count {
                    return ms;
                }
                rank -= count;
            }
            unreachable!()
        })
    }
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-time soak; set HUEBEAT_SOAK_SECONDS to override the default 30 minutes"]
async fn stage2_soak() {
    let seconds: u64 = std::env::var("HUEBEAT_SOAK_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|&seconds| seconds > 0)
        .unwrap_or(1_800);
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let (publish, mut telemetry) = tokio::sync::mpsc::channel(128);
    let drops = Arc::new(AtomicU64::new(0));
    let diagnostics_drops = drops.clone();
    // Pause only the session task, leaving input capture and DTLS reception live.
    let stall = std::env::var("HUEBEAT_STALL_PHASE_MS")
        .ok()
        .map(|s| s.parse::<u64>().unwrap());
    let origin = Arc::new(AtomicU64::new(u64::MAX));
    let first_click = origin.clone();
    let injected = AtomicBool::new(false);
    let session = fixture.session_with(move |event| {
        if let Event::FrameTiming { now, click, .. } = &event {
            if let Some(at) = click {
                origin.fetch_min(*at, Ordering::Relaxed);
            }
            let start = origin.load(Ordering::Relaxed);
            if stall.is_some_and(|phase| start != u64::MAX && *now >= start + 9000 + phase)
                && !injected.swap(true, Ordering::Relaxed)
            {
                println!("inject at={now} origin={start}");
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        if matches!(event, Event::FrameTiming { .. } | Event::Telemetry(_))
            && publish.try_send(event).is_err()
        {
            diagnostics_drops.fetch_add(1, Ordering::Relaxed);
        }
    });
    let runtime = tokio::runtime::Handle::current().metrics();
    let initial_tasks = runtime.num_alive_tasks();
    let initial_rss = rss();
    let id = start(&session, &bridge);
    state(&session, SessionState::Running).await;
    session
        .live(LiveArgs {
            session_id: id,
            action: LiveAction::Cue {
                scene_id: effects::Scene::Unison.id().into(),
                when: CueWhen::Now,
            },
        })
        .unwrap();
    let began = Instant::now();
    // Put both edges halfway between clicks, independent of handshake duration.
    let wire_start = wait(|| {
        let at = first_click.load(Ordering::Relaxed);
        (at != u64::MAX).then_some(at)
    })
    .await
        + 8_250;
    let wire_end = wire_start + seconds * 1_000;
    let mut pulses = WirePulses::default();
    let mut samples = Latencies::default();
    let mut wire_samples = Latencies::default();
    let mut next_report = 60;
    let mut clicks = 0;
    let mut detections = 0;
    let mut renders = 0;
    let mut capture_by_sequence = BTreeMap::new();
    let mut arrival_by_sequence = BTreeMap::new();
    let mut next_sequence = 0_u8;
    let mut high_water = 0;
    let mut peak_rss = initial_rss;
    let mut wire_frames = 0;
    let mut wire_high_water = 0;
    let mut frame_drops = 0;
    let mut pacing_skips = 0;
    let mut audio_drops = 0;
    let mut worst_scheduler_late = 0;
    while fixture.clock.now_ms() < wire_end + 60 {
        sleep(Duration::from_millis(250)).await;
        high_water = high_water.max(telemetry.len());
        while let Ok(event) = telemetry.try_recv() {
            match event {
                Event::FrameTiming {
                    sample_ms,
                    sent_ms,
                    now,
                    late,
                    click,
                    detected,
                    rendered,
                    levels,
                    limited,
                } => {
                    worst_scheduler_late = worst_scheduler_late.max(late);
                    if now >= wire_start && now < wire_end {
                        clicks += usize::from(click.is_some());
                        detections += usize::from(detected.is_some());
                        renders += usize::from(rendered.is_some());
                    }
                    if click.is_some() || detected.is_some() || rendered.is_some() || late >= 50 {
                        println!("tick={now} late={late} click={click:?} detected={detected:?} render={rendered:?} raw_governed={levels:?} limited={limited} sent={sent_ms} seq={next_sequence}");
                    }
                    if let Some(sample_ms) = sample_ms {
                        samples.push(sent_ms.saturating_sub(sample_ms));
                    }
                    capture_by_sequence.insert(next_sequence, sample_ms);
                    next_sequence = next_sequence.wrapping_add(1);
                }
                Event::Telemetry(telemetry) => {
                    frame_drops = telemetry.frame_drops.as_u64().unwrap_or_default();
                    pacing_skips = telemetry.pacing_skips.as_u64().unwrap_or_default();
                    audio_drops = telemetry.meter.audio_drops.as_u64().unwrap_or_default();
                    worst_scheduler_late = worst_scheduler_late
                        .max(telemetry.scheduler_late_ms.as_u64().unwrap_or_default());
                }
                _ => {}
            }
        }
        let mut frames = fixture.frames.lock().unwrap();
        wire_high_water = wire_high_water.max(frames.len());
        wire_frames += frames.len();
        for (at, bytes) in frames.drain(..) {
            if at < wire_end {
                let before = pulses.count;
                pulses.observe(at, &bytes);
                if before != pulses.count {
                    println!("rise={at} seq={} level={:.3}", bytes[11], pulses.high);
                }
            }
            if at < wire_start {
                pulses.count = 0;
                pulses.shortest_gap_ms = None;
                pulses.longest_gap_ms = 0;
            }
            arrival_by_sequence.insert(bytes[11], at);
        }
        capture_by_sequence.retain(|sequence, sample| {
            let Some(received) = arrival_by_sequence.remove(sequence) else {
                return true;
            };
            if let Some(sample) = sample {
                wire_samples.push(received.saturating_sub(*sample));
            }
            false
        });
        assert!(arrival_by_sequence.len() < 32 && capture_by_sequence.len() < 32);
        drop(frames);
        let current = rss();
        peak_rss = peak_rss.max(current);
        if began.elapsed().as_secs() >= next_report {
            println!("seconds={next_report} rss={current} bins=[{},{}] clicks={clicks} detections={detections} renders={renders} rises={}", samples.0.len(), wire_samples.0.len(), pulses.count);
            next_report += 60;
        }
    }
    assert_eq!(session.stop().await.state, SessionState::Idle);
    sleep(Duration::from_millis(1_200)).await;
    let end_rss = rss();
    let end_tasks = runtime.num_alive_tasks();
    let latency = samples.percentiles();
    let wire_latency = wire_samples.percentiles();
    println!(
        "window={wire_start}..{wire_end} clicks={clicks} detections={detections} renders={renders}"
    );
    println!(
        "wire_pulses={} expected={} pacing_skips={pacing_skips} beat_gap_min_max_ms=[{:?},{}]",
        pulses.count,
        seconds * 2,
        pulses.shortest_gap_ms,
        pulses.longest_gap_ms,
    );
    println!("elapsed_seconds={:.2} rss_bytes_start_peak_end=[{initial_rss},{peak_rss},{end_rss}] diagnostic_queue_peak={high_water} receiver_queue_peak={wire_high_water} diagnostic_drops={} audio_drops={audio_drops} frame_drops={frame_drops} wire_frames={wire_frames} scheduler_max_late_ms={worst_scheduler_late} capture_to_dtls_submit_p50_p95_p99_ms={latency:?} capture_to_receiver_p50_p95_p99_ms={wire_latency:?} tasks_before_start_after_stop=[{initial_tasks},{end_tasks}]", began.elapsed().as_secs_f64(), drops.load(Ordering::Relaxed));
    assert!(wire_frames > 0 && wire_latency[1] <= 100);
    assert_eq!(pulses.count, seconds * 2);
    assert_eq!(frame_drops, 0);
    assert_eq!(audio_drops, 0);
    assert!(pulses.shortest_gap_ms.is_some_and(|gap| gap >= 350) && pulses.longest_gap_ms <= 650);
    assert_eq!(drops.load(Ordering::Relaxed), 0);
    assert!(end_tasks <= initial_tasks);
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

async fn state(session: &Session, goal: SessionState) -> Snapshot {
    timeout(Duration::from_secs(15), async {
        loop {
            let snapshot = session.snapshot();
            if snapshot.state == goal {
                break snapshot;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("expected {goal:?}, got {:?}", session.snapshot()))
}

fn dark(packet: &[u8]) -> bool {
    packet[52..]
        .chunks_exact(7)
        .all(|channel| channel[1..].iter().all(|&value| value == 0))
}

fn start(session: &Session, bridge_id: &str) -> Id {
    session
        .start(StartArgs {
            input: Input::Synthetic {
                fixture: "click".into(),
            },
            target: Target::Hue {
                bridge_id: bridge_id.into(),
                area_id: AREA.into(),
            },
        })
        .unwrap()
        .session_id
        .unwrap()
}

#[tokio::test]
async fn ribbon_and_two_bulbs_recover_and_restore_through_the_production_session() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    assert_eq!(session.snapshot().state, SessionState::Idle);
    assert!(fixture.frames.lock().unwrap().is_empty());
    let id = start(&session, &bridge);
    assert_eq!(
        state(&session, SessionState::Running).await.target,
        Some(Target::Hue {
            bridge_id: bridge,
            area_id: AREA.into()
        })
    );
    let (_, lit) = fixture.frame_after(0, Some(false)).await;
    assert_eq!(lit.len(), 52 + 7 * 3);
    assert_eq!(
        lit[52..]
            .chunks_exact(7)
            .map(|channel| channel[0])
            .collect::<Vec<_>>(),
        [4, 5, 6]
    );
    let before = fixture.clip.starts.load(Ordering::Relaxed);
    fixture.clip.offline.store(true, Ordering::Relaxed);
    state(&session, SessionState::Degraded).await;
    *fixture.clip.owner.lock().unwrap() = None;
    fixture.clip.offline.store(false, Ordering::Relaxed);
    let resumed = state(&session, SessionState::Running).await;
    assert!(resumed.armed);
    assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), before + 1);
    let after = fixture.clock.now_ms();
    fixture.frame_after(after, Some(false)).await;
    let blackout = fixture.clock.now_ms();
    session
        .blackout(BlackoutArgs {
            enabled: true,
            session_id: Some("stale".into()),
        })
        .unwrap();
    let (black_at, _) = fixture.frame_after(blackout, Some(true)).await;
    assert!(
        black_at.saturating_sub(blackout) <= 100,
        "black packet arrived after {} ms",
        black_at - blackout
    );
    session
        .blackout(BlackoutArgs {
            enabled: false,
            session_id: Some(id),
        })
        .unwrap();
    assert_eq!(session.stop().await.state, SessionState::Idle);
    assert!(fixture.service.pending().unwrap().is_none());
    let restored = fixture.clip.restored.lock().unwrap();
    for lamp in LAMPS {
        assert_eq!(restored[lamp], json!({"on":{"on":false}}));
    }
}

#[tokio::test]
async fn slow_clip_and_active_dtls_disconnect_recover_and_stop_to_black() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    fixture
        .clip
        .transition_delay_ms
        .store(80, Ordering::Relaxed);
    fixture.clip.warn_restore.store(true, Ordering::Relaxed);
    start(&session, &bridge);
    state(&session, SessionState::Running).await;
    fixture.frame_after(0, Some(false)).await;
    let initial_starts = fixture.clip.starts.load(Ordering::Relaxed);
    fixture.clip.request_delay_ms.store(350, Ordering::Relaxed);
    fixture.clip.drop_dtls.store(true, Ordering::Relaxed);
    let began = Instant::now();
    state(&session, SessionState::Degraded).await;
    let resumed = state(&session, SessionState::Running).await;
    assert!(resumed.armed && began.elapsed() < Duration::from_secs(30));
    println!(
        "DTLS recovery with 350 ms CLIP responses: {} ms",
        began.elapsed().as_millis()
    );
    assert_eq!(
        fixture.clip.starts.load(Ordering::Relaxed),
        initial_starts + 1
    );
    fixture
        .frame_after(fixture.clock.now_ms(), Some(false))
        .await;
    let stopped = fixture.clock.now_ms();
    assert_eq!(session.stop().await.state, SessionState::Idle);
    let frames = fixture.frames.lock().unwrap();
    let black: Vec<_> = frames
        .iter()
        .filter(|(when, packet)| *when >= stopped && dark(packet))
        .collect();
    assert!(
        black.len() >= 3,
        "received {} final black packets",
        black.len()
    );
    assert!(black
        .windows(2)
        .all(|pair| pair[1].0.saturating_sub(pair[0].0) >= 18));
    assert_eq!(fixture.clip.restored.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn clip_rejection_and_throttled_start_remain_distinct() {
    for status in [403, 429, 503] {
        let fixture = Fixture::new().await;
        let bridge = fixture.register_legacy().await;
        let session = fixture.session();
        fixture
            .clip
            .next_start_status
            .store(status, Ordering::Relaxed);
        start(&session, &bridge);
        if status == 403 {
            let result = state(&session, SessionState::Faulted).await;
            assert!(result
                .faults
                .iter()
                .any(|fault| fault.code == FaultCode::Authentication));
            assert!(result.restore.is_none());
        } else {
            state(&session, SessionState::Running).await;
            assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), 1);
            assert_eq!(session.stop().await.state, SessionState::Idle);
        }
    }
}

#[tokio::test]
async fn start_reports_busy_and_missing_areas_without_claiming_them() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    *fixture.clip.owner.lock().unwrap() = Some("another-app".into());
    start(&session, &bridge);
    let busy = state(&session, SessionState::Faulted).await;
    assert_eq!(busy.faults[0].code, FaultCode::AreaBusy);
    fixture.clip.area_missing.store(true, Ordering::Relaxed);
    start(&session, &bridge);
    let missing = state(&session, SessionState::Faulted).await;
    assert_eq!(missing.faults[0].code, FaultCode::AreaMissing);
    assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), 0);
    assert_eq!(fixture.clip.stops.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn late_blackout_and_occupied_recovery_require_explicit_rearm() {
    for case in ["expired", "dark", "occupied"] {
        let fixture = Fixture::new().await;
        let bridge = fixture.register_legacy().await;
        let session = fixture.session();
        let id = start(&session, &bridge);
        state(&session, SessionState::Running).await;
        let initial = fixture.clip.starts.load(Ordering::Relaxed);
        if case == "dark" {
            session
                .blackout(BlackoutArgs {
                    enabled: true,
                    session_id: None,
                })
                .unwrap();
        }
        if case == "occupied" {
            *fixture.clip.owner.lock().unwrap() = Some("another-controller".into());
        } else {
            fixture.clip.offline.store(true, Ordering::Relaxed);
        }
        state(&session, SessionState::Degraded).await;
        if case == "expired" {
            fixture.clock.offset.fetch_add(31_000, Ordering::Relaxed);
        }
        if case == "occupied" {
            wait(|| {
                session
                    .snapshot()
                    .faults
                    .iter()
                    .find(|fault| fault.code == FaultCode::AreaBusy)
                    .cloned()
            })
            .await;
            assert_eq!(fixture.clip.starts.load(Ordering::Relaxed), initial);
        }
        *fixture.clip.owner.lock().unwrap() = None;
        fixture.clip.offline.store(false, Ordering::Relaxed);
        wait(|| {
            let snapshot = session.snapshot();
            (fixture.clip.starts.load(Ordering::Relaxed) > initial
                && snapshot.output_state == OutputState::Ready)
                .then_some(snapshot)
        })
        .await;
        let snapshot = session.snapshot();
        assert_eq!(snapshot.state, SessionState::Degraded);
        assert!(!snapshot.armed);
        fixture
            .frame_after(fixture.clock.now_ms(), Some(true))
            .await;
        if case == "dark" {
            session
                .blackout(BlackoutArgs {
                    enabled: false,
                    session_id: Some(id.clone()),
                })
                .unwrap();
        }
        assert!(
            session
                .live(LiveArgs {
                    session_id: id,
                    action: LiveAction::Rearm
                })
                .unwrap()
                .armed
        );
        assert_eq!(session.stop().await.state, SessionState::Idle);
    }
}

#[tokio::test]
async fn durable_checkpoint_restores_after_offline_startup_and_explicit_retry() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    start(&session, &bridge);
    state(&session, SessionState::Running).await;
    let contents = fs::read_to_string(fixture.service.journal_path()).unwrap();
    assert!(!contents.contains(APP_KEY) && !contents.contains(CLIENT_KEY));
    fixture.clip.refuse_restore.store(true, Ordering::Relaxed);
    assert_eq!(
        session.stop().await.output_state,
        OutputState::RestorePending
    );
    let count = fixture.clip.requests.load(Ordering::Relaxed);
    let reopened = fixture.session();
    let pending = reopened.snapshot().restore.unwrap();
    assert_eq!(pending.pending.len(), 3);
    assert_eq!(fixture.clip.requests.load(Ordering::Relaxed), count);
    fixture.clip.refuse_restore.store(false, Ordering::Relaxed);
    assert_eq!(
        reopened
            .restore(RestoreArgs {
                restore_id: pending.id,
                action: RestoreArgsAction::Retry
            })
            .await
            .unwrap()
            .state,
        SessionState::Idle
    );
    assert!(fixture.service.pending().unwrap().is_none());
    assert_eq!(fixture.clip.restored.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn interrupted_worker_leaves_a_restartable_lease_and_identify_addresses_one_lamp() {
    let fixture = Fixture::new().await;
    let bridge = fixture.register_legacy().await;
    let session = fixture.session();
    start(&session, &bridge);
    state(&session, SessionState::Running).await;
    session.abort_worker_for_fixture();
    state(&session, SessionState::Faulted).await;
    assert_eq!(fixture.clip.stops.load(Ordering::Relaxed), 0);
    assert!(fixture.service.pending().unwrap().is_some());
    assert_eq!(
        session.snapshot().restore.as_ref().unwrap().pending.len(),
        3
    );
    assert!(
        session
            .blackout(BlackoutArgs {
                enabled: true,
                session_id: None
            })
            .unwrap()
            .blackout
    );
    assert!(session.stop().await.blackout);
    let reopened = fixture.session();
    let job = reopened.snapshot().restore.unwrap();
    assert_eq!(job.pending.len(), 3);
    reopened
        .restore(RestoreArgs {
            restore_id: job.id,
            action: RestoreArgsAction::Retry,
        })
        .await
        .unwrap();
    assert_eq!(fixture.clip.stops.load(Ordering::Relaxed), 1);
    let before = fixture.clock.now_ms();
    reopened
        .test_pattern(TestPatternArgs {
            target: Target::Hue {
                bridge_id: bridge,
                area_id: AREA.into(),
            },
            pattern: TestPattern::Identify {
                lamp_id: LAMPS[0].into(),
            },
            duration_ms: 6_000.into(),
        })
        .unwrap();
    state(&reopened, SessionState::Running).await;
    let (_, packet) = fixture.frame_after(before, Some(false)).await;
    assert_eq!(packet.len(), 52 + 7 * 3);
    assert_eq!(packet[52], 4);
    assert!(packet[53..59].iter().any(|component| *component != 0));
    for channel in packet[59..].chunks_exact(7) {
        assert!(channel[1..].iter().all(|component| *component == 0));
    }
    assert_eq!(reopened.stop().await.state, SessionState::Idle);
}

#[test]
fn four_virtual_hours_keep_the_output_governor_bounded() {
    use core_types::{FrameGovernor, FrameMode, LightChannel, LightFrame, SafetyPolicy};
    let mut governor = effects::OutputGovernor::default();
    let policy = SafetyPolicy::default();
    let mut general = WireFlash::default();
    let mut red = WireFlash::default();
    let mut lit = 0;
    let mut limited = 0;
    for now in (0..4 * 60 * 60 * 1_000).step_by(100) {
        let bright = (now / 100) % 2 == 0;
        let rgb = if bright { [1.0, 0.9, 0.6] } else { [0.0; 3] };
        let frame = LightFrame {
            channels: vec![LightChannel {
                lamp_id: "ribbon".into(),
                channel_id: 4,
                rgb,
            }],
        };
        let governed = governor.apply(now, &policy, FrameMode::Standard, frame);
        let [r, g, b] = governed.frame.channels[0].rgb;
        general.record(now, 0.2126 * r + 0.7152 * g + 0.0722 * b, 0.10);
        red.record(
            now,
            if r > 0.0 && r >= 0.8 * (r + g + b) {
                1.0
            } else {
                0.0
            },
            0.5,
        );
        lit += usize::from(r > 0.0);
        limited += usize::from(governed.general_limited);
    }
    assert!(lit > 0 && limited > 0);
    assert!(general.peak <= 3 && red.peak <= 3);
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
                line.eq_ignore_ascii_case(&format!("hue-application-key: {APP_KEY}"))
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
                let channels: Vec<_> = (0..3)
                .map(|i| {
                    json!({"channel_id":4+i,"position":{"x":i as f32-1.0,"y":0,"z":0},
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
                let mut data: Vec<_> = (0..3)
                .map(|i| json!({"id":format!("service-{i}"),"renderer_reference":{"rid":LAMPS[i],"rtype":"light"},"owner":{"rid":format!("device-{i}")}}))
                .collect();
                data.push(json!({"id":"proxy","renderer":false}));
                json!({"errors":[],"data":data})
            }
            ("GET", "/clip/v2/resource/light") => {
                let mut data: Vec<_> = LAMPS
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    json!({"id":id,"owner":{"rid":format!("device-{i}")},
                "metadata":{"name":if i == 0 {"Shelf"} else {"Hue bulb"},
                    "archetype":match i { 0 => Some("hue_lightstrip"), 1 => Some("classic_bulb"), _ => None }},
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
                if fixture.refuse_restore.load(Ordering::Relaxed)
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
    for _ in 0..900 {
        sleep(Duration::from_secs(1)).await;
        let stops = clip.stops.load(Ordering::Relaxed);
        if stops >= 3
            && (std::env::var_os("HUEBEAT_SETUP_MOCK").is_none() || desktop_condition("done"))
            && clip.restored.lock().unwrap().len() == 3
        {
            assert!(!frames.lock().unwrap().is_empty());
            sleep(Duration::from_secs(5)).await;
            println!(
                "starts={} stops={stops} frames={} restored=3",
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

#[tokio::test]
async fn both_tests_run_on_the_wire_and_restore_before_the_next_start() {
    let f = Fixture::new().await;
    let bridge = f.register_legacy().await;
    let session = f.session();
    for pattern in [
        TestPattern::Identify {
            lamp_id: LAMPS[0].into(),
        },
        TestPattern::Rainbow,
    ] {
        let before = f.clock.now_ms();
        session
            .test_pattern(TestPatternArgs {
                target: Target::Hue {
                    bridge_id: bridge.clone(),
                    area_id: AREA.into(),
                },
                pattern,
                duration_ms: 1000.into(),
            })
            .unwrap();
        state(&session, SessionState::Running).await;
        f.frame_after(before, Some(false)).await;
        state(&session, SessionState::Idle).await;
        assert!(f.service.pending().unwrap().is_none());
        assert_eq!(f.clip.restored.lock().unwrap().len(), 3);
        f.clip.restored.lock().unwrap().clear();
    }
    assert_eq!(f.clip.stops.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn trial_wire_restore_and_private_report() {
    use crate::session::trial::Action;
    let f = Fixture::new().await;
    let bridge = f.register_legacy().await;
    let mut store = crate::settings::Store::open(&f.dir);
    let mut output = store.state().settings.output;
    output.low_stimulation = true;
    output.brightness_limit = number(0.1);
    store.update(serde_json::from_value(json!({"expected_rev":store.state().revision,"patch":{"output":output},"persist":true})).unwrap()).unwrap();
    let read = || fs::read(f.dir.join("settings-v1.json")).unwrap();
    let before = read();
    let target = Target::Hue {
        bridge_id: bridge.clone(),
        area_id: AREA.into(),
    };
    let observed = Arc::new(Mutex::new(Vec::new()));
    let samples = observed.clone();
    let s = f.session_with(move |event| {
        if let Event::FrameTiming {
            levels,
            limited: false,
            ..
        } = event
        {
            if levels[0] > 0.01 {
                samples.lock().unwrap().push(levels);
            }
        }
    });
    let id = s
        .start_trial(target.clone(), s.stop_generation())
        .unwrap()
        .session_id
        .unwrap();
    let snap = state(&s, SessionState::Running).await;
    assert_eq!(snap.input_state, AudioState::Off);
    assert_eq!(snap.master.as_f64(), Some(1.0));
    for action in [
        LiveAction::Freeze { enabled: true },
        LiveAction::Master { value: number(0.1) },
    ] {
        assert!(s
            .live(LiveArgs {
                session_id: id.clone(),
                action
            })
            .is_err());
    }
    let area = snap.area.unwrap();
    for step in 0..15 {
        if step == 14 {
            wait(|| {
                s.trial_action(&id, step, Action::Poll)
                    .ok()
                    .filter(|v| !v.warning)
            })
            .await;
        }
        f.frame_after(f.clock.now_ms(), Some(false)).await;
        let at = f.clock.now_ms();
        s.blackout(BlackoutArgs {
            enabled: true,
            session_id: None,
        })
        .unwrap();
        let (_, packet) = f.frame_after(at + 1, None).await;
        assert!(dark(&packet));
        if step == 2 {
            f.clip.offline.store(true, Ordering::Relaxed);
            state(&s, SessionState::Degraded).await;
            f.clip.offline.store(false, Ordering::Relaxed);
            wait(|| (s.snapshot().output_state == OutputState::Ready).then_some(())).await;
            assert!(dark(&f.frame_after(f.clock.now_ms(), None).await.1));
            assert!(!s.snapshot().armed);
        }
        s.blackout(BlackoutArgs {
            enabled: false,
            session_id: Some(id.clone()),
        })
        .unwrap();
        if step == 2 {
            s.live(LiveArgs {
                session_id: id.clone(),
                action: LiveAction::Rearm,
            })
            .unwrap();
        }
        s.trial_action(&id, step, Action::Answer(0)).unwrap();
    }
    state(&s, SessionState::Idle).await;
    assert_eq!(f.clip.restored.lock().unwrap().len(), 3);
    assert!(f.service.pending().unwrap().is_none());
    let report = s.trial_report().unwrap();
    for secret in [bridge.as_str(), AREA, area.name.as_str()]
        .into_iter()
        .chain(
            area.lamps
                .iter()
                .flat_map(|l| [l.id.as_str(), l.name.as_str()]),
        )
    {
        assert!(secret.is_empty() || !report.contains(secret));
    }
    assert!(!report.contains(&f.endpoint.ip().to_string()));
    let samples = observed.lock().unwrap();
    assert!(!samples.is_empty());
    assert!(samples
        .iter()
        .all(|[raw, actual]| (actual - raw * 0.30).abs() < 0.001
            || (actual - raw * 0.50).abs() < 0.001
            || (actual - raw * 0.70).abs() < 0.001));
    assert_eq!(before, read());
}

#[tokio::test]
async fn trial_stop_timeout_and_restart() {
    let f = Fixture::new().await;
    let target = Target::Hue {
        bridge_id: f.register_legacy().await,
        area_id: AREA.into(),
    };
    for mode in ["stop", "timeout", "abort"] {
        let s = f.session();
        s.start_trial(target.clone(), s.stop_generation()).unwrap();
        state(&s, SessionState::Running).await;
        match mode {
            "abort" => {
                s.abort_worker_for_fixture();
                state(&s, SessionState::Faulted).await;
                let reopened = f.session();
                assert!(reopened.start_trial(target.clone(), 0).is_err());
                let restore_id = reopened.snapshot().restore.unwrap().id;
                reopened
                    .restore(RestoreArgs {
                        restore_id,
                        action: RestoreArgsAction::Retry,
                    })
                    .await
                    .unwrap();
            }
            "timeout" => {
                f.clock.offset.fetch_add(600_001, Ordering::Relaxed);
                state(&s, SessionState::Idle).await;
            }
            _ => {
                s.stop().await;
            }
        }
        assert!(f.service.pending().unwrap().is_none());
        assert_eq!(f.clip.restored.lock().unwrap().len(), 3);
        f.clip.restored.lock().unwrap().clear();
    }
}

fn desktop_condition(name: &str) -> bool {
    std::env::var_os("HUEBEAT_SETUP_MOCK")
        .is_some_and(|dir| PathBuf::from(dir).join(name).is_file())
}
