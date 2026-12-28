//! Safe per-turn working-tree snapshot, per-turn FileDiff extraction, and non-destructive Undo (`2h` / `A2`).
//!
//! Security & correctness invariants:
//! - Only tracks files inside a verified Git repository; rejects `.git/*`, path traversal, and symlink escapes.
//! - Compares post-turn state strictly against pre-turn state (NOT `HEAD`), so uncommitted edits
//!   the user made BEFORE the turn are never misattributed to the turn and never clobbered on Undo.
//! - Tracks EVERY pre-existing dirty/untracked entry (no truncation cap on `pre_dirty`), while bounding
//!   raw in-memory undo payloads to 8 MiB and individual file snapshots to 1 MiB.

pub(crate) mod git_helpers;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use akmux_protocol::*;
use base64::Engine;
use serde::{Deserialize, Serialize};

use git_helpers::{
    build_per_turn_unified_patch, file_mtime_ns, git_head_exists, git_read_head_file, is_safe_rel_path, list_porcelain_entries, resolve_git_toplevel, sanitize_id_segment,
    sha256_hex, verify_no_symlink_components, HeadFileState,
};

pub(super) const MAX_SNAPSHOT_FILE_BYTES: u64 = 1024 * 1024;
const MAX_SNAPSHOT_TOTAL_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SNAPSHOT_FILES: usize = 200;

