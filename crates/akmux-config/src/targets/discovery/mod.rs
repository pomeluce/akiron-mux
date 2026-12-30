mod detect;
mod wsl;

#[cfg(test)]
mod tests;

pub use detect::detect_tool;
pub use wsl::{decode_wsl_output, indicates_no_wsl_distros, parse_wsl_list, WslDistro};

use std::collections::BTreeSet;
use std::sync::Arc;

#[cfg(windows)]
use self::wsl::{cached_ready_wsl_distros, discover_wsl_targets};
use crate::core::command::CommandRunner;
use crate::core::model::{AppConfig, Target, TargetKind, TargetStatus, ToolId};
use crate::targets::exec::TargetExecutor;
use crate::targets::io::TargetIo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefreshOptions
{
    /// When false (startup background refresh), already-cached Ready WSL distros
    /// that are currently stopped will not be cold-booted just to re-probe them.
    pub probe_stopped_wsl: bool,
}

impl Default for RefreshOptions
{
    fn default() -> Self
    {
        Self { probe_stopped_wsl: true }
    }
}

pub struct DiscoveryResult
{
    pub targets: Vec<Target>,
    pub warnings: Vec<String>,
    pub wsl_distros: Option<BTreeSet<String>>,
}

pub fn refresh_targets(config: &mut AppConfig, local_runner: Arc<dyn CommandRunner>, io: &dyn TargetIo) -> Vec<String>
{
    let discovered = collect_target_refresh(config, RefreshOptions::default(), local_runner, io);
    apply_target_refresh(config, discovered)
}

pub fn collect_target_refresh(existing: &AppConfig, options: RefreshOptions, local_runner: Arc<dyn CommandRunner>, io: &dyn TargetIo) -> DiscoveryResult
{
    let mut discovered = discover_host_targets_with_options(existing, options, local_runner.clone(), io);

    // Detect tools on discovered targets so background discovery captures detections
    // before merging back into live UI state (including renamed reinstalls).
    for target in &mut discovered.targets {
        if target.status != TargetStatus::Ready {
            continue;
        }
        let executor = TargetExecutor::for_target(target, local_runner.clone());
        for tool in ToolId::ALL {
            let detection = detect_tool(target, tool, &executor, io);
            discovered.warnings.extend(detection.warnings.iter().cloned());
            target.set_detection(detection);
        }
    }

    discovered
}

pub fn apply_target_refresh(config: &mut AppConfig, discovered: DiscoveryResult) -> Vec<String>
{
    let mut warnings = merge_discovered_targets(config, discovered);

    for target in config.targets.iter().filter(|target| target.status == TargetStatus::Ready) {
        for tool in ToolId::ALL {
            if let Some(detection) = target.detection(tool) {
                warnings.extend(detection.warnings.iter().cloned());
            }
        }
    }

    warnings.sort();
    warnings.dedup();
    warnings
}

fn merge_discovered_targets(config: &mut AppConfig, mut discovered: DiscoveryResult) -> Vec<String>
{
    let warnings = std::mem::take(&mut discovered.warnings);

    // Merge by stable ID or WSL (distribution, install_id), preserving profiles and applied records.
    for target in discovered.targets {
        if target.kind == TargetKind::Wsl {
            if let Some(index) = config.targets.iter().position(|item| {
                item.kind == TargetKind::Wsl
                    && item.distribution == target.distribution
                    && (item.install_id == target.install_id || (item.install_id.is_none() && target.install_id.is_none()))
            }) {
                merge_metadata(&mut config.targets[index], target);
                continue;
            }
            if let Some(index) = config.targets.iter().position(|item| {
                item.kind == TargetKind::Wsl
                    && item.distribution == target.distribution
                    && item.status != TargetStatus::Missing
                    && item.install_id.is_some()
                    && target.install_id.is_some()
                    && item.install_id != target.install_id
            }) {
                if !config.targets[index].has_user_state() {
                    merge_metadata(&mut config.targets[index], target);
                    continue;
                }
                config.targets[index].status = TargetStatus::Missing;
                config.targets[index].status_reason = Some("This WSL distribution was reinstalled.".to_owned());
                let suffix = target.install_id.as_deref().map(short_hash).unwrap_or_else(|| "new".to_owned());
                let dist = target.distribution.as_deref().unwrap_or("wsl");
                let new_id = format!("wsl:{dist}#{suffix}");
                let mut replacement = target;
                replacement.id = new_id.clone();
                replacement.display_name = format!("{} (new)", replacement.display_name);
                if let Some(existing_idx) = config.targets.iter().position(|item| item.id == new_id) {
                    merge_metadata(&mut config.targets[existing_idx], replacement);
                } else {
                    config.targets.push(replacement);
                }
                continue;
            }
        }
        if let Some(index) = config.targets.iter().position(|item| item.id == target.id) {
            merge_metadata(&mut config.targets[index], target);
        } else {
            config.targets.push(target);
        }
    }

    if let Some(discovered_ids) = &discovered.wsl_distros {
        for target in &mut config.targets {
            if target.kind == TargetKind::Wsl
                && !discovered_ids.contains(target.distribution.as_deref().unwrap_or(""))
                && target.has_user_state()
                && target.status != TargetStatus::Missing
            {
                target.status = TargetStatus::Missing;
                target.status_reason = Some("The WSL distribution is not registered.".to_owned());
            }
        }
        config.targets.retain(|target| {
            if target.kind != TargetKind::Wsl {
                return true;
            }
            let registered = discovered_ids.contains(target.distribution.as_deref().unwrap_or(""));
            if !registered && !target.has_user_state() {
                return false;
            }
            if target.status == TargetStatus::Missing && !target.has_user_state() {
                return false;
            }
            true
        });
    }

    warnings
}

