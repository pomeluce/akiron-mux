use std::path::Path;
use std::time::Duration;

use akmux_protocol::Project;

use super::git_ops::run_git;
use super::{GitWorktreeManager, WorktreeError};
use crate::storage::{normalize_path, now_rfc3339};

fn init_temp_git_repo() -> (tempfile::TempDir, Project)
{
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]).unwrap();
    run_git(&repo, &["config", "user.email", "test@akmux.dev"]).unwrap();
    run_git(&repo, &["config", "user.name", "AkironMux Test"]).unwrap();
    run_git(&repo, &["config", "core.autocrlf", "false"]).unwrap();
    std::fs::write(repo.join("README.md"), "# Demo\nLine 2\n").unwrap();
    run_git(&repo, &["add", "."]).unwrap();
    run_git(&repo, &["commit", "-m", "initial commit"]).unwrap();

    let now = now_rfc3339();
    let proj = Project {
        id: "proj-demo".into(),
        name: "repo".into(),
        root_path: normalize_path(&repo.to_string_lossy()),
        alias: None,
        pinned: false,
        default_branch: Some("main".into()),
        current_branch: Some("main".into()),
        is_dirty: false,
        setup_hook: None,
        created_at: now.clone(),
        updated_at: now,
    };
    (dir, proj)
}

#[test]
fn worktree_lifecycle_parallel_edits_hook_timeout_handoff_commit_merge_and_discard()
{
    let (dir, mut proj) = init_temp_git_repo();
    let mgr = GitWorktreeManager::new(dir.path().join("worktrees"));

    // 1. Setup hook receives AKMUX_PORT AND prints >100 KiB to stdout without deadlocking!
    #[cfg(windows)]
    {
        proj.setup_hook = Some("(for /L %i in (1,1,2000) do @echo xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx) && >.akmux_port echo %AKMUX_PORT%".into());
    }
    #[cfg(not(windows))]
    {
        proj.setup_hook = Some("head -c 100000 /dev/zero | tr '\\0' 'x'; printf '%s' \"$AKMUX_PORT\" > .akmux_port".into());
    }
    let wt1 = mgr.create_worktree(&proj, Some("feat/alpha"), &[]).unwrap();
    let port1 = wt1.allocated_port.unwrap();
    assert_eq!(std::fs::read_to_string(Path::new(&wt1.path).join(".akmux_port")).unwrap().trim(), port1.to_string());
    std::fs::remove_file(Path::new(&wt1.path).join(".akmux_port")).unwrap();

    // 2. Parallel second worktree gets a distinct port even without passing existing slice (in-process reservation!)
    proj.setup_hook = None;
    let wt2 = mgr.create_worktree(&proj, Some("feat/beta"), &[]).unwrap();
    assert_ne!(wt1.allocated_port, wt2.allocated_port);

    std::fs::write(Path::new(&wt1.path).join("alpha.txt"), "hello alpha\n").unwrap();
    std::fs::write(Path::new(&wt2.path).join("beta.txt"), "hello beta\n").unwrap();
    assert!(!Path::new(&wt1.path).join("beta.txt").exists());
    assert!(!Path::new(&wt2.path).join("alpha.txt").exists());

    // 3. Diff summary includes untracked files in nested dirs; dirty worktree refuses non-force remove
    std::fs::create_dir_all(Path::new(&wt1.path).join("nested")).unwrap();
    std::fs::write(Path::new(&wt1.path).join("nested/sub.txt"), "nested\n").unwrap();
    let diff1 = mgr.git_diff(Path::new(&wt1.path)).unwrap();
    assert_eq!(diff1.files_changed, 2);
    assert!(diff1.patch_unified.contains("nested/sub.txt"));
    assert!(matches!(mgr.remove_worktree(&proj, &wt1, false), Err(WorktreeError::DirtyWorktree)));

    // 4. Commit in wt1 and merge cleanly into main
    mgr.git_commit(Path::new(&wt1.path), "feat: add alpha").unwrap();
    mgr.merge_worktree(&proj, &wt1).unwrap();
    assert_eq!(std::fs::read_to_string(Path::new(&proj.root_path).join("alpha.txt")).unwrap(), "hello alpha\n");

    // 5. Single-file discard & stage reject .git (case-insensitive), pathspec magic, non-git dir, symlink escape, and handle staged-only files!
    assert!(mgr.git_discard_file(Path::new(&proj.root_path), ".git/HEAD").is_err());
    assert!(mgr.git_discard_file(Path::new(&proj.root_path), ".GIT/config").is_err());
    assert!(mgr.git_discard_file(Path::new(&proj.root_path), ":(glob)*").is_err());
    assert!(mgr.git_stage_file(Path::new(&proj.root_path), ":(glob)*").is_err());
    assert!(mgr.git_discard_file(Path::new(&proj.root_path), "../escape").is_err());
    assert!(mgr.git_discard_file(dir.path(), "outside.txt").is_err());

    std::fs::write(Path::new(&proj.root_path).join("staged_new.txt"), "temp\n").unwrap();
    run_git(Path::new(&proj.root_path), &["add", "staged_new.txt"]).unwrap();
    mgr.git_discard_file(Path::new(&proj.root_path), "staged_new.txt").unwrap();
    assert!(!Path::new(&proj.root_path).join("staged_new.txt").exists());

    // 6. Handoff Local -> Worktree moves BOTH tracked and untracked files cleanly
    std::fs::write(Path::new(&proj.root_path).join("README.md"), "# Demo\nLine 2\nLocal Edit\n").unwrap();
    std::fs::write(Path::new(&proj.root_path).join("brand_new.txt"), "untracked payload\n").unwrap();
    let wt_handoff = mgr.handoff_local_to_worktree(&proj, Some("feat/handoff"), &[wt1.clone(), wt2.clone()]).unwrap();
    assert!(!Path::new(&proj.root_path).join("brand_new.txt").exists());
    assert_eq!(std::fs::read_to_string(Path::new(&wt_handoff.path).join("brand_new.txt")).unwrap(), "untracked payload\n");

    // 7. Handoff Worktree -> Local brings tracked + untracked changes back
    mgr.handoff_worktree_to_local(&proj, &wt_handoff).unwrap();
    assert!(Path::new(&proj.root_path).join("brand_new.txt").exists());
    mgr.git_discard_file(Path::new(&proj.root_path), "README.md").unwrap();
    mgr.git_discard_file(Path::new(&proj.root_path), "brand_new.txt").unwrap();

    // 8. Setup hook timeout kills process group cleanly and rolls back
    let fast_mgr = GitWorktreeManager::new(dir.path().join("worktrees")).with_setup_hook_timeout(Duration::from_millis(80));
    #[cfg(windows)]
    {
        proj.setup_hook = Some("ping -n 6 127.0.0.1 >nul".into());
    }
    #[cfg(not(windows))]
    {
        proj.setup_hook = Some("sleep 5".into());
    }
    let err = fast_mgr.create_worktree(&proj, Some("feat/timeout"), &[]).unwrap_err();
    assert!(matches!(err, WorktreeError::SetupHookTimeout(_)));

    // 9. Force remove dirty wt2 cleans up
    mgr.remove_worktree(&proj, &wt2, true).unwrap();
    assert!(!Path::new(&wt2.path).exists());
}