#[derive(Clone, Debug)]
pub struct PreTurnFileState
{
    pub existed: bool,
    pub size_bytes: Option<u64>,
    pub mtime_ns: Option<i128>,
    pub sha256: Option<String>,
    pub bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct PreTurnSnapshot
{
    pub repo_root: PathBuf,
    pub cwd: PathBuf,
    /// Complete snapshot of EVERY file that was already modified, staged, deleted, or untracked before the turn began.
    pub pre_dirty: BTreeMap<String, PreTurnFileState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TurnFileUndoEntry
{
    pub rel_path: String,
    pub before_existed: bool,
    #[serde(default)]
    pub before_b64: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TurnUndoRecord
{
    pub thread_id: String,
    pub turn_id: String,
    pub repo_root: String,
    pub entries: Vec<TurnFileUndoEntry>,
}

#[derive(Clone)]
pub struct TurnUndoStore
{
    root_dir: PathBuf,
}

impl TurnUndoStore
{
    pub fn new(root_dir: impl Into<PathBuf>) -> Self
    {
        Self { root_dir: root_dir.into() }
    }

    pub fn capture_pre_turn(&self, cwd: &Path) -> Option<PreTurnSnapshot>
    {
        let repo_root = resolve_git_toplevel(cwd)?;
        let dirty_entries = list_porcelain_entries(&repo_root)?;
        let mut pre_dirty = BTreeMap::new();
        let mut total_bytes = 0u64;

        // Record EVERY pre-existing dirty/untracked path without truncation so repositories with
        // hundreds or thousands of pre-existing uncommitted files never leak into this turn's FileDiff.
        for (rel, _untracked) in dirty_entries {
            if !is_safe_rel_path(&rel) || verify_no_symlink_components(&repo_root, &rel).is_err() {
                continue;
            }
            let full = repo_root.join(&rel);
            match std::fs::symlink_metadata(&full) {
                Ok(meta) if meta.file_type().is_file() => {
                    let size = meta.len();
                    let mtime = file_mtime_ns(&meta);
                    if size <= MAX_SNAPSHOT_FILE_BYTES {
                        match std::fs::read(&full) {
                            Ok(bytes) => {
                                let hash = sha256_hex(&bytes);
                                let keep_bytes = if total_bytes.saturating_add(bytes.len() as u64) <= MAX_SNAPSHOT_TOTAL_BYTES {
                                    total_bytes = total_bytes.saturating_add(bytes.len() as u64);
                                    Some(bytes)
                                } else {
                                    None
                                };
                                pre_dirty.insert(
                                    rel,
                                    PreTurnFileState {
                                        existed: true,
                                        size_bytes: Some(size),
                                        mtime_ns: mtime,
                                        sha256: Some(hash),
                                        bytes: keep_bytes,
                                    },
                                );
                            }
                            Err(_) => {
                                pre_dirty.insert(
                                    rel,
                                    PreTurnFileState {
                                        existed: true,
                                        size_bytes: Some(size),
                                        mtime_ns: mtime,
                                        sha256: None,
                                        bytes: None,
                                    },
                                );
                            }
                        }
                    } else {
                        pre_dirty.insert(
                            rel,
                            PreTurnFileState {
                                existed: true,
                                size_bytes: Some(size),
                                mtime_ns: mtime,
                                sha256: None,
                                bytes: None,
                            },
                        );
                    }
                }
                Err(_) => {
                    // File was already deleted before the turn started.
                    pre_dirty.insert(
                        rel,
                        PreTurnFileState {
                            existed: false,
                            size_bytes: None,
                            mtime_ns: None,
                            sha256: None,
                            bytes: None,
                        },
                    );
                }
                Ok(_) => {
                    // Submodule directory or special entry already dirty before turn started.
                    pre_dirty.insert(
                        rel,
                        PreTurnFileState {
                            existed: true,
                            size_bytes: None,
                            mtime_ns: None,
                            sha256: None,
                            bytes: None,
                        },
                    );
                }
            }
        }

        Some(PreTurnSnapshot {
            repo_root,
            cwd: cwd.to_path_buf(),
            pre_dirty,
        })
    }

    /// Compares current working tree against `pre`, persists a `TurnUndoRecord` if any files
    /// changed during this turn, and returns `CanonicalTimelineItem::FileDiff` items for the turn.
    pub fn finalize_turn(&self, thread_id: &str, turn_id: &str, pre: &PreTurnSnapshot) -> Vec<CanonicalTimelineItem>
    {
        let Some(post_dirty) = list_porcelain_entries(&pre.repo_root) else {
            return Vec::new();
        };
        let mut untracked_set: BTreeSet<String> = BTreeSet::new();
        let mut candidate_paths: BTreeSet<String> = BTreeSet::new();
        for (rel, is_untracked) in post_dirty {
            if is_untracked {
                untracked_set.insert(rel.clone());
            }
            candidate_paths.insert(rel);
        }
        for rel in pre.pre_dirty.keys() {
            candidate_paths.insert(rel.clone());
        }

        let head_exists = git_head_exists(&pre.repo_root);
        let mut undo_entries = Vec::new();
        let mut diff_items = Vec::new();
        let mut total_saved = 0u64;

        for rel in candidate_paths {
            if diff_items.len() >= MAX_SNAPSHOT_FILES {
                break;
            }
            if !is_safe_rel_path(&rel) || verify_no_symlink_components(&pre.repo_root, &rel).is_err() {
                continue;
            }
            let full = pre.repo_root.join(&rel);
            let (after_bytes, after_size, after_mtime): (Option<Vec<u8>>, Option<u64>, Option<i128>) = match std::fs::symlink_metadata(&full) {
                Ok(meta) if meta.file_type().is_file() && meta.len() <= MAX_SNAPSHOT_FILE_BYTES => (std::fs::read(&full).ok(), Some(meta.len()), file_mtime_ns(&meta)),
                Ok(_) => continue, // symlink / dir / too large
                Err(_) => (None, None, None),
            };
            let after_hash = after_bytes.as_deref().map(sha256_hex);

            let (before_existed, before_bytes, can_undo): (bool, Option<Vec<u8>>, bool) = if let Some(pre_st) = pre.pre_dirty.get(&rel) {
                if pre_st.existed == after_bytes.is_some() {
                    if pre_st.sha256.is_some() && pre_st.sha256 == after_hash {
                        // Content hash identical to pre-turn state -> untouched during this turn.
                        continue;
                    }
                    if pre_st.sha256.is_none() && pre_st.size_bytes == after_size && pre_st.mtime_ns == after_mtime {
                        // Oversized/unreadable pre-dirty entry unchanged during this turn.
                        continue;
                    }
                }
                if pre_st.existed && pre_st.bytes.is_none() {
                    if pre_st.sha256.is_none() {
                        // Oversized (>1 MiB) or non-file pre-dirty entry: skip rather than misclassify as newly created.
                        continue;
                    }
                    // Pre-dirty file exceeded the 8 MiB raw undo buffer, yet its hash genuinely changed this turn.
                    // Diff against HEAD if tracked (or /dev/null if untracked) without recording an incomplete undo payload.
                    let fallback_before = if !untracked_set.contains(&rel) && head_exists {
                        match git_read_head_file(&pre.repo_root, &rel) {
                            HeadFileState::Present(b) => Some(b),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    (fallback_before.is_some(), fallback_before, false)
                } else {
                    (pre_st.existed, pre_st.bytes.clone(), true)
                }
            } else if untracked_set.contains(&rel) || !head_exists {
                // Newly created untracked file (or repo has no HEAD commit yet) — avoid spawning `git show`.
                (false, None, true)
            } else {
                // File was clean in HEAD before this turn; distinguish TooLarge/Error from Missing (`P0-1`).
                match git_read_head_file(&pre.repo_root, &rel) {
                    HeadFileState::Present(head_bytes) => (true, Some(head_bytes), true),
                    HeadFileState::Missing => (false, None, true),
                    HeadFileState::TooLarge | HeadFileState::Error => continue,
                }
            };

            let before_hash = before_bytes.as_deref().map(sha256_hex);
            if before_existed == after_bytes.is_some() && before_hash == after_hash {
                // File did NOT change during this turn.
                continue;
            }

            let (patch_unified, additions, deletions) = build_per_turn_unified_patch(&rel, before_bytes.as_deref(), after_bytes.as_deref());

            if can_undo {
                let before_b64 = before_bytes.as_ref().and_then(|b| {
                    if total_saved.saturating_add(b.len() as u64) <= MAX_SNAPSHOT_TOTAL_BYTES {
                        total_saved = total_saved.saturating_add(b.len() as u64);
                        Some(base64::engine::general_purpose::STANDARD.encode(b))
                    } else {
                        None
                    }
                });
                if (!before_existed || before_b64.is_some()) && undo_entries.len() < MAX_SNAPSHOT_FILES {
                    undo_entries.push(TurnFileUndoEntry {
                        rel_path: rel.clone(),
                        before_existed,
                        before_b64,
                    });
                }
            }

            diff_items.push(CanonicalTimelineItem::FileDiff {
                id: format!("fdiff-{turn_id}-{}", sha256_hex(rel.as_bytes()).chars().take(10).collect::<String>()),
                path: rel,
                patch_unified,
                additions,
                deletions,
            });
        }

        if !undo_entries.is_empty() {
            let record = TurnUndoRecord {
                thread_id: thread_id.to_owned(),
                turn_id: turn_id.to_owned(),
                repo_root: pre.repo_root.to_string_lossy().into_owned(),
                entries: undo_entries,
            };
            let _ = self.save_record(&record);
        }

        diff_items
    }

    pub fn undo_turn(&self, thread_id: &str, turn_id: &str, expected_cwd: Option<&Path>) -> Result<(Vec<String>, Vec<String>), RpcError>
    {
        let path = self.record_path(thread_id, turn_id)?;
        let raw = std::fs::read_to_string(&path).map_err(|_| RpcError::new(RpcErrorCode::NotFound, "no undo snapshot is available for this turn"))?;
        let record: TurnUndoRecord = serde_json::from_str(&raw).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("corrupt undo record: {e}")))?;

        let repo_root =
            crate::storage::canonicalize_clean(Path::new(&record.repo_root)).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("repository root unavailable: {e}")))?;
        if let Some(cwd) = expected_cwd {
            let expected_root = resolve_git_toplevel(cwd).ok_or_else(|| RpcError::new(RpcErrorCode::Unauthorized, "thread workspace is not a valid git repository"))?;
            if expected_root != repo_root {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, "undo snapshot belongs to a different repository"));
            }
        }
        let mut restored = Vec::new();
        let mut removed = Vec::new();

