use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

use super::{decode_key, CredentialError, CredentialStore, SecretString};
use crate::core::files;

pub(super) const VAULT_MAGIC: &[u8; 8] = b"AKMUXV1\n";
const VAULT_AAD: &[u8] = b"akmux-host-vault/v1";

/// File-backed AES-256-GCM encrypted Host Vault (`vault.enc`) used by `akmuxd`
/// on headless Linux and WSL2 Hosts where an interactive OS keyring is absent.
///
/// Strictly fail-closed: every operation fails with `CredentialError::Unavailable`
/// until unlocked with a valid 32-byte master key.
#[derive(Clone)]
pub struct HostVaultCredentialStore
{
    path: PathBuf,
    state: Arc<Mutex<HostVaultState>>,
}

struct HostVaultState
{
    key: Option<Zeroizing<[u8; 32]>>,
}

impl fmt::Debug for HostVaultCredentialStore
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter
            .debug_struct("HostVaultCredentialStore")
            .field("path", &self.path)
            .field("unlocked", &self.is_unlocked())
            .finish()
    }
}

impl HostVaultCredentialStore
{
    pub fn new(path: impl Into<PathBuf>) -> Self
    {
        Self {
            path: path.into(),
            state: Arc::new(Mutex::new(HostVaultState { key: None })),
        }
    }

    pub fn path(&self) -> &Path
    {
        &self.path
    }

    pub fn is_unlocked(&self) -> bool
    {
        self.state.lock().map(|guard| guard.key.is_some()).unwrap_or(false)
    }

    pub fn unlock_with_key(&self, key: Zeroizing<[u8; 32]>) -> std::result::Result<(), CredentialError>
    {
        // Verify key can decrypt an existing vault before accepting unlock.
        if self.path.exists() {
            let _ = self.read_map_with_key(&key)?;
        }
        let mut guard = self.state.lock().map_err(|_| CredentialError::Backend("host vault lock poisoned".to_owned()))?;
        guard.key = Some(key);
        Ok(())
    }

    pub fn unlock_from_base64(&self, encoded: &str) -> std::result::Result<(), CredentialError>
    {
        let key = decode_key(encoded.trim()).map_err(|e| CredentialError::Backend(e.to_string()))?;
        self.unlock_with_key(key)
    }

    pub fn unlock_from_key_file(&self, key_file: &Path) -> std::result::Result<(), CredentialError>
    {
        let raw = std::fs::read_to_string(key_file).map_err(|e| CredentialError::Unavailable(format!("cannot read vault key file: {e}")))?;
        self.unlock_from_base64(&raw)
    }

    pub fn lock(&self)
    {
        if let Ok(mut guard) = self.state.lock() {
            guard.key = None;
        }
    }

    fn require_key(&self) -> std::result::Result<Zeroizing<[u8; 32]>, CredentialError>
    {
        let guard = self.state.lock().map_err(|_| CredentialError::Backend("host vault lock poisoned".to_owned()))?;
        guard
            .key
            .clone()
            .ok_or_else(|| CredentialError::Unavailable("Host Vault is locked; unlock via AKMUX_VAULT_KEY_FILE or the UnlockHostVault RPC".to_owned()))
    }

