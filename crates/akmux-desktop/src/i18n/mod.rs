//! Complete bilingual (`zh-CN` / `en`) localization, platform-aware shortcut labels,
//! localized Local host naming, and localized built-in slash command descriptions (`D2`, `D4`, `D7`, `D15`).

mod commands;
mod dict_nav;
mod dict_settings;
mod dict_workspace;
mod errors;
#[cfg(test)]
mod tests;

use akmux_protocol::{DiagnosticCode, HostInfo, HostKind};
use serde::{Deserialize, Serialize};

pub use commands::{localized_builtin_command_name, slash_command_description, slash_command_display_name};
pub use errors::{format_error_message, format_user_error};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language
{
    #[default]
    ZhCn,
    English,
}

/// Concise bilingual selector eliminating repetitive `match lang { ... }` boilerplate across the UI.
#[inline]
pub const fn pick<'a>(lang: Language, zh: &'a str, en: &'a str) -> &'a str
{
    match lang {
        Language::ZhCn => zh,
        Language::English => en,
    }
}

/// Platform-native primary modifier prefix (`⌘` on macOS, `Ctrl+` on Linux/Windows) (`D7`).
pub fn mod_key_prefix() -> &'static str
{
    #[cfg(target_os = "macos")]
    {
        "⌘"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+"
    }
}

/// Formats a keyboard shortcut label for the current OS (`⌘N` on macOS, `Ctrl+N` on Linux/Windows).
pub fn shortcut_label(key: &str) -> String
{
    format!("{}{key}", mod_key_prefix())
}

/// Formats the localized user-facing name for a Host (`D15`):
/// Local host displays cleanly as `"本地"` / `"Local"`, matching Paseo & Orca.
pub fn host_display_name(lang: Language, host: Option<&HostInfo>) -> String
{
    match host {
        None => text(lang, "host.local").to_owned(),
        Some(h) if h.kind == HostKind::Local => text(lang, "host.local").to_owned(),
        Some(h) if h.kind == HostKind::Wsl => match h.distribution.as_deref() {
            Some(d) if !d.trim().is_empty() => format!("WSL · {d}"),
            _ => h.display_name.clone(),
        },
        Some(h) => h.display_name.clone(),
    }
}

/// Secondary subtitle for a Host in pickers & Settings → Hosts.
pub fn host_subtitle(lang: Language, host: &HostInfo) -> String
{
    let lat = host.latency_ms.map(|m| format!("{m}ms")).unwrap_or_else(|| "—".into());
    let transport = match (lang, host.transport) {
        (Language::ZhCn, akmux_protocol::TransportMode::LocalIpc) => "本机进程通信",
        (Language::English, akmux_protocol::TransportMode::LocalIpc) => "Local IPC",
        (Language::ZhCn, akmux_protocol::TransportMode::WslBridge) => "WSL 桥接",
        (Language::English, akmux_protocol::TransportMode::WslBridge) => "WSL Bridge",
        (Language::ZhCn, akmux_protocol::TransportMode::SshTunnel) => "SSH 隧道",
        (Language::English, akmux_protocol::TransportMode::SshTunnel) => "SSH Tunnel",
        (Language::ZhCn, akmux_protocol::TransportMode::DirectE2ee) => "端到端直连",
        (Language::English, akmux_protocol::TransportMode::DirectE2ee) => "Direct E2EE",
        (Language::ZhCn, akmux_protocol::TransportMode::E2eeRelay) => "端到端中继",
        (Language::English, akmux_protocol::TransportMode::E2eeRelay) => "E2EE Relay",
    };
    if host.kind == HostKind::Local && !host.display_name.is_empty() && !host.display_name.eq_ignore_ascii_case("local") && !host.display_name.eq_ignore_ascii_case("local host") {
        format!("{} · {} ({}) · {transport}", host.display_name, host.os, host.arch)
    } else {
        format!("{} ({}) · {transport} · {lat}", host.os, host.arch)
    }
}

pub fn text(lang: Language, key: &str) -> &'static str
{
    dict_nav::lookup(lang, key)
        .or_else(|| dict_workspace::lookup(lang, key))
        .or_else(|| dict_settings::lookup(lang, key))
        .unwrap_or("")
}

