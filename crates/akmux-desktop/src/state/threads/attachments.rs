//! Composer local file attachment validation, clipboard image staging, and chunked RPC upload (`#18`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use akmux_protocol::*;
use base64::Engine;

use crate::client::HostClient;
use crate::i18n;
use crate::state::{ToastLevel, WorkspaceState};

/// Mirrors `akmux_daemon::attachments::DEFAULT_MAX_ATTACHMENT_BYTES` (25 MiB).
pub const MAX_COMPOSER_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;
const STAGE_CHUNK_BYTES: usize = 256 * 1024;

static NEXT_ATTACHMENT_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_attachment_id() -> String
{
    let seq = NEXT_ATTACHMENT_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = chrono::Utc::now().timestamp_millis();
    format!("att-{ts}-{seq}")
}

pub fn guess_attachment_mime(path: &Path) -> &'static str
{
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "md" | "markdown" => "text/markdown",
        "json" | "jsonl" => "application/json",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "xml" => "application/xml",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "txt" | "log" | "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "hpp" | "sh" | "toml" | "yaml" | "yml" | "nix" => "text/plain",
        _ => "application/octet-stream",
    }
}

pub fn format_attachment_size(bytes: u64) -> String
{
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} B")
    }
}

impl WorkspaceState
{
    pub fn current_attachments(&self) -> &[AttachmentRef]
    {
        if let Some(active) = &self.active_thread {
            self.drafts.get(&active.summary.id).map(|d| d.attachments.as_slice()).unwrap_or(&[])
        } else {
            &self.new_thread_draft.attachments
        }
    }

    pub fn remove_composer_attachment(&mut self, attachment_id: &str)
    {
        if let Some(active) = &self.active_thread {
            if let Some(d) = self.drafts.get_mut(&active.summary.id) {
                d.attachments.retain(|a| a.id != attachment_id);
            }
        } else {
            self.new_thread_draft.attachments.retain(|a| a.id != attachment_id);
        }
    }

    /// Validates and attaches local OS files (from drag-and-drop, paste, or file picker) to the
    /// active thread draft or new blank draft. Returns the number of newly attached files.
    pub fn add_local_file_attachments(&mut self, paths: &[PathBuf]) -> usize
    {
        if paths.is_empty() {
            return 0;
        }
        let lang = self.language;
        let mut added = 0usize;
        let mut skipped_dirs = 0usize;
        let mut oversized: Vec<String> = Vec::new();
        let mut unreadable: Vec<String> = Vec::new();
        let mut to_push: Vec<AttachmentRef> = Vec::new();

        let existing_paths: Vec<String> = self.current_attachments().iter().map(|a| a.host_path.clone()).collect();

        for raw_path in paths {
            let meta = match fs::metadata(raw_path) {
                Ok(m) => m,
                Err(_) => {
                    unreadable.push(raw_path.display().to_string());
                    continue;
                }
            };
            if meta.is_dir() {
                skipped_dirs += 1;
                continue;
            }
            let file_name = raw_path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or("attachment")
                .to_owned();
            let size_bytes = meta.len();
            if size_bytes > MAX_COMPOSER_ATTACHMENT_BYTES {
                oversized.push(file_name);
                continue;
            }
            let resolved = fs::canonicalize(raw_path).unwrap_or_else(|_| raw_path.clone());
            let path_str = resolved.to_string_lossy().into_owned();
            if existing_paths.iter().any(|p| p == &path_str) || to_push.iter().any(|a| a.host_path == path_str) {
                continue;
            }
            let mime_type = guess_attachment_mime(&resolved).to_owned();
            to_push.push(AttachmentRef {
                id: next_attachment_id(),
                file_name,
                host_path: path_str,
                mime_type,
                size_bytes,
                sha256: String::new(),
            });
            added += 1;
        }

        if !to_push.is_empty() {
            let list = if let Some(active) = &self.active_thread {
                &mut self.drafts.entry(active.summary.id.clone()).or_default().attachments
            } else {
                &mut self.new_thread_draft.attachments
            };
            list.extend(to_push);
        }

        if !oversized.is_empty() {
            let names = oversized.join(", ");
            self.push_toast(
                ToastLevel::Warning,
                match lang {
                    i18n::Language::ZhCn => format!("以下文件超过 25 MB 限制，已跳过：{names}"),
                    i18n::Language::English => format!("Skipped files larger than 25 MB: {names}"),
                },
            );
        }
        if skipped_dirs > 0 && added == 0 {
            self.push_toast(
                ToastLevel::Warning,
                i18n::pick(lang, "暂不支持直接附加文件夹，请拖拽具体文件", "Folders cannot be attached directly; drop files instead"),
            );
        }
        if !unreadable.is_empty() && added == 0 {
            self.push_toast(ToastLevel::Warning, i18n::pick(lang, "无法读取拖拽的文件", "Unable to read dropped file"));
        }
        added
    }

