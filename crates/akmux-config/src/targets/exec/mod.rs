mod unix;
mod version;
mod windows;

#[cfg(test)]
mod tests;

pub use version::{parse_version, version_at_least};

use std::sync::Arc;
use std::time::Duration;

use self::unix::{find_unix_executable_spec, parse_unix_executable_stdout, unix_version_sh_spec};
use self::version::{extract_version_from_output, format_probe_note};
use self::windows::{find_in_windows_path, probe_windows_version};
use crate::core::command::{CommandError, CommandOutput, CommandRunner, CommandSpec};
use crate::core::error::{Error, Result};
use crate::core::model::{Target, TargetKind};

pub(super) const FIND_EXECUTABLE_TIMEOUT: Duration = Duration::from_secs(10);
pub(super) const VERSION_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionProbe
{
    pub version: Option<String>,
    pub notes: Vec<String>,
}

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
        let is_windows_native = self.target.is_windows_native();
        let spec = if is_windows_native {
            CommandSpec::new("where.exe").args([name]).timeout(FIND_EXECUTABLE_TIMEOUT)
        } else {
            find_unix_executable_spec(name)
        };
        let output = self.run(&spec).ok()?;
        if !output.success() {
            return None;
        }
        if is_windows_native {
            if cfg!(windows) && output.stdout.contains('\u{FFFD}') {
                if let Some(found) = find_in_windows_path(name) {
                    return Some(found);
                }
            }
            let candidates: Vec<&str> = output.stdout.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
            let preferred = candidates.iter().copied().find(|path| {
                let lower = path.to_ascii_lowercase();
                lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat") || lower.ends_with(".com")
            });
            preferred.or_else(|| candidates.first().copied()).map(ToOwned::to_owned)
        } else {
            parse_unix_executable_stdout(&output.stdout)
        }
    }

    pub fn probe_version(&self, executable: &str) -> VersionProbe
    {
        if self.target.is_windows_native() {
            return probe_windows_version(self, executable);
        }

        let mut notes = Vec::new();
        let res = self.run(&CommandSpec::new(executable).args(["--version"]).timeout(VERSION_TIMEOUT));
        if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
            return VersionProbe {
                version: Some(version),
                notes: Vec::new(),
            };
        }
        notes.push(format_probe_note("direct", &res));

        let res = self.run(&unix_version_sh_spec(executable));
        if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
            return VersionProbe {
                version: Some(version),
                notes: Vec::new(),
            };
        }
        notes.push(format_probe_note("sh", &res));
        VersionProbe { version: None, notes }
    }

    pub fn version_of(&self, executable: &str) -> Option<String>
    {
        self.probe_version(executable).version
    }

    fn make_private_with_mode(&self, native_path: &str, mode: &str) -> Result<()>
    {
        if !cfg!(windows) || self.target.kind != TargetKind::Wsl {
            return Ok(());
        }
        let script = format!("PATH=\"$PATH:/run/current-system/sw/bin:/usr/bin:/bin\"; chmod {mode} -- \"$1\"");
        let output = self.run(&CommandSpec::new("/bin/sh").args(["-lc", &script, "akmux", native_path]).timeout(Duration::from_secs(5)));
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

    /// Sets Unix permissions after writing through a WSL UNC path. On native
    /// targets the atomic writer already used the right mode.
    pub fn make_private(&self, native_path: &str) -> Result<()>
    {
        self.make_private_with_mode(native_path, "600")
    }

    pub fn make_private_dir(&self, native_path: &str) -> Result<()>
    {
        self.make_private_with_mode(native_path, "700")
    }
}

pub struct WslCommandRunner
{
    pub(super) distribution: String,
    pub(super) user: Option<String>,
    pub(super) local: Arc<dyn CommandRunner>,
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
        args.push("--exec".to_owned());
        args.push(spec.program.clone());
        args.extend(spec.args.iter().cloned());

        let mut wrapped = CommandSpec::new("wsl.exe").args(args).timeout(spec.timeout).max_output(spec.max_output);
        if let Some(cancel) = &spec.cancel {
            wrapped = wrapped.cancel(cancel.clone());
        }
        self.local.run(&wrapped)
    }
}
