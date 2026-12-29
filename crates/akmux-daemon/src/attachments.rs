use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use akmux_protocol::AttachmentRef;
use base64::Engine;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const DEFAULT_MAX_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024; // 25 MiB

#[derive(Debug, Error)]
pub enum AttachmentError
{
    #[error("attachment exceeds maximum allowed size ({size} > {limit} bytes)")]
    TooLarge
    {
        size: u64, limit: u64
    },
    #[error("invalid attachment parameter: {0}")]
    Invalid(String),
    #[error("invalid base64 chunk: {0}")]
    Base64(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

struct PendingUpload
{
    temp_path: PathBuf,
    file_name: String,
    mime_type: String,
    expected_total: u64,
    written: u64,
    hasher: Sha256,
}

#[derive(Clone)]
pub struct AttachmentStore
{
    root: PathBuf,
    max_bytes: u64,
    pending: Arc<Mutex<HashMap<(String, String), PendingUpload>>>,
}

impl AttachmentStore
{
    pub fn new(root: impl Into<PathBuf>) -> Self
    {
        Self {
            root: root.into(),
            max_bytes: DEFAULT_MAX_ATTACHMENT_BYTES,
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self
    {
        self.max_bytes = max_bytes;
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stage_chunk(
        &self,
        thread_id: &str,
        attachment_id: &str,
        file_name: &str,
        mime_type: &str,
        total_bytes: u64,
        offset: u64,
        data_base64: &str,
        final_chunk: bool,
    ) -> Result<Option<AttachmentRef>, AttachmentError>
    {
        if total_bytes > self.max_bytes {
            return Err(AttachmentError::TooLarge {
                size: total_bytes,
                limit: self.max_bytes,
            });
        }
        let safe_thread = sanitize_segment(thread_id)?;
        let safe_id = sanitize_segment(attachment_id)?;
        let safe_name = sanitize_filename(file_name)?;
        let chunk = base64::engine::general_purpose::STANDARD
            .decode(data_base64)
            .map_err(|e| AttachmentError::Base64(e.to_string()))?;

        let thread_dir = self.root.join(&safe_thread);
        fs::create_dir_all(&thread_dir)?;

        let mut map = self.pending.lock().map_err(|_| AttachmentError::Invalid("attachment store lock poisoned".into()))?;
        let key = (safe_thread.clone(), safe_id.clone());

        if offset == 0 {
            let temp_path = thread_dir.join(format!(".{safe_id}.part"));
            let _ = fs::remove_file(&temp_path);
            map.insert(
                key.clone(),
                PendingUpload {
                    temp_path,
                    file_name: safe_name.clone(),
                    mime_type: mime_type.to_owned(),
                    expected_total: total_bytes,
                    written: 0,
                    hasher: Sha256::new(),
                },
            );
        }

        let entry = map.get_mut(&key).ok_or_else(|| AttachmentError::Invalid("missing initial chunk at offset 0".into()))?;
        if entry.written != offset {
            return Err(AttachmentError::Invalid(format!("out-of-order chunk: expected offset {}, got {offset}", entry.written)));
        }
        let next_size = entry.written.saturating_add(chunk.len() as u64);
        if next_size > self.max_bytes || next_size > entry.expected_total {
            let temp = entry.temp_path.clone();
            map.remove(&key);
            let _ = fs::remove_file(temp);
            return Err(AttachmentError::TooLarge {
                size: next_size,
                limit: self.max_bytes.min(total_bytes),
            });
        }

        {
            let mut file = OpenOptions::new().create(true).append(true).open(&entry.temp_path)?;
            file.write_all(&chunk)?;
        }
        entry.hasher.update(&chunk);
        entry.written = next_size;

        if !final_chunk {
            return Ok(None);
        }

        let finished = map.remove(&key).unwrap();
        if finished.written != finished.expected_total {
            let _ = fs::remove_file(&finished.temp_path);
            return Err(AttachmentError::Invalid(format!(
                "incomplete upload: expected {} bytes, received {}",
                finished.expected_total, finished.written
            )));
        }

        let sha256 = hex_lower(&finished.hasher.finalize());
        // Deduplicate per thread by (sha256 prefix + safe filename)
        let final_path = thread_dir.join(format!("{}_{}", &sha256[..16], finished.file_name));
        if final_path.exists() {
            let _ = fs::remove_file(&finished.temp_path);
        } else {
            fs::rename(&finished.temp_path, &final_path)?;
        }

        let att = AttachmentRef {
            id: safe_id.clone(),
            file_name: finished.file_name,
            host_path: final_path.to_string_lossy().into_owned(),
            mime_type: finished.mime_type,
            size_bytes: finished.written,
            sha256,
        };
        let _ = self.record_manifest_entry(&thread_dir, &att);
        Ok(Some(att))
    }

    fn record_manifest_entry(&self, thread_dir: &Path, att: &AttachmentRef) -> Result<(), AttachmentError>
    {
        let manifest_path = thread_dir.join(".manifest.json");
        let mut entries: HashMap<String, AttachmentRef> = fs::read(&manifest_path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        entries.insert(att.id.clone(), att.clone());
        let bytes = serde_json::to_vec(&entries).map_err(|e| AttachmentError::Invalid(e.to_string()))?;
        fs::write(&manifest_path, bytes)?;
        Ok(())
    }

    /// Resolves staged `AttachmentRef`s by `attachment_id` (preserving exact `mime_type`,
    /// `sha256`, and `host_path`).
    pub fn resolve_attachments(&self, thread_id: &str, ids: &[String]) -> Vec<AttachmentRef>
    {
        if ids.is_empty() {
            return Vec::new();
        }
        let Ok(safe) = sanitize_segment(thread_id) else {
            return Vec::new();
        };
        let manifest_path = self.root.join(safe).join(".manifest.json");
        let entries: HashMap<String, AttachmentRef> = fs::read(&manifest_path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        ids.iter().filter_map(|id| sanitize_segment(id).ok().and_then(|k| entries.get(&k).cloned())).collect()
    }
}

fn sanitize_segment(raw: &str) -> Result<String, AttachmentError>
{
    let cleaned: String = raw.chars().filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_').collect();
    if cleaned.is_empty() {
        return Err(AttachmentError::Invalid("empty identifier".into()));
    }
    Ok(cleaned)
}

fn sanitize_filename(raw: &str) -> Result<String, AttachmentError>
{
    let base = Path::new(raw).file_name().and_then(|n| n.to_str()).unwrap_or("").trim();
    if base.is_empty() || base == "." || base == ".." || base.contains('/') || base.contains('\\') || base.chars().any(char::is_control) {
        return Err(AttachmentError::Invalid(format!("unsafe attachment filename: {raw}")));
    }
    Ok(base.to_owned())
}

fn hex_lower(bytes: &[u8]) -> String
{
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn stages_chunked_upload_deduplicates_sha256_and_enforces_limit()
    {
        let dir = tempfile::tempdir().unwrap();
        let store = AttachmentStore::new(dir.path()).with_max_bytes(64);
        let b64 = |s: &[u8]| base64::engine::general_purpose::STANDARD.encode(s);

        // Rejects oversized attachment immediately
        let err = store
            .stage_chunk("thr-1", "att-big", "big.bin", "application/octet-stream", 100, 0, &b64(b"hello"), true)
            .unwrap_err();
        assert!(matches!(err, AttachmentError::TooLarge { .. }));

        // Chunked upload succeeds
        assert!(store
            .stage_chunk("thr-1", "att-1", "notes.md", "text/markdown", 11, 0, &b64(b"hello "), false)
            .unwrap()
            .is_none());
        let att1 = store
            .stage_chunk("thr-1", "att-1", "notes.md", "text/markdown", 11, 6, &b64(b"world"), true)
            .unwrap()
            .unwrap();
        assert_eq!(att1.size_bytes, 11);
        assert_eq!(std::fs::read_to_string(&att1.host_path).unwrap(), "hello world");

        // Second upload with identical content deduplicates to the exact same host_path
        let att2 = store
            .stage_chunk("thr-1", "att-2", "notes.md", "text/markdown", 11, 0, &b64(b"hello world"), true)
            .unwrap()
            .unwrap();
        assert_eq!(att1.sha256, att2.sha256);
        assert_eq!(att1.host_path, att2.host_path);

        // Resolve by attachment_id preserves exact mime_type, sha256, and host_path
        let resolved = store.resolve_attachments("thr-1", &["att-1".into(), "att-2".into(), "missing".into()]);
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].mime_type, "text/markdown");
        assert_eq!(resolved[0].sha256, att1.sha256);

        // Path traversal rejected
        assert!(store.stage_chunk("thr-1", "att-3", "../../etc/passwd", "text/plain", 3, 0, &b64(b"abc"), true).is_ok()); // file_name() strips directory components safely -> "passwd"
        assert!(store.stage_chunk("thr-1", "att-4", "..", "text/plain", 3, 0, &b64(b"abc"), true).is_err());
    }
}
