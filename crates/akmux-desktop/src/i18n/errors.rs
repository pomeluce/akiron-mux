//! Unified user-facing bilingual error formatting without leaking raw internal error strings.

use akmux_protocol::{DiagnosticCode, RpcError, RpcErrorCode};

use super::{pick, Language};

/// Unified, fully localized user-facing error formatter (`#4`).
/// Never exposes raw Rust/serde/SQLite stack strings; maps diagnostics, RPC codes, and known
/// failure categories to clear bilingual copy (with only a brief safe case label when helpful).
pub fn format_user_error(err: &RpcError, lang: Language) -> String
{
    if let Some(diag) = err.diagnostic {
        return match diag {
            DiagnosticCode::BrowserRuntimeDisabled => pick(
                lang,
                "内置浏览器运行时未启用，请前往「设置 → 浏览器」开启并下载 Chromium。",
                "Built-in browser runtime is disabled. Enable and download Chromium in Settings → Browser.",
            ),
            DiagnosticCode::SessionLockedInOtherApp => pick(
                lang,
                "该会话已在另一个应用中打开，请先在那边关闭，或点击「创建聊天分支」继续。",
                "This session is open in another app. Close it there first or fork the chat to continue.",
            ),
            DiagnosticCode::CliNotFound => pick(
                lang,
                "未检测到对应的 Agent CLI，请确认已安装并加入 PATH。",
                "Agent CLI not found on this Host. Install it and ensure it is in PATH.",
            ),
            DiagnosticCode::CliVersionBelowMinimum => pick(
                lang,
                "当前 Agent CLI 版本过低，请升级到受支持版本后再试。",
                "Agent CLI version is below the minimum supported version. Please upgrade.",
            ),
            DiagnosticCode::CliVersionUnknown => pick(
                lang,
                "无法识别当前 Agent CLI 版本号，请检查 CLI 安装状态。",
                "Could not determine Agent CLI version. Check the CLI installation.",
            ),
            DiagnosticCode::AntigravityGatewayUnsupportedWindows => pick(
                lang,
                "Windows 原生环境暂不支持 Antigravity Gateway，建议通过 WSL 主机使用。",
                "Antigravity Gateway is not supported natively on Windows; use a WSL Host instead.",
            ),
            DiagnosticCode::AntigravityAdminSettingsPresent => pick(
                lang,
                "检测到 Antigravity 系统级管理员配置，部分设置可能无法覆盖。",
                "Antigravity admin-managed settings detected; some options may be locked.",
            ),
            DiagnosticCode::AntigravityAcpSettingsPresent => pick(
                lang,
                "检测到 Antigravity ACP 配置文件，请确认与当前供应商配置无冲突。",
                "Antigravity ACP configuration detected; check for conflicts with provider settings.",
            ),
            DiagnosticCode::AntigravityEnvOverride => pick(
                lang,
                "检测到环境变量正在覆盖 Antigravity 接口配置。",
                "Environment variables are overriding Antigravity endpoint settings.",
            ),
            DiagnosticCode::CredentialStoreUnavailable => pick(
                lang,
                "系统凭据存储不可用，请启用主机密钥库或临时提供密钥。",
                "OS credential store is unavailable. Use Host Vault or transient apply.",
            ),
            DiagnosticCode::HostVaultLocked => pick(
                lang,
                "主机密钥库已锁定，请前往「设置 → 模型供应商」解锁后再试。",
                "Host vault is locked. Unlock it in Settings → Models & Providers.",
            ),
            DiagnosticCode::ExternalManagedConflict => pick(
                lang,
                "检测到原生配置文件已被外部修改，请预览变更或选择强制覆盖。",
                "Native configuration drift detected. Review the diff or choose force override.",
            ),
            DiagnosticCode::CorruptNativeFile => pick(
                lang,
                "原生配置文件格式损坏，无法自动解析。",
                "Native configuration file is malformed and could not be parsed.",
            ),
            DiagnosticCode::ApprovalTimedOut => pick(lang, "权限审批已超时，操作未执行。", "Approval request timed out; action was not executed."),
            DiagnosticCode::SchedulePausedOrphan => pick(
                lang,
                "关联的项目或会话已删除/归档，定时任务已自动暂停。",
                "Linked project or thread was removed or archived; scheduled task paused.",
            ),
            DiagnosticCode::ActiveTurnsNotRestarted => pick(
                lang,
                "当前仍有进行中的对话任务，配置生效将在新对话或任务完成后应用。",
                "Active turns are still running; changes will apply to new turns once finished.",
            ),
        }
        .to_owned();
    }

    if let Some(mapped) = classify_known_error_text(&err.message, lang) {
        return mapped;
    }

    match err.code {
        RpcErrorCode::Unauthorized => pick(lang, "操作未获授权：此操作仅支持在本地主机执行或权限不足。", "Action not authorized on this Host session.").to_owned(),
        RpcErrorCode::VaultLocked => pick(lang, "主机密钥库未解锁，请先在设置中解锁密钥库。", "Host vault is locked. Unlock it in Settings first.").to_owned(),
        RpcErrorCode::NotFound => pick(lang, "未找到请求的资源，可能已被移动或删除。", "Requested item was not found.").to_owned(),
        RpcErrorCode::Conflict => pick(lang, "操作冲突，请刷新状态后重试。", "Operation conflict. Refresh and try again.").to_owned(),
        RpcErrorCode::Timeout => pick(lang, "请求超时，请检查网络连接或稍后重试。", "Request timed out. Check connection and try again.").to_owned(),
        RpcErrorCode::Cancelled => pick(lang, "操作已取消。", "Operation cancelled.").to_owned(),
        RpcErrorCode::Unsupported => pick(lang, "当前主机或配置暂不支持此操作。", "This operation is not supported on the current Host.").to_owned(),
        RpcErrorCode::InvalidRequest => pick(lang, "输入参数无效，请检查填写内容后重试。", "Invalid input parameters. Please check your entries.").to_owned(),
        RpcErrorCode::Internal => pick(lang, "后台服务处理失败，请稍后重试。", "Background service error. Please try again.").to_owned(),
    }
}

