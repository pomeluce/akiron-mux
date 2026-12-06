use std::sync::Arc;
use std::time::Duration;

use crate::core::command::{CommandError, CommandOutput, CommandRunner, CommandSpec};
use crate::core::error::{Error, Result};
use crate::core::model::{Target, TargetKind};

#[derive(Clone)]
pub struct TargetExecutor
{
    target: Target,
    runner: Arc<dyn CommandRunner>,
}

impl TargetExecutor
{
    pub fn for_target(target: &Target, local: Arc<dyn CommandRunner>) -> Self
    {
        let runner: Arc<dyn CommandRunner> = if target.kind == TargetKind::Wsl && cfg!(windows) {
            Arc::new(WslCommandRunner {
                distribution: target.distribution.clone().unwrap_or_default(),
                user: target.user.clone(),
                local,
            })
        } else {
            local
        };
        Self { target: target.clone(), runner }
    }

    pub fn with_runner(target: &Target, runner: Arc<dyn CommandRunner>) -> Self
    {
        Self { target: target.clone(), runner }
    }

    pub fn target(&self) -> &Target
    {
        &self.target
    }

    pub fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
    {
        self.runner.run(spec)
    }

    pub fn run_checked(&self, spec: &CommandSpec, stage: &str) -> Result<CommandOutput>
    {
        match self.runner.run(spec) {
            Ok(output) => {
                output.ensure_success(&self.target.display_name, stage)?;
                Ok(output)
            }
            Err(CommandError::NotFound(program)) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                message: format!("{program} was not found"),
            }),
            Err(CommandError::Timeout { seconds, .. }) => Err(Error::CommandTimeout {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                seconds,
            }),
            Err(CommandError::Cancelled { .. }) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                message: "cancelled".to_owned(),
            }),
            Err(CommandError::Io { message, .. }) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                message,
            }),
        }
    }

    /// Resolves an executable name with the target's own PATH environment.
    pub fn find_executable(&self, name: &str) -> Option<String>
    {
        let is_windows_native = self.target.kind == TargetKind::Native && cfg!(windows);
        let spec = if is_windows_native {
            CommandSpec::new("where.exe").args([name]).timeout(Duration::from_secs(4))
        } else {
            CommandSpec::new("/bin/sh")
                .args([
                    "-lc",
                    "export PATH=\"$HOME/.local/bin:$HOME/.npm-global/bin:$HOME/.cargo/bin:$PATH\"; printf '__AKMUX_EXE__\\n'; command -v -- \"$1\"",
                    "akmux",
                    name,
                ])
                .timeout(Duration::from_secs(4))
        };
        let output = self.run(&spec).ok()?;
        if !output.success() {
            return None;
        }
        if is_windows_native {
            let candidates: Vec<&str> = output.stdout.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
            let preferred = candidates.iter().copied().find(|path| {
                let lower = path.to_ascii_lowercase();
                lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat") || lower.ends_with(".com")
            });
            preferred.or_else(|| candidates.first().copied()).map(ToOwned::to_owned)
        } else {
            let mut lines = output.stdout.lines().map(str::trim);
            if lines.find(|line| *line == "__AKMUX_EXE__").is_some() {
                lines.find(|line| !line.is_empty()).map(ToOwned::to_owned)
            } else {
                output.stdout.lines().map(str::trim).find(|line| !line.is_empty()).map(ToOwned::to_owned)
            }
        }
    }

    pub fn version_of(&self, executable: &str) -> Option<String>
    {
        let output = self.run(&CommandSpec::new(executable).args(["--version"]).timeout(Duration::from_secs(5))).ok()?;
        if !output.success() {
            return None;
        }
        parse_version(&output.stdout)
    }

    /// Sets Unix permissions after writing through a WSL UNC path. On native
    /// targets the atomic writer already used the right mode.
    pub fn make_private(&self, native_path: &str) -> Result<()>
    {
        if !cfg!(windows) || self.target.kind != TargetKind::Wsl {
            return Ok(());
        }
        let output = self.run(&CommandSpec::new("chmod").args(["600", "--", native_path]).timeout(Duration::from_secs(5)));
        match output {
            Ok(output) if output.success() => Ok(()),
            Ok(output) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: "chmod".to_owned(),
                message: crate::core::redaction::redact_text(output.stderr.trim()),
            }),
            Err(error) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: "chmod".to_owned(),
                message: error.to_string(),
            }),
        }
    }

    pub fn make_private_dir(&self, native_path: &str) -> Result<()>
    {
        if !cfg!(windows) || self.target.kind != TargetKind::Wsl {
            return Ok(());
        }
        let output = self.run(&CommandSpec::new("chmod").args(["700", "--", native_path]).timeout(Duration::from_secs(5)));
        match output {
            Ok(output) if output.success() => Ok(()),
            Ok(output) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: "chmod".to_owned(),
                message: crate::core::redaction::redact_text(output.stderr.trim()),
            }),
            Err(error) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: "chmod".to_owned(),
                message: error.to_string(),
            }),
        }
    }
}

