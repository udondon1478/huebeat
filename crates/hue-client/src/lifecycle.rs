use std::{collections::BTreeMap, future::Future, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::Instant;

use crate::{HueClient, HueError, Result};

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
}

/// Persist alongside the selected bridge ID using the settings writer. It
/// contains light state only. Rehydrate with the same approved credentials.
#[derive(Clone, Serialize, Deserialize)]
pub struct RestoreJournal {
    area: String,
    pending: Vec<LampSnapshot>,
    phase: Phase,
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
        })
    }

    pub fn pending(&self) -> &[LampSnapshot] {
        &self.pending
    }

    pub fn journal(&self) -> RestoreJournal {
        RestoreJournal {
            area: self.area.clone(),
            pending: self.pending.clone(),
            phase: self.phase,
        }
    }

    pub fn resume(journal: RestoreJournal, application_id: String) -> Result<Self> {
        let mut lease = Self::new(journal.area, application_id)?;
        for lamp in &journal.pending {
            resource_id(&lamp.lamp_id)?;
        }
        lease.pending = journal.pending;
        lease.phase = journal.phase;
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
        mut save: impl FnMut(RestoreJournal) -> Result<()> + Send,
    ) -> Result<()> {
        if self.phase != Phase::Idle {
            return Err(HueError::Bridge("lease already used".into()));
        }
        require_inactive(clip.status(&self.area).await?)?;
        let snapshots = clip.snapshot(&self.area).await?;
        if snapshots.is_empty() {
            return Err(HueError::Bridge("area has no participating lights".into()));
        }
        require_inactive(clip.status(&self.area).await?)?;
        self.pending = snapshots;
        self.phase = Phase::StartIssued;
        if let Err(error) = save(self.journal()) {
            self.phase = Phase::Idle;
            self.pending.clear();
            return Err(error);
        }
        if let Err(error) = clip.action(&self.area, true).await {
            if matches!(error, HueError::Rejected) {
                self.phase = Phase::Idle;
                self.pending.clear();
                save(self.journal())?;
            }
            return Err(error);
        }
        if self.owns(clip.status(&self.area).await?) {
            self.phase = Phase::Owned;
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
            save(self.journal())?;
        }
        Ok(status)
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
        let status = bounded(deadline, clip.status(&self.area)).await?;
        if self.phase != Phase::Released && self.owns(status.clone()) {
            // A lost STOP response may still have released the area.
            let result = bounded(deadline, clip.action(&self.area, false)).await;
            require_inactive(bounded(deadline, clip.status(&self.area)).await?)?;
            self.phase = Phase::Released;
            let _ = result;
        } else {
            require_inactive(status)?;
            if self.phase == Phase::StartIssued {
                // No observed ownership. Retain the ambiguous start for a
                // later reconciliation rather than assuming it never arrived.
                return Err(HueError::Bridge("start outcome is unresolved".into()));
            }
            self.phase = Phase::Released;
        }
        save(self.journal())?;

        let mut index = 0;
        while index < self.pending.len() {
            if Instant::now() >= deadline {
                break;
            }
            require_inactive(bounded(deadline, clip.status(&self.area)).await?)?;
            let next_update = Instant::now() + Duration::from_millis(125);
            if bounded(deadline, clip.restore(&self.pending[index]))
                .await
                .is_ok()
            {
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
                let owner = service
                    .pointer("/owner/rid")
                    .and_then(Value::as_str)
                    .ok_or_else(malformed_membership)?;
                let mut matches = records(&lights).filter(|light| {
                    light.pointer("/owner/rid").and_then(Value::as_str) == Some(owner)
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
        if start {
            require_inactive(self.status(area).await?)?;
        } else {
            let id = self.application_id().await?;
            match self.status(area).await? {
                AreaStatus::Active { owner: Some(owner) } if owner == id => {}
                _ => return Err(HueError::Bridge("cannot verify stream ownership".into())),
            }
        }
        let action = if start { "start" } else { "stop" };
        self.put(
            &format!("resource/entertainment_configuration/{area}"),
            json!({"action":action}),
        )
        .await?;
        Ok(())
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
        self.put(&format!("resource/light/{id}"), lamp.update.clone())
            .await?;
        Ok(())
    }
}

fn snapshot_light(lamp_id: String, value: &Value) -> Result<LampSnapshot> {
    let on = value
        .pointer("/on/on")
        .and_then(Value::as_bool)
        .ok_or_else(|| HueError::Unexpected("missing light power state".into()))?;
    let mut update = json!({ "on": { "on": on } });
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
    HueError::Unexpected("invalid or ambiguous entertainment channel membership".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const AREA: &str = "01234567-89ab-cdef-0123-456789abcdef";
    const LAMP_A: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const LAMP_B: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

    struct Mock {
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
            assert_eq!(
                lamp.update,
                json!({"on":{"on":false},"dimming":{"brightness":36.0}})
            );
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
}
