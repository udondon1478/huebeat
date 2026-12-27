use std::{collections::BTreeMap, future::Future, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::Instant;

use crate::{validate_clip, HueClient, HueError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AreaStatus {
    Missing,
    Inactive,
    Active { owner: Option<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamHealth {
    Owned,
    ProbeFailed,
    Lost,
}

/// Put this monitor on the CLIP polling path independently of frame writes.
pub struct AreaMonitor {
    area: String,
    owner: String,
    failed_probes: u8,
}

impl AreaMonitor {
    pub const INTERVAL: Duration = Duration::from_millis(2_500);

    pub async fn poll(&mut self, clip: &impl ClipControl) -> StreamHealth {
        match clip.status(&self.area).await {
            Ok(AreaStatus::Active { owner: Some(owner) }) if owner == self.owner => {
                self.failed_probes = 0;
                StreamHealth::Owned
            }
            Ok(_) => StreamHealth::Lost,
            Err(_) => {
                self.failed_probes = self.failed_probes.saturating_add(1);
                if self.failed_probes >= 2 {
                    StreamHealth::Lost
                } else {
                    StreamHealth::ProbeFailed
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AreaLamp {
    pub id: String,
    pub name: String,
    pub archetype: Option<String>,
    pub channels: Vec<u8>,
    pub position: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LampSnapshot {
    pub lamp_id: String,
    update: Value,
}

pub trait ClipControl: Send + Sync {
    fn status(&self, area: &str) -> impl Future<Output = Result<AreaStatus>> + Send;
    fn action(&self, area: &str, start: bool) -> impl Future<Output = Result<()>> + Send;
    fn snapshot(&self, area: &str) -> impl Future<Output = Result<Vec<LampSnapshot>>> + Send;
    fn restore(&self, lamp: &LampSnapshot) -> impl Future<Output = Result<()>> + Send;
}

/// Keep one lease per output session, including while start or cleanup is
/// pending. The caller serializes commands and retains this after cancellation.
pub struct AreaLease {
    area: String,
    owner: String,
    pending: Vec<LampSnapshot>,
    phase: Phase,
    ever_owned: bool,
    recovery: RecoveryStep,
}

/// Persist alongside the selected bridge ID using the settings writer. It
/// contains light state only. Rehydrate with the same approved credentials.
#[derive(Clone, Serialize, Deserialize)]
pub struct RestoreJournal {
    area: String,
    pending: Vec<LampSnapshot>,
    phase: Phase,
    #[serde(default)]
    ever_owned: bool,
    #[serde(default)]
    recovery: RecoveryStep,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum RecoveryStep {
    #[default]
    Inspect,
    StopIssued,
    WaitInactive,
    Start,
    Confirm,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Idle,
    StartIssued,
    Owned,
    Released,
}

impl RestoreJournal {
    pub fn pending_ids(&self) -> Vec<String> {
        self.pending
            .iter()
            .map(|snapshot| snapshot.lamp_id.clone())
            .collect()
    }
}

impl AreaLease {
    pub fn new(area: String, application_id: String) -> Result<Self> {
        resource_id(&area)?;
        if application_id.is_empty() {
            return Err(HueError::Unexpected("missing stream owner identity".into()));
        }
        Ok(Self {
            area,
            owner: application_id,
            pending: Vec::new(),
            phase: Phase::Idle,
            ever_owned: false,
            recovery: RecoveryStep::Inspect,
        })
    }

    pub fn pending(&self) -> &[LampSnapshot] {
        &self.pending
    }

    /// Only a confirmed release can be carried into another performance.
    pub fn can_continue(&self, area: &str) -> bool {
        self.area == area && self.phase == Phase::Released && !self.pending.is_empty()
    }

    pub fn journal(&self) -> RestoreJournal {
        RestoreJournal {
            area: self.area.clone(),
            pending: self.pending.clone(),
            phase: self.phase,
            ever_owned: self.ever_owned,
            recovery: self.recovery,
        }
    }

    pub fn resume(journal: RestoreJournal, application_id: String) -> Result<Self> {
        let mut lease = Self::new(journal.area, application_id)?;
        for lamp in &journal.pending {
            resource_id(&lamp.lamp_id)?;
        }
        lease.pending = journal.pending;
        lease.phase = journal.phase;
        lease.ever_owned =
            journal.ever_owned || matches!(journal.phase, Phase::Owned | Phase::Released);
        lease.recovery = journal.recovery;
        Ok(lease)
    }

    pub fn monitor(&self) -> Option<AreaMonitor> {
        (self.phase == Phase::Owned).then(|| AreaMonitor {
            area: self.area.clone(),
            owner: self.owner.clone(),
            failed_probes: 0,
        })
    }

    /// Cancellation of this future leaves the journal in place once START has
    /// been issued. Always run stop_restore with a fresh deadline afterwards.
    pub async fn start(&mut self, clip: &impl ClipControl) -> Result<()> {
        self.start_with_checkpoint(clip, |_| Ok(())).await
    }

    /// Persist the snapshot before START can reach the bridge. The callback
    /// must atomically save the journal and must not write credentials.
    pub async fn start_with_checkpoint(
        &mut self,
        clip: &impl ClipControl,
        save: impl FnMut(RestoreJournal) -> Result<()> + Send,
    ) -> Result<()> {
        if self.phase != Phase::Idle {
            return Err(HueError::Bridge("lease already used".into()));
        }
        self.start_preserving_pending(clip, save).await
    }

    pub async fn start_preserving_pending(
        &mut self,
        clip: &impl ClipControl,
        mut save: impl FnMut(RestoreJournal) -> Result<()> + Send,
    ) -> Result<()> {
        if !matches!(self.phase, Phase::Idle | Phase::Released) {
            return Err(HueError::Bridge("area has not been released".into()));
        }
        require_inactive(clip.status(&self.area).await?)?;
        let mut snapshots = clip.snapshot(&self.area).await?;
        snapshots.retain(|new| !self.pending.iter().any(|old| old.lamp_id == new.lamp_id));
        if snapshots.is_empty() {
            return Err(HueError::Bridge("area has no participating lights".into()));
        }
        require_inactive(clip.status(&self.area).await?)?;
        let old = self.journal();
        self.pending.extend(snapshots);
        self.ever_owned = false;
        self.recovery = RecoveryStep::Inspect;
        self.phase = Phase::StartIssued;
        if let Err(error) = save(self.journal()) {
            *self = Self::resume(old, self.owner.clone())?;
            return Err(error);
        }
        if let Err(error) = clip.action(&self.area, true).await {
            if error.start_rejected() {
                *self = Self::resume(old, self.owner.clone())?;
                save(self.journal())?;
            }
            return Err(error);
        }
        if self.owns(clip.status(&self.area).await?) {
            self.phase = Phase::Owned;
            self.ever_owned = true;
            save(self.journal())?;
            return Ok(());
        }
        Err(HueError::Bridge(
            "CLIP did not confirm stream ownership".into(),
        ))
    }

    pub async fn healthy(&self, clip: &impl ClipControl) -> Result<bool> {
        Ok(self.phase == Phase::Owned && self.owns(clip.status(&self.area).await?))
    }

    /// Reclaim the same area while preserving the pre-show snapshots.
    pub async fn reacquire(
        &mut self,
        clip: &impl ClipControl,
        mut save: impl FnMut(RestoreJournal) -> Result<()> + Send,
    ) -> Result<AreaStatus> {
        if self.pending.is_empty() || !matches!(self.phase, Phase::Owned | Phase::StartIssued) {
            return Err(HueError::Bridge("no stream lease to recover".into()));
        }
        let status = clip.status(&self.area).await?;
        if self.owns(status.clone()) {
            self.phase = Phase::Owned;
            self.ever_owned = true;
            save(self.journal())?;
            return Ok(status);
        }
        if status != AreaStatus::Inactive {
            return Ok(status);
        }
        self.phase = Phase::StartIssued;
        save(self.journal())?;
        clip.action(&self.area, true).await?;
        let status = clip.status(&self.area).await?;
        if self.owns(status.clone()) {
            self.phase = Phase::Owned;
            self.ever_owned = true;
            save(self.journal())?;
        }
        Ok(status)
    }

    /// Restart an owned CLIP stream after the DTLS transport was closed.
    /// Reuse the same lease across attempts. Only returned active ownership
    /// matching this lease authorizes a new DTLS handshake.
    pub async fn restart_for_recovery(
        &mut self,
        clip: &impl ClipControl,
        mut save: impl FnMut(RestoreJournal) -> Result<()> + Send,
    ) -> Result<AreaStatus> {
        if self.pending.is_empty() || !matches!(self.phase, Phase::Owned | Phase::StartIssued) {
            return Err(HueError::Bridge("no stream lease to recover".into()));
        }
        let mut status = clip.status(&self.area).await?;
        if status != AreaStatus::Inactive && !self.owns(status.clone()) {
            return Ok(status);
        }
        if self.owns(status.clone())
            && matches!(
                self.recovery,
                RecoveryStep::Inspect | RecoveryStep::StopIssued
            )
        {
            if !self.ever_owned {
                return Err(HueError::Bridge(
                    "stream was not previously confirmed".into(),
                ));
            }
            self.recovery = RecoveryStep::StopIssued;
            save(self.journal())?;
            clip.action(&self.area, false).await?;
            self.recovery = RecoveryStep::WaitInactive;
            save(self.journal())?;
            status = clip.status(&self.area).await?;
        }
        if self.owns(status.clone()) {
            if matches!(self.recovery, RecoveryStep::Confirm | RecoveryStep::Ready) {
                self.phase = Phase::Owned;
                self.ever_owned = true;
                self.recovery = RecoveryStep::Ready;
                save(self.journal())?;
                return Ok(status);
            }
            return Err(HueError::Bridge(
                "waiting for stream to become inactive".into(),
            ));
        }
        if status != AreaStatus::Inactive {
            return Ok(status);
        }
        if self.recovery == RecoveryStep::Confirm {
            // START was acknowledged, but the bridge now reports inactivity.
            // A later attempt can retry after a fresh observation.
            self.recovery = RecoveryStep::Start;
            save(self.journal())?;
            return Ok(status);
        }
        self.phase = Phase::StartIssued;
        self.recovery = RecoveryStep::Confirm;
        save(self.journal())?;
        if let Err(error) = clip.action(&self.area, true).await {
            if error.start_rejected() {
                self.recovery = RecoveryStep::Start;
                save(self.journal())?;
            }
            return Err(error);
        }
        status = clip.status(&self.area).await?;
        if self.owns(status.clone()) {
            self.phase = Phase::Owned;
            self.ever_owned = true;
            self.recovery = RecoveryStep::Ready;
            save(self.journal())?;
        }
        Ok(status)
    }

    /// Call after the recovered DTLS connection is installed.
    pub fn finish_recovery(&mut self) {
        self.recovery = RecoveryStep::Inspect;
    }

    fn owns(&self, status: AreaStatus) -> bool {
        matches!(status, AreaStatus::Active { owner: Some(owner) } if owner == self.owner)
    }

    /// Close DTLS first. Re-read the CLIP owner before issuing STOP and confirm
    /// inactivity before restoration. Successful lamps are removed immediately.
    pub async fn stop_restore(
        &mut self,
        clip: &impl ClipControl,
        deadline: Instant,
    ) -> Result<Vec<String>> {
        self.stop_restore_with_checkpoint(clip, deadline, |_| Ok(()))
            .await
    }

    pub async fn stop_restore_with_checkpoint(
        &mut self,
        clip: &impl ClipControl,
        deadline: Instant,
        mut save: impl FnMut(RestoreJournal) -> Result<()> + Send,
    ) -> Result<Vec<String>> {
        if self.phase == Phase::Idle {
            save(self.journal())?;
            return Ok(Vec::new());
        }
        let mut status = bounded(deadline, clip.status(&self.area)).await?;
        if self.phase == Phase::StartIssued && !self.ever_owned {
            let quiet_until = Instant::now() + Duration::from_secs(3);
            while status == AreaStatus::Inactive && Instant::now() < quiet_until {
                bounded(deadline, async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    Ok(())
                })
                .await?;
                status = bounded(deadline, clip.status(&self.area)).await?;
            }
        }
        if self.phase != Phase::Released && self.owns(status.clone()) {
            // A lost STOP response may still have released the area.
            let result = bounded(deadline, clip.action(&self.area, false)).await;
            require_inactive(bounded(deadline, clip.status(&self.area)).await?)?;
            self.phase = Phase::Released;
            let _ = result;
        } else {
            require_inactive(status)?;
            self.phase = Phase::Released;
        }
        save(self.journal())?;

        let mut index = 0;
        while index < self.pending.len() {
            if Instant::now() >= deadline {
                break;
            }
            let mut attempts = 0;
            let restored = loop {
                require_inactive(bounded(deadline, clip.status(&self.area)).await?)?;
                attempts += 1;
                match bounded(deadline, clip.restore(&self.pending[index])).await {
                    Ok(()) => break true,
                    Err(error) if error.retry_status() && attempts < crate::HTTP_ATTEMPTS => {
                        let retry_at = Instant::now() + crate::RETRY_INTERVAL;
                        if retry_at >= deadline {
                            break false;
                        }
                        tokio::time::sleep_until(retry_at).await;
                    }
                    Err(_) => break false,
                }
            };
            let next_update = Instant::now() + Duration::from_millis(125);
            if restored {
                self.pending.remove(index);
                save(self.journal())?;
            } else {
                index += 1;
            }
            if index < self.pending.len() {
                tokio::time::sleep_until(next_update.min(deadline)).await;
            }
        }
        if self.pending.is_empty() {
            self.phase = Phase::Idle;
            self.ever_owned = false;
            self.recovery = RecoveryStep::Inspect;
            save(self.journal())?;
        }
        Ok(self
            .pending
            .iter()
            .map(|lamp| lamp.lamp_id.clone())
            .collect())
    }
}

async fn bounded<T>(deadline: Instant, future: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout_at(deadline, future)
        .await
        .map_err(|_| HueError::Bridge("cleanup deadline reached".into()))?
}

fn require_inactive(status: AreaStatus) -> Result<()> {
    match status {
        AreaStatus::Inactive => Ok(()),
        AreaStatus::Missing => Err(HueError::Bridge("entertainment area missing".into())),
        AreaStatus::Active { .. } => Err(HueError::Bridge("entertainment area occupied".into())),
    }
}

pub(crate) fn resource_id(id: &str) -> Result<&str> {
    let valid = id.len() == 36
        && id.bytes().enumerate().all(|(index, b)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        });
    valid
        .then_some(id)
        .ok_or_else(|| HueError::Unexpected("invalid CLIP resource id".into()))
}

impl HueClient {
    /// Validate the channel map again at checkpoint time. Lamps excluded from
    /// this performance already have a durable snapshot from an earlier lease.
    pub async fn snapshot_selected(
        &self,
        area: &str,
        selected: &[(String, Vec<u8>)],
    ) -> Result<Vec<LampSnapshot>> {
        let participants = self.participants(area).await?;
        selected
            .iter()
            .map(|(id, channels)| {
                let (lamp, value) = participants.get(id).ok_or_else(malformed_membership)?;
                if &lamp.channels != channels {
                    return Err(malformed_membership());
                }
                snapshot_light(id.clone(), value)
            })
            .collect()
    }

    async fn area(&self, id: &str) -> Result<Option<Value>> {
        resource_id(id)?;
        let body = self.get("resource/entertainment_configuration").await?;
        let area = records(&body).find(|item| item["id"] == id).cloned();
        Ok(area)
    }

    async fn participants(&self, area_id: &str) -> Result<BTreeMap<String, (AreaLamp, Value)>> {
        let area = self
            .area(area_id)
            .await?
            .ok_or_else(|| HueError::Bridge("entertainment area missing".into()))?;
        let services = self.get("resource/entertainment").await?;
        let lights = self.get("resource/light").await?;
        let mut participants = BTreeMap::new();
        for channel in array(&area["channels"])? {
            let channel_id = channel["channel_id"]
                .as_u64()
                .and_then(|id| u8::try_from(id).ok())
                .ok_or_else(malformed_membership)?;
            let position = &channel["position"];
            let position = position["x"]
                .as_f64()
                .zip(position["y"].as_f64())
                .zip(position["z"].as_f64())
                .map(|((x, y), z)| [x as f32, y as f32, z as f32]);
            for member in array(&channel["members"])? {
                let service_id = member
                    .pointer("/service/rid")
                    .and_then(Value::as_str)
                    .ok_or_else(malformed_membership)?;
                let service = records(&services)
                    .find(|value| value["id"] == service_id)
                    .ok_or_else(malformed_membership)?;
                let renderer = service
                    .pointer("/renderer_reference/rid")
                    .and_then(Value::as_str);
                let owner = service.pointer("/owner/rid").and_then(Value::as_str);
                let mut matches = records(&lights).filter(|light| match renderer {
                    Some(id) => light["id"] == id,
                    None => {
                        owner.is_some()
                            && light.pointer("/owner/rid").and_then(Value::as_str) == owner
                    }
                });
                let light = matches.next().ok_or_else(malformed_membership)?;
                if matches.next().is_some() {
                    return Err(malformed_membership());
                }
                let id = resource_id(light["id"].as_str().ok_or_else(malformed_membership)?)?;
                let (lamp, _) = participants.entry(id.to_owned()).or_insert_with(|| {
                    (
                        AreaLamp {
                            id: id.to_owned(),
                            name: light
                                .pointer("/metadata/name")
                                .and_then(Value::as_str)
                                .unwrap_or("light")
                                .to_owned(),
                            archetype: light
                                .pointer("/metadata/archetype")
                                .and_then(Value::as_str)
                                .filter(|value| !value.is_empty())
                                .map(str::to_owned),
                            channels: Vec::new(),
                            position,
                        },
                        light.clone(),
                    )
                });
                if !lamp.channels.contains(&channel_id) {
                    lamp.channels.push(channel_id);
                }
            }
        }
        Ok(participants)
    }

    pub async fn area_lamps(&self, area: &str) -> Result<Vec<AreaLamp>> {
        Ok(self
            .participants(area)
            .await?
            .into_values()
            .map(|(lamp, _)| lamp)
            .collect())
    }

    pub async fn identify_lamp(&self, area: &str, lamp: &str) -> Result<()> {
        resource_id(lamp)?;
        if !self.participants(area).await?.contains_key(lamp) {
            return Err(HueError::Bridge(
                "light is outside the selected area".into(),
            ));
        }
        require_inactive(self.status(area).await?)?;
        self.put(
            &format!("resource/light/{lamp}"),
            json!({"identify":{"action":"identify"}}),
        )
        .await?;
        Ok(())
    }
}

impl ClipControl for HueClient {
    async fn status(&self, area: &str) -> Result<AreaStatus> {
        let Some(area) = self.area(area).await? else {
            return Ok(AreaStatus::Missing);
        };
        match area["status"].as_str() {
            Some("inactive") => Ok(AreaStatus::Inactive),
            Some("active") => Ok(AreaStatus::Active {
                owner: area
                    .pointer("/active_streamer/rid")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
            }),
            _ => Err(HueError::Unexpected("unknown entertainment status".into())),
        }
    }

    async fn action(&self, area: &str, start: bool) -> Result<()> {
        let area = resource_id(area)?;
        let owner = if start {
            None
        } else {
            Some(self.application_id().await?)
        };
        let path = format!("resource/entertainment_configuration/{area}");
        let body = json!({"action": if start { "start" } else { "stop" }});
        let mut ambiguous = false;
        for attempt in 1..=crate::HTTP_ATTEMPTS {
            let status = self.status(area).await?;
            if let Some(id) = &owner {
                match status {
                    AreaStatus::Active { owner: Some(owner) } if &owner == id => {}
                    _ => return Err(HueError::Bridge("cannot verify stream ownership".into())),
                }
            } else {
                require_inactive(status)?;
            }
            match self.put(&path, body.clone()).await {
                Ok(_) => return Ok(()),
                Err(error) if error.retry_status() && attempt < crate::HTTP_ATTEMPTS => {
                    ambiguous |=
                        matches!(error, HueError::HttpStatus(status) if status.as_u16() == 503);
                    tokio::time::sleep(crate::RETRY_INTERVAL).await;
                }
                Err(error) if ambiguous && error.start_rejected() => {
                    return Err(HueError::Transport)
                }
                Err(error) => return Err(error),
            }
        }
        unreachable!()
    }

    async fn snapshot(&self, area: &str) -> Result<Vec<LampSnapshot>> {
        self.participants(area)
            .await?
            .into_values()
            .map(|(lamp, value)| snapshot_light(lamp.id, &value))
            .collect()
    }

    async fn restore(&self, lamp: &LampSnapshot) -> Result<()> {
        let id = resource_id(&lamp.lamp_id)?;
        let path = format!("resource/light/{id}");
        let off = json!({"on":{"on":false}});
        let update = if lamp.update.pointer("/on/on").and_then(Value::as_bool) == Some(false) {
            &off
        } else {
            &lamp.update
        };
        let envelope = self.put_envelope(&path, update).await?;
        let warnings_only = envelope["errors"].as_array().is_some_and(|errors| {
            !errors.is_empty()
                && errors.iter().all(|error| {
                    error["description"].as_str().is_some_and(|text| {
                        text.to_ascii_lowercase().contains("may not have effect")
                    })
                })
        });
        if !warnings_only {
            validate_clip(envelope)?;
            return Ok(());
        }
        let readback = self.get(&path).await?;
        if records(&readback).any(|light| light["id"] == id && includes_update(light, update)) {
            return Ok(());
        }
        Err(HueError::Rejected)
    }
}

fn includes_update(actual: &Value, requested: &Value) -> bool {
    match requested {
        Value::Object(fields) => fields.iter().all(|(key, value)| {
            actual
                .get(key)
                .is_some_and(|found| includes_update(found, value))
        }),
        Value::Array(items) => actual.as_array().is_some_and(|found| {
            items.len() == found.len()
                && found.iter().zip(items).all(|(a, b)| includes_update(a, b))
        }),
        Value::Number(_) => actual.as_f64() == requested.as_f64(),
        _ => actual == requested,
    }
}

fn snapshot_light(lamp_id: String, value: &Value) -> Result<LampSnapshot> {
    let on = value
        .pointer("/on/on")
        .and_then(Value::as_bool)
        .ok_or_else(|| HueError::Unexpected("missing light power state".into()))?;
    let mut update = json!({ "on": { "on": on } });
    if !on {
        return Ok(LampSnapshot { lamp_id, update });
    }
    if let Some(brightness) = value.pointer("/dimming/brightness").and_then(Value::as_f64) {
        update["dimming"] = json!({"brightness": brightness});
    }
    if value
        .pointer("/color_temperature/mirek_valid")
        .and_then(Value::as_bool)
        == Some(true)
    {
        if let Some(mirek) = value
            .pointer("/color_temperature/mirek")
            .and_then(Value::as_u64)
        {
            update["color_temperature"] = json!({"mirek": mirek});
        }
    } else if let Some((x, y)) = value
        .pointer("/color/xy/x")
        .and_then(Value::as_f64)
        .zip(value.pointer("/color/xy/y").and_then(Value::as_f64))
    {
        update["color"] = json!({"xy": {"x": x, "y": y}});
    }
    if let Some(points) = value.pointer("/gradient/points").and_then(Value::as_array) {
        if !points.is_empty() {
            let mut colors = Vec::with_capacity(points.len());
            for point in points {
                let x = point
                    .pointer("/color/xy/x")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| HueError::Unexpected("invalid gradient snapshot".into()))?;
                let y = point
                    .pointer("/color/xy/y")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| HueError::Unexpected("invalid gradient snapshot".into()))?;
                colors.push(json!({"color":{"xy":{"x":x,"y":y}}}));
            }
            update
                .as_object_mut()
                .expect("snapshot is an object")
                .remove("color");
            update["gradient"] = json!({ "points": colors });
            if let Some(mode) = value.pointer("/gradient/mode").and_then(Value::as_str) {
                update["gradient"]["mode"] = json!(mode);
            }
        }
    }
    Ok(LampSnapshot { lamp_id, update })
}

fn records(body: &Value) -> impl Iterator<Item = &Value> {
    body["data"].as_array().into_iter().flatten()
}

fn array(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(malformed_membership)
}

fn malformed_membership() -> HueError {
    HueError::Membership
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const AREA: &str = "01234567-89ab-cdef-0123-456789abcdef";
    const LAMP_A: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const LAMP_B: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

    struct Mock {
        reject: bool,
        status: Mutex<AreaStatus>,
        commands: Mutex<Vec<String>>,
        lose_start_response: bool,
        suspend_start_response: bool,
        fail_second_restore: Mutex<bool>,
        fail_status: Mutex<bool>,
    }

    impl Mock {
        fn new(status: AreaStatus) -> Self {
            Self {
                reject: false,
                status: Mutex::new(status),
                commands: Mutex::new(Vec::new()),
                lose_start_response: false,
                suspend_start_response: false,
                fail_second_restore: Mutex::new(false),
                fail_status: Mutex::new(false),
            }
        }
    }

    fn active(owner: Option<&str>) -> AreaStatus {
        AreaStatus::Active {
            owner: owner.map(str::to_owned),
        }
    }

    impl ClipControl for Mock {
        async fn status(&self, area: &str) -> Result<AreaStatus> {
            assert_eq!(area, AREA);
            if *self.fail_status.lock().unwrap() {
                return Err(HueError::Transport);
            }
            Ok(self.status.lock().unwrap().clone())
        }

        async fn action(&self, _: &str, start: bool) -> Result<()> {
            if start && self.reject {
                return Err(HueError::Rejected);
            }
            self.commands
                .lock()
                .unwrap()
                .push(if start { "start" } else { "stop" }.into());
            *self.status.lock().unwrap() = if start {
                active(Some("local"))
            } else {
                AreaStatus::Inactive
            };
            if start && self.suspend_start_response {
                std::future::pending::<()>().await;
            }
            if start && self.lose_start_response {
                return Err(HueError::Transport);
            }
            Ok(())
        }

        async fn snapshot(&self, _: &str) -> Result<Vec<LampSnapshot>> {
            self.commands.lock().unwrap().push("snapshot".into());
            [LAMP_A, LAMP_B]
                .into_iter()
                .map(|lamp| {
                    snapshot_light(
                        lamp.into(),
                        &json!({"on":{"on":false},"dimming":{"brightness":36}}),
                    )
                })
                .collect()
        }

        async fn restore(&self, lamp: &LampSnapshot) -> Result<()> {
            self.commands.lock().unwrap().push(lamp.lamp_id.clone());
            assert_eq!(lamp.update, json!({"on":{"on":false}}));
            if lamp.lamp_id == LAMP_B
                && std::mem::take(&mut *self.fail_second_restore.lock().unwrap())
            {
                return Err(HueError::Transport);
            }
            Ok(())
        }
    }

    fn lease() -> AreaLease {
        AreaLease::new(AREA.into(), "local".into()).unwrap()
    }

    #[tokio::test]
    async fn released_legacy_checkpoint_survives_interrupted_save_and_rejection() {
        let legacy = json!({"area":AREA, "phase":"Released",
            "pending":[{"lamp_id":LAMP_B,"update":{"on":{"on":true}}}]});
        for mode in 0..4 {
            let mut durable: RestoreJournal = serde_json::from_value(legacy.clone()).unwrap();
            let mut lease = AreaLease::resume(durable.clone(), "local".into()).unwrap();
            let mut clip = Mock::new(AreaStatus::Inactive);
            clip.reject = mode == 2;
            let result = lease
                .start_preserving_pending(&clip, |next| {
                    if mode == 0 {
                        return Err(HueError::Transport);
                    }
                    durable = next;
                    if mode == 1 {
                        return Err(HueError::Transport);
                    }
                    Ok(())
                })
                .await;
            assert_eq!(result.is_ok(), mode == 3);
            let resumed = AreaLease::resume(durable, "local".into()).unwrap();
            assert_eq!(resumed.pending.len(), if mode % 2 == 0 { 1 } else { 2 });
            assert_eq!(resumed.pending[0].lamp_id, LAMP_B);
            assert_eq!(resumed.pending[0].update, json!({"on":{"on":true}}));
            if mode % 2 == 1 {
                assert_eq!(resumed.pending[1].lamp_id, LAMP_A);
            }
        }
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(2)
    }

    #[tokio::test]
    async fn missing_and_occupied_areas_receive_no_mutations() {
        for state in [
            AreaStatus::Missing,
            active(None),
            active(Some("other")),
            active(Some("local")),
        ] {
            let clip = Mock::new(state);
            let mut lease = lease();
            assert!(lease.start(&clip).await.is_err());
            assert!(lease
                .stop_restore(&clip, deadline())
                .await
                .unwrap()
                .is_empty());
            assert!(clip.commands.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn ownership_change_or_unknown_owner_prevents_stop_and_restore() {
        let clip = Mock::new(AreaStatus::Inactive);
        let mut lease = lease();
        lease.start(&clip).await.unwrap();
        assert!(lease.healthy(&clip).await.unwrap());
        for state in [active(Some("other")), active(None)] {
            *clip.status.lock().unwrap() = state;
            assert!(!lease.healthy(&clip).await.unwrap());
            assert!(lease.stop_restore(&clip, deadline()).await.is_err());
        }
        assert_eq!(*clip.commands.lock().unwrap(), ["snapshot", "start"]);
    }

    #[tokio::test]
    async fn lost_start_response_and_partial_restore_retry() {
        let mut clip = Mock::new(AreaStatus::Inactive);
        clip.lose_start_response = true;
        *clip.fail_second_restore.lock().unwrap() = true;
        let mut lease = lease();
        let mut serialized = Vec::new();
        assert!(lease
            .start_with_checkpoint(&clip, |journal| {
                serialized = serde_json::to_vec(&journal).unwrap();
                Ok(())
            })
            .await
            .is_err());
        let mut lease =
            AreaLease::resume(serde_json::from_slice(&serialized).unwrap(), "local".into())
                .unwrap();
        assert_eq!(
            lease
                .stop_restore_with_checkpoint(&clip, deadline(), |journal| {
                    serialized = serde_json::to_vec(&journal).unwrap();
                    Ok(())
                })
                .await
                .unwrap(),
            [LAMP_B]
        );
        let mut lease =
            AreaLease::resume(serde_json::from_slice(&serialized).unwrap(), "local".into())
                .unwrap();
        assert!(lease
            .stop_restore(&clip, deadline())
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            *clip.commands.lock().unwrap(),
            ["snapshot", "start", "stop", LAMP_A, LAMP_B, LAMP_B]
        );
    }

    #[tokio::test]
    async fn cancelled_start_keeps_cleanup_journal() {
        let mut clip = Mock::new(AreaStatus::Inactive);
        clip.suspend_start_response = true;
        let mut lease = lease();
        assert!(
            tokio::time::timeout(Duration::from_millis(10), lease.start(&clip))
                .await
                .is_err()
        );
        assert_eq!(lease.pending().len(), 2);
        assert!(lease
            .stop_restore(&clip, deadline())
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            *clip.commands.lock().unwrap(),
            ["snapshot", "start", "stop", LAMP_A, LAMP_B]
        );
    }

    #[tokio::test]
    async fn monitor_detects_inactivity_and_two_consecutive_failed_polls() {
        let clip = Mock::new(AreaStatus::Inactive);
        let mut lease = lease();
        lease.start(&clip).await.unwrap();
        let mut monitor = lease.monitor().unwrap();
        *clip.fail_status.lock().unwrap() = true;
        assert_eq!(monitor.poll(&clip).await, StreamHealth::ProbeFailed);
        *clip.fail_status.lock().unwrap() = false;
        assert_eq!(monitor.poll(&clip).await, StreamHealth::Owned);
        *clip.fail_status.lock().unwrap() = true;
        assert_eq!(monitor.poll(&clip).await, StreamHealth::ProbeFailed);
        assert_eq!(monitor.poll(&clip).await, StreamHealth::Lost);
        *clip.fail_status.lock().unwrap() = false;
        *clip.status.lock().unwrap() = AreaStatus::Inactive;
        assert_eq!(monitor.poll(&clip).await, StreamHealth::Lost);
    }

    #[tokio::test]
    async fn failed_reacquire_preserves_confirmed_stream_for_cleanup() {
        let mut clip = Mock::new(AreaStatus::Inactive);
        let mut lease = lease();
        lease.start(&clip).await.unwrap();
        *clip.status.lock().unwrap() = AreaStatus::Inactive;
        clip.lose_start_response = true;
        assert!(lease.reacquire(&clip, |_| Ok(())).await.is_err());
        *clip.status.lock().unwrap() = AreaStatus::Inactive;
        let saved = serde_json::to_vec(&lease.journal()).unwrap();
        let mut resumed =
            AreaLease::resume(serde_json::from_slice(&saved).unwrap(), "local".into()).unwrap();
        assert!(resumed
            .stop_restore(&clip, deadline())
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn staged_restart_resumes_after_stop_and_does_not_repeat_confirmed_start() {
        let clip = Mock::new(AreaStatus::Inactive);
        let mut lease = lease();
        lease.start(&clip).await.unwrap();
        let mut checkpoint = None;
        assert!(lease
            .restart_for_recovery(&clip, |journal| {
                let stopped = journal.recovery == RecoveryStep::WaitInactive;
                checkpoint = Some(journal);
                if stopped {
                    Err(HueError::Transport)
                } else {
                    Ok(())
                }
            })
            .await
            .is_err());
        let mut lease = AreaLease::resume(checkpoint.unwrap(), "local".into()).unwrap();
        assert_eq!(
            *clip.commands.lock().unwrap(),
            ["snapshot", "start", "stop"]
        );
        for owner in [None, Some("other")] {
            *clip.status.lock().unwrap() = active(owner);
            assert_eq!(
                lease.restart_for_recovery(&clip, |_| Ok(())).await.unwrap(),
                active(owner)
            );
            assert_eq!(
                *clip.commands.lock().unwrap(),
                ["snapshot", "start", "stop"]
            );
        }
        *clip.status.lock().unwrap() = AreaStatus::Inactive;
        for _ in 0..2 {
            assert_eq!(
                lease.restart_for_recovery(&clip, |_| Ok(())).await.unwrap(),
                active(Some("local"))
            );
        }
        assert_eq!(
            *clip.commands.lock().unwrap(),
            ["snapshot", "start", "stop", "start"]
        );
        lease.finish_recovery();
        assert_eq!(
            lease.restart_for_recovery(&clip, |_| Ok(())).await.unwrap(),
            active(Some("local"))
        );
        assert_eq!(
            *clip.commands.lock().unwrap(),
            ["snapshot", "start", "stop", "start", "stop", "start"]
        );
    }

    #[tokio::test]
    async fn old_owned_journal_defaults_to_confirmed_for_cleanup() {
        let clip = Mock::new(AreaStatus::Inactive);
        let mut lease = lease();
        lease.start(&clip).await.unwrap();
        let mut old = serde_json::to_value(lease.journal()).unwrap();
        old.as_object_mut().unwrap().remove("ever_owned");
        old.as_object_mut().unwrap().remove("recovery");
        let mut lease =
            AreaLease::resume(serde_json::from_value(old).unwrap(), "local".into()).unwrap();
        assert!(lease.ever_owned);
        *clip.status.lock().unwrap() = AreaStatus::Inactive;
        assert!(lease
            .stop_restore(&clip, deadline())
            .await
            .unwrap()
            .is_empty());
    }
}
