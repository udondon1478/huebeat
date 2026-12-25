use super::*;
use core_types::RestoreFailure;
use std::{fs, io, path::Path};

pub(super) fn load(path: Option<&Path>, snapshot: &mut Snapshot) -> bool {
    let Some(path) = path else { return false };
    match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Ok(bytes) => match serde_json::from_slice::<Option<Restore>>(&bytes) {
            Ok(Some(restore)) => {
                mark_pending(snapshot, Some(restore));
                false
            }
            Ok(None) => false,
            Err(_) => mark_corrupt(snapshot),
        },
        Err(_) => mark_corrupt(snapshot),
    }
}

fn mark_corrupt(snapshot: &mut Snapshot) -> bool {
    mark_pending(snapshot, None);
    snapshot.faults.push(journal_fault());
    true
}

pub(super) fn store(path: Option<&Path>, restore: Option<&Restore>) -> io::Result<()> {
    if let Some(path) = path {
        let bytes = serde_json::to_vec(&restore).map_err(io::Error::other)?;
        crate::settings::write_atomic(path, &bytes)?;
    }
    Ok(())
}

pub(super) fn pending_fault() -> Fault {
    let mut fault = fault(
        FaultCode::RestorePending,
        FaultSource::Hue,
        "Light state restoration is pending",
    );
    fault.retryable = true;
    fault
}

pub(super) fn journal_fault() -> Fault {
    fault(
        FaultCode::SaveFailed,
        FaultSource::Settings,
        "The restore journal could not be read or saved",
    )
}

pub(super) fn mark_pending(snapshot: &mut Snapshot, restore: Option<Restore>) {
    snapshot.state = SessionState::Faulted;
    snapshot.output_state = OutputState::RestorePending;
    snapshot.armed = false;
    snapshot.restore = restore;
    if !snapshot
        .faults
        .iter()
        .any(|fault| fault.code == FaultCode::RestorePending)
    {
        snapshot.faults.push(pending_fault());
    }
}

pub(super) fn items(failures: &[RestoreFailure], lamps: &[OutputLamp]) -> Vec<RestorePendingItem> {
    failures
        .iter()
        .map(|failure| {
            let mut fault = pending_fault();
            fault.retryable = failure.error.retryable;
            fault.lamp_ids = vec![failure.lamp_id.clone()];
            RestorePendingItem {
                lamp_id: failure.lamp_id.clone(),
                name: lamps
                    .iter()
                    .find(|lamp| lamp.id == failure.lamp_id)
                    .map_or_else(|| failure.lamp_id.clone(), |lamp| lamp.name.clone()),
                fault: Some(fault),
            }
        })
        .collect()
}