/// Formats a standalone error string (e.g. browser download error, turn error, client error) into
/// a clean localized user-facing message without leaking raw Rust internals (`#4`).
pub fn format_error_message(raw: &str, lang: Language) -> String
{
    if let Some(mapped) = classify_known_error_text(raw, lang) {
        return mapped;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return pick(lang, "操作失败，请稍后重试。", "Operation failed. Please try again.").to_owned();
    }
    // If the message is already clean localized Chinese in ZhCn mode, keep concise form
    if lang == Language::ZhCn && trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) && !trimmed.contains("RpcError") && !trimmed.contains("serde") {
        return truncate_error_text(trimmed, 160);
    }
    pick(
        lang,
        "操作未能完成，请检查配置或网络连接后重试。",
        "Operation could not be completed. Check settings or network and try again.",
    )
    .to_owned()
}

fn classify_known_error_text(raw: &str, lang: Language) -> Option<String>
{
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let hit = |zh: &str, en: &str| Some(pick(lang, zh, en).to_owned());

    if lower.contains("unknown variant") && lower.contains("expected one of") {
        return hit(
            "后台 akmuxd 版本较旧，暂不支持此功能，请重启 akmuxd 后重试。",
            "Running akmuxd daemon is outdated; restart akmuxd and retry.",
        );
    }
    if crate::timeline_model::is_quota_or_rate_limit_text(raw) {
        let concise = truncate_error_text(raw.trim(), 200);
        return Some(match lang {
            Language::ZhCn => format!("订阅用量已达上限（已触发限流）：{concise}"),
            Language::English => format!("Subscription quota / rate limit reached: {concise}"),
        });
    }
    if lower.contains("wsl_akmuxd_not_found") {
        return hit(
            "WSL 中未找到可执行的 akmuxd 或正在运行的 akmuxd.sock，请先在 WSL 中安装或启动 akmuxd。",
            "No runnable akmuxd binary or active akmuxd.sock found in WSL. Install or start akmuxd inside WSL and try again.",
        );
    }
    if lower.contains("wsl deploy error") || lower.contains("failed to deploy akmuxd to wsl") {
        return hit(
            "向 WSL 部署 akmuxd 失败，请检查 WSL 发行版状态与权限。",
            "Failed to deploy akmuxd into WSL. Check WSL distribution status and permissions.",
        );
    }
    if lower.contains("bridge handshake failed") || lower.contains("invalid bridge magic header") {
        return hit(
            "WSL / SSH 桥接握手失败，请确认目标环境中 akmuxd 可正常运行且启动脚本无额外输出。",
            "WSL / SSH bridge handshake failed. Verify akmuxd runs cleanly in the target environment.",
        );
    }
    if lower.contains("built-in browser runtime is disabled") {
        return hit(
            "内置浏览器运行时未启用，请前往「设置 → 浏览器」开启并下载 Chromium。",
            "Built-in browser runtime is disabled. Enable and download Chromium in Settings → Browser.",
        );
    }
    if lower.contains("no managed chromium") || lower.contains("no chromium/chrome executable found") || lower.contains("cef runtime not installed") {
        return hit(
            "尚未安装内置独立 Chromium 运行时，请前往「设置 → 浏览器」下载。",
            "Embedded Chromium runtime is not installed. Download it in Settings → Browser.",
        );
    }
    if lower.contains("exceeds size limit") || lower.contains("exceeded extracted size limit") || lower.contains("exceeded 550 mb") || lower.contains("size limit") {
        return hit("归档文件超出安全大小限制，下载或解压已中止。", "Archive exceeded safety size limit and was aborted.");
    }
    if lower.contains("sha-1 mismatch") || lower.contains("checksum") {
        return hit(
            "下载包校验失败（文件可能不完整），请重新下载。",
            "Download integrity verification failed. Please retry the download.",
        );
    }
    if lower.contains("download cancelled") {
        return hit("下载已取消。", "Download cancelled.");
    }
    if lower.contains("cef runtime download timed out") {
        return hit(
            "内置 Chromium 运行时下载超时，请检查网络连接或代理设置后重试。",
            "Embedded Chromium download timed out. Check your network or proxy settings and retry.",
        );
    }
    if lower.contains("akmux-cef-host") && lower.contains("not found") {
        return hit(
            "未找到 akmux-cef-host 辅助进程，请在当前主机安装或构建 akmux-cef-host（与 akmuxd 同目录或加入 PATH）。",
            "akmux-cef-host helper binary not found on this Host. Install or build akmux-cef-host next to akmuxd or in PATH.",
        );
    }
    if lower.contains("akmux-cef-host") && (lower.contains("exited early") || lower.contains("timed out") || lower.contains("control")) {
        return hit(
            "内置 Chromium 渲染进程启动失败，请前往「设置 → 浏览器」检查运行时或确认当前主机已正确安装 akmux-cef-host。",
            "Embedded Chromium renderer failed to start. Check the runtime in Settings → Browser or verify akmux-cef-host on this Host.",
        );
    }
    if lower.contains("patchelf") || lower.contains("akmux_elf_interpreter") {
        return hit(
            "当前 Linux 环境缺少运行时链接配置，无法初始化内置 Chromium。",
            "Linux runtime linker patching failed while preparing embedded Chromium.",
        );
    }
    if lower.contains("already open in another") || lower.contains("session is locked") || lower.contains("conversation is locked") {
        return hit(
            "该会话已在另一个应用中打开，请先在那边关闭，或点击「创建聊天分支」继续。",
            "This session is open in another app. Close it there first or fork the chat to continue.",
        );
    }
    if lower.contains("manifest.json") {
        return hit(
            "所选目录或扩展包缺少有效的 manifest.json 文件。",
            "Selected folder or archive does not contain a valid manifest.json.",
        );
    }
    if lower.contains("skill.md") {
        return hit("所选技能包缺少有效的 SKILL.md 文件。", "Selected skill package is missing a valid SKILL.md file.");
    }
    if lower.contains("is disabled on this host") || lower.contains("no agents enabled") || lower.contains("was disabled in settings") {
        return hit(
            "当前主机未启用该智能体，请前往「设置 → 智能体」开启。",
            "This Agent is disabled on the current Host. Enable it in Settings → Agents.",
        );
    }
    if lower.contains("not a git repository") {
        return hit("当前目录不是 Git 仓库。", "Current folder is not a Git repository.");
    }
    if lower.contains("uncommitted") || lower.contains("dirty") {
        return hit("当前工作区存在未提交改动，请先处理后再操作。", "Working tree has uncommitted changes.");
    }
    if lower.contains("merge") && lower.contains("conflict") {
        return hit("Git 合并存在冲突，请先解决冲突。", "Git merge conflict detected. Resolve conflicts first.");
    }
    if lower.contains("provider manager not configured") || lower.contains("secure credential store is not configured") {
        return hit(
            "当前主机未初始化凭证存储服务，请重启应用后重试。",
            "Credential store is not initialized on this Host. Restart the app and retry.",
        );
    }
    if lower.contains("vault") && lower.contains("lock") {
        return hit(
            "主机密钥库已锁定，请前往「设置 → 模型供应商」解锁。",
            "Host vault is locked. Unlock it in Settings → Models & Providers.",
        );
    }
    if lower.contains("requires https") || lower.contains("unsupported download scheme") || lower.contains("invalid url") || lower.contains("valid http") {
        return hit(
            "链接格式无效或不支持该协议，请使用有效的 HTTPS 地址。",
            "Invalid URL or unsupported protocol. Use a valid HTTPS URL.",
        );
    }
    if lower.contains("curl") || lower.contains("download failed") || lower.contains("connection refused") || lower.contains("failed to connect") || lower.contains("broken pipe") {
        return hit(
            "网络连接失败或服务无响应，请检查网络、代理设置或重启后台服务。",
            "Network connection failed or service unreachable. Check network/proxy settings.",
        );
    }
    if lower.contains("already resolved or unknown") || (lower.contains("approval") && (lower.contains("expired") || lower.contains("conflict"))) {
        return hit("该审批请求已过期或已处理，已同步最新状态。", "Approval request already expired or resolved.");
    }
    if lower.contains("session busy") || lower.contains("already has an active turn") || lower.contains("prompt already in progress") {
        return hit(
            "当前会话仍有进行中的任务，请等待完成或点击停止后重试。",
            "Session still has an active turn. Wait for it to finish or stop it first.",
        );
    }
    if lower.contains("exited before responding") || lower.contains("closed stdout unexpectedly") || lower.contains("terminated before response") {
        return hit(
            "后台 Agent 进程意外退出，请重试以自动恢复会话。",
            "Background Agent process exited unexpectedly. Retry to resume the session.",
        );
    }
    if lower.contains("agent protocol error") {
        return hit(
            "Agent 协议响应异常，会话已重置，请重新发送消息。",
            "Agent protocol error; session has been reset. Please resend your message.",
        );
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return hit("操作超时，请稍后重试。", "Operation timed out. Please try again.");
    }
    if lower.contains("outside") && (lower.contains("workspace") || lower.contains("registered") || lower.contains("escapes")) {
        return hit("路径超出当前授权工作区范围，已拒绝访问。", "Path is outside authorized workspace boundaries.");
    }
    if lower.contains("local host session") {
        return hit(
            "出于安全限制，该操作仅允许在本地主机上执行。",
            "For security, this operation requires a local Host session.",
        );
    }
    if lower.contains("already exists") {
        return hit("目标名称已存在，请更换名称后重试。", "Target already exists. Choose another name.");
    }
    if lower.contains("no active host") || lower.contains("no target host") {
        return hit("当前未连接到可用主机，请检查连接状态。", "No active Host connected.");
    }
    None
}

fn truncate_error_text(s: &str, max_chars: usize) -> String
{
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use crate::timeline_model::{is_quota_or_rate_limit_text, is_standalone_quota_alert_markdown};

    #[test]
    fn classifies_and_formats_subscription_quota_rate_limit_messages()
    {
        let agy_quota = "RESOURCE_EXHAUSTED (code 429): Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 1h1m23s.";
        assert!(is_quota_or_rate_limit_text(agy_quota));
        assert!(is_standalone_quota_alert_markdown(agy_quota));

        let zh = format_error_message(agy_quota, Language::ZhCn);
        assert!(zh.contains("订阅用量已达上限"));
        assert!(zh.contains("Individual quota reached"));
        assert!(zh.contains("Resets in 1h1m23s"));

        // Normal multi-line prose or fenced code mentioning rate limits must NOT be misclassified as an error card.
        let code_reply = "Here is how to handle it:\n```rust\n// Individual quota reached\n```";
        assert!(!is_standalone_quota_alert_markdown(code_reply));
    }
}