    fn read_map_with_key(&self, key: &[u8; 32]) -> std::result::Result<BTreeMap<String, String>, CredentialError>
    {
        if !self.path.exists() {
            return Ok(BTreeMap::new());
        }
        let raw = std::fs::read(&self.path).map_err(|e| CredentialError::Backend(format!("could not read host vault: {e}")))?;
        if raw.len() < VAULT_MAGIC.len() + 12 || &raw[..VAULT_MAGIC.len()] != VAULT_MAGIC {
            return Err(CredentialError::Backend("host vault file header is invalid or corrupt".to_owned()));
        }
        let nonce_start = VAULT_MAGIC.len();
        let nonce_end = nonce_start + 12;
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| CredentialError::Backend(format!("vault cipher init failed: {e}")))?;
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    Nonce::from_slice(&raw[nonce_start..nonce_end]),
                    Payload {
                        msg: &raw[nonce_end..],
                        aad: VAULT_AAD,
                    },
                )
                .map_err(|_| CredentialError::Backend("host vault decryption failed (wrong key or tampered data)".to_owned()))?,
        );
        serde_json::from_slice(&plaintext).map_err(|e| CredentialError::Backend(format!("host vault payload corrupt: {e}")))
    }

    fn write_map_with_key(&self, key: &[u8; 32], map: &BTreeMap<String, String>) -> std::result::Result<(), CredentialError>
    {
        let plaintext = Zeroizing::new(serde_json::to_vec(map).map_err(|e| CredentialError::Backend(format!("vault encode failed: {e}")))?);
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| CredentialError::Backend(format!("vault cipher init failed: {e}")))?;
        let mut nonce = [0u8; 12];
        getrandom::getrandom(&mut nonce).map_err(|e| CredentialError::Backend(format!("OS random failed: {e}")))?;
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&nonce), Payload { msg: &plaintext, aad: VAULT_AAD })
            .map_err(|_| CredentialError::Backend("host vault encryption failed".to_owned()))?;
        let mut out = Vec::with_capacity(VAULT_MAGIC.len() + 12 + ciphertext.len());
        out.extend_from_slice(VAULT_MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ciphertext);
        if let Some(parent) = self.path.parent() {
            files::ensure_dir(parent, true).map_err(|e| CredentialError::Backend(e.to_string()))?;
        }
        files::write_atomic_internal(&self.path, &out, true).map_err(|e| CredentialError::Backend(e.to_string()))?;
        Ok(())
    }
}

impl CredentialStore for HostVaultCredentialStore
{
    fn availability(&self) -> std::result::Result<(), CredentialError>
    {
        self.require_key().map(|_| ())
    }

    fn set(&self, reference: &str, secret: &str) -> std::result::Result<(), CredentialError>
    {
        let key = self.require_key()?;
        let mut map = self.read_map_with_key(&key)?;
        map.insert(reference.to_owned(), secret.to_owned());
        self.write_map_with_key(&key, &map)
    }

    fn get(&self, reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
    {
        let key = self.require_key()?;
        let map = self.read_map_with_key(&key)?;
        Ok(map.get(reference).cloned().map(SecretString::new))
    }

    fn delete(&self, reference: &str) -> std::result::Result<(), CredentialError>
    {
        let key = self.require_key()?;
        let mut map = self.read_map_with_key(&key)?;
        if map.remove(reference).is_some() {
            self.write_map_with_key(&key, &map)?;
        }
        Ok(())
    }
}

/// Ephemeral in-memory overlay used for Client-Brokered Apply so a remote Host
/// can materialize native `0600` config files without persisting the third-party
/// API key in remote credential storage.
#[derive(Clone)]
pub struct OverlayCredentialStore
{
    base: Arc<dyn CredentialStore>,
    transient_ref: String,
    transient_secret: SecretString,
}

impl OverlayCredentialStore
{
    pub fn new(base: Arc<dyn CredentialStore>, reference: impl Into<String>, secret: SecretString) -> Self
    {
        Self {
            base,
            transient_ref: reference.into(),
            transient_secret: secret,
        }
    }
}

impl CredentialStore for OverlayCredentialStore
{
    fn availability(&self) -> std::result::Result<(), CredentialError>
    {
        Ok(())
    }

    fn set(&self, reference: &str, secret: &str) -> std::result::Result<(), CredentialError>
    {
        self.base.set(reference, secret)
    }

    fn get(&self, reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
    {
        if reference == self.transient_ref {
            return Ok(Some(self.transient_secret.clone()));
        }
        self.base.get(reference)
    }

    fn delete(&self, reference: &str) -> std::result::Result<(), CredentialError>
    {
        self.base.delete(reference)
    }
}
