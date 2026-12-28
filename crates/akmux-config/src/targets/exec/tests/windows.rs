use super::super::version::extract_version_from_output;
#[cfg(unix)]
use super::super::windows::resolve_reparse_components;
use super::super::windows::{find_in_path_env, is_windows_absolute, parse_scoop_shim, resolve_scoop_shim, strip_windows_device_prefix};
use super::{sample_windows_native_target, ScriptedRunner};
#[cfg(unix)]
use crate::core::command::CommandError;
use crate::core::command::CommandOutput;
use crate::targets::exec::TargetExecutor;
use std::sync::Arc;

#[test]
fn parses_scoop_shim_variants()
{
    let quoted = "path = \"C:\\Users\\Alice Smith\\scoop\\apps\\codex\\current\\codex.exe\"\n";
    assert_eq!(
        parse_scoop_shim(quoted),
        Some((r"C:\Users\Alice Smith\scoop\apps\codex\current\codex.exe".to_owned(), Vec::new()))
    );

    let unquoted = "path = C:\\scoop\\apps\\claude\\current\\claude.exe\n";
    assert_eq!(parse_scoop_shim(unquoted), Some((r"C:\scoop\apps\claude\current\claude.exe".to_owned(), Vec::new())));

    let node_with_args = "\u{feff}path = C:\\scoop\\apps\\nodejs\\current\\node.exe\nargs = \"C:\\scoop\\apps\\tool\\cli.js\" --flag \"a \\\"b\\\" c\"\n";
    assert_eq!(
        parse_scoop_shim(node_with_args),
        Some((
            r"C:\scoop\apps\nodejs\current\node.exe".to_owned(),
            vec![r"C:\scoop\apps\tool\cli.js".to_owned(), "--flag".to_owned(), "a \"b\" c".to_owned(),]
        ))
    );
}

#[test]
fn version_of_resolves_scoop_shim_before_fallback()
{
    let dir = tempfile::tempdir().unwrap();
    let exe_path = dir.path().join("codex.exe");
    let shim_path = dir.path().join("codex.shim");
    let real_bin = dir.path().join("apps").join("codex").join("real-codex.exe");
    std::fs::write(&exe_path, b"").unwrap();
    std::fs::write(&shim_path, format!("path = {}\nargs = --shim-flag\n", real_bin.display())).unwrap();

    let runner = Arc::new(ScriptedRunner::default());
    runner.push_ok("codex-cli 0.172.0\n", "");

    let target = sample_windows_native_target();
    let executor = TargetExecutor::with_runner(&target, runner.clone());
    let version = executor.version_of(&exe_path.to_string_lossy());

    assert_eq!(version.as_deref(), Some("0.172.0"));
    let calls = runner.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, real_bin.to_string_lossy());
    assert_eq!(calls[0].args, vec!["--shim-flag", "--version"]);
}

#[test]
fn version_of_windows_falls_back_to_cmd_and_reads_stderr_ansi_and_utf16()
{
    let runner = Arc::new(ScriptedRunner::default());
    runner.push_fail();
    runner.push_ok("", "\x1b[32m2.1.332 (Claude Code)\x1b[0m\n");

    let target = sample_windows_native_target();
    let executor = TargetExecutor::with_runner(&target, runner.clone());
    assert_eq!(executor.version_of(r"C:\missing\claude.exe").as_deref(), Some("2.1.332"));

    let calls = runner.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].program, r"C:\missing\claude.exe");
    assert_eq!(calls[1].program, "cmd.exe");
    assert_eq!(calls[1].args, vec!["/D", "/C", r"C:\missing\claude.exe", "--version"]);

    let mut utf16 = vec![0xff, 0xfe];
    for unit in "codex-cli 0.172.0\r\n".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let utf16_out = CommandOutput {
        status: Some(0),
        stdout: String::new(),
        stdout_bytes: utf16,
        stderr: String::new(),
        stderr_bytes: Vec::new(),
        truncated: false,
    };
    assert_eq!(extract_version_from_output(&utf16_out).as_deref(), Some("0.172.0"));
}

#[test]
fn version_of_windows_does_not_fallback_to_cmd_for_ps1()
{
    let runner = Arc::new(ScriptedRunner::default());
    runner.push_fail();

    let target = sample_windows_native_target();
    let executor = TargetExecutor::with_runner(&target, runner.clone());
    assert_eq!(executor.version_of(r"C:\Users\alice\scoop\shims\codex.ps1"), None);

    let calls = runner.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "powershell.exe");
}