#[test]
fn merge_conflict_aborts_cleanly_without_leaving_main_repo_broken()
{
    let (dir, proj) = init_temp_git_repo();
    let mgr = GitWorktreeManager::new(dir.path().join("worktrees"));
    let wt = mgr.create_worktree(&proj, Some("feat/conflict"), &[]).unwrap();

    std::fs::write(Path::new(&proj.root_path).join("README.md"), "# Main change\n").unwrap();
    mgr.git_commit(Path::new(&proj.root_path), "main edit").unwrap();

    std::fs::write(Path::new(&wt.path).join("README.md"), "# Worktree change\n").unwrap();
    mgr.git_commit(Path::new(&wt.path), "wt edit").unwrap();

    let err = mgr.merge_worktree(&proj, &wt).unwrap_err();
    assert!(matches!(err, WorktreeError::MergeConflict { .. }));
    assert!(!mgr.is_dirty(Path::new(&proj.root_path)).unwrap());
}

#[test]
fn scoped_git_diff_and_stage_unstage_roundtrip_cleanly()
{
    let (_dir, proj) = init_temp_git_repo();
    let mgr = GitWorktreeManager::new(Path::new(&proj.root_path).join(".wt"));
    let root = Path::new(&proj.root_path);

    std::fs::write(root.join("README.md"), "# Demo\nEdited\n").unwrap();
    std::fs::write(root.join("extra.txt"), "new line\n").unwrap();

    let uncomm = mgr.git_diff_scoped(root, akmux_protocol::GitDiffScope::Uncommitted).unwrap();
    assert_eq!(uncomm.files_changed, 2);
    assert!(uncomm.files.iter().all(|f| !f.staged));

    mgr.git_stage_file(root, "README.md").unwrap();
    let staged = mgr.git_diff_scoped(root, akmux_protocol::GitDiffScope::Staged).unwrap();
    assert_eq!(staged.files_changed, 1);
    assert_eq!(staged.files[0].path, "README.md");
    assert!(staged.files[0].staged);

    mgr.git_unstage_file(root, "README.md").unwrap();
    let staged_after = mgr.git_diff_scoped(root, akmux_protocol::GitDiffScope::Staged).unwrap();
    assert_eq!(staged_after.files_changed, 0);

    mgr.git_stage_all(root).unwrap();
    let all_staged = mgr.git_diff_scoped(root, akmux_protocol::GitDiffScope::Staged).unwrap();
    assert_eq!(all_staged.files_changed, 2);

    // Unstaged scope excludes staged changes and includes unstaged working tree edits
    std::fs::write(root.join("README.md"), "# Demo\nEdited\nUnstaged line\n").unwrap();
    let unstaged = mgr.git_diff_scoped(root, akmux_protocol::GitDiffScope::Unstaged).unwrap();
    assert_eq!(unstaged.files_changed, 1);
    assert_eq!(unstaged.files[0].path, "README.md");

    // Commit and verify git_list_commits + Committed { sha } scope (`#20`)
    mgr.git_stage_all(root).unwrap();
    mgr.git_commit(root, "feat: add extra file").unwrap();
    let commits = mgr.git_list_commits(root, 10).unwrap();
    assert!(commits.len() >= 2);
    assert_eq!(commits[0].subject, "feat: add extra file");
    let commit_diff = mgr.git_diff_scoped(root, akmux_protocol::GitDiffScope::Committed { sha: commits[0].sha.clone() }).unwrap();
    assert!(commit_diff.files.iter().any(|f| f.path == "extra.txt"));
    assert!(mgr.git_diff_scoped(root, akmux_protocol::GitDiffScope::Committed { sha: "--bad-flag".into() },).is_err());
}