pub fn diagnostic_message(lang: Language, code: DiagnosticCode) -> &'static str
{
    match (lang, code) {
        (Language::ZhCn, DiagnosticCode::CliNotFound) => "未在该主机上检测到对应 CLI 可执行文件。",
        (Language::English, DiagnosticCode::CliNotFound) => "CLI executable was not found on this Host.",
        (Language::ZhCn, DiagnosticCode::CliVersionBelowMinimum) => "CLI 版本低于最低要求，请先升级。",
        (Language::English, DiagnosticCode::CliVersionBelowMinimum) => "CLI version is below the minimum requirement.",
        (Language::ZhCn, DiagnosticCode::AntigravityGatewayUnsupportedWindows) => "Windows 原生 agy CLI 不支持企业网关，请切换至 WSL 主机。",
        (Language::English, DiagnosticCode::AntigravityGatewayUnsupportedWindows) => "Windows-native agy CLI does not support enterprise gateways; use a WSL Host.",
        (Language::ZhCn, DiagnosticCode::HostVaultLocked) => "主机加密保险库已锁定，请解锁或使用客户端代理应用。",
        (Language::English, DiagnosticCode::HostVaultLocked) => "Host Vault is locked; unlock it or use Client-Brokered Apply.",
        (Language::ZhCn, DiagnosticCode::ExternalManagedConflict) => "检测到外部修改了受管配置字段，请确认后再覆盖应用。",
        (Language::English, DiagnosticCode::ExternalManagedConflict) => "Managed configuration fields were modified externally; review before applying.",
        (Language::ZhCn, DiagnosticCode::CorruptNativeFile) => "原生配置文件损坏，已拒绝覆盖以保护现有数据。",
        (Language::English, DiagnosticCode::CorruptNativeFile) => "Native configuration file is corrupt; overwrite blocked.",
        (Language::ZhCn, DiagnosticCode::SchedulePausedOrphan) => "关联会话、项目或 Agent 已移除/关闭，定时任务已自动暂停。",
        (Language::English, DiagnosticCode::SchedulePausedOrphan) => "Associated thread, project, or Agent was removed/disabled; scheduled task paused.",
        (Language::ZhCn, DiagnosticCode::ActiveTurnsNotRestarted) => "新配置将对后续新启/重启的会话生效，不强杀当前活跃轮次。",
        (Language::English, DiagnosticCode::ActiveTurnsNotRestarted) => "Applied config takes effect for new/restarted sessions; active turns continue uninterrupted.",
        (Language::ZhCn, _) => "诊断警告",
        (Language::English, _) => "Diagnostic warning",
    }
}

pub fn vault_mode_label(lang: Language, mode: akmux_protocol::HostVaultMode) -> &'static str
{
    use akmux_protocol::HostVaultMode;
    match (lang, mode) {
        (Language::ZhCn, HostVaultMode::OsKeyring) => "系统钥匙串",
        (Language::English, HostVaultMode::OsKeyring) => "OS Keyring",
        (Language::ZhCn, HostVaultMode::HostVault) => "主机加密库",
        (Language::English, HostVaultMode::HostVault) => "Host Vault",
        (Language::ZhCn, HostVaultMode::ClientBrokered) => "客户端代理",
        (Language::English, HostVaultMode::ClientBrokered) => "Client Brokered",
        (Language::ZhCn, HostVaultMode::Unavailable) => "不可用",
        (Language::English, HostVaultMode::Unavailable) => "Unavailable",
    }
}

pub fn provider_sync_label(lang: Language, sync: &akmux_protocol::ProviderSyncStateDto) -> &'static str
{
    use akmux_protocol::ProviderSyncStateDto;
    match (lang, sync) {
        (Language::ZhCn, ProviderSyncStateDto::InSync) => "已同步",
        (Language::English, ProviderSyncStateDto::InSync) => "In sync",
        (Language::ZhCn, ProviderSyncStateDto::OutOfSync { .. }) => "待应用变更",
        (Language::English, ProviderSyncStateDto::OutOfSync { .. }) => "Out of sync",
        (Language::ZhCn, ProviderSyncStateDto::NeverApplied) => "尚未应用",
        (Language::English, ProviderSyncStateDto::NeverApplied) => "Never applied",
        (Language::ZhCn, ProviderSyncStateDto::ExternalManagedConflict { .. }) => "外部修改冲突",
        (Language::English, ProviderSyncStateDto::ExternalManagedConflict { .. }) => "External conflict",
        (Language::ZhCn, ProviderSyncStateDto::NativeMissing { .. }) => "缺少原生配置",
        (Language::English, ProviderSyncStateDto::NativeMissing { .. }) => "Native config missing",
        (Language::ZhCn, ProviderSyncStateDto::Corrupt { .. }) => "原生文件损坏",
        (Language::English, ProviderSyncStateDto::Corrupt { .. }) => "Corrupt native file",
        (Language::ZhCn, ProviderSyncStateDto::NotInstalled) => "CLI 未安装",
        (Language::English, ProviderSyncStateDto::NotInstalled) => "CLI not installed",
        (Language::ZhCn, ProviderSyncStateDto::Unsupported { .. }) => "当前环境不支持",
        (Language::English, ProviderSyncStateDto::Unsupported { .. }) => "Unsupported",
        (Language::ZhCn, ProviderSyncStateDto::NeedsAttention { .. }) => "需要处理",
        (Language::English, ProviderSyncStateDto::NeedsAttention { .. }) => "Needs attention",
    }
}

