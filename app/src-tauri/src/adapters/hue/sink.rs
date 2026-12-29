use std::{future::Future, sync::Arc, time::Duration};

use core_types::{
    LightFrame, LightSink, Operation, OutputLamp, OutputRecovery, OutputTarget, PortFuture,
    SinkHealth, Submission,
};
use hue_client::{AreaMonitor, StreamHealth};
use hue_stream::HueStreamer;
use tokio::{sync::watch, task::JoinHandle, time};

use super::*;

pub struct HueSink {
    pub excluded: usize,
    service: Arc<Service>,
    bridge_id: Id,
    area_id: Id,
    connected: Option<Connection>,
    first: bool,
    streamer: Option<HueStreamer>,
    monitor: Option<(JoinHandle<()>, watch::Receiver<SinkHealth>)>,
    lease_lock: Option<fs::File>,
}

struct Connection {
    entry: Entry,
    clip: Arc<HueClient>,
    credentials: Credentials,
    owner: Id,
    lease: AreaLease,
    lamps: Vec<OutputLamp>,
}

impl HueSink {
    pub fn new(service: Arc<Service>, bridge_id: Id, area_id: Id) -> Self {
        Self {
            excluded: 0,
            service,
            bridge_id,
            area_id,
            connected: None,
            first: true,
            streamer: None,
            monitor: None,
            lease_lock: None,
        }
    }

    async fn prepare_inner(&mut self, target: &OutputTarget) -> Result<Vec<OutputLamp>, PortError> {
        if !self.matches(target) {
            return Err(port_error("Output target changed"));
        }
        self.lease_lock = Some(self.service.lease_lock().map_err(port_fault)?);
        let (entry, clip, credentials) =
            self.service.client(&self.bridge_id).map_err(port_fault)?;
        let trust = entry.trust().map_err(port_fault)?;
        diag::record(format!(
            "client_key_length_ok={}",
            credentials.client_key.len() == 32
        ));
        let cert = diag::Stage::new("certificate");
        let observed = pin::probe(trust.endpoint).await.map_err(|_| {
            port_fault(failure(
                FaultCode::BridgeUnavailable,
                "The bridge certificate could not be checked",
            ))
        })?;
        cert.finish(observed == trust.fingerprint);
        if observed != trust.fingerprint {
            return Err(port_fault(failure(
                FaultCode::TrustChanged,
                "The bridge certificate changed",
            )));
        }
        let previous = self.service.read_journal().map_err(port_fault)?;
        match diag::timed("area_status", clip.status(&self.area_id))
            .await
            .map_err(|error| port_fault(wire_error(error)))?
        {
            AreaStatus::Inactive => {}
            AreaStatus::Missing => {
                return Err(port_fault(failure(
                    FaultCode::AreaMissing,
                    "The selected area was not found",
                )))
            }
            AreaStatus::Active { .. } => {
                return Err(port_fault(failure(
                    FaultCode::AreaBusy,
                    "The selected area is occupied",
                )))
            }
        }
        let lamps = diag::timed("mapping", clip.area_lamps(&self.area_id))
            .await
            .map(output_lamps)
            .map_err(|error| port_fault(wire_error(error)))?;
        let owner = clip
            .application_id()
            .await
            .map_err(|error| port_fault(wire_error(error)))?;
        let mut selected = lamps.clone();
        let lease = if let Some(job) = previous {
            if job.bridge_id != self.bridge_id || job.area_id != self.area_id {
                return Err(port_fault(failure(
                    FaultCode::RestorePending,
                    "前のエリアに戻せていない灯があります",
                )));
            }
            if job.fingerprint != entry.fingerprint
                || job.application_id != owner
                || job.pending != job.lease.pending_ids()
            {
                return Err(port_error("Restoration target changed"));
            }
            let lease = AreaLease::resume(job.lease, owner.clone())
                .map_err(|_| port_error("Invalid restoration journal"))?;
            if !lease.can_continue(&self.area_id) {
                return Err(port_error("Release not confirmed"));
            }
            self.excluded = lease.pending().len();
            selected.retain(|lamp| !lease.pending().iter().any(|old| old.lamp_id == lamp.id));
            lease
        } else {
            AreaLease::new(self.area_id.clone(), owner.clone())
                .map_err(|_| port_error("Invalid output lease"))?
        };
        if selected.is_empty() && self.excluded > 0 {
            return Err(port_fault(failure(
                FaultCode::RestorePending,
                "すべての灯が復元待ちです",
            )));
        }
        if selected.len() > 10 {
            return Err(PortError {
                kind: core_types::PortErrorKind::TooManyLamps,
                message: "At most ten lamps are supported".into(),
                retryable: false,
            });
        }
        if selected.is_empty() {
            return Err(port_error("No usable performance area"));
        }
        let connected = self.connected.insert(Connection {
            entry,
            clip: Arc::new(clip),
            credentials,
            owner,
            lease,
            lamps: lamps.clone(),
        });
        let mut transition = ConfirmTransition::new(&connected.clip, &connected.owner);
        transition.selected = Some(
            selected
                .iter()
                .map(|lamp| (lamp.id.clone(), lamp.channels.clone()))
                .collect(),
        );
        connected
            .lease
            .start_preserving_pending(&transition, |journal| {
                self.service
                    .checkpoint(&connected.entry, &self.area_id, &connected.owner, journal)
            })
            .await
            .map_err(|error| port_fault(wire_error(error)))?;
        self.open_stream().await?;
        Ok(selected)
    }

