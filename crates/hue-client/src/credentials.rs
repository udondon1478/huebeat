//! Storage boundary for bridge credentials. The fake uses memory only.

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub application_key: String,
    pub client_key: String,
}

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("approved bridge could not authenticate the legacy credentials")]
    Authentication,
    #[error("credential store write or read failed")]
    Store,
    #[error("credential store already contains different credentials")]
    Conflict,
    #[error("credential store readback did not match")]
    Readback,
    #[error("atomic settings replacement failed")]
    Settings,
}

/// The settings callback must atomically replace the validated legacy file
/// with a secret-free settings document and must create no plaintext backup.
/// On failure the stored credentials can be reused by a subsequent migration.
pub async fn migrate_legacy<S: CredentialStore>(
    bridge: crate::pin::TrustedBridge,
    bridge_id: &str,
    credentials: &Credentials,
    store: &mut S,
    replace_settings: impl FnOnce() -> std::io::Result<()>,
) -> Result<(), MigrationError> {
    let client = crate::HueClient::with_trust(bridge, credentials)
        .map_err(|_| MigrationError::Authentication)?;
    client
        .application_id()
        .await
        .map_err(|_| MigrationError::Authentication)?;
    commit_migration(bridge_id, credentials, store, replace_settings)
}

/// Use under the app's settings writer lock. `original` is the exact source
/// that the caller validated and parsed. Serialize the replacement from a
/// settings type that has no secret fields before calling this function.
pub fn replace_legacy_settings(path: &Path, original: &[u8], replacement: &[u8]) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut temporary_name = name.to_os_string();
    temporary_name.push(".hue-migration.tmp");
    let temporary = path.with_file_name(temporary_name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = file.write_all(replacement).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| {
        if fs::read(path)? != original {
            return Err(io::Error::other("legacy configuration changed"));
        }
        fs::rename(&temporary, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn commit_migration<S: CredentialStore>(
    bridge_id: &str,
    credentials: &Credentials,
    store: &mut S,
    replace_settings: impl FnOnce() -> std::io::Result<()>,
) -> Result<(), MigrationError> {
    match store.get(bridge_id).map_err(|_| MigrationError::Store)? {
        Some(existing) if &existing != credentials => return Err(MigrationError::Conflict),
        Some(_) => {}
        None => store
            .put(bridge_id, credentials.clone())
            .map_err(|_| MigrationError::Store)?,
    }
    let readback = store.get(bridge_id).map_err(|_| MigrationError::Store)?;
    if readback.as_ref() != Some(credentials) {
        return Err(MigrationError::Readback);
    }
    replace_settings().map_err(|_| MigrationError::Settings)
}

#[cfg(windows)]
mod windows_store;
#[cfg(windows)]
pub use windows_store::WindowsCredentials;

pub trait CredentialStore {
    type Error;

    fn put(&mut self, bridge_id: &str, value: Credentials) -> Result<(), Self::Error>;
    fn get(&self, bridge_id: &str) -> Result<Option<Credentials>, Self::Error>;
    fn remove(&mut self, bridge_id: &str) -> Result<(), Self::Error>;
}

#[derive(Default)]
pub struct MemoryCredentials(HashMap<String, Credentials>);

impl CredentialStore for MemoryCredentials {
    type Error = std::convert::Infallible;

    fn put(&mut self, bridge_id: &str, value: Credentials) -> Result<(), Self::Error> {
        self.0.insert(bridge_id.to_owned(), value);
        Ok(())
    }

    fn get(&self, bridge_id: &str) -> Result<Option<Credentials>, Self::Error> {
        Ok(self.0.get(bridge_id).cloned())
    }

    fn remove(&mut self, bridge_id: &str) -> Result<(), Self::Error> {
        self.0.remove(bridge_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[derive(Default)]
    struct FaultStore {
        inner: MemoryCredentials,
        reads: Cell<usize>,
        fail_read: Option<usize>,
        fail_write: bool,
        lose_write: bool,
    }

    impl CredentialStore for FaultStore {
        type Error = ();

        fn put(&mut self, id: &str, value: Credentials) -> Result<(), ()> {
            if self.fail_write {
                return Err(());
            }
            if !self.lose_write {
                self.inner.put(id, value).unwrap();
            }
            Ok(())
        }

        fn get(&self, id: &str) -> Result<Option<Credentials>, ()> {
            let read = self.reads.get() + 1;
            self.reads.set(read);
            if self.fail_read == Some(read) {
                return Err(());
            }
            Ok(self.inner.get(id).unwrap())
        }

        fn remove(&mut self, id: &str) -> Result<(), ()> {
            self.inner.remove(id).unwrap();
            Ok(())
        }
    }

    fn credentials() -> Credentials {
        Credentials {
            application_key: "fixture-application".into(),
            client_key: "fixture-client".into(),
        }
    }

    #[test]
    fn write_and_readback_failures_preserve_legacy_source() {
        for mut store in [
            FaultStore {
                fail_read: Some(1),
                ..Default::default()
            },
            FaultStore {
                fail_write: true,
                ..Default::default()
            },
            FaultStore {
                fail_read: Some(2),
                ..Default::default()
            },
            FaultStore {
                lose_write: true,
                ..Default::default()
            },
        ] {
            assert!(commit_migration("fixture", &credentials(), &mut store, || {
                panic!("settings must survive a credential store failure")
            })
            .is_err());
        }
    }

    #[test]
    fn settings_failure_keeps_verified_credentials_for_retry() {
        let mut store = MemoryCredentials::default();
        let credentials = credentials();
        let id = "fixture";
        let error = commit_migration(id, &credentials, &mut store, || {
            Err(std::io::Error::other("simulated replace failure"))
        });
        assert!(matches!(error, Err(MigrationError::Settings)));
        assert!(store.get(id).unwrap().as_ref() == Some(&credentials));
        let completed = Cell::new(false);
        commit_migration(id, &credentials, &mut store, || {
            completed.set(true);
            Ok(())
        })
        .unwrap();
        assert!(completed.get());
    }

    #[cfg(windows)]
    #[test]
    fn windows_store_round_trips_using_a_fresh_test_namespace() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        WindowsCredentials::new("pw.hue2.app.bridge").unwrap();
        let mut store = WindowsCredentials::new(&format!(
            "pw.hue2.app.bridge.test.{}.{nonce}",
            std::process::id()
        ))
        .unwrap();
        let value = credentials();
        store.put("hue-192.0.2.1", value.clone()).unwrap();
        let readback = store.get("hue-192.0.2.1");
        store.remove("hue-192.0.2.1").unwrap();
        assert!(readback.unwrap() == Some(value));
    }
}