        for entry in &record.entries {
            if !is_safe_rel_path(&entry.rel_path) {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("unsafe path in undo record: {}", entry.rel_path)));
            }
            verify_no_symlink_components(&repo_root, &entry.rel_path)?;
            let target = repo_root.join(&entry.rel_path);

            if entry.before_existed {
                let Some(b64) = &entry.before_b64 else {
                    continue;
                };
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("invalid undo payload: {e}")))?;
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
                    verify_no_symlink_components(&repo_root, &entry.rel_path)?;
                }
                if let Ok(meta) = std::fs::symlink_metadata(&target) {
                    if meta.file_type().is_symlink() {
                        return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("refusing to overwrite symlink {}", entry.rel_path)));
                    }
                }
                std::fs::write(&target, bytes).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed restoring {}: {e}", entry.rel_path)))?;
                restored.push(entry.rel_path.clone());
            } else if let Ok(meta) = std::fs::symlink_metadata(&target) {
                if meta.file_type().is_file() {
                    std::fs::remove_file(&target).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed removing {}: {e}", entry.rel_path)))?;
                    removed.push(entry.rel_path.clone());
                }
            }
        }

        let _ = std::fs::remove_file(&path);
        Ok((restored, removed))
    }

    fn save_record(&self, record: &TurnUndoRecord) -> std::io::Result<()>
    {
        let Ok(path) = self.record_path(&record.thread_id, &record.turn_id) else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec(record).map_err(std::io::Error::other)?;
        std::fs::write(path, bytes)
    }

    fn record_path(&self, thread_id: &str, turn_id: &str) -> Result<PathBuf, RpcError>
    {
        let tid = sanitize_id_segment(thread_id)?;
        let turn = sanitize_id_segment(turn_id)?;
        Ok(self.root_dir.join(tid).join(format!("{turn}.json")))
    }
}