pub fn unattended_policy_label(lang: Language, p: akmux_protocol::UnattendedPolicy) -> &'static str
{
    use akmux_protocol::UnattendedPolicy;
    match (lang, p) {
        (Language::ZhCn, UnattendedPolicy::ReadOnly) => "只读模式",
        (Language::English, UnattendedPolicy::ReadOnly) => "Read-only",
        (Language::ZhCn, UnattendedPolicy::WorktreeSandbox) => "Worktree 沙箱",
        (Language::English, UnattendedPolicy::WorktreeSandbox) => "Worktree sandbox",
        (Language::ZhCn, UnattendedPolicy::PauseOnApproval) => "审批时暂停",
        (Language::English, UnattendedPolicy::PauseOnApproval) => "Pause on approval",
    }
}

pub fn inbox_kind_label(lang: Language, kind: akmux_protocol::AutomationInboxKind) -> &'static str
{
    use akmux_protocol::AutomationInboxKind;
    match (lang, kind) {
        (Language::ZhCn, AutomationInboxKind::ScheduleRun) => "定时任务",
        (Language::English, AutomationInboxKind::ScheduleRun) => "Schedule",
        (Language::ZhCn, AutomationInboxKind::ScheduledTaskPaused) => "已暂停任务",
        (Language::English, AutomationInboxKind::ScheduledTaskPaused) => "Paused Task",
    }
}

pub fn schedule_status_label(lang: Language, st: akmux_protocol::ScheduleRunStatus) -> &'static str
{
    use akmux_protocol::ScheduleRunStatus;
    match (lang, st) {
        (Language::ZhCn, ScheduleRunStatus::Pending) => "等待执行",
        (Language::English, ScheduleRunStatus::Pending) => "Pending",
        (Language::ZhCn, ScheduleRunStatus::Running) => "运行中",
        (Language::English, ScheduleRunStatus::Running) => "Running",
        (Language::ZhCn, ScheduleRunStatus::Completed) => "已完成",
        (Language::English, ScheduleRunStatus::Completed) => "Completed",
        (Language::ZhCn, ScheduleRunStatus::Failed) => "失败",
        (Language::English, ScheduleRunStatus::Failed) => "Failed",
        (Language::ZhCn, ScheduleRunStatus::Cancelled) => "已取消",
        (Language::English, ScheduleRunStatus::Cancelled) => "Cancelled",
    }
}

pub fn host_status_label(lang: Language, st: akmux_protocol::HostStatus) -> &'static str
{
    use akmux_protocol::HostStatus;
    match (lang, st) {
        (Language::ZhCn, HostStatus::Online) => "在线",
        (Language::English, HostStatus::Online) => "Online",
        (Language::ZhCn, HostStatus::Connecting) => "连接中…",
        (Language::English, HostStatus::Connecting) => "Connecting…",
        (Language::ZhCn, HostStatus::Offline) => "主机离线",
        (Language::English, HostStatus::Offline) => "Offline",
        (Language::ZhCn, HostStatus::OfflinePaused) => "离线已暂停",
        (Language::English, HostStatus::OfflinePaused) => "Offline (paused)",
        (Language::ZhCn, HostStatus::NeedsAttention) => "需要处理",
        (Language::English, HostStatus::NeedsAttention) => "Needs attention",
    }
}

pub fn console_level_label(lang: Language, lv: akmux_protocol::BrowserConsoleLevel) -> &'static str
{
    use akmux_protocol::BrowserConsoleLevel;
    match (lang, lv) {
        (Language::ZhCn, BrowserConsoleLevel::Error) => "错误",
        (Language::English, BrowserConsoleLevel::Error) => "error",
        (Language::ZhCn, BrowserConsoleLevel::Warning) => "警告",
        (Language::English, BrowserConsoleLevel::Warning) => "warn",
        (Language::ZhCn, BrowserConsoleLevel::Info) => "信息",
        (Language::English, BrowserConsoleLevel::Info) => "info",
        (Language::ZhCn, BrowserConsoleLevel::Debug) => "调试",
        (Language::English, BrowserConsoleLevel::Debug) => "debug",
        (Language::ZhCn, BrowserConsoleLevel::Log) => "日志",
        (Language::English, BrowserConsoleLevel::Log) => "log",
    }
}
