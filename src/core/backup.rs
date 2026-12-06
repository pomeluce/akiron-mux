use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

use crate::core::credentials::{decode_key, encode_key, random_key, CredentialStore};
use crate::core::error::{Error, Result};
use crate::core::files;
use crate::core::fingerprint::sha256_hex;
use crate::core::model::{now_rfc3339, slug, ToolId};

pub const BACKUP_SCHEMA_VERSION: u32 = 1;
pub const BACKUP_KEY_REFERENCE: &str = "credential://akmux/backup-key";
pub const DEFAULT_RETENTION: usize = 20;
const MAGIC_V1: &[u8; 8] = b"AKMUXB1\n";
const MAGIC_V2: &[u8; 8] = b"AKMUXB2\n";
static BACKUP_KEY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone)]
pub struct BackupFileInput
{
    pub logical_name: String,
    pub original_native_path: String,
    pub contents: Vec<u8>,
    pub contains_secret: bool,
    pub classification: Option<String>,
}

impl fmt::Debug for BackupFileInput
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter
            .debug_struct("BackupFileInput")
            .field("logical_name", &self.logical_name)
            .field("original_native_path", &self.original_native_path)
            .field("contents_len", &self.contents.len())
            .field("contains_secret", &self.contains_secret)
            .field("classification", &self.classification)
            .finish()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupFile
{
    pub logical_name: String,
    pub original_path: String,
    pub file_name: String,
    pub sha256: String,
    pub size: u64,
    pub encrypted: bool,
    #[serde(default)]
    pub classification: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupRecord
{
    pub schema_version: u32,
    pub id: String,
    pub target_id: String,
    pub tool: ToolId,
    pub created_at: String,
    pub reason: String,
    pub files: Vec<BackupFile>,
    #[serde(default)]
    pub contains_secrets: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl BackupRecord
{
    pub fn file(&self, logical_name: &str) -> Option<&BackupFile>
    {
        self.files.iter().find(|file| file.logical_name == logical_name)
    }
}

#[derive(Clone)]
pub struct BackupManager
{
    root: PathBuf,
    credentials: Arc<dyn CredentialStore>,
    retention: usize,
}

impl BackupManager
{
    pub fn new(root: impl Into<PathBuf>, credentials: Arc<dyn CredentialStore>) -> Self
    {
        Self {
            root: root.into(),
            credentials,
            retention: DEFAULT_RETENTION,
        }
    }

    pub fn with_retention(mut self, retention: usize) -> Self
    {
        self.retention = retention.max(1);
        self
    }

    pub fn root(&self) -> &Path
    {
        &self.root
    }

    pub fn create(&self, target_id: &str, tool: ToolId, reason: &str, inputs: Vec<BackupFileInput>) -> Result<BackupRecord>
    {
        let target_slug = safe_slug_component(target_id)?;
        let mut seen_logical = BTreeSet::new();
        let mut seen_files = BTreeSet::new();
        for input in &inputs {
            if input.logical_name.trim().is_empty() || !seen_logical.insert(input.logical_name.clone()) {
                return Err(Error::Backup(format!("duplicate or empty backup logical name: {}", input.logical_name)));
            }
            let file_slug = safe_slug_component(&input.logical_name)?;
            let file_name = if input.contains_secret { format!("{file_slug}.enc") } else { file_slug };
            if !seen_files.insert(file_name.clone()) {
                return Err(Error::Backup(format!("colliding backup file name: {file_name}")));
            }
        }

        let contains_secrets = inputs.iter().any(|input| input.contains_secret);
        let key = if contains_secrets { Some(self.get_or_create_backup_key()?) } else { None };

        let (id, id_dir) = self.claim_backup_dir()?;
        let target_dir = id_dir.join(&target_slug);
        let tool_dir = target_dir.join(tool.key());
        files::ensure_dir(&tool_dir.join("files"), true)?;

        let result = (|| -> Result<BackupRecord> {
            let mut stored = Vec::with_capacity(inputs.len());
            for input in inputs {
                let file_slug = safe_slug_component(&input.logical_name)?;
                let file_name = if input.contains_secret { format!("{file_slug}.enc") } else { file_slug };
                let aad = backup_aad(BACKUP_SCHEMA_VERSION, &id, target_id, tool, &input.logical_name);
                let bytes = if input.contains_secret {
                    encrypt(key.as_ref().expect("key loaded for secret backup"), &aad, &input.contents)?
                } else {
                    input.contents.clone()
                };
                files::write_atomic_internal(&tool_dir.join("files").join(&file_name), &bytes, true)?;
                stored.push(BackupFile {
                    logical_name: input.logical_name,
                    original_path: input.original_native_path,
                    file_name,
                    sha256: sha256_hex(&bytes),
                    size: bytes.len() as u64,
                    encrypted: input.contains_secret,
                    classification: input.classification,
                });
            }

            let record = BackupRecord {
                schema_version: BACKUP_SCHEMA_VERSION,
                id: id.clone(),
                target_id: target_id.to_owned(),
                tool,
                created_at: now_rfc3339(),
                reason: reason.to_owned(),
                files: stored,
                contains_secrets,
                locked: false,
                extra: Map::new(),
            };
            let mut bytes = serde_json::to_vec_pretty(&record).map_err(|error| Error::Backup(format!("could not serialize backup: {error}")))?;
            bytes.push(b'\n');
            files::write_atomic_internal(&tool_dir.join("meta.json"), &bytes, true)?;
            Ok(record)
        })();

        if result.is_err() {
            let _ = std::fs::remove_dir_all(&tool_dir);
            let _ = std::fs::remove_dir(&target_dir);
            let _ = std::fs::remove_dir(&id_dir);
        }
        let record = result?;
        self.prune(target_id, tool)?;
        Ok(record)
    }

    pub fn list(&self, target_id: &str, tool: ToolId) -> Result<Vec<BackupRecord>>
    {
        let mut records = Vec::new();
        let target_slug = safe_slug_component(target_id)?;
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(records),
            Err(error) => return Err(Error::io(&self.root, error)),
        };
        for entry in entries {
            let entry = entry.map_err(|error| Error::io(&self.root, error))?;
            if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                continue;
            }
            let dir_name = entry.file_name();
            let meta_path = entry.path().join(&target_slug).join(tool.key()).join("meta.json");
            let Some(bytes) = files::read_optional(&meta_path)? else {
                continue;
            };
            if let Ok(record) = serde_json::from_slice::<BackupRecord>(&bytes) {
                if valid_id(&record.id)
                    && OsStr::new(&record.id) == dir_name.as_os_str()
                    && record.schema_version > 0
                    && record.schema_version <= BACKUP_SCHEMA_VERSION
                    && record.target_id == target_id
                    && record.tool == tool
                {
                    records.push(record);
                }
            }
        }
        records.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(records)
    }

    pub fn load(&self, target_id: &str, tool: ToolId, id: &str) -> Result<BackupRecord>
    {
        if !valid_id(id) {
            return Err(Error::BackupNotFound(id.to_owned()));
        }
        let target_slug = safe_slug_component(target_id)?;
        let path = self.root.join(id).join(target_slug).join(tool.key()).join("meta.json");
        let bytes = files::read_optional(&path)?.ok_or_else(|| Error::BackupNotFound(id.to_owned()))?;
        let record: BackupRecord = serde_json::from_slice(&bytes).map_err(|error| Error::parse(&path, error.to_string()))?;
        if record.schema_version == 0 || record.schema_version > BACKUP_SCHEMA_VERSION {
            return Err(Error::Backup(format!("backup {} uses unsupported schema version {}", id, record.schema_version)));
        }
        if record.id != id || record.target_id != target_id || record.tool != tool {
            return Err(Error::BackupMismatch(format!("backup {} belongs to {}/{}", id, record.target_id, record.tool)));
        }
        Ok(record)
    }

    pub fn read_file(&self, record: &BackupRecord, logical_name: &str) -> Result<Vec<u8>>
    {
        if !valid_id(&record.id) {
            return Err(Error::Backup(format!("backup has invalid id {}", record.id)));
        }
        let target_slug = safe_slug_component(&record.target_id)?;
        let file = record
            .file(logical_name)
            .ok_or_else(|| Error::Backup(format!("backup {} has no {logical_name}", record.id)))?;
        let mut comps = Path::new(&file.file_name).components();
        if !matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None)) {
            return Err(Error::Backup(format!("backup {} has invalid file name {}", record.id, file.file_name)));
        }
        let path = self.root.join(&record.id).join(target_slug).join(record.tool.key()).join("files").join(&file.file_name);
        let bytes = files::read_optional(&path)?.ok_or_else(|| Error::BackupNotFound(format!("{} ({})", record.id, file.file_name)))?;
        if file.encrypted {
            if bytes.starts_with(MAGIC_V2) {
                if bytes.len() as u64 != file.size || sha256_hex(&bytes) != file.sha256 {
                    return Err(Error::Backup(format!("backup {} file {} failed integrity verification", record.id, logical_name)));
                }
                let aad = backup_aad(record.schema_version, &record.id, &record.target_id, record.tool, logical_name);
                decrypt_v2(&*self.load_backup_key()?, &aad, &bytes)
            } else if bytes.starts_with(MAGIC_V1) {
                let plaintext = decrypt_v1(&*self.load_backup_key()?, &bytes)?;
                if plaintext.len() as u64 != file.size || sha256_hex(&plaintext) != file.sha256 {
                    return Err(Error::Backup(format!("backup {} file {} failed integrity verification", record.id, logical_name)));
                }
                Ok(plaintext)
            } else {
                Err(Error::Backup("backup file has an invalid encrypted header".to_owned()))
            }
        } else {
            if bytes.len() as u64 != file.size || sha256_hex(&bytes) != file.sha256 {
                return Err(Error::Backup(format!("backup {} file {} failed integrity verification", record.id, logical_name)));
            }
            Ok(bytes)
        }
    }

    pub fn set_locked(&self, target_id: &str, tool: ToolId, id: &str, locked: bool) -> Result<BackupRecord>
    {
        let mut record = self.load(target_id, tool, id)?;
        record.locked = locked;
        let path = self.root.join(id).join(safe_slug_component(target_id)?).join(tool.key()).join("meta.json");
        let mut bytes = serde_json::to_vec_pretty(&record).map_err(|error| Error::Backup(format!("could not serialize backup: {error}")))?;
        bytes.push(b'\n');
        files::write_atomic_internal(&path, &bytes, true)?;
        Ok(record)
    }

    pub fn latest_official_auth(&self, target_id: &str, tool: ToolId) -> Result<Option<(BackupRecord, Vec<u8>)>>
    {
        let mut records = self.list(target_id, tool)?;
        records.reverse();
        for record in records {
            if let Some(file) = record.files.iter().find(|file| file.classification.as_deref() == Some("official_auth")) {
                let bytes = self.read_file(&record, &file.logical_name)?;
                return Ok(Some((record, bytes)));
            }
        }
        Ok(None)
    }

    fn load_backup_key(&self) -> Result<Zeroizing<[u8; 32]>>
    {
        let stored = self.credentials.get(BACKUP_KEY_REFERENCE).map_err(|error| match error {
            crate::core::credentials::CredentialError::Unavailable(message) => Error::SecretBackupUnavailable(message),
            crate::core::credentials::CredentialError::Backend(message) => Error::SecretBackupUnavailable(message),
        })?;
        match stored {
            Some(secret) => decode_key(secret.expose()),
            None => Err(Error::SecretBackupUnavailable("backup encryption key is missing from credential storage".to_owned())),
        }
    }

    fn get_or_create_backup_key(&self) -> Result<Zeroizing<[u8; 32]>>
    {
        let _guard = BACKUP_KEY_LOCK.lock().map_err(|_| Error::SecretBackupUnavailable("backup key lock poisoned".to_owned()))?;
        let stored = self.credentials.get(BACKUP_KEY_REFERENCE).map_err(|error| match error {
            crate::core::credentials::CredentialError::Unavailable(message) => Error::SecretBackupUnavailable(message),
            crate::core::credentials::CredentialError::Backend(message) => Error::SecretBackupUnavailable(message),
        })?;
        match stored {
            Some(secret) => decode_key(secret.expose()),
            None => {
                let key = random_key()?;
                let encoded = encode_key(&key);
                self.credentials.set(BACKUP_KEY_REFERENCE, encoded.as_str()).map_err(|error| match error {
                    crate::core::credentials::CredentialError::Unavailable(message) => Error::SecretBackupUnavailable(message),
                    crate::core::credentials::CredentialError::Backend(message) => Error::SecretBackupUnavailable(message),
                })?;
                Ok(key)
            }
        }
    }

    fn prune(&self, target_id: &str, tool: ToolId) -> Result<()>
    {
        let records = self.list(target_id, tool)?;
        let mut unlocked: Vec<_> = records.into_iter().filter(|record| !record.locked).collect();
        if unlocked.len() <= self.retention {
            return Ok(());
        }
        let remove_count = unlocked.len() - self.retention;
        unlocked.truncate(remove_count);
        let target_slug = safe_slug_component(target_id)?;
        for record in unlocked {
            if !valid_id(&record.id) {
                continue;
            }
            let id_dir = self.root.join(&record.id);
            let target_dir = id_dir.join(&target_slug);
            let tool_dir = target_dir.join(tool.key());
            if let Err(error) = std::fs::remove_dir_all(&tool_dir) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Err(Error::io(&tool_dir, error));
                }
            }
            let _ = std::fs::remove_dir(&target_dir);
            let _ = std::fs::remove_dir(&id_dir);
        }
        Ok(())
    }

    fn claim_backup_dir(&self) -> Result<(String, PathBuf)>
    {
        files::ensure_dir(&self.root, true)?;
        let base = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true).replace([':', '.'], "-");
        for counter in 1u32..=10_000 {
            let candidate = if counter == 1 { base.clone() } else { format!("{base}-{counter:04}") };
            let dir = self.root.join(&candidate);
            #[cfg(unix)]
            let create_res = {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new().mode(0o700).create(&dir)
            };
            #[cfg(not(unix))]
            let create_res = std::fs::create_dir(&dir);
            match create_res {
                Ok(()) => return Ok((candidate, dir)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(Error::io(&dir, error)),
            }
        }
        Err(Error::Backup("could not allocate a unique backup directory".to_owned()))
    }
}

