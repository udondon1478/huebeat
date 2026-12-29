use hue_client::diag;
use std::{
    collections::BTreeMap,
    fs, io,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use core_types::{Clock, Operation, OutputLamp, PortError, RestoreFailure};
use hue_client::{
    credentials::{self, CredentialStore, Credentials},
    pin::{self, Fingerprint, TrustedBridge},
    AreaLease, AreaStatus, ClipControl, HueClient, HueError, RestoreJournal,
};
use serde::{Deserialize, Serialize};

use crate::{
    ipc::types::*,
    adapters::{fault, number},
    settings::write_atomic,
};

mod sink;
pub use sink::HueSink;
#[cfg(test)]
mod tests;

struct ConfirmTransition<'a> {
    selected: Option<Vec<(String, Vec<u8>)>>,
    client: &'a HueClient,
    owner: &'a str,
    pending: Mutex<Option<(bool, tokio::time::Instant)>>,
}

impl<'a> ConfirmTransition<'a> {
    fn new(client: &'a HueClient, owner: &'a str) -> Self {
        Self {
            selected: None,
            client,
            owner,
            pending: Mutex::new(None),
        }
    }
}

impl ClipControl for ConfirmTransition<'_> {
    async fn status(&self, area: &str) -> hue_client::Result<AreaStatus> {
        let pending = self.pending.lock().unwrap().take();
        let stage = diag::Stage::new(if pending.is_some() {
            "ownership"
        } else {
            "area_status"
        });
        loop {
            let status = self.client.status(area).await?;
            let Some((start, deadline)) = pending else {
                stage.finish(true);
                return Ok(status);
            };
            let settling = if start {
                matches!(
                    status,
                    AreaStatus::Inactive | AreaStatus::Active { owner: None }
                )
            } else {
                matches!(&status, AreaStatus::Active { owner: Some(owner) } if owner == self.owner)
            };
            if !settling || tokio::time::Instant::now() >= deadline {
                let matched =
                    matches!(&status,AreaStatus::Active{owner:Some(id)} if id==self.owner);
                diag::record(format!("owner_match={matched}"));
                stage.finish(if start {
                    matched
                } else {
                    status == AreaStatus::Inactive
                });
                return Ok(status);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn action(&self, area: &str, start: bool) -> hue_client::Result<()> {
        diag::timed(
            if start { "start" } else { "stop" },
            self.client.action(area, start),
        )
        .await?;
        *self.pending.lock().unwrap() =
            Some((start, tokio::time::Instant::now() + Duration::from_secs(2)));
        Ok(())
    }

    async fn snapshot(&self, area: &str) -> hue_client::Result<Vec<hue_client::LampSnapshot>> {
        if let Some(lamps) = &self.selected {
            return self.client.snapshot_selected(area, lamps).await;
        }
        self.client.snapshot(area).await
    }

    async fn restore(&self, lamp: &hue_client::LampSnapshot) -> hue_client::Result<()> {
        diag::timed("restore", self.client.restore(lamp)).await
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    bridge: Bridge,
    endpoint: SocketAddr,
    fingerprint: String,
    #[serde(default)]
    hardware_id: Option<Id>,
}

impl Entry {
    fn trust(&self) -> Result<TrustedBridge, Fault> {
        Ok(TrustedBridge {
            endpoint: self.endpoint,
            fingerprint: self
                .fingerprint
                .parse()
                .map_err(|_| failure(FaultCode::TrustRequired, "Approve the bridge certificate"))?,
        })
    }
}

#[derive(Clone)]
struct Probe {
    trust: TrustedBridge,
    expires: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    bridge_id: Id,
    area_id: Id,
    fingerprint: String,
    application_id: Id,
    pending: Vec<Id>,
    lease: RestoreJournal,
}

#[derive(Default)]
struct Known {
    entries: BTreeMap<Id, Entry>,
    probes: BTreeMap<Id, Probe>,
    checked: BTreeMap<Id, BridgeStatus>,
    next_probe: u64,
}

pub struct Service {
    dir: PathBuf,
    #[cfg(test)]
    pub black_sends: std::sync::Mutex<Vec<u64>>,
    pub clock: Arc<dyn Clock>,
    known: Mutex<Known>,
    registry_writable: std::sync::atomic::AtomicBool,
    mutations: tokio::sync::Mutex<()>,
    #[cfg(any(test, feature = "isolated-desktop"))]
    fixture_keys: Option<Arc<std::sync::Mutex<credentials::MemoryCredentials>>>,
    #[cfg(test)]
    fixture_discovery: Option<Vec<Discovery>>,
    #[cfg(test)]
    fixture_endpoint: Option<SocketAddr>,
    dtls_port: u16,
}

impl Service {
    pub fn new(dir: PathBuf, clock: Arc<dyn Clock>) -> Self {
        let entries = read_json(&dir.join("bridges-v1.json"));
        let registry_writable = entries.is_ok();
        Self {
            #[cfg(test)]
            black_sends: Default::default(),
            dir,
            clock,
            known: Mutex::new(Known {
                entries: entries.ok().flatten().unwrap_or_default(),
                ..Known::default()
            }),
            registry_writable: registry_writable.into(),
            mutations: Default::default(),
            #[cfg(any(test, feature = "isolated-desktop"))]
            fixture_keys: cfg!(feature = "isolated-desktop")
                .then(|| Arc::new(Mutex::new(credentials::MemoryCredentials::default()))),
            #[cfg(test)]
            fixture_discovery: None,
            #[cfg(test)]
            fixture_endpoint: None,
            dtls_port: hue_stream::unverified::PORT,
        }
    }

    fn registry_path(&self) -> PathBuf {
        self.dir.join("bridges-v1.json")
    }
    fn journal_path(&self) -> PathBuf {
        self.dir.join("hue-restore-v1.json")
    }

    fn lease_lock(&self) -> Result<fs::File, Fault> {
        fs::create_dir_all(&self.dir).map_err(|_| save_fault())?;
        let path = self.dir.join("hue-session.lock");
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|_| save_fault())?;
        file.try_lock().map_err(|_| {
            failure(
                FaultCode::AreaBusy,
                "Another process controls the local Hue session",
            )
        })?;
        Ok(file)
    }

    pub(crate) fn registry_unreadable(&self) -> bool {
        !self.registry_writable.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn list(&self) -> Result<Vec<BridgeStatus>, Fault> {
        if self.registry_unreadable() {
            return Err(failure(
                FaultCode::SettingsCorrupt,
                "Saved bridge settings are unreadable",
            ));
        }
        let known = self.known.lock().unwrap();
        let mut values: Vec<_> = known
            .entries
            .values()
            .map(|entry| {
                known
                    .checked
                    .get(&entry.bridge.id)
                    .cloned()
                    .unwrap_or(BridgeStatus {
                        bridge: entry.bridge.clone(),
                        health: BridgeHealth::Unchecked,
                        checked_at_ms: None,
                    })
            })
            .collect();
        if let Ok(Some(legacy)) = self.legacy() {
            let entry = legacy.1;
            let id = bridge_id(&entry.ip);
            if !known.entries.contains_key(&id) {
                values.push(BridgeStatus {
                    bridge: Bridge {
                        id,
                        ip: entry.ip,
                        label: "Legacy Hue bridge".into(),
                    },
                    health: BridgeHealth::Legacy,
                    checked_at_ms: None,
                });
            }
        }
        Ok(values)
    }

    pub async fn discover(&self) -> Result<Vec<Discovery>, Fault> {
        #[cfg(test)]
        if let Some(fixtures) = &self.fixture_discovery {
            return Ok(fixtures.clone());
        }
        #[cfg(feature = "isolated-desktop")]
        if crate::stage::fixture::enabled() {
            return Ok(vec![Discovery {
                id: None,
                ip: std::net::Ipv4Addr::LOCALHOST.to_string(),
                label: "Hue".into(),
            }]);
        }
        let discovered =
            tokio::task::spawn_blocking(|| hue_client::discover_bridges(Duration::from_secs(3)))
                .await
                .map_err(|_| failure(FaultCode::BridgeUnavailable, "Bridge discovery failed"))?
                .map_err(wire_error)?;
        Ok(discovered
            .into_iter()
            .map(|bridge| Discovery {
                ip: bridge.ip,
                label: bridge.name,
                id: bridge.bridge_id,
            })
            .collect())
    }

    pub async fn probe(&self, ip: &str) -> Result<Trust, Fault> {
        let ip = ip
            .parse::<IpAddr>()
            .map_err(|_| failure(FaultCode::InvalidArgument, "Enter a bridge IP address"))?;
        #[cfg(test)]
        if let Some(endpoint) = self.fixture_endpoint {
            assert!(ip.is_loopback() && endpoint.ip() == ip);
            return self.probe_endpoint(endpoint).await;
        }
        self.probe_endpoint(SocketAddr::new(ip, 443)).await
    }

    async fn probe_endpoint(&self, endpoint: SocketAddr) -> Result<Trust, Fault> {
        let fingerprint = pin::probe(endpoint).await.map_err(wire_error)?;
        let expires = self.clock.now_ms().saturating_add(190_000);
        let mut known = self.known.lock().unwrap();
        let now = self.clock.now_ms();
        known.probes.retain(|_, probe| probe.expires > now);
        if known.probes.len() >= 16 {
            return Err(failure(
                FaultCode::Busy,
                "Too many pending bridge certificate probes",
            ));
        }
        known.next_probe += 1;
        let probe_id = format!("probe-{}", known.next_probe);
        known.probes.insert(
            probe_id.clone(),
            Probe {
                trust: TrustedBridge {
                    endpoint,
                    fingerprint,
                },
                expires,
            },
        );
        Ok(Trust {
            probe_id,
            ip: endpoint.ip().to_string(),
            fingerprint_sha256: fingerprint.to_string(),
            expires_at_ms: expires.into(),
        })
    }

    fn approved(&self, probe_id: &str, accepted: &str) -> Result<TrustedBridge, Fault> {
        let accepted: Fingerprint = accepted.parse().map_err(wire_error)?;
        let known = self.known.lock().unwrap();
        let probe = known
            .probes
            .get(probe_id)
            .filter(|value| {
                value.expires > self.clock.now_ms() && value.trust.fingerprint == accepted
            })
            .ok_or_else(|| {
                failure(
                    FaultCode::TrustRequired,
                    "The confirmed fingerprint must match a current probe",
                )
            })?;
        Ok(probe.trust)
    }

    pub async fn pair(
        &self,
        probe_id: &str,
        accepted: &str,
        replace: Option<&str>,
    ) -> Result<Bridge, Fault> {
        let _guard = self.mutations.lock().await;
        let trust = self.approved(probe_id, accepted)?;
        self.require_writable()?;
        let _lease = self.lease_lock()?;
        if self.read_journal()?.is_some() {
            return Err(failure(
                FaultCode::RestorePending,
                "Resolve restoration before pairing",
            ));
        }
        let ip = trust.endpoint.ip().to_string();
        let hardware = trust.bridge_id().await.map_err(wire_error)?;
        let canonical = bridge_id(&hardware);
        let mut id = canonical.clone();
        for entry in self.known.lock().unwrap().entries.values() {
            if entry.bridge.id == canonical || entry.hardware_id.as_ref() == Some(&hardware) {
                if entry.bridge.ip != ip && entry.fingerprint != trust.fingerprint.to_string() {
                    return Err(failure(
                        FaultCode::TrustChanged,
                        "The selected address does not match the saved bridge",
                    ));
                }
                id.clone_from(&entry.bridge.id);
            } else if entry.bridge.ip == ip {
                return Err(failure(
                    FaultCode::TrustRequired,
                    "Use certificate confirmation for the previously saved bridge",
                ));
            }
        }
        if self
            .legacy()
            .ok()
            .flatten()
            .is_some_and(|(_, legacy, _)| legacy.ip == ip)
        {
            // Keep the selected IP-derived ID so that the new registry entry
            // shadows the TOML registration even after a restart or IP change.
            let legacy_id = bridge_id(&ip);
            let known = self.known.lock().unwrap();
            if replace != Some(&legacy_id)
                || (id != canonical && id != legacy_id)
                || known.entries.contains_key(&canonical)
                || (id != legacy_id && known.entries.contains_key(&legacy_id))
            {
                return Err(failure(
                    FaultCode::TrustRequired,
                    "Select the saved bridge for re-pairing",
                ));
            }
            id = legacy_id;
        }
        if replace.is_some_and(|selected| selected != id) {
            return Err(failure(
                FaultCode::TrustRequired,
                "The selected bridge does not match the probe",
            ));
        }
        let mut keys = self.vault()?;
        let previous = keys.get(&id).map_err(|_| credential_fault())?;
        let value = hue_client::pair_trusted(trust, "huebeat#desktop")
            .await
            .map_err(wire_error)?;
        let result = (|| {
            keys.put(&id, value.clone())
                .map_err(|_| credential_fault())?;
            if keys.get(&id).map_err(|_| credential_fault())?.as_ref() != Some(&value) {
                return Err(credential_fault());
            }
            self.upsert(id.clone(), trust, hardware.clone())
        })();
        if result.is_err() {
            if let Some(previous) = previous {
                keys.put(&id, previous).map_err(|_| credential_fault())?;
            } else {
                keys.remove(&id).map_err(|_| credential_fault())?;
            }
        } else {
            self.known.lock().unwrap().probes.remove(probe_id);
        }
        result
    }

    pub async fn confirm(&self, id: &str, probe_id: &str, accepted: &str) -> Result<Bridge, Fault> {
        let _guard = self.mutations.lock().await;
        let trust = self.approved(probe_id, accepted)?;
        self.require_writable()?;
        let ip = trust.endpoint.ip().to_string();
        let saved = self.known.lock().unwrap().entries.get(id).cloned();
        let legacy = self
            .legacy()
            .ok()
            .flatten()
            .filter(|(_, bridge, _)| saved.is_none() && bridge_id(&bridge.ip) == id);
        if saved.is_none() && legacy.as_ref().is_none_or(|(_, bridge, _)| bridge.ip != ip) {
            return Err(failure(
                FaultCode::TrustRequired,
                "Probe the address of the selected bridge",
            ));
        }
        let hardware = trust.bridge_id().await.map_err(wire_error)?;
        if let Some(entry) = &saved {
            if entry.hardware_id.as_ref().is_some_and(|id| id != &hardware)
                || (entry.bridge.ip != ip
                    && (entry.hardware_id.as_ref() != Some(&hardware)
                        || entry.fingerprint != trust.fingerprint.to_string()))
            {
                return Err(failure(
                    FaultCode::TrustChanged,
                    "The selected address does not match the saved bridge",
                ));
            }
        }
        let mut keys = self.vault()?;
        let stored_id = if legacy.is_some() && saved.is_none() {
            bridge_id(&hardware)
        } else {
            id.to_owned()
        };
        if let Some((original, pair, config)) = legacy {
            let new_settings = toml::to_string_pretty(&config).map_err(|_| save_fault())?;
            let path = crate::config::config_path(&self.dir);
            let creds = Credentials {
                application_key: pair.app_key,
                client_key: pair.client_key,
            };
            credentials::migrate_legacy(trust, &stored_id, &creds, &mut keys, || {
                self.upsert(stored_id.clone(), trust, hardware.clone())
                    .map_err(|_| io::Error::other("bridge settings save failed"))?;
                crate::config::replace_after_migration(&path, &original, new_settings.as_bytes())
            })
            .await
            .map_err(|e| match e {
                credentials::MigrationError::Bridge(e) => wire_error(e),
                _ => save_fault(),
            })?;
        } else {
            let creds = keys
                .get(id)
                .map_err(|_| credential_fault())?
                .ok_or_else(credential_fault)?;
            HueClient::with_trust(trust, &creds)
                .map_err(wire_error)?
                .application_id()
                .await
                .map_err(wire_error)?;
            self.upsert(stored_id.clone(), trust, hardware)?;
        }
        self.known.lock().unwrap().probes.remove(probe_id);
        Ok(self.entry(&stored_id)?.bridge)
    }

    fn require_writable(&self) -> Result<(), Fault> {
        if !self
            .registry_writable
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(save_fault());
        }
        Ok(())
    }

    fn upsert(&self, id: Id, trust: TrustedBridge, hardware_id: Id) -> Result<Bridge, Fault> {
        let mut known = self.known.lock().unwrap();
        let bridge = Bridge {
            id: id.clone(),
            ip: trust.endpoint.ip().to_string(),
            label: "Philips Hue".into(),
        };
        let entry = Entry {
            bridge: bridge.clone(),
            endpoint: trust.endpoint,
            fingerprint: trust.fingerprint.to_string(),
            hardware_id: Some(hardware_id),
        };
        let mut entries = known.entries.clone();
        entries.insert(id.clone(), entry);
        save_json(&self.registry_path(), &entries).map_err(|_| save_fault())?;
        known.entries = entries;
        known.checked.insert(
            id.clone(),
            BridgeStatus {
                bridge: bridge.clone(),
                health: BridgeHealth::Reachable,
                checked_at_ms: Some(self.clock.now_ms().into()),
            },
        );
        Ok(bridge)
    }

    #[cfg(test)]
    pub async fn forget(&self, id: &str) -> Result<(), Fault> {
        let _guard = self.mutations.lock().await;
        self.require_writable()?;
        if self.read_journal()?.is_some_and(|job| job.bridge_id == id) {
            return Err(failure(
                FaultCode::RestorePending,
                "Resolve restoration before forgetting the bridge",
            ));
        }
        let mut known = self.known.lock().unwrap();
        if self
            .legacy()
            .ok()
            .flatten()
            .is_some_and(|(_, bridge, _)| bridge_id(&bridge.ip) == id)
        {
            // Deleting an entry must not resurrect its old plaintext credentials.
            save_json(&self.dir.join("forgotten-legacy-v1.json"), &id).map_err(|_| save_fault())?;
            if !known.entries.contains_key(id) {
                return Ok(());
            }
        }
        if !known.entries.contains_key(id) {
            return Err(failure(
                FaultCode::TrustRequired,
                "Bridge is not registered",
            ));
        }
        let mut entries = known.entries.clone();
        entries.remove(id);
        save_json(&self.registry_path(), &entries).map_err(|_| save_fault())?;
        known.entries = entries;
        known.checked.remove(id);
        self.vault()?.remove(id).map_err(|_| credential_fault())
    }

    fn entry(&self, id: &str) -> Result<Entry, Fault> {
        self.known
            .lock()
            .unwrap()
            .entries
            .get(id)
            .cloned()
            .ok_or_else(|| {
                failure(
                    FaultCode::TrustRequired,
                    "Approve the saved bridge before connecting",
                )
            })
    }

    fn client(&self, id: &str) -> Result<(Entry, HueClient, Credentials), Fault> {
        let entry = self.entry(id)?;
        let registration = || failure(FaultCode::Authentication, "登録情報を読めません");
        let credentials = self
            .vault().map_err(|_| registration())?
            .get(id)
            .map_err(|_| registration())?
            .ok_or_else(registration)?;
        let client = HueClient::with_trust(entry.trust()?, &credentials).map_err(wire_error)?;
        Ok((entry, client, credentials))
    }

    pub async fn check(&self, id: &str) -> Result<BridgeStatus, Fault> {
        diag::record("check".into());
        let entry = self.entry(id)?;
        let trust = entry.trust()?;
        self.known.lock().unwrap().checked.remove(id);
        let stage = diag::Stage::new("certificate");
        let probe = pin::probe(trust.endpoint).await;
        stage.finish(matches!(&probe,Ok(fp) if *fp==trust.fingerprint));
        let health = match probe {
            Ok(fingerprint) if fingerprint != trust.fingerprint => BridgeHealth::TrustChanged,
            Ok(_) => {
                let (_, client, credentials) = self.client(id)?;
                diag::record(format!(
                    "client_key_length_ok={}",
                    credentials.client_key.len() == 32
                ));
                client.application_id().await.map_err(wire_error)?;
                let _ = trust.bridge_id().await;
                BridgeHealth::Reachable
            }
            Err(HueError::Timeout) => return Err(wire_error(HueError::Timeout)),
            Err(_) => BridgeHealth::Unreachable,
        };
        let status = BridgeStatus {
            bridge: entry.bridge,
            health,
            checked_at_ms: Some(self.clock.now_ms().into()),
        };
        self.known
            .lock()
            .unwrap()
            .checked
            .insert(id.to_owned(), status.clone());
        Ok(status)
    }

    pub async fn areas(&self, id: &str) -> Result<Vec<Area>, Fault> {
        let (_, client, _) = self.client(id)?;
        let mut areas = Vec::new();
        diag::record("list_areas".into());
        let configs = client.entertainment_configs().await.map_err(wire_error)?;
        diag::record(format!("areas={}", configs.len()));
        let any = !configs.is_empty();
        for (index, area) in configs.into_iter().enumerate() {
            diag::record(format!(
                "area-{} channels={}",
                index + 1,
                area.channels.len()
            ));
            let availability = match client.status(&area.id).await {
                Ok(AreaStatus::Inactive) => AreaAvailability::Available,
                Ok(AreaStatus::Active { .. }) => AreaAvailability::Busy,
                _ => AreaAvailability::Unknown,
            };
            if area.channels.is_empty() {
                continue;
            }
            let lamps = match diag::timed("mapping", client.area_lamps(&area.id)).await {
                Ok(l) if !l.is_empty() => l,
                Ok(_) | Err(HueError::Membership | HueError::Unexpected(_)) => continue,
                Err(e) => return Err(wire_error(e)),
            };
            diag::record(format!("lamps={}", lamps.len()));
            let lamps = lamps
                .into_iter()
                .map(|lamp| {
                    let position = lamp.position.map(|position| position.map(number));
                    Lamp {
                        id: lamp.id,
                        name: lamp.name,
                        archetype: lamp.archetype,
                        channels: lamp.channels.into_iter().map(Into::into).collect(),
                        bridge_position: position.clone(),
                        position,
                        role: None,
                    }
                })
                .collect();
            areas.push(Area {
                id: area.id,
                name: area.name,
                availability,
                lamps,
            });
        }
        if any && areas.is_empty() {
            return Err(failure(FaultCode::AreaMissing, "No mapped lamps"));
        }
        Ok(areas)
    }

    fn legacy(
        &self,
    ) -> Result<Option<(Vec<u8>, hue_client::PairedBridge, crate::config::AppConfig)>, Fault> {
        let path = crate::config::config_path(&self.dir);
        let source = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(save_fault()),
        };
        let text = std::str::from_utf8(&source).map_err(|_| save_fault())?;
        let mut config: crate::config::AppConfig =
            toml::from_str(text).map_err(|_| save_fault())?;
        let forgotten: Option<Id> =
            read_json(&self.dir.join("forgotten-legacy-v1.json")).map_err(|_| save_fault())?;
        Ok(config
            .bridge
            .take()
            .filter(|bridge| forgotten.as_ref() != Some(&bridge_id(&bridge.ip)))
            .map(|bridge| (source, bridge, config)))
    }

    fn vault(&self) -> Result<Vault, Fault> {
        #[cfg(any(test, feature = "isolated-desktop"))]
        if let Some(fixture) = &self.fixture_keys {
            return Ok(Vault::Fixture(fixture.clone()));
        }
        #[cfg(windows)]
        {
            return credentials::WindowsCredentials::new(&format!(
                "{}.bridge",
                self.dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or_else(credential_fault)?
            ))
            .map(Vault::Windows)
            .map_err(|_| credential_fault());
        }
        #[cfg(not(windows))]
        Err(credential_fault())
    }

    fn read_journal(&self) -> Result<Option<Journal>, Fault> {
        read_json(&self.journal_path()).map_err(|_| {
            failure(
                FaultCode::RestorePending,
                "The restoration journal is unreadable",
            )
        })
    }

    pub(crate) fn archive_restore(&self, prepare: impl FnOnce() -> std::io::Result<()>) -> Result<(), Fault> {
        let _change = self.mutations.try_lock().map_err(|_| save_fault())?;
        let _lease = self.lease_lock()?;
        let path = self.journal_path();
        if !path.is_file() || matches!(self.read_journal(), Ok(None)) {
            return Err(save_fault());
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| save_fault())?
            .as_nanos();
        let backup = self.dir.join(format!("hue-restore-archived-{stamp}.json"));
        if backup.try_exists().map_err(|_| save_fault())? {
            return Err(save_fault());
        }
        prepare().map_err(|_| save_fault())?;
        self.archive_bad_registry()?;
        fs::rename(path, backup).map_err(|_| save_fault())
    }

    pub fn pending(&self) -> Result<Option<Restore>, Fault> {
        Ok(self.read_journal()?.map(|job| Restore {
            id: format!("restore-{}", job.area_id),
            target: RestoreTarget {
                kind: RestoreTargetKind::Hue,
                bridge_id: job.bridge_id,
                area_id: job.area_id,
            },
            pending: job
                .pending
                .into_iter()
                .map(|lamp_id| RestorePendingItem {
                    name: lamp_id.clone(),
                    lamp_id,
                    fault: None,
                })
                .collect(),
        }))
    }

    pub(crate) fn repair_registry(
        &self,
        prepare: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<(), Fault> {
        let _mutation = self
            .mutations
            .try_lock()
            .map_err(|_| failure(FaultCode::Busy, "A bridge setup operation is active"))?;
        let _lease = self.lease_lock()?;
        // Another process may have fixed the registration since startup.
        if !self.registry_unreadable()
            || self.read_journal()?.is_some()
            || !self.registry_path().is_file()
            || self.registry_readable()
        {
            return Err(save_fault());
        }
        prepare().map_err(|_| save_fault())?;
        self.archive_bad_registry()
    }

    pub(crate) fn registry_readable(&self) -> bool {
        read_json::<BTreeMap<Id, Entry>>(&self.registry_path()).is_ok()
    }

    fn archive_bad_registry(&self) -> Result<(), Fault> {
        if self.registry_unreadable() {
            if !self.registry_path().is_file() {
                return Err(save_fault());
            }
            crate::settings::archive_corrupt(&self.registry_path()).map_err(|_| save_fault())?;
            self.registry_writable
                .store(true, std::sync::atomic::Ordering::Release);
        }
        Ok(())
    }

    fn save_journal(&self, value: Option<Journal>) -> hue_client::Result<()> {
        save_json(&self.journal_path(), &value)
            .map_err(|_| HueError::Bridge("restoration checkpoint failed".into()))
    }

    pub async fn retry(
        &self,
        restore: &Restore,
        operation: &Operation,
    ) -> Result<Vec<RestoreFailure>, PortError> {
        let _lock = self.lease_lock().map_err(port_fault)?;
        let job = self
            .read_journal()
            .map_err(port_fault)?
            .ok_or_else(|| port_error("Restoration journal is missing"))?;
        let (entry, clip, _) = self.client(&job.bridge_id).map_err(port_fault)?;
        if restore.target.bridge_id != job.bridge_id
            || restore.target.area_id != job.area_id
            || job.fingerprint != entry.fingerprint
        {
            return Err(port_error("Restoration target no longer matches"));
        }
        let application_id = clip
            .application_id()
            .await
            .map_err(|error| port_fault(wire_error(error)))?;
        if application_id != job.application_id {
            return Err(port_error("Restoration owner no longer matches"));
        }
        let mut lease = AreaLease::resume(job.lease, application_id.clone())
            .map_err(|_| port_error("Invalid restoration journal"))?;
        self.cleanup(
            &mut lease,
            &clip,
            &entry,
            &job.area_id,
            &application_id,
            operation,
        )
        .await
    }

    async fn cleanup(
        &self,
        lease: &mut AreaLease,
        clip: &HueClient,
        entry: &Entry,
        area: &str,
        owner: &str,
        operation: &Operation,
    ) -> Result<Vec<RestoreFailure>, PortError> {
        let deadline = tokio::time::Instant::now()
            + Duration::from_millis(operation.deadline_ms.saturating_sub(self.clock.now_ms()));
        let transition = ConfirmTransition::new(clip, owner);
        let result = lease
            .stop_restore_with_checkpoint(&transition, deadline, |journal| {
                self.checkpoint(entry, area, owner, journal)
            })
            .await;
        match result {
            Ok(pending) => {
                if pending.is_empty() {
                    self.save_journal(None)
                        .map_err(|_| port_error("Unable to clear restoration journal"))?;
                }
                Ok(pending
                    .into_iter()
                    .map(|lamp_id| RestoreFailure {
                        lamp_id,
                        error: port_error("Lamp restoration failed"),
                    })
                    .collect())
            }
            Err(error) => Err(port_fault(wire_error(error))),
        }
    }

    fn checkpoint(
        &self,
        entry: &Entry,
        area: &str,
        owner: &str,
        journal: RestoreJournal,
    ) -> hue_client::Result<()> {
        let pending = journal.pending_ids();
        self.save_journal(Some(Journal {
            bridge_id: entry.bridge.id.clone(),
            area_id: area.into(),
            fingerprint: entry.fingerprint.clone(),
            application_id: owner.into(),
            pending,
            lease: journal,
        }))
    }
}

fn bridge_id(ip: &str) -> String {
    format!("hue-{ip}")
}
fn failure(code: FaultCode, message: &str) -> Fault {
    fault(code, FaultSource::Hue, message)
}
fn credential_fault() -> Fault {
    failure(
        FaultCode::SaveFailed,
        "ブリッジの登録情報を読み書きできません。",
    )
}
fn save_fault() -> Fault {
    failure(FaultCode::SaveFailed, "Bridge settings could not be saved")
}
fn port_fault(fault: Fault) -> PortError {
    use core_types::PortErrorKind::*;
    PortError {
        kind: match fault.code {
            FaultCode::AreaBusy => AreaBusy,
            FaultCode::AreaMissing => AreaMissing,
            FaultCode::Authentication => Authentication,
            FaultCode::TrustRequired => TrustRequired,
            FaultCode::TrustChanged => TrustChanged,
            FaultCode::BridgeUnavailable => BridgeUnavailable,
            FaultCode::RestorePending => RestorePending,
            _ => Stream,
        },
        message: fault.message,
        retryable: fault.retryable,
    }
}
fn port_error(message: &str) -> PortError {
    PortError {
        kind: core_types::PortErrorKind::Stream,
        message: message.into(),
        retryable: true,
    }
}
fn wire_error(error: HueError) -> Fault {
    match error {
        HueError::TrustRequired => {
            failure(FaultCode::TrustRequired, "Confirm the bridge certificate")
        }
        HueError::LinkButtonNotPressed => failure(
            FaultCode::LinkButton,
            "ブリッジ本体の丸いボタンを押してから、30秒以内にもう一度押してください",
        ),
        HueError::Rejected => failure(
            FaultCode::BridgeUnavailable,
            "ブリッジが要求を拒否しました。",
        ),
        HueError::HttpStatus(status) if matches!(status.as_u16(), 401 | 403) => failure(
            FaultCode::Authentication,
            &format!("ブリッジが認証を拒否しました（HTTP {}）。", status.as_u16()),
        ),
        HueError::Timeout => failure(
            FaultCode::BridgeUnavailable,
            "ブリッジの応答が時間切れになりました。",
        ),
        HueError::Identity(Some(401 | 403)) => failure(
            FaultCode::Authentication,
            "ブリッジの登録を確認してください",
        ),
        HueError::Identity(status) => failure(
            FaultCode::BridgeUnavailable,
            &format!(
                "ブリッジから配信用の識別子を取得できませんでした（{}）。",
                status
                    .map(|s| format!("HTTP {s}"))
                    .unwrap_or_else(|| "通信断".into())
            ),
        ),
        HueError::HttpStatus(status) => failure(
            FaultCode::BridgeUnavailable,
            &format!("ブリッジが HTTP {} を返しました。", status.as_u16()),
        ),
        HueError::Transport => failure(
            FaultCode::BridgeUnavailable,
            "ブリッジから応答を確認できませんでした。",
        ),
        HueError::Bridge(ref message) if message == "entertainment area occupied" => {
            failure(FaultCode::AreaBusy, "エリアは別の配信が使用中です。")
        }
        HueError::Bridge(ref message) if message == "entertainment area missing" => {
            failure(FaultCode::AreaMissing, "エリアが見つかりません。")
        }
        HueError::Bridge(ref message) if message == "CLIP did not confirm stream ownership" => {
            failure(
                FaultCode::BridgeUnavailable,
                "開始要求後に配信の所有を確認できませんでした。",
            )
        }
        _ => failure(FaultCode::BridgeUnavailable, "The bridge request failed"),
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn save_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec(value).map_err(io::Error::other)?)
}

enum Vault {
    #[cfg(windows)]
    Windows(credentials::WindowsCredentials),
    #[cfg(any(test, feature = "isolated-desktop"))]
    Fixture(Arc<Mutex<credentials::MemoryCredentials>>),
}

impl CredentialStore for Vault {
    type Error = ();
    fn put(&mut self, id: &str, value: Credentials) -> Result<(), ()> {
        match self {
            #[cfg(windows)]
            Self::Windows(store) => store.put(id, value).map_err(|_| ()),
            #[cfg(any(test, feature = "isolated-desktop"))]
            Self::Fixture(store) => store.lock().unwrap().put(id, value).map_err(|_| ()),
            #[allow(unreachable_patterns)]
            _ => Err(()),
        }
    }
    fn get(&self, id: &str) -> Result<Option<Credentials>, ()> {
        match self {
            #[cfg(windows)]
            Self::Windows(store) => store.get(id).map_err(|_| ()),
            #[cfg(any(test, feature = "isolated-desktop"))]
            Self::Fixture(store) => store.lock().unwrap().get(id).map_err(|_| ()),
            #[allow(unreachable_patterns)]
            _ => Err(()),
        }
    }
    fn remove(&mut self, id: &str) -> Result<(), ()> {
        match self {
            #[cfg(windows)]
            Self::Windows(store) => store.remove(id).map_err(|_| ()),
            #[cfg(any(test, feature = "isolated-desktop"))]
            Self::Fixture(store) => store.lock().unwrap().remove(id).map_err(|_| ()),
            #[allow(unreachable_patterns)]
            _ => Err(()),
        }
    }
}

fn output_lamps(lamps: Vec<hue_client::AreaLamp>) -> Vec<OutputLamp> {
    lamps
        .into_iter()
        .map(|lamp| OutputLamp {
            id: lamp.id,
            name: lamp.name,
            archetype: lamp.archetype,
            channels: lamp.channels,
            position: lamp.position,
        })
        .collect()
}