#[test]
fn find_in_path_env_prefers_executable_extensions_with_unicode_paths()
{
    let dir = tempfile::tempdir().unwrap();
    let unicode_dir = dir.path().join("用户目录");
    std::fs::create_dir_all(&unicode_dir).unwrap();
    let ps1 = unicode_dir.join("codex.ps1");
    let cmd = unicode_dir.join("codex.cmd");
    std::fs::write(&ps1, b"").unwrap();
    std::fs::write(&cmd, b"").unwrap();

    let path_var = std::env::join_paths([&unicode_dir]).unwrap();
    let pathext_var = std::ffi::OsString::from(".PS1;.CMD;.EXE");
    let found = find_in_path_env("codex", Some(&path_var), Some(&pathext_var));
    assert_eq!(found, Some(cmd.to_string_lossy().into_owned()));

    std::fs::remove_file(&cmd).unwrap();
    let fallback = find_in_path_env("codex", Some(&path_var), Some(&pathext_var));
    assert_eq!(fallback, Some(ps1.to_string_lossy().into_owned()));
}

#[test]
fn is_windows_absolute_recognizes_drive_unc_and_relative()
{
    assert!(is_windows_absolute(r"C:\Users\alice\codex.exe"));
    assert!(is_windows_absolute("D:/tools/claude.exe"));
    assert!(is_windows_absolute(r"\\server\share\tool.exe"));
    assert!(!is_windows_absolute(r"apps\codex\codex.exe"));
    assert!(!is_windows_absolute("relative/tool.exe"));
}

#[test]
fn resolve_scoop_shim_decodes_utf16le_with_bom()
{
    let dir = tempfile::tempdir().unwrap();
    let exe_path = dir.path().join("claude.exe");
    let shim_path = dir.path().join("claude.shim");
    std::fs::write(&exe_path, b"").unwrap();
    let content = "path = \"C:\\Users\\alice\\scoop\\apps\\claude-code\\current\\claude.exe\"\r\nargs = --test\r\n";
    let mut bytes = vec![0xff, 0xfe];
    for unit in content.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&shim_path, bytes).unwrap();

    assert_eq!(
        resolve_scoop_shim(&exe_path.to_string_lossy()),
        Some((r"C:\Users\alice\scoop\apps\claude-code\current\claude.exe".to_owned(), vec!["--test".to_owned()]))
    );
}

#[test]
fn strip_windows_device_prefix_handles_drive_unc_and_volume_paths()
{
    assert_eq!(strip_windows_device_prefix(r"\\?\C:\Users\alice\codex.exe"), r"C:\Users\alice\codex.exe");
    assert_eq!(strip_windows_device_prefix(r"\??\D:/tools/claude.exe"), "D:/tools/claude.exe");
    assert_eq!(strip_windows_device_prefix(r"\\?\UNC\server\share\tool.exe"), r"\\server\share\tool.exe");
    assert_eq!(strip_windows_device_prefix(r"\??\unc\server\share\tool.exe"), r"\\server\share\tool.exe");
    assert_eq!(
        strip_windows_device_prefix(r"\\?\Volume{12345678-1234-1234-1234-1234567890ab}\tool.exe"),
        r"\\?\Volume{12345678-1234-1234-1234-1234567890ab}\tool.exe"
    );
    assert_eq!(strip_windows_device_prefix(r"C:\Users\alice\codex.exe"), r"C:\Users\alice\codex.exe");
}