fn valid_id(id: &str) -> bool
{
    !id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

fn safe_slug_component(value: &str) -> Result<String>
{
    let component = slug(value);
    let mut comps = Path::new(&component).components();
    if !matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None)) {
        return Err(Error::Backup(format!("invalid backup path component derived from {value}")));
    }
    Ok(component)
}

fn backup_aad(schema_version: u32, id: &str, target_id: &str, tool: ToolId, logical_name: &str) -> Vec<u8>
{
    format!("{schema_version}\0{id}\0{target_id}\0{}\0{logical_name}", tool.key()).into_bytes()
}

fn encrypt(key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>>
{
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|error| Error::Backup(format!("could not initialize backup cipher: {error}")))?;
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|error| Error::Backup(format!("OS random source failed: {error}")))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: plaintext, aad })
        .map_err(|_| Error::Backup("could not encrypt backup file".to_owned()))?;
    let mut output = Vec::with_capacity(MAGIC_V2.len() + nonce.len() + ciphertext.len());
    output.extend_from_slice(MAGIC_V2);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

fn decrypt_v2(key: &[u8; 32], aad: &[u8], bytes: &[u8]) -> Result<Vec<u8>>
{
    if bytes.len() < MAGIC_V2.len() + 12 || !bytes.starts_with(MAGIC_V2) {
        return Err(Error::Backup("backup file has an invalid encrypted header".to_owned()));
    }
    let nonce = &bytes[MAGIC_V2.len()..MAGIC_V2.len() + 12];
    let ciphertext = &bytes[MAGIC_V2.len() + 12..];
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|error| Error::Backup(format!("could not initialize backup cipher: {error}")))?;
    cipher
        .decrypt(Nonce::from_slice(nonce), Payload { msg: ciphertext, aad })
        .map_err(|_| Error::Backup("could not decrypt backup file".to_owned()))
}