pub struct WslCommandRunner
{
    distribution: String,
    user: Option<String>,
    local: Arc<dyn CommandRunner>,
}

impl CommandRunner for WslCommandRunner
{
    fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
    {
        let mut args = vec!["-d".to_owned(), self.distribution.clone()];
        if let Some(user) = &self.user {
            if !user.trim().is_empty() {
                args.push("-u".to_owned());
                args.push(user.clone());
            }
        }
        if let Some(cwd) = &spec.cwd {
            args.push("--cd".to_owned());
            args.push(cwd.to_string_lossy().into_owned());
        }
        args.push("--".to_owned());
        args.push(spec.program.clone());
        args.extend(spec.args.iter().cloned());

        let mut wrapped = CommandSpec::new("wsl.exe").args(args).timeout(spec.timeout).max_output(spec.max_output);
        if let Some(cancel) = &spec.cancel {
            wrapped = wrapped.cancel(cancel.clone());
        }
        self.local.run(&wrapped)
    }
}

pub fn parse_version(output: &str) -> Option<String>
{
    for token in output.split(|ch: char| !(ch.is_ascii_digit() || ch == '.')) {
        let trimmed = token.trim_matches('.');
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<_> = trimmed.split('.').collect();
        if parts.len() >= 2 && parts.iter().all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit())) {
            return Some(trimmed.to_owned());
        }
    }
    None
}

pub fn version_at_least(found: &str, minimum: &str) -> bool
{
    let parse = |value: &str| -> Vec<u64> { value.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect() };
    let found = parse(found);
    let minimum = parse(minimum);
    let length = found.len().max(minimum.len());
    for index in 0..length {
        let found_part = found.get(index).copied().unwrap_or(0);
        let minimum_part = minimum.get(index).copied().unwrap_or(0);
        if found_part != minimum_part {
            return found_part > minimum_part;
        }
    }
    true
}

#[cfg(test)]
mod tests
{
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

    use std::sync::Mutex;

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
        assert_eq!(captured.args, vec!["-d", "Ubuntu", "-u", "alice", "--cd", "/home/alice", "--", "sh", "-c", "echo hi"]);
    }

    #[test]
    fn find_executable_skips_shell_login_banner_before_sentinel()
    {
        let recorder = Arc::new(RecordingRunner {
            recorded: Mutex::new(None),
            stdout: "Welcome to Ubuntu!\nLast login: Mon Jan 1\n__AKMUX_EXE__\n/usr/local/bin/codex\n".to_owned(),
        });
        let target = Target {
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
        };
        let executor = TargetExecutor::with_runner(&target, recorder);
        assert_eq!(executor.find_executable("codex").as_deref(), Some("/usr/local/bin/codex"));
    }
}
