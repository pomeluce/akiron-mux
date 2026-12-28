mod windows;

use std::sync::Mutex;

#[cfg(unix)]
use super::unix::UNIX_PATH_BOOTSTRAP;
use super::*;

#[test]
fn parses_versions_from_common_cli_output()
{
    assert_eq!(parse_version("codex-cli 0.52.0"), Some("0.52.0".to_owned()));
    assert_eq!(parse_version("2.15.0 (build 4)"), Some("2.15.0".to_owned()));
    assert_eq!(parse_version("no version here"), None);
}

#[test]
fn compares_versions_numerically()
{
    assert!(version_at_least("1.2.15", "1.2.15"));
    assert!(version_at_least("1.10.0", "1.2.15"));
    assert!(!version_at_least("1.2.9", "1.2.15"));
}

#[derive(Debug)]
struct RecordingRunner
{
    recorded: Mutex<Option<CommandSpec>>,
    stdout: String,
}

impl CommandRunner for RecordingRunner
{
    fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
    {
        *self.recorded.lock().unwrap() = Some(spec.clone());
        Ok(CommandOutput {
            status: Some(0),
            stdout: self.stdout.clone(),
            stdout_bytes: Vec::new(),
            stderr: String::new(),
            stderr_bytes: Vec::new(),
            truncated: false,
        })
    }
}

#[test]
fn wsl_command_runner_passes_distro_user_and_cd_args()
{
    let recorder = Arc::new(RecordingRunner {
        recorded: Mutex::new(None),
        stdout: String::new(),
    });
    let runner = WslCommandRunner {
        distribution: "Ubuntu".to_owned(),
        user: Some("alice".to_owned()),
        local: recorder.clone(),
    };
    runner.run(&CommandSpec::new("sh").args(["-c", "echo hi"]).cwd("/home/alice")).unwrap();

    let captured = recorder.recorded.lock().unwrap().clone().unwrap();
    assert_eq!(captured.program, "wsl.exe");
    assert_eq!(captured.args, vec!["-d", "Ubuntu", "-u", "alice", "--cd", "/home/alice", "--exec", "sh", "-c", "echo hi"]);
}

#[test]
fn find_executable_skips_shell_login_banner_before_sentinel()
{
    let recorder = Arc::new(RecordingRunner {
        recorded: Mutex::new(None),
        stdout: "Welcome to Ubuntu!\nLast login: Mon Jan 1\n__AKMUX_EXE__\n/usr/local/bin/codex\n".to_owned(),
    });
    let target = sample_wsl_target();
    let executor = TargetExecutor::with_runner(&target, recorder.clone());
    assert_eq!(executor.find_executable("codex").as_deref(), Some("/usr/local/bin/codex"));

    let captured = recorder.recorded.lock().unwrap().clone().unwrap();
    assert_eq!(captured.program, "/bin/sh");
    let script = captured.args.get(1).map(String::as_str).unwrap_or("");
    assert!(script.contains("$HOME/.nix-profile/bin"));
    assert!(script.contains("/etc/profiles/per-user/"));
    assert!(script.contains("/run/current-system/sw/bin"));
    assert!(script.contains("/opt/homebrew/bin"));
    assert!(script.contains("/home/linuxbrew/.linuxbrew/bin"));
    assert!(script.contains("$HOME/.nvm/current/bin"));
    assert!(script.contains("$HOME/.local/share/fnm/aliases/default/bin"));
    assert!(script.contains("/mnt/*"));
    assert!(script.contains("command -s -- $argv[1]"));
    assert!(script.contains("-lic"));
    assert!(!script.contains("grep -E"));

    #[cfg(unix)]
    {
        let syntax = std::process::Command::new("/bin/sh").args(["-n", "-c", script]).output().unwrap();
        assert!(syntax.status.success(), "sh -n stderr: {}", String::from_utf8_lossy(&syntax.stderr));
    }
}

pub(super) fn sample_wsl_target() -> Target
{
    Target {
        id: "wsl:Ubuntu".to_owned(),
        kind: TargetKind::Wsl,
        display_name: "WSL Ubuntu".to_owned(),
        distribution: Some("Ubuntu".to_owned()),
        user: Some("alice".to_owned()),
        home: "/home/alice".to_owned(),
        os: Some("linux".to_owned()),
        arch: Some("x86_64".to_owned()),
        status: crate::core::model::TargetStatus::Ready,
        status_reason: None,
        tools: Default::default(),
        detections: Default::default(),
        install_id: None,
        extra: Default::default(),
    }
}

pub(super) fn sample_windows_native_target() -> Target
{
    Target {
        id: "native:local".to_owned(),
        kind: TargetKind::Native,
        display_name: "Windows 本机".to_owned(),
        distribution: None,
        user: Some("alice".to_owned()),
        home: r"C:\Users\alice".to_owned(),
        os: Some("windows".to_owned()),
        arch: Some("x86_64".to_owned()),
        status: crate::core::model::TargetStatus::Ready,
        status_reason: None,
        tools: Default::default(),
        detections: Default::default(),
        install_id: None,
        extra: Default::default(),
    }
}

#[derive(Default)]
pub(super) struct ScriptedRunner
{
    pub(super) calls: Mutex<Vec<CommandSpec>>,
    pub(super) responses: Mutex<std::collections::VecDeque<std::result::Result<CommandOutput, CommandError>>>,
}

