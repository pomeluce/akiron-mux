#[cfg(any(windows, test))]
use std::collections::BTreeSet;
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::time::Duration;

#[cfg(any(windows, test))]
use super::RefreshOptions;
#[cfg(windows)]
use crate::core::command::{CommandRunner, CommandSpec};
#[cfg(windows)]
use crate::core::model::Target;
#[cfg(windows)]
use crate::core::model::{AppConfig, TargetKind, TargetStatus, ToolId};

#[cfg(any(windows, test))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WslMetadata
{
    pub user: Option<String>,
    pub home: Option<String>,
    pub os: Option<String>,
    pub arch: Option<String>,
    pub install_id: Option<String>,
}

pub fn indicates_no_wsl_distros(text: &str) -> bool
{
    let lower = text.to_ascii_lowercase();
    lower.contains("no installed distributions")
        || lower.contains("wsl.exe --install")
        || lower.contains("wsl --install")
        || lower.contains("aka.ms/wslstore")
        || text.contains("没有已安装的分发")
        || text.contains("没有已安装的发行版")
}

#[cfg(any(windows, test))]
pub(super) fn indicates_no_running_wsl_distros(text: &str) -> bool
{
    let lower = text.to_ascii_lowercase();
    lower.contains("no running distributions") || text.contains("没有正在运行的分发") || text.contains("没有正在运行的发行版")
}

#[cfg(any(windows, test))]
pub(super) fn parse_wsl_running_list(bytes: &[u8], known_distros: &BTreeSet<String>) -> BTreeSet<String>
{
    let text = decode_wsl_output(bytes);
    text.lines()
        .map(|line| line.trim().trim_start_matches('*').trim().to_owned())
        .filter(|name| !name.is_empty() && known_distros.contains(name))
        .collect()
}

#[cfg(any(windows, test))]
pub(super) fn parse_wsl_metadata(stdout: &str) -> WslMetadata
{
    let mut meta = WslMetadata::default();
    for line in stdout.lines() {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if let Some(value) = trimmed.strip_prefix("USER=") {
            let value = value.trim();
            if !value.is_empty() {
                meta.user = Some(value.to_owned());
            }
        } else if let Some(value) = trimmed.strip_prefix("HOME=") {
            let value = value.trim();
            if value.starts_with('/') {
                meta.home = Some(value.to_owned());
            }
        } else if let Some(value) = trimmed.strip_prefix("UNAME=") {
            let mut parts = value.split_whitespace();
            meta.os = parts.next().map(str::to_lowercase);
            meta.arch = parts.next().map(ToOwned::to_owned);
        } else if let Some(value) = trimmed.strip_prefix("MACHINE_ID=") {
            let value = value.trim();
            if !value.is_empty() {
                meta.install_id = Some(value.to_owned());
            }
        }
    }
    meta
}

#[cfg(windows)]
pub(super) fn cached_ready_wsl_distros(config: &AppConfig) -> BTreeSet<String>
{
    config
        .targets
        .iter()
        .filter(|target| {
            target.kind == TargetKind::Wsl
                && target.status == TargetStatus::Ready
                && !target.home.is_empty()
                && target.user.is_some()
                && ToolId::ALL.into_iter().all(|tool| target.detection(tool).is_some())
        })
        .filter_map(|target| target.distribution.clone())
        .collect()
}

#[cfg(any(windows, test))]
pub(super) fn should_probe_wsl_distro(distro_name: &str, options: RefreshOptions, running_distros: Option<&BTreeSet<String>>, cached_distros: &BTreeSet<String>) -> bool
{
    if options.probe_stopped_wsl || !cached_distros.contains(distro_name) {
        return true;
    }
    match running_distros {
        None => true,
        Some(running) => running.contains(distro_name),
    }
}

