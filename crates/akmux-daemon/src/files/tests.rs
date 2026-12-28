use std::fs;

use akmux_protocol::WorkspaceFileContentKind;

use super::meta::infer_language_for_file;
use super::*;

#[test]
fn workspace_files_blocks_path_traversal_and_symlink_escape()
{
    let outer = tempfile::tempdir().unwrap();
    let ws = outer.path().join("project");
    fs::create_dir_all(ws.join("src")).unwrap();
    fs::write(ws.join("src/main.rs"), "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
    let secret_outside = outer.path().join("outside-secret.txt");
    fs::write(&secret_outside, "top-secret").unwrap();

    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret_outside, ws.join("escape.txt")).unwrap();

    let cwd = ws.to_string_lossy().to_string();
    assert!(read_workspace_file(&cwd, "../outside-secret.txt", None).is_err());
    assert!(read_workspace_file(&cwd, &secret_outside.to_string_lossy(), None).is_err());
    #[cfg(unix)]
    assert!(read_workspace_file(&cwd, "escape.txt", None).is_err());

    let preview = read_workspace_file(&cwd, "src/main.rs", None).unwrap();
    assert_eq!(preview.kind, WorkspaceFileContentKind::Text);
    assert_eq!(preview.language.as_deref(), Some("rust"));
    assert_eq!(preview.line_count, 3);

    let entries = list_workspace_dir(&cwd, None, false).unwrap();
    assert!(entries.iter().any(|e| e.name == "src" && e.is_dir));

    let hits = search_workspace_files(&cwd, "main", Some(10)).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].rel_path, "src/main.rs");
}

#[test]
fn classifies_binary_image_and_oversized_files_safely()
{
    let ws = tempfile::tempdir().unwrap();
    fs::write(ws.path().join("bin.dat"), [0u8, 1, 2, 3, 0, 255]).unwrap();
    fs::write(ws.path().join("pic.png"), [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A]).unwrap();
    fs::write(ws.path().join("huge.txt"), "a".repeat(2048)).unwrap();
    let cwd = ws.path().to_string_lossy().to_string();

    assert_eq!(read_workspace_file(&cwd, "bin.dat", None).unwrap().kind, WorkspaceFileContentKind::Binary);
    let img = read_workspace_file(&cwd, "pic.png", None).unwrap();
    assert_eq!(img.kind, WorkspaceFileContentKind::Image);
    assert_eq!(img.mime_type.as_deref(), Some("image/png"));
    assert_eq!(read_workspace_file(&cwd, "huge.txt", Some(1024)).unwrap().kind, WorkspaceFileContentKind::TooLarge);
}

#[test]
fn host_directory_browser_detects_git_repos_and_hidden_dirs_and_infers_nix_language()
{
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("alpha-repo/.git")).unwrap();
    fs::create_dir_all(root.path().join("beta-folder")).unwrap();
    fs::create_dir_all(root.path().join(".hidden-dir")).unwrap();
    fs::write(root.path().join("flake.nix"), "{ outputs = _: {}; }\n").unwrap();

    let (cur, parent, entries) = browse_host_directories(Some(root.path().to_str().unwrap()), root.path(), false).unwrap();
    assert!(!cur.is_empty());
    assert!(parent.is_some());
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().any(|e| e.name == "alpha-repo" && e.is_git_repo));
    assert!(entries.iter().any(|e| e.name == "beta-folder" && !e.is_git_repo));

    let (_, _, with_hidden) = browse_host_directories(Some(root.path().to_str().unwrap()), root.path(), true).unwrap();
    assert!(with_hidden.iter().any(|e| e.name == ".hidden-dir"));

    assert_eq!(infer_language_for_file("flake.nix", "nix").as_deref(), Some("nix"));
    assert_eq!(infer_language_for_file("Dockerfile", "").as_deref(), Some("dockerfile"));
    assert_eq!(infer_language_for_file("Makefile", "").as_deref(), Some("makefile"));
}