    /// Persists pasted clipboard image bytes into a temporary file and attaches it to the composer.
    pub fn add_clipboard_image_attachment(&mut self, bytes: &[u8], ext: &str) -> bool
    {
        if bytes.is_empty() || bytes.len() as u64 > MAX_COMPOSER_ATTACHMENT_BYTES {
            return false;
        }
        let dir = std::env::temp_dir().join("akmux-clipboard");
        if fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let seq = NEXT_ATTACHMENT_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let safe_ext = ext.trim_start_matches('.').to_ascii_lowercase();
        let safe_ext = if safe_ext.is_empty() { "png" } else { safe_ext.as_str() };
        let path = dir.join(format!("pasted-{ts}-{seq}.{safe_ext}"));
        if fs::write(&path, bytes).is_err() {
            return false;
        }
        self.add_local_file_attachments(&[path]) > 0
    }

    /// Uploads any un-staged local draft attachments to the active Host daemon via chunked
    /// `StageAttachmentChunk` RPCs, updating `attachments` in place with staged `AttachmentRef`s.
    pub(super) fn stage_draft_attachments(&self, client: &dyn HostClient, thread_id: &str, attachments: &mut [AttachmentRef]) -> Result<Vec<String>, RpcError>
    {
        let mut ids = Vec::with_capacity(attachments.len());
        for att in attachments.iter_mut() {
            if !att.sha256.is_empty() {
                ids.push(att.id.clone());
                continue;
            }
            let bytes = fs::read(&att.host_path).map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("failed to read attachment '{}': {e}", att.file_name)))?;
            let total_bytes = bytes.len() as u64;
            if total_bytes > MAX_COMPOSER_ATTACHMENT_BYTES {
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("attachment '{}' exceeds 25 MB limit", att.file_name)));
            }
            let mut offset = 0usize;
            let mut staged_ref: Option<AttachmentRef> = None;
            loop {
                let end = (offset + STAGE_CHUNK_BYTES).min(bytes.len());
                let final_chunk = end >= bytes.len();
                let data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes[offset..end]);
                let resp = client.call(RpcRequest::StageAttachmentChunk(Box::new(StageAttachmentChunkParams {
                    thread_id: thread_id.to_owned(),
                    attachment_id: att.id.clone(),
                    file_name: att.file_name.clone(),
                    mime_type: att.mime_type.clone(),
                    total_bytes,
                    offset: offset as u64,
                    data_base64,
                    final_chunk,
                })))?;
                if final_chunk {
                    if let RpcResponse::AttachmentStaged(staged) = resp {
                        staged_ref = Some(staged);
                    }
                    break;
                }
                offset = end;
            }
            if let Some(staged) = staged_ref {
                *att = staged;
            }
            ids.push(att.id.clone());
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests
{
    use std::sync::Arc;

    use super::*;
    use crate::client::InMemoryHostAdapter;

    #[test]
    fn attaches_local_files_deduplicates_and_stages_on_send()
    {
        let dir = tempfile::tempdir().unwrap();
        let file_a = dir.path().join("design.md");
        fs::write(&file_a, b"# Architecture\nhello").unwrap();
        let sub_dir = dir.path().join("folder");
        fs::create_dir(&sub_dir).unwrap();

        let client = Arc::new(InMemoryHostAdapter::seeded("local", "Local Host", HostKind::Local));
        let mut state = WorkspaceState::new(client);
        state.enter_new_thread_draft(ThreadSpace::Session, None, None);

        // Attaching file + duplicate + folder attaches only the regular file once.
        let added = state.add_local_file_attachments(&[file_a.clone(), file_a.clone(), sub_dir]);
        assert_eq!(added, 1);
        assert_eq!(state.current_attachments().len(), 1);
        assert_eq!(state.current_attachments()[0].file_name, "design.md");
        assert_eq!(state.current_attachments()[0].mime_type, "text/markdown");

        // Sending with empty text + attachment must succeed and deliver the staged attachment!
        let outcome = state.submit_composer_input(String::new()).unwrap();
        assert_eq!(outcome, crate::state::ComposerSubmitOutcome::SentTurn);
        let active = state.active_thread.as_ref().expect("thread created");
        assert!(state.current_attachments().is_empty());
        let has_att = active.turns.iter().any(|t| {
            t.items
                .iter()
                .any(|item| matches!(item, CanonicalTimelineItem::UserMessage { attachments, .. } if attachments.iter().any(|a| a.file_name == "design.md")))
        });
        assert!(has_att, "staged attachment must be preserved on sent turn");
    }
}