    fn matches(&self, target: &OutputTarget) -> bool {
        matches!(target, OutputTarget::Hue { bridge_id, area_id } if bridge_id == &self.bridge_id && area_id == &self.area_id)
    }

    async fn open_stream(&mut self) -> Result<(), PortError> {
        let connection = self
            .connected
            .as_ref()
            .ok_or_else(|| port_error("Bridge connection is missing"))?;
        let endpoint = SocketAddr::new(connection.entry.endpoint.ip(), self.service.dtls_port);
        self.first = true;
        let streamer = diag::timed(
            "dtls",
            HueStreamer::connect_endpoint(
                endpoint,
                &connection.owner,
                &connection.credentials.client_key,
                &self.area_id,
            ),
        )
        .await
        .map_err(|e| {
            let cause = match e {
                hue_stream::StreamError::Timeout => "timeout",
                hue_stream::StreamError::BadClientKey => "key",
                hue_stream::StreamError::Identity => "identity",
                _ => "other",
            };
            diag::record(format!("dtls_error={cause}"));
            port_error("Entertainment stream could not connect")
        })?;
        let mut monitor = connection
            .lease
            .monitor()
            .ok_or_else(|| port_error("Area ownership is unconfirmed"))?;
        let clip = connection.clip.clone();
        let (report, health) = watch::channel(SinkHealth::Ready);
        let closed = streamer.transport_closed();
        let task = tokio::spawn(async move {
            tokio::pin!(closed);
            let mut ticks = time::interval_at(
                time::Instant::now() + AreaMonitor::INTERVAL,
                AreaMonitor::INTERVAL,
            );
            ticks.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = &mut closed => {
                        report.send_replace(SinkHealth::Lost);
                        return;
                    }
                    status = async {
                        ticks.tick().await;
                        monitor.poll(&*clip).await
                    } => {
                        if status == StreamHealth::Lost {
                            report.send_replace(SinkHealth::Lost);
                            return;
                        }
                    }
                }
            }
        });
        self.streamer = Some(streamer);
        self.monitor = Some((task, health));
        Ok(())
    }

    async fn close_stream(&mut self) {
        if let Some((monitor, _)) = self.monitor.take() {
            monitor.abort();
            let _ = monitor.await;
        }
        if let Some(streamer) = self.streamer.take() {
            let _ = time::timeout(Duration::from_millis(250), streamer.close()).await;
        }
    }

    async fn recover_inner(&mut self, target: &OutputTarget) -> Result<OutputRecovery, PortError> {
        if !self.matches(target) {
            return Ok(OutputRecovery::TargetChanged);
        }
        self.close_stream().await;
        let Some(connection) = &mut self.connected else {
            return Ok(OutputRecovery::Waiting);
        };
        let changed = |code| {
            Err(port_fault(failure(
                code,
                "Cannot verify previous stream target",
            )))
        };
        let approved = connection.entry.trust().map_err(port_fault)?;
        if self
            .service
            .entry(&self.bridge_id)
            .map_err(port_fault)?
            .fingerprint
            != connection.entry.fingerprint
        {
            return changed(FaultCode::TrustChanged);
        }
        match pin::probe(approved.endpoint).await {
            Ok(fingerprint) if fingerprint != approved.fingerprint => {
                return changed(FaultCode::TrustChanged)
            }
            Err(_) => return Ok(OutputRecovery::Waiting),
            Ok(_) => {}
        }
        match connection.clip.status(&self.area_id).await {
            Ok(AreaStatus::Missing) => return changed(FaultCode::AreaMissing),
            Ok(AreaStatus::Active { owner })
                if owner.as_deref() != Some(connection.owner.as_str()) =>
            {
                return Ok(OutputRecovery::Occupied)
            }
            Err(_) => return Ok(OutputRecovery::Waiting),
            _ => {}
        }
        let lamps = connection
            .clip
            .area_lamps(&self.area_id)
            .await
            .map(output_lamps)
            .map_err(|_| port_error("Area membership could not be checked"))?;
        if lamps.len() != connection.lamps.len()
            || lamps
                .iter()
                .zip(&connection.lamps)
                .any(|(new, previous)| new.id != previous.id || new.channels != previous.channels)
        {
            return Ok(OutputRecovery::TargetChanged);
        }
        let transition = ConfirmTransition::new(&connection.clip, &connection.owner);
        match connection
            .lease
            .restart_for_recovery(&transition, |journal| {
                self.service.checkpoint(
                    &connection.entry,
                    &self.area_id,
                    &connection.owner,
                    journal,
                )
            })
            .await
            .map_err(|_| port_error("Area recovery is unresolved"))?
        {
            AreaStatus::Active { owner: Some(owner) } if owner == connection.owner => {
                self.open_stream().await?;
                self.connected.as_mut().unwrap().lease.finish_recovery();
                Ok(OutputRecovery::SameTarget)
            }
            AreaStatus::Active { .. } => Ok(OutputRecovery::Occupied),
            AreaStatus::Missing => changed(FaultCode::AreaMissing),
            AreaStatus::Inactive => Ok(OutputRecovery::Waiting),
        }
    }
}