impl ScriptedRunner
{
    pub(super) fn push_ok(&self, stdout: &str, stderr: &str)
    {
        self.responses.lock().unwrap().push_back(Ok(CommandOutput {
            status: Some(0),
            stdout: stdout.to_owned(),
            stdout_bytes: Vec::new(),
            stderr: stderr.to_owned(),
            stderr_bytes: Vec::new(),
            truncated: false,
        }));
    }

    pub(super) fn push_fail(&self)
    {
        self.responses.lock().unwrap().push_back(Ok(CommandOutput {
            status: Some(1),
            stdout: String::new(),
            stdout_bytes: Vec::new(),
            stderr: "failed".to_owned(),
            stderr_bytes: Vec::new(),
            truncated: false,
        }));
    }
}

impl CommandRunner for ScriptedRunner
{
    fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
    {
        self.calls.lock().unwrap().push(spec.clone());
        self.responses.lock().unwrap().pop_front().unwrap_or_else(|| {
            Ok(CommandOutput {
                status: Some(1),
                stdout: String::new(),
                stdout_bytes: Vec::new(),
                stderr: String::new(),
                stderr_bytes: Vec::new(),
                truncated: false,
            })
        })
    }
}

#[test]
fn version_of_unix_falls_back_to_sh_when_direct_call_fails()
{
    let runner = Arc::new(ScriptedRunner::default());
    runner.push_fail();
    runner.push_ok("1.5.23\n", "");

    let target = sample_wsl_target();
    let executor = TargetExecutor::with_runner(&target, runner.clone());
    assert_eq!(executor.version_of("/home/alice/.nix-profile/bin/agy").as_deref(), Some("1.5.23"));

    let calls = runner.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].program, "/home/alice/.nix-profile/bin/agy");
    assert_eq!(calls[0].args, vec!["--version"]);
    assert_eq!(calls[1].program, "/bin/sh");
    assert_eq!(calls[1].args.first().map(String::as_str), Some("-lc"));
    assert!(calls[1].args[1].contains("$HOME/.nix-profile/bin"));
    assert!(calls[1].args[1].contains("_exe_dir=\"${1%/*}\""));
    assert_eq!(calls[1].args[3], "/home/alice/.nix-profile/bin/agy");
}

#[cfg(unix)]
#[test]
fn unix_path_bootstrap_preserves_native_order_and_syntax()
{
    let dir = tempfile::tempdir().unwrap();
    let custom_dir = dir.path().join("custom-bin");
    let local_bin = dir.path().join("home").join(".local").join("bin");
    std::fs::create_dir_all(&custom_dir).unwrap();
    std::fs::create_dir_all(&local_bin).unwrap();
    let mnt_dir = "/mnt/c/Windows/System32";

    let script = format!("{UNIX_PATH_BOOTSTRAP}printf '%s' \"$PATH\"");
    let output = std::process::Command::new("/bin/sh")
        .args(["-c", &script])
        .env("HOME", dir.path().join("home"))
        .env("PATH", format!("{mnt_dir}:{}", custom_dir.display()))
        .output()
        .unwrap();
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    let final_path = String::from_utf8_lossy(&output.stdout);
    let parts: Vec<&str> = final_path.split(':').collect();

    let custom_pos = parts.iter().position(|p| *p == custom_dir.to_string_lossy()).unwrap();
    let local_pos = parts.iter().position(|p| *p == local_bin.to_string_lossy()).unwrap();
    let mnt_pos = parts.iter().position(|p| *p == mnt_dir).unwrap();
    assert!(custom_pos < local_pos);
    assert!(local_pos < mnt_pos);
}

#[test]
fn probe_version_captures_redacted_notes_on_failure_and_clears_on_success()
{
    let runner = Arc::new(ScriptedRunner::default());
    runner.responses.lock().unwrap().push_back(Ok(CommandOutput {
        status: Some(1),
        stdout: "Authorization: Bearer sk-secret-123456".to_owned(),
        stdout_bytes: Vec::new(),
        stderr: r"C:\Users\alice\broken".to_owned(),
        stderr_bytes: Vec::new(),
        truncated: false,
    }));
    runner.responses.lock().unwrap().push_back(Err(CommandError::Timeout {
        stage: "cmd.exe".to_owned(),
        seconds: 12,
    }));

    let target = sample_windows_native_target();
    let executor = TargetExecutor::with_runner(&target, runner.clone());
    let failed = executor.probe_version(r"C:\missing\codex.exe");
    assert_eq!(failed.version, None);
    assert_eq!(failed.notes.len(), 2);
    assert!(failed.notes[0].starts_with("direct: status=Some(1)"));
    assert!(!failed.notes[0].contains("sk-secret-123456"));
    assert!(!failed.notes[0].contains("alice"));
    assert!(failed.notes[1].contains("cmd: error="));
    assert!(failed.notes[1].contains("12 seconds"));

    runner.push_ok("codex-cli 0.174.0\n", "");
    let ok = executor.probe_version(r"C:\missing\codex.exe");
    assert_eq!(ok.version.as_deref(), Some("0.174.0"));
    assert!(ok.notes.is_empty());
}
