mod crypto;
mod types;

#[cfg(test)]
mod tests;

pub use types::{BackupFile, BackupFileInput, BackupRecord, BACKUP_KEY_REFERENCE, BACKUP_SCHEMA_VERSION, DEFAULT_RETENTION};

use serde_json::Map;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

use self::crypto::{backup_aad, decrypt_v1, decrypt_v2, encrypt, safe_slug_component, valid_id, MAGIC_V1, MAGIC_V2};
use crate::core::credentials::{decode_key, encode_key, random_key, CredentialStore};
use crate::core::error::{Error, Result};
use crate::core::files;
use crate::core::fingerprint::sha256_hex;
use crate::core::model::{now_rfc3339, ToolId};

#[derive(Clone)]
pub struct BackupManager
{
    root: PathBuf,
    credentials: Arc<dyn CredentialStore>,
    retention: usize,
    key_lock: Arc<Mutex<()>>,
}

impl BackupManager
{
    pub fn new(root: impl Into<PathBuf>, credentials: Arc<dyn CredentialStore>) -> Self
    {
        Self {
            root: root.into(),
            credentials,
            retention: DEFAULT_RETENTION,
            key_lock: Arc::new(Mutex::new(())),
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
        // Prune is best-effort maintenance; never fail a completed backup creation if pruning hits a transient FS error (`C3`).
        let _ = self.prune(target_id, tool);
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
        let _guard = self.key_lock.lock().map_err(|_| Error::SecretBackupUnavailable("backup key lock poisoned".to_owned()))?;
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