#[cfg(windows)]
pub(super) fn discover_wsl_targets(
    local_runner: Arc<dyn CommandRunner>,
    options: RefreshOptions,
    cached_distros: &BTreeSet<String>,
) -> (Vec<Target>, Vec<String>, Option<BTreeSet<String>>)
{
    let mut targets = Vec::new();
    let mut warnings = Vec::new();
    let output = match run_wsl(&local_runner, &["-l", "-v"]) {
        Ok(output) => output,
        Err(error) => {
            warnings.push(format!("WSL discovery failed: {error}"));
            return (targets, warnings, None);
        }
    };
    if !output.success() {
        let combined = format!("{}\n{}", decode_wsl_output(&output.stdout_bytes), decode_wsl_output(&output.stderr_bytes));
        if indicates_no_wsl_distros(&combined) {
            return (targets, warnings, Some(BTreeSet::new()));
        }
        let decoded_stderr = decode_wsl_output(&output.stderr_bytes);
        let stderr = crate::core::redaction::redact_text(&decoded_stderr);
        if !stderr.trim().is_empty() && !stderr.contains("WSL") {
            warnings.push(format!("WSL discovery returned an error: {stderr}"));
        }
        return (targets, warnings, None);
    }

    let distros: Vec<WslDistro> = parse_wsl_list(&output.stdout_bytes)
        .into_iter()
        .filter(|distro| !matches!(distro.name.as_str(), "docker-desktop" | "docker-desktop-data"))
        .collect();
    let distro_names: BTreeSet<String> = distros.iter().map(|distro| distro.name.clone()).collect();

    let running_distros = if !options.probe_stopped_wsl && !cached_distros.is_empty() && !distros.is_empty() {
        match run_wsl(&local_runner, &["-l", "-q", "--running"]) {
            Ok(out) if out.success() => Some(parse_wsl_running_list(&out.stdout_bytes, &distro_names)),
            Ok(out) => {
                let combined = format!("{}\n{}", decode_wsl_output(&out.stdout_bytes), decode_wsl_output(&out.stderr_bytes));
                if indicates_no_running_wsl_distros(&combined) {
                    Some(BTreeSet::new())
                } else {
                    None
                }
            }
            Err(_) => None,
        }
    } else {
        None
    };

    const METADATA_SCRIPT: &str = concat!(
        "PATH=\"$PATH:/run/current-system/sw/bin:/usr/bin:/bin\"\n",
        "printf 'USER=%s\\n' \"$(id -un 2>/dev/null || true)\"\n",
        "printf 'HOME=%s\\n' \"${HOME:-}\"\n",
        "printf 'UNAME=%s\\n' \"$(uname -sm 2>/dev/null || true)\"\n",
        "mid=\"$(cat /etc/machine-id 2>/dev/null || cat /var/lib/dbus/machine-id 2>/dev/null || true)\"\n",
        "printf 'MACHINE_ID=%s\\n' \"$mid\"\n",
    );

    for distro in distros {
        if !should_probe_wsl_distro(&distro.name, options, running_distros.as_ref(), cached_distros) {
            continue;
        }
        let meta = run_wsl_timeout(&local_runner, &["-d", &distro.name, "--exec", "/bin/sh", "-c", METADATA_SCRIPT], Duration::from_secs(15))
            .ok()
            .filter(|out| out.success())
            .map(|out| parse_wsl_metadata(&out.stdout))
            .unwrap_or_default();

        let (status, status_reason) = if meta.home.is_some() {
            if meta.user.is_none() {
                (TargetStatus::NeedsAttention, Some("The default WSL user could not be resolved.".to_owned()))
            } else {
                (TargetStatus::Ready, None)
            }
        } else {
            (TargetStatus::NeedsAttention, Some("The WSL HOME directory could not be resolved.".to_owned()))
        };

        targets.push(Target {
            id: format!("wsl:{}", distro.name),
            kind: TargetKind::Wsl,
            display_name: format!("WSL {}", distro.name),
            distribution: Some(distro.name),
            user: meta.user,
            home: meta.home.unwrap_or_default(),
            os: meta.os,
            arch: meta.arch,
            status,
            status_reason,
            tools: Default::default(),
            detections: Default::default(),
            install_id: meta.install_id,
            extra: Default::default(),
        });
    }

    (targets, warnings, Some(distro_names))
}

#[cfg(windows)]
fn run_wsl(local_runner: &Arc<dyn CommandRunner>, args: &[&str]) -> std::result::Result<crate::core::command::CommandOutput, crate::core::command::CommandError>
{
    run_wsl_timeout(local_runner, args, Duration::from_secs(12))
}

#[cfg(windows)]
fn run_wsl_timeout(
    local_runner: &Arc<dyn CommandRunner>,
    args: &[&str],
    timeout: Duration,
) -> std::result::Result<crate::core::command::CommandOutput, crate::core::command::CommandError>
{
    local_runner.run(&CommandSpec::new("wsl.exe").args(args.iter().copied()).timeout(timeout))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WslDistro
{
    pub name: String,
    pub state: String,
    pub version: Option<u32>,
}

pub fn decode_wsl_output(bytes: &[u8]) -> String
{
    let looks_utf16 = bytes.starts_with(&[0xff, 0xfe]) || (bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).any(|byte| *byte == 0));
    if looks_utf16 {
        let start = if bytes.starts_with(&[0xff, 0xfe]) { 2 } else { 0 };
        let (chunks, _) = bytes[start..].as_chunks::<2>();
        let units: Vec<u16> = chunks.iter().map(|chunk| u16::from_le_bytes(*chunk)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

pub fn parse_wsl_list(bytes: &[u8]) -> Vec<WslDistro>
{
    let text = decode_wsl_output(bytes);
    let mut distros = Vec::new();
    let mut first_line = true;
    for line in text.lines() {
        let line = line.trim().trim_start_matches('*').trim();
        if line.is_empty() {
            continue;
        }
        // `wsl.exe -l -v` always prints a header. Skip the first non-empty
        // line unconditionally so localized headers are handled as well.
        if first_line {
            first_line = false;
            continue;
        }
        let tokens: Vec<_> = line.split_whitespace().collect();
        if tokens.len() < 3 {
            continue;
        }
        let Some(last_token) = tokens.last() else {
            continue;
        };
        let Ok(version) = last_token.parse::<u32>() else {
            continue;
        };
        let without_version = line[..line.len() - last_token.len()].trim_end();
        let (name, state) = if let Some((left, right)) = without_version.rsplit_once("  ") {
            let trimmed_name = left.trim_end();
            let trimmed_state = right.trim();
            if !trimmed_name.is_empty() && !trimmed_state.is_empty() {
                (trimmed_name.to_owned(), trimmed_state.to_owned())
            } else {
                (tokens[..tokens.len() - 2].join(" "), tokens[tokens.len() - 2].to_owned())
            }
        } else {
            (tokens[..tokens.len() - 2].join(" "), tokens[tokens.len() - 2].to_owned())
        };
        if name.is_empty() {
            continue;
        }
        distros.push(WslDistro {
            name,
            state,
            version: Some(version),
        });
    }
    distros
}