#[cfg(unix)]
#[test]
fn resolve_reparse_components_handles_nested_relative_and_cyclic_links()
{
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();

    let real_bin = root.join("apps").join("codex").join("0.174.0").join("bin");
    std::fs::create_dir_all(&real_bin).unwrap();
    let real_exe = real_bin.join("codex.exe");
    std::fs::write(&real_exe, b"").unwrap();

    let current_link = root.join("apps").join("codex").join("current");
    symlink("0.174.0", &current_link).unwrap();

    let via_current = current_link.join("bin").join("codex.exe");
    assert_eq!(resolve_reparse_components(&via_current), Some(real_exe.clone()));

    // Relative link with `..` + nested symlink
    let alias_dir = root.join("aliases");
    std::fs::create_dir_all(&alias_dir).unwrap();
    let rel_link = alias_dir.join("codex_home");
    symlink("../apps/codex/current", &rel_link).unwrap();
    assert_eq!(resolve_reparse_components(&rel_link.join("bin").join("codex.exe")), Some(real_exe));

    // Non-link path returns None
    let plain_file = root.join("plain.exe");
    std::fs::write(&plain_file, b"").unwrap();
    assert_eq!(resolve_reparse_components(&plain_file), None);

    // Symlink cycle terminates cleanly without hanging
    let loop_a = root.join("loop_a");
    let loop_b = root.join("loop_b");
    symlink(&loop_b, &loop_a).unwrap();
    symlink(&loop_a, &loop_b).unwrap();
    assert_eq!(resolve_reparse_components(&loop_a.join("file")), None);
}

#[cfg(unix)]
#[test]
fn probe_version_windows_falls_back_to_reparse_resolved_shim_and_direct_paths()
{
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();

    let real_bin = root.join("apps").join("codex").join("0.174.0").join("bin");
    std::fs::create_dir_all(&real_bin).unwrap();
    let real_exe = real_bin.join("codex.exe");
    let real_cli_js = real_bin.join("cli.js");
    std::fs::write(&real_exe, b"").unwrap();
    std::fs::write(&real_cli_js, b"").unwrap();

    let current_link = root.join("apps").join("codex").join("current");
    symlink("0.174.0", &current_link).unwrap();

    let shims_dir = root.join("shims");
    std::fs::create_dir_all(&shims_dir).unwrap();
    let shim_exe = shims_dir.join("codex.exe");
    let shim_file = shims_dir.join("codex.shim");
    let target_via_current = current_link.join("bin").join("codex.exe");
    let arg_via_current = current_link.join("bin").join("cli.js");
    std::fs::write(&shim_exe, b"").unwrap();
    std::fs::write(
        &shim_file,
        format!("path = \"{}\"\nargs = \"{}\" --flag\n", target_via_current.display(), arg_via_current.display()),
    )
    .unwrap();

    let runner = Arc::new(ScriptedRunner::default());
    runner.responses.lock().unwrap().push_back(Err(CommandError::Io {
        stage: target_via_current.to_string_lossy().into_owned(),
        message: "无法遍历该路径，因为它包含不受信任的装入点。 (os error 448)".to_owned(),
    }));
    runner.push_ok("codex-cli 0.174.0\n", "");

    let target = sample_windows_native_target();
    let executor = TargetExecutor::with_runner(&target, runner.clone());
    let probed = executor.probe_version(&shim_exe.to_string_lossy());
    assert_eq!(probed.version.as_deref(), Some("0.174.0"));
    assert!(probed.notes.is_empty());

    let calls = runner.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].program, target_via_current.to_string_lossy());
    assert_eq!(calls[1].program, real_exe.to_string_lossy());
    assert_eq!(calls[1].args, vec![real_cli_js.to_string_lossy().into_owned(), "--flag".to_owned(), "--version".to_owned()]);
    drop(calls);

    // Direct symlinked executable fallback (`direct` fails with Io error -> `direct-resolved` succeeds)
    let direct_link = root.join("direct-codex.exe");
    symlink(&target_via_current, &direct_link).unwrap();
    let runner2 = Arc::new(ScriptedRunner::default());
    runner2.responses.lock().unwrap().push_back(Err(CommandError::Io {
        stage: direct_link.to_string_lossy().into_owned(),
        message: "os error 448".to_owned(),
    }));
    runner2.push_ok("codex-cli 0.174.0\n", "");

    let executor2 = TargetExecutor::with_runner(&target, runner2.clone());
    let probed2 = executor2.probe_version(&direct_link.to_string_lossy());
    assert_eq!(probed2.version.as_deref(), Some("0.174.0"));
    assert!(probed2.notes.is_empty());

    let calls2 = runner2.calls.lock().unwrap();
    assert_eq!(calls2.len(), 2);
    assert_eq!(calls2[0].program, direct_link.to_string_lossy());
    assert_eq!(calls2[1].program, real_exe.to_string_lossy());
    assert_eq!(calls2[1].args, vec!["--version"]);
}