fn decrypt_v1(key: &[u8; 32], bytes: &[u8]) -> Result<Vec<u8>>
{
    if bytes.len() < MAGIC_V1.len() + 12 || !bytes.starts_with(MAGIC_V1) {
        return Err(Error::Backup("backup file has an invalid encrypted header".to_owned()));
    }
    let nonce = &bytes[MAGIC_V1.len()..MAGIC_V1.len() + 12];
    let ciphertext = &bytes[MAGIC_V1.len() + 12..];
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|error| Error::Backup(format!("could not initialize backup cipher: {error}")))?;
    cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| Error::Backup("could not decrypt backup file".to_owned()))
}

impl std::fmt::Debug for BackupManager
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result
    {
        formatter
            .debug_struct("BackupManager")
            .field("root", &self.root)
            .field("retention", &self.retention)
            .finish()
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::core::credentials::{CredentialError, MemoryCredentialStore, SecretString};

    struct FailingCredentialStore;

    impl CredentialStore for FailingCredentialStore
    {
        fn availability(&self) -> std::result::Result<(), CredentialError>
        {
            Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
        }

        fn set(&self, _reference: &str, _secret: &str) -> std::result::Result<(), CredentialError>
        {
            Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
        }

        fn get(&self, _reference: &str) -> std::result::Result<Option<SecretString>, CredentialError>
        {
            Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
        }

        fn delete(&self, _reference: &str) -> std::result::Result<(), CredentialError>
        {
            Err(CredentialError::Unavailable("keyring unavailable".to_owned()))
        }
    }

    fn manager(dir: &Path) -> BackupManager
    {
        BackupManager::new(dir, Arc::new(MemoryCredentialStore::new())).with_retention(2)
    }

    #[test]
    fn secret_backup_is_encrypted_and_restores()
    {
        let dir = tempfile::tempdir().unwrap();
        let manager = manager(dir.path());
        let record = manager
            .create(
                "wsl:Ubuntu",
                ToolId::Codex,
                "apply",
                vec![BackupFileInput {
                    logical_name: "auth".to_owned(),
                    original_native_path: "/home/dev/.codex/auth.json".to_owned(),
                    contents: br#"{"OPENAI_API_KEY":"sk-test-secret"}"#.to_vec(),
                    contains_secret: true,
                    classification: Some("third_party_auth".to_owned()),
                }],
            )
            .unwrap();
        assert!(record.contains_secrets);
        let file = record.file("auth").unwrap();
        assert!(file.encrypted);
        let raw = std::fs::read(dir.path().join(&record.id).join("wsl-Ubuntu").join("codex").join("files").join(&file.file_name)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("sk-test-secret"));
        let restored = manager.read_file(&record, "auth").unwrap();
        assert_eq!(restored, br#"{"OPENAI_API_KEY":"sk-test-secret"}"#);
        let meta = std::fs::read_to_string(dir.path().join(&record.id).join("wsl-Ubuntu").join("codex").join("meta.json")).unwrap();
        assert!(!meta.contains("sk-test-secret"));
    }

    #[test]
    fn retention_keeps_locked_and_latest()
    {
        let dir = tempfile::tempdir().unwrap();
        let manager = manager(dir.path());
        let mut records = Vec::new();
        let first = manager
            .create(
                "native:local",
                ToolId::ClaudeCode,
                "apply",
                vec![BackupFileInput {
                    logical_name: "settings".to_owned(),
                    original_native_path: "/home/dev/.claude/settings.json".to_owned(),
                    contents: b"{\"index\":0}".to_vec(),
                    contains_secret: false,
                    classification: None,
                }],
            )
            .unwrap();
        manager.set_locked("native:local", ToolId::ClaudeCode, &first.id, true).unwrap();
        records.push(first);
        for index in 1..4 {
            records.push(
                manager
                    .create(
                        "native:local",
                        ToolId::ClaudeCode,
                        "apply",
                        vec![BackupFileInput {
                            logical_name: "settings".to_owned(),
                            original_native_path: "/home/dev/.claude/settings.json".to_owned(),
                            contents: format!("{{\"index\":{index}}}").into_bytes(),
                            contains_secret: false,
                            classification: None,
                        }],
                    )
                    .unwrap(),
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let listed = manager.list("native:local", ToolId::ClaudeCode).unwrap();
        assert_eq!(listed.len(), 3);
        assert!(listed.iter().any(|record| record.id == records[0].id));
        assert!(!listed.iter().any(|record| record.id == records[1].id));
    }

    #[test]
    fn rejects_mismatched_target_or_tool()
    {
        let dir = tempfile::tempdir().unwrap();
        let manager = manager(dir.path());
        let record = manager
            .create(
                "native:local",
                ToolId::Codex,
                "apply",
                vec![BackupFileInput {
                    logical_name: "config".to_owned(),
                    original_native_path: "/tmp/config.toml".to_owned(),
                    contents: b"model_provider = \"akmux\"\n".to_vec(),
                    contains_secret: false,
                    classification: None,
                }],
            )
            .unwrap();
        assert!(manager.load("native:local", ToolId::ClaudeCode, &record.id).is_err());
    }

    #[test]
    fn rejects_path_traversal_in_backup_file_name_and_scopes_prune()
    {
        let dir = tempfile::tempdir().unwrap();
        let manager = manager(dir.path());
        let mut record = manager
            .create(
                "native:local",
                ToolId::Codex,
                "apply",
                vec![BackupFileInput {
                    logical_name: "config".to_owned(),
                    original_native_path: "/tmp/config.toml".to_owned(),
                    contents: b"model_provider = \"akmux\"\n".to_vec(),
                    contains_secret: false,
                    classification: None,
                }],
            )
            .unwrap();
        record.files[0].file_name = "../../evil".to_owned();
        assert!(manager.read_file(&record, "config").is_err());

        assert!(manager.load("native:local", ToolId::Codex, "../evil").is_err());

        // Creating backups for Claude and another target must not be pruned by Codex retention on native:local.
        let claude_rec = manager
            .create(
                "native:local",
                ToolId::ClaudeCode,
                "apply",
                vec![BackupFileInput {
                    logical_name: "settings".to_owned(),
                    original_native_path: "/tmp/settings.json".to_owned(),
                    contents: b"{}".to_vec(),
                    contains_secret: false,
                    classification: None,
                }],
            )
            .unwrap();
        for _ in 0..3 {
            manager
                .create(
                    "native:local",
                    ToolId::Codex,
                    "apply",
                    vec![BackupFileInput {
                        logical_name: "config".to_owned(),
                        original_native_path: "/tmp/config.toml".to_owned(),
                        contents: b"model_provider = \"akmux\"\n".to_vec(),
                        contains_secret: false,
                        classification: None,
                    }],
                )
                .unwrap();
        }
        assert!(manager.load("native:local", ToolId::ClaudeCode, &claude_rec.id).is_ok());
    }

    #[test]
    fn missing_key_on_read_fails_without_writing_new_key_and_detects_tampering()
    {
        let dir = tempfile::tempdir().unwrap();
        let creds = Arc::new(MemoryCredentialStore::new());
        let manager = BackupManager::new(dir.path(), creds.clone());
        let record = manager
            .create(
                "native:local",
                ToolId::Codex,
                "apply",
                vec![BackupFileInput {
                    logical_name: "auth".to_owned(),
                    original_native_path: "/home/dev/.codex/auth.json".to_owned(),
                    contents: br#"{"OPENAI_API_KEY":"sk-secret"}"#.to_vec(),
                    contains_secret: true,
                    classification: Some("third_party_auth".to_owned()),
                }],
            )
            .unwrap();

        // Missing key during read must fail and MUST NOT synthesize a replacement key.
        creds.delete(BACKUP_KEY_REFERENCE).unwrap();
        assert!(matches!(manager.read_file(&record, "auth"), Err(Error::SecretBackupUnavailable(_))));
        assert!(creds.get(BACKUP_KEY_REFERENCE).unwrap().is_none());

        // Wrong key / tampered ciphertext fails.
        creds.set(BACKUP_KEY_REFERENCE, &encode_key(&random_key().unwrap())).unwrap();
        assert!(manager.read_file(&record, "auth").is_err());

        // Plaintext metadata tampering also fails checksum verification.
        let mut altered = record.clone();
        altered.id = format!("{}-tampered", record.id);
        assert!(manager.read_file(&altered, "auth").is_err());
    }

    #[test]
    fn secret_backup_cleans_up_partial_dir_when_credential_store_unavailable()
    {
        let dir = tempfile::tempdir().unwrap();
        let manager = BackupManager::new(dir.path(), Arc::new(FailingCredentialStore));
        let err = manager
            .create(
                "native:local",
                ToolId::Codex,
                "apply",
                vec![BackupFileInput {
                    logical_name: "auth".to_owned(),
                    original_native_path: "/home/dev/.codex/auth.json".to_owned(),
                    contents: br#"{"OPENAI_API_KEY":"sk-fail-test"}"#.to_vec(),
                    contains_secret: true,
                    classification: Some("third_party_auth".to_owned()),
                }],
            )
            .unwrap_err();
        assert!(matches!(err, Error::SecretBackupUnavailable(_)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(manager.list("native:local", ToolId::Codex).unwrap().is_empty());
    }
}
