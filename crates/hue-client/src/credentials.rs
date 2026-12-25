//! Storage boundary for bridge credentials. The fake uses memory only.

use std::collections::HashMap;

#[derive(Clone)]
pub struct Credentials {
    pub application_key: String,
    pub client_key: String,
}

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
