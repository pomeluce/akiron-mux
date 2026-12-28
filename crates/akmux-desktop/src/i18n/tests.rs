use akmux_protocol::{DiagnosticCode, HostInfo, HostKind, HostStatus, RpcError, RpcErrorCode, SlashCommandInfo, SlashCommandSource};

use super::*;

#[test]
fn host_local_name_and_builtin_slash_localization_work_in_both_languages()
{
    let local = HostInfo {
        host_id: "local".into(),
        display_name: "nixos".into(),
        kind: HostKind::Local,
        status: HostStatus::Online,
        transport: akmux_protocol::TransportMode::LocalIpc,
        os: "linux".into(),
        arch: "x86_64".into(),
        home_dir: "/home/a".into(),
        general_root_dir: "/home/a/.local/share/akmux/sessions".into(),
        daemon_version: "3.1.0".into(),
        protocol_version: akmux_protocol::PROTOCOL_VERSION,
        distribution: None,
        latency_ms: Some(0),
        status_reason: None,
        enabled_agents: vec![],
        registered_agents: vec![],
    };
    assert_eq!(host_display_name(Language::ZhCn, Some(&local)), "本地");
    assert_eq!(host_display_name(Language::English, Some(&local)), "Local");

    let builtin = SlashCommandInfo {
        name: "compact".into(),
        description: "Compact context".into(),
        source: SlashCommandSource::AgentBuiltin,
        agent: Some(akmux_protocol::AgentKind::Codex),
        argument_hint: None,
    };
    assert!(slash_command_description(Language::ZhCn, &builtin).contains("压缩"));

    let skill = SlashCommandInfo {
        name: "tdd".into(),
        description: "Keep English Skill Desc".into(),
        source: SlashCommandSource::Skill,
        agent: Some(akmux_protocol::AgentKind::Codex),
        argument_hint: None,
    };
    assert_eq!(slash_command_description(Language::ZhCn, &skill), "Keep English Skill Desc");

    for key in [
        "set.gen.theme",
        "set.gen.language",
        "set.gen.density",
        "set.gen.activity_mode",
        "set.ws.session_root",
        "set.auto.unattended",
        "menu.pin",
        "menu.copy_markdown",
        "composer.skill_title",
        "composer.ref_title",
    ] {
        assert!(!text(Language::ZhCn, key).is_empty(), "missing zh-CN key {key}");
        assert!(!text(Language::English, key).is_empty(), "missing en key {key}");
    }
}

#[test]
fn unified_error_formatter_hides_raw_internals_and_localizes_both_languages()
{
    let raw_serde = RpcError::new(RpcErrorCode::Internal, "serde_json error: unknown variant `Foo`, expected one of `Bar`");
    let zh = format_user_error(&raw_serde, Language::ZhCn);
    let en = format_user_error(&raw_serde, Language::English);
    assert!(!zh.contains("serde_json"));
    assert!(!en.contains("serde_json"));
    assert!(zh.contains("akmuxd"));
    assert!(en.contains("akmuxd"));

    let cef_err = format_error_message("CEF archive entry 'Release/libcef.so' exceeds size limit", Language::ZhCn);
    assert!(!cef_err.contains("libcef.so"));
    assert!(cef_err.contains("归档"));
    let cef_err_en = format_error_message("CEF archive entry 'Release/libcef.so' exceeds size limit", Language::English);
    assert!(!cef_err_en.contains("libcef.so"));
    assert!(cef_err_en.contains("Archive"));

    let diag_err = RpcError::new(RpcErrorCode::Conflict, "raw internal detail").with_diagnostic(DiagnosticCode::BrowserRuntimeDisabled);
    assert!(format_user_error(&diag_err, Language::ZhCn).contains("浏览器"));
    assert!(format_user_error(&diag_err, Language::English).contains("Browser"));
}
