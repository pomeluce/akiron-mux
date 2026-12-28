mod vault;

#[cfg(test)]
mod tests;

pub use vault::{HostVaultCredentialStore, OverlayCredentialStore};

use base64::Engine;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

use crate::core::error::Result;

const SERVICE_NAME: &str = "akmux";
const PROBE_REFERENCE: &str = "credential://akmux/probe";

#[derive(Debug, thiserror::Error)]
pub enum CredentialError
{
    #[error("no operating-system credential backend is available: {0}")]
    Unavailable(String),
    #[error("credential backend error: {0}")]
    Backend(String),
}

/// A credential held in memory. `Debug` never reveals the value.
#[derive(Clone)]
pub struct SecretString(Zeroizing<String>);

impl SecretString
{
    pub fn new(value: impl Into<String>) -> Self
    {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str
    {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool
    {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretString
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter.write_str("SecretString(••••)")
    }
}

pub trait CredentialStore: Send + Sync
{
    /// Whether the backend can be used. This must not prompt the user; use
    /// [`CredentialStore::probe`] for an active check.
    fn availability(&self) -> Result<(), CredentialError>;

    /// Actively verifies the backend by writing and deleting a probe value.
    fn probe(&self) -> Result<(), CredentialError>
    {
        let secret = SecretString::new("akmux-probe");
        self.set(PROBE_REFERENCE, secret.expose())?;
        self.delete(PROBE_REFERENCE)
    }

    fn set(&self, reference: &str, secret: &str) -> Result<(), CredentialError>;
    fn get(&self, reference: &str) -> Result<Option<SecretString>, CredentialError>;
    fn delete(&self, reference: &str) -> Result<(), CredentialError>;
}

#[derive(Debug, Default, Clone)]
pub struct OsCredentialStore;

impl OsCredentialStore
{
    pub fn new() -> Self
    {
        Self
    }

    fn map_keyring_error(error: keyring::Error) -> CredentialError
    {
        match error {
            keyring::Error::NoStorageAccess(inner) => CredentialError::Unavailable(inner.to_string()),
            keyring::Error::PlatformFailure(inner) => CredentialError::Unavailable(inner.to_string()),
            other => CredentialError::Backend(other.to_string()),
        }
    }

    fn entry(reference: &str) -> std::result::Result<keyring::Entry, CredentialError>
    {
        keyring::Entry::new(SERVICE_NAME, reference).map_err(Self::map_keyring_error)
    }
}

impl CredentialStore for OsCredentialStore
{
    fn availability(&self) -> std::result::Result<(), CredentialError>
    {
        // keyring does not expose a non-prompting health check. The GUI calls
        // `probe` when the user first saves a secret or explicitly checks it.
        Ok(())
    }

    fn set(&self, reference: &str, secret: &str) -> std::result::Result<(), CredentialError>
    {
        Self::entry(reference)?.set_password(secret).map_err(Self::map_keyring_error)
    }

    fn get(&self, reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
    {
        match Self::entry(reference)?.get_password() {
            Ok(secret) => Ok(Some(SecretString::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(Self::map_keyring_error(error)),
        }
    }

    fn delete(&self, reference: &str) -> std::result::Result<(), CredentialError>
    {
        match Self::entry(reference)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(Self::map_keyring_error(error)),
        }
    }
}

/// In-memory implementation used by tests and by the UI when demonstrating a
/// missing credential backend.
#[derive(Clone, Default)]
pub struct MemoryCredentialStore
{
    values: Arc<Mutex<BTreeMap<String, SecretString>>>,
}

impl fmt::Debug for MemoryCredentialStore
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        let count = self.values.lock().map(|map| map.len()).unwrap_or(0);
        formatter.debug_struct("MemoryCredentialStore").field("entry_count", &count).finish()
    }
}

impl MemoryCredentialStore
{
    pub fn new() -> Self
    {
        Self::default()
    }
}

impl CredentialStore for MemoryCredentialStore
{
    fn availability(&self) -> std::result::Result<(), CredentialError>
    {
        Ok(())
    }

    fn set(&self, reference: &str, secret: &str) -> std::result::Result<(), CredentialError>
    {
        self.values
            .lock()
            .map_err(|_| CredentialError::Backend("credential store lock poisoned".to_owned()))?
            .insert(reference.to_owned(), SecretString::new(secret));
        Ok(())
    }

    fn get(&self, reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
    {
        Ok(self
            .values
            .lock()
            .map_err(|_| CredentialError::Backend("credential store lock poisoned".to_owned()))?
            .get(reference)
            .cloned())
    }

    fn delete(&self, reference: &str) -> std::result::Result<(), CredentialError>
    {
        self.values
            .lock()
            .map_err(|_| CredentialError::Backend("credential store lock poisoned".to_owned()))?
            .remove(reference);
        Ok(())
    }
}

pub fn require_secret(store: &dyn CredentialStore, reference: &str) -> Result<SecretString>
{
    match store.get(reference)? {
        Some(secret) if !secret.is_empty() => Ok(secret),
        _ => Err(crate::core::error::Error::MissingCredential(reference.to_owned())),
    }
}

pub fn random_key() -> Result<Zeroizing<[u8; 32]>>
{
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(key.as_mut()).map_err(|error| crate::core::error::Error::Other(format!("OS random source failed: {error}")))?;
    Ok(key)
}

pub fn encode_key(key: &[u8; 32]) -> Zeroizing<String>
{
    Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(key))
}

pub fn decode_key(value: &str) -> Result<Zeroizing<[u8; 32]>>
{
    let bytes = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(value)
            .map_err(|error| crate::core::error::Error::Credential(format!("invalid backup key: {error}")))?,
    );
    if bytes.len() != 32 {
        return Err(crate::core::error::Error::Credential("backup key has the wrong length".to_owned()));
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&bytes);
    Ok(key)
}
