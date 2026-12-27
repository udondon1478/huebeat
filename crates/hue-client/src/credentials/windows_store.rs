use std::{ptr, slice};

use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::ERROR_NOT_FOUND,
        Security::Credentials::{
            CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
            CRED_TYPE_GENERIC,
        },
    },
};

use super::{CredentialStore, Credentials};

#[derive(Debug, thiserror::Error)]
#[error("Windows Credential Manager operation failed")]
pub struct StoreError;

pub struct WindowsCredentials {
    namespace: String,
}

impl WindowsCredentials {
    pub fn new(namespace: &str) -> Result<Self, StoreError> {
        validate_name(namespace)?;
        Ok(Self {
            namespace: namespace.to_owned(),
        })
    }

    fn target(&self, id: &str) -> Result<Vec<u16>, StoreError> {
        validate_name(id)?;
        Ok(format!("huebeat/{}/{id}", self.namespace)
            .encode_utf16()
            .chain([0])
            .collect())
    }
}

fn validate_name(name: &str) -> Result<(), StoreError> {
    if name.is_empty()
        || name.len() > 100
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(StoreError);
    }
    Ok(())
}

struct ReadBuffer(*mut CREDENTIALW);

impl Drop for ReadBuffer {
    fn drop(&mut self) {
        // This pointer was returned by CredReadW and has exactly one owner.
        unsafe { CredFree(self.0.cast()) };
    }
}

impl CredentialStore for WindowsCredentials {
    type Error = StoreError;

    fn put(&mut self, bridge_id: &str, value: Credentials) -> Result<(), StoreError> {
        let mut target = self.target(bridge_id)?;
        let mut blob = Vec::new();
        if value.application_key.is_empty()
            || value.client_key.is_empty()
            || value.application_key.contains('\0')
            || value.client_key.contains('\0')
            || value
                .application_key
                .len()
                .saturating_add(value.client_key.len())
                >= 2560
        {
            return Err(StoreError);
        }
        blob.extend_from_slice(value.application_key.as_bytes());
        blob.push(0);
        blob.extend_from_slice(value.client_key.as_bytes());
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // Windows copies the target and blob synchronously.
        unsafe { CredWriteW(&credential, 0) }.map_err(|_| StoreError)
    }

    fn get(&self, bridge_id: &str) -> Result<Option<Credentials>, StoreError> {
        let target = self.target(bridge_id)?;
        let mut pointer = ptr::null_mut();
        // The target is NUL-terminated and the output pointer is writable.
        match unsafe {
            CredReadW(
                PCWSTR(target.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &mut pointer,
            )
        } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
            Err(_) => return Err(StoreError),
        }
        let buffer = ReadBuffer(pointer);
        // CredReadW returned the blob in the same allocation as the record.
        let credential = unsafe { &*buffer.0 };
        if credential.CredentialBlobSize == 0 || credential.CredentialBlob.is_null() {
            return Err(StoreError);
        }
        let blob = unsafe {
            slice::from_raw_parts(
                credential.CredentialBlob,
                credential.CredentialBlobSize as usize,
            )
        };
        let value = std::str::from_utf8(blob).map_err(|_| StoreError)?;
        let (application_key, client_key) = value.split_once('\0').ok_or(StoreError)?;
        if application_key.is_empty() || client_key.is_empty() || client_key.contains('\0') {
            return Err(StoreError);
        }
        Ok(Some(Credentials {
            application_key: application_key.into(),
            client_key: client_key.into(),
        }))
    }

    fn remove(&mut self, bridge_id: &str) -> Result<(), StoreError> {
        let target = self.target(bridge_id)?;
        // The target is NUL-terminated and valid for the duration of the call.
        match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
            Err(_) => Err(StoreError),
        }
    }
}