impl Drop for HueSink {
    fn drop(&mut self) {
        if let Some((monitor, _)) = self.monitor.take() {
            monitor.abort();
        }
    }
}

impl LightSink for HueSink {
    fn prepare<'a>(
        &'a mut self,
        target: &'a OutputTarget,
        operation: &'a Operation,
    ) -> PortFuture<'a, Vec<OutputLamp>> {
        let clock = self.service.clock.clone();
        Box::pin(bounded(clock, operation, self.prepare_inner(target)))
    }

    fn submit<'a>(
        &'a mut self,
        frame: &'a LightFrame,
        operation: &'a Operation,
    ) -> PortFuture<'a, Submission> {
        self.submit_at(frame, self.service.clock.now_ms(), false, operation)
    }

    fn can_submit(&self, now_ms: u64) -> bool {
        self.streamer
            .as_ref()
            .is_some_and(|stream| stream.can_submit(now_ms))
    }

    fn submit_at<'a>(
        &'a mut self,
        frame: &'a LightFrame,
        now: u64,
        forced_black: bool,
        operation: &'a Operation,
    ) -> PortFuture<'a, Submission> {
        Box::pin(async move {
            let clock = self.service.clock.clone();
            if !forced_black
                && self
                    .monitor
                    .as_ref()
                    .is_none_or(|(_, health)| *health.borrow() != SinkHealth::Ready)
            {
                return Err(port_error("Area stream is unavailable"));
            }
            let stream = self
                .streamer
                .as_mut()
                .ok_or_else(|| port_error("Area stream is unavailable"))?;
            let stage = std::mem::take(&mut self.first).then(|| diag::Stage::new("first_send"));
            let result = bounded(clock, operation, async {
                let result = if forced_black {
                    #[cfg(test)]
                    let sent_at = self.service.clock.now_ms();
                    let sent = stream.submit_forced_black(frame, now).await;
                    #[cfg(test)]
                    if sent.is_ok() {
                        self.service.black_sends.lock().unwrap().push(sent_at);
                    }
                    sent
                } else {
                    stream.submit(frame, now).await
                };
                result.map_err(|_| port_error("Entertainment send failed"))
            })
            .await;
            if let Some(stage) = stage {
                stage.finish(result.is_ok())
            }
            if result.is_err() && !forced_black && !operation.cancellation.is_cancelled() {
                self.close_stream().await;
            }
            result
        })
    }

    fn health<'a>(&'a mut self, _: &'a Operation) -> PortFuture<'a, SinkHealth> {
        Box::pin(async {
            Ok(self
                .monitor
                .as_ref()
                .map_or(SinkHealth::Lost, |(_, rx)| *rx.borrow()))
        })
    }

    fn recover<'a>(
        &'a mut self,
        target: &'a OutputTarget,
        operation: &'a Operation,
    ) -> PortFuture<'a, OutputRecovery> {
        let clock = self.service.clock.clone();
        Box::pin(async move {
            let result = bounded(clock, operation, self.recover_inner(target)).await;
            tracing::debug!(result = ?result, "Hue stream recovery attempt");
            result
        })
    }

    fn stop_restore<'a>(
        &'a mut self,
        operation: &'a Operation,
    ) -> PortFuture<'a, Vec<RestoreFailure>> {
        Box::pin(async move {
            self.close_stream().await;
            let Some(connection) = &mut self.connected else {
                return Ok(Vec::new());
            };
            self.service
                .cleanup(
                    &mut connection.lease,
                    &connection.clip,
                    &connection.entry,
                    &self.area_id,
                    &connection.owner,
                    operation,
                )
                .await
        })
    }
}

