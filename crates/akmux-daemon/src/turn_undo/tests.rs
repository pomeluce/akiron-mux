use std::path::Path;
use std::process::Command;

use akmux_protocol::CanonicalTimelineItem;

use super::git_helpers::{build_per_turn_unified_patch, infer_diff_status_from_patch, normalize_stored_file_patch, sanitize_id_segment, synthesize_working_tree_file_patch};
use super::{TurnUndoStore, MAX_SNAPSHOT_FILE_BYTES};

fn git(dir: &Path, args: &[&str])
{
    let st = Command::new("git").args(args).current_dir(dir).status().unwrap();
    assert!(st.success(), "git {args:?} failed");
}

#[test]
fn turn_undo_preserves_pre_turn_uncommitted_edits_and_reverts_only_turn_changes()
{
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@akmux.dev"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    std::fs::write(repo.join("app.rs"), "fn main() {\n    println!(\"v1\");\n}\n").unwrap();
    std::fs::write(repo.join("keep.rs"), "pub const X: i32 = 1;\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "init"]);

    // User makes pre-turn uncommitted edits to BOTH app.rs and keep.rs
    std::fs::write(repo.join("app.rs"), "fn main() {\n    println!(\"user-edit\");\n}\n").unwrap();
    std::fs::write(repo.join("keep.rs"), "pub const X: i32 = 42;\n").unwrap();

    let store = TurnUndoStore::new(tmp.path().join("undo"));
    let pre = store.capture_pre_turn(&repo).unwrap();

    // Now the agent modifies app.rs AND creates a brand new file agent_new.rs (does NOT touch keep.rs)
    std::fs::write(repo.join("app.rs"), "fn main() {\n    println!(\"user-edit\");\n    println!(\"agent-added\");\n}\n").unwrap();
    std::fs::write(repo.join("agent_new.rs"), "pub fn helper() {}\n").unwrap();

    let diffs = store.finalize_turn("thr-1", "turn-1", &pre);
    // keep.rs MUST NOT appear in turn diffs!
    assert_eq!(diffs.len(), 2);
    let paths: Vec<&str> = diffs
        .iter()
        .filter_map(|d| match d {
            CanonicalTimelineItem::FileDiff { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    assert!(paths.contains(&"app.rs"));
    assert!(paths.contains(&"agent_new.rs"));
    assert!(!paths.contains(&"keep.rs"));

    // Undo the turn: app.rs reverts to user's pre-turn edit (NOT HEAD), agent_new.rs is removed, keep.rs untouched!
    let (restored, removed) = store.undo_turn("thr-1", "turn-1", Some(&repo)).unwrap();
    assert_eq!(restored, vec!["app.rs".to_owned()]);
    assert_eq!(removed, vec!["agent_new.rs".to_owned()]);
    assert_eq!(std::fs::read_to_string(repo.join("app.rs")).unwrap(), "fn main() {\n    println!(\"user-edit\");\n}\n");
    assert!(!repo.join("agent_new.rs").exists());
    assert_eq!(std::fs::read_to_string(repo.join("keep.rs")).unwrap(), "pub const X: i32 = 42;\n");
}

#[test]
fn turn_undo_never_deletes_preexisting_large_tracked_file_and_rejects_unsafe_ids()
{
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@akmux.dev"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    // Commit a pre-existing > 1 MiB tracked file AND a small file
    let big = vec![b'A'; (MAX_SNAPSHOT_FILE_BYTES as usize) + 64];
    std::fs::write(repo.join("large.bin"), &big).unwrap();
    std::fs::write(repo.join("small.txt"), "hello\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "init"]);

    let store = TurnUndoStore::new(tmp.path().join("undo"));
    let pre = store.capture_pre_turn(&repo).unwrap();

    // Turn shrinks large.bin under 1 MiB AND edits small.txt
    std::fs::write(repo.join("large.bin"), "shrunk\n").unwrap();
    std::fs::write(repo.join("small.txt"), "hello world\n").unwrap();

    let diffs = store.finalize_turn("thr-big", "turn-big", &pre);
    // large.bin MUST be skipped (not classified as newly created!), while small.txt is tracked.
    assert_eq!(diffs.len(), 1);
    let (restored, removed) = store.undo_turn("thr-big", "turn-big", Some(&repo)).unwrap();
    assert_eq!(restored, vec!["small.txt".to_owned()]);
    assert!(removed.is_empty());
    assert!(repo.join("large.bin").exists(), "pre-existing >1MiB tracked file MUST NOT be deleted on undo");

    // Unsafe IDs with slashes must be rejected rather than silently stripped & collided (`P1-2`).
    assert!(sanitize_id_segment("a/b").is_err());
    assert!(sanitize_id_segment("..").is_err());
}

#[test]
fn turn_undo_excludes_hundreds_of_preexisting_dirty_files_and_emits_only_turn_changes()
{
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("pre")).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@akmux.dev"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    std::fs::write(repo.join("base.rs"), "pub fn base() -> i32 { 1 }\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "init"]);

    // Seed 450 pre-existing untracked files (past the old 400-file truncation limit) + 1 dirty tracked file
    for idx in 0..450 {
        std::fs::write(repo.join(format!("pre/file_{idx:03}.txt")), format!("preexisting {idx}\n")).unwrap();
    }
    std::fs::write(repo.join("base.rs"), "pub fn base() -> i32 { 2 }\n").unwrap();

    let store = TurnUndoStore::new(tmp.path().join("undo"));
    let pre = store.capture_pre_turn(&repo).unwrap();
    assert!(pre.pre_dirty.len() >= 451);

    // Agent touches ONLY two files in this turn: edits base.rs and adds a brand-new file
    std::fs::write(repo.join("base.rs"), "pub fn base() -> i32 { 3 }\n").unwrap();
    std::fs::write(repo.join("turn_created.rs"), "pub fn created_now() {}\n").unwrap();

    let diffs = store.finalize_turn("thr-many", "turn-many", &pre);
    assert_eq!(diffs.len(), 2, "must emit ONLY files modified/created in this turn");
    let mut paths: Vec<&str> = diffs
        .iter()
        .filter_map(|d| match d {
            CanonicalTimelineItem::FileDiff { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, vec!["base.rs", "turn_created.rs"]);

    // Verify newly added file patch has valid Git new-file headers & exact hunk counts
    let created_patch = diffs
        .iter()
        .find_map(|d| match d {
            CanonicalTimelineItem::FileDiff { path, patch_unified, .. } if path == "turn_created.rs" => Some(patch_unified.as_str()),
            _ => None,
        })
        .unwrap();
    assert!(created_patch.starts_with("diff --git a/turn_created.rs b/turn_created.rs\n"));
    assert!(created_patch.contains("new file mode 100644\n"));
    assert!(created_patch.contains("--- /dev/null\n+++ b/turn_created.rs\n@@ -0,0 +1,1 @@\n"));
    assert_eq!(infer_diff_status_from_patch(created_patch), "A");
}

#[test]
fn per_turn_patch_generation_and_legacy_normalization_cover_added_modified_and_deleted_files()
{
    // Large modified file (>500 lines) with 1 changed line produces compact -U3 context hunk (not truncated dump)
    let before_lines: Vec<String> = (1..=520).map(|i| format!("let v{i} = {i};")).collect();
    let mut after_lines = before_lines.clone();
    after_lines[260] = "let v261 = 9999;".into();
    let before = format!("{}\n", before_lines.join("\n"));
    let after = format!("{}\n", after_lines.join("\n"));
    let (patch, add, del) = build_per_turn_unified_patch("src/big.rs", Some(before.as_bytes()), Some(after.as_bytes()));
    assert_eq!((add, del), (1, 1));
    assert!(patch.starts_with("diff --git a/src/big.rs b/src/big.rs\n"));
    assert!(patch.lines().count() < 25, "expected compact -U3 hunk, got {} lines", patch.lines().count());
    assert_eq!(infer_diff_status_from_patch(&patch), "M");

    // Deleted file patch
    let (del_patch, d_add, d_del) = build_per_turn_unified_patch("old.txt", Some(b"a\nb\n"), None);
    assert_eq!((d_add, d_del), (0, 2));
    assert!(del_patch.contains("deleted file mode 100644\n"));
    assert!(del_patch.contains("@@ -1,2 +0,0 @@\n"));
    assert_eq!(infer_diff_status_from_patch(&del_patch), "D");

    // Legacy persisted patch missing `diff --git` and using `@@ -1,0 +1,2 @@` gets upgraded cleanly
    let legacy = "--- /dev/null\n+++ b/new.rs\n@@ -1,0 +1,2 @@\n+line1\n+line2\n";
    let norm = normalize_stored_file_patch("new.rs", legacy);
    assert!(norm.starts_with("diff --git a/new.rs b/new.rs\nnew file mode 100644\n"));
    assert!(norm.contains("@@ -0,0 +1,2 @@\n"));

    // Working-tree fallback synthesizes diff for an untracked file on disk
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    std::fs::write(repo.join("fresh.rs"), "pub fn hi() {}\n").unwrap();
    let (synth, sa, sd, st) = synthesize_working_tree_file_patch(&repo, "fresh.rs").unwrap();
    assert_eq!((sa, sd, st), (1, 0, "A"));
    assert!(synth.contains("new file mode 100644\n"));
}