pub fn discover_host_targets(local_runner: Arc<dyn CommandRunner>, io: &dyn TargetIo) -> DiscoveryResult
{
    discover_host_targets_with_options(&AppConfig::default(), RefreshOptions::default(), local_runner, io)
}

pub fn discover_host_targets_with_options(existing: &AppConfig, options: RefreshOptions, local_runner: Arc<dyn CommandRunner>, _io: &dyn TargetIo) -> DiscoveryResult
{
    let mut targets = Vec::new();
    #[allow(unused_mut)]
    let mut warnings = Vec::new();

    let native = native_target();
    targets.push(native);

    #[cfg(windows)]
    let wsl_distros = {
        let cached = cached_ready_wsl_distros(existing);
        let (wsl_targets, wsl_warnings, distros) = discover_wsl_targets(local_runner.clone(), options, &cached);
        targets.extend(wsl_targets);
        warnings.extend(wsl_warnings);
        distros
    };
    #[cfg(not(windows))]
    let wsl_distros = {
        let _ = (existing, options, &local_runner);
        None
    };

    DiscoveryResult { targets, warnings, wsl_distros }
}

pub fn native_target() -> Target
{
    let home = dirs::home_dir().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let (display_name, os) = host_description();
    Target {
        id: "native:local".to_owned(),
        kind: TargetKind::Native,
        display_name,
        distribution: None,
        user: std::env::var("USER").ok().or_else(|| std::env::var("USERNAME").ok()),
        home: home.clone(),
        os: Some(os),
        arch: Some(std::env::consts::ARCH.to_owned()),
        status: if home.is_empty() { TargetStatus::NeedsAttention } else { TargetStatus::Ready },
        status_reason: None,
        tools: Default::default(),
        detections: Default::default(),
        install_id: None,
        extra: Default::default(),
    }
}

fn host_description() -> (String, String)
{
    #[cfg(target_os = "macos")]
    {
        ("macOS 本机".to_owned(), "macos".to_owned())
    }
    #[cfg(target_os = "windows")]
    {
        ("Windows 本机".to_owned(), "windows".to_owned())
    }
    #[cfg(target_os = "linux")]
    {
        ("Linux 本机".to_owned(), "linux".to_owned())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        (format!("{} 本机", std::env::consts::OS), std::env::consts::OS.to_owned())
    }
}

fn merge_metadata(existing: &mut Target, discovered: Target)
{
    existing.kind = discovered.kind;
    existing.display_name = discovered.display_name;
    existing.distribution = discovered.distribution;
    existing.user = discovered.user;
    existing.home = discovered.home;
    existing.os = discovered.os;
    existing.arch = discovered.arch;
    existing.status = discovered.status;
    existing.status_reason = discovered.status_reason;
    existing.install_id = discovered.install_id.or(existing.install_id.take());
    if !discovered.detections.is_empty() {
        existing.detections = discovered.detections;
    }
    // Keep tools and applied state; they are owned by the user.
}

fn short_hash(value: &str) -> String
{
    crate::core::fingerprint::sha256_hex(value.as_bytes())[..8].to_owned()
}