async fn bounded<T>(
    clock: Arc<dyn Clock>,
    operation: &Operation,
    future: impl Future<Output = Result<T, PortError>>,
) -> Result<T, PortError> {
    if operation.is_finished(clock.now_ms()) {
        if !operation.cancellation.is_cancelled() {
            diag::try_record(format!(
                "expired before submit deadline_ms={}",
                operation.deadline_ms
            ));
        }
        return Err(port_error("Operation cancelled or expired"));
    }
    let remaining = Duration::from_millis(operation.deadline_ms.saturating_sub(clock.now_ms()));
    let cancelled = async {
        while !operation.cancellation.is_cancelled() {
            time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        biased;
        _ = cancelled => Err(port_error("Operation cancelled")),
        result = time::timeout(remaining, future) => result.map_err(|_| {diag::try_record(format!("operation timeout deadline_ms={}", operation.deadline_ms));port_error("Operation expired")})?,
    }
}

#[cfg(test)]
#[tokio::test]
async fn frame_deadline_with_backpressured_receiver() {
    use tokio::sync::mpsc;
    struct Timer(std::time::Instant);
    impl Clock for Timer {
        fn now_ms(&self) -> u64 {
            self.0.elapsed().as_millis() as u64
        }
    }
    for (deadline_ms, release_ms, expected) in
        [(80, 120, false), (250, 120, true), (250, 400, false)]
    {
        let (tx, mut rx) = mpsc::channel(1);
        tx.send(0).await.unwrap();
        let clock = Arc::new(Timer(std::time::Instant::now()));
        let op = Operation {
            deadline_ms,
            cancellation: Default::default(),
        };
        let receiver = tokio::spawn(async move {
            time::sleep(Duration::from_millis(release_ms)).await;
            assert_eq!(rx.recv().await, Some(0));
            rx.recv().await
        });
        let sent = bounded(clock.clone(), &op, async {
            tx.send(1).await.map_err(|_| port_error("closed"))
        })
        .await;
        eprintln!(
            "deadline={deadline_ms} release={release_ms} elapsed={} sent={}",
            clock.now_ms(),
            sent.is_ok()
        );
        assert_eq!(sent.is_ok(), expected);
        drop(tx);
        assert_eq!(receiver.await.unwrap(), expected.then_some(1));
    }
}
