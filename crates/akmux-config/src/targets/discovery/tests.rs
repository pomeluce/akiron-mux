use super::wsl::{indicates_no_running_wsl_distros, indicates_no_wsl_distros, parse_wsl_metadata, parse_wsl_running_list, should_probe_wsl_distro};
use super::*;
use crate::core::command::CommandSpec;
use crate::core::model::{CapabilityState, ToolDetection, ANTIGRAVITY_MINIMUM_CLI_VERSION};
use crate::targets::paths::TargetPaths;

#[test]
fn parses_utf16_wsl_listing()
{
    let text = "  NAME      STATE           VERSION\r\n* Ubuntu    Running         2\r\n  Debian    Stopped         2\r\n";
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let distros = parse_wsl_list(&bytes);
    assert_eq!(distros.len(), 2);
    assert_eq!(distros[0].name, "Ubuntu");
    assert_eq!(distros[0].state, "Running");
    assert_eq!(distros[0].version, Some(2));
    assert_eq!(distros[1].name, "Debian");
}

#[test]
fn parses_names_with_spaces()
{
    let text = "NAME STATE VERSION\nUbuntu 24.04 Running 2\n";
    let distros = parse_wsl_list(text.as_bytes());
    assert_eq!(distros[0].name, "Ubuntu 24.04");
}

#[test]
fn parses_localized_multiword_wsl_states_and_ignores_help_lines()
{
    let text = "  名称              状态            版本\n* Ubuntu-22.04    正在运行        2\n  Arch Linux      Not Running     2\n有关详细信息，请访问 https://aka.ms/wsl\n";
    let distros = parse_wsl_list(text.as_bytes());
    assert_eq!(distros.len(), 2);
    assert_eq!(distros[0].name, "Ubuntu-22.04");
    assert_eq!(distros[0].state, "正在运行");
    assert_eq!(distros[0].version, Some(2));
    assert_eq!(distros[1].name, "Arch Linux");
    assert_eq!(distros[1].state, "Not Running");
    assert_eq!(distros[1].version, Some(2));
}

fn make_wsl_target(id: &str, distro: &str, install_id: Option<&str>) -> Target
{
    Target {
        id: id.to_owned(),
        kind: TargetKind::Wsl,
        display_name: format!("WSL {distro}"),
        distribution: Some(distro.to_owned()),
        user: Some("alice".to_owned()),
        home: "/home/alice".to_owned(),
        os: Some("linux".to_owned()),
        arch: Some("x86_64".to_owned()),
        status: TargetStatus::Ready,
        status_reason: None,
        tools: Default::default(),
        detections: Default::default(),
        install_id: install_id.map(ToOwned::to_owned),
        extra: Default::default(),
    }
}

#[test]
fn merges_wsl_reinstall_and_reconciles_vanished_distros()
{
    let mut config = AppConfig::default();
    let mut ubuntu = make_wsl_target("wsl:Ubuntu", "Ubuntu", Some("old-install-id"));
    ubuntu.tools.codex.active_profile_id = Some("saved-prof".to_owned());
    let mut debian_with_state = make_wsl_target("wsl:Debian", "Debian", Some("deb-id"));
    debian_with_state.tools.antigravity.active_profile_id = Some("deb-prof".to_owned());
    let empty_arch = make_wsl_target("wsl:Arch", "Arch", Some("arch-id"));
    let mut empty_alpine = make_wsl_target("wsl:Alpine", "Alpine", Some("old-alpine-id"));
    empty_alpine.set_detection(ToolDetection {
        tool: ToolId::Codex,
        installed: true,
        version: Some("0.1.0".to_owned()),
        executable: Some("/usr/bin/codex".to_owned()),
        below_minimum: false,
        minimum_version: None,
        capability: CapabilityState::Supported,
        reason: None,
        config_paths: Vec::new(),
        warnings: Vec::new(),
        probe_notes: Vec::new(),
        checked_at: None,
        extra: Default::default(),
    });
    config.targets.push(ubuntu);
    config.targets.push(debian_with_state);
    config.targets.push(empty_arch);
    config.targets.push(empty_alpine);

    let mut new_ubuntu_target = make_wsl_target("wsl:Ubuntu", "Ubuntu", Some("new-install-id"));
    new_ubuntu_target.set_detection(ToolDetection {
        tool: ToolId::Codex,
        installed: true,
        version: Some("0.2.0".to_owned()),
        executable: Some("/usr/local/bin/codex".to_owned()),
        below_minimum: false,
        minimum_version: None,
        capability: CapabilityState::Supported,
        reason: None,
        config_paths: Vec::new(),
        warnings: Vec::new(),
        probe_notes: Vec::new(),
        checked_at: None,
        extra: Default::default(),
    });
    let new_alpine_target = make_wsl_target("wsl:Alpine", "Alpine", Some("new-alpine-id"));

    let discovered = DiscoveryResult {
        targets: vec![new_ubuntu_target, new_alpine_target],
        warnings: Vec::new(),
        wsl_distros: Some(BTreeSet::from(["Ubuntu".to_owned(), "Alpine".to_owned()])),
    };
    merge_discovered_targets(&mut config, discovered);

    let old_ubuntu = config.targets.iter().find(|t| t.id == "wsl:Ubuntu").unwrap();
    assert_eq!(old_ubuntu.status, TargetStatus::Missing);
    assert!(old_ubuntu.status_reason.as_deref().unwrap_or("").contains("reinstalled"));
    assert_eq!(old_ubuntu.tools.codex.active_profile_id.as_deref(), Some("saved-prof"));

    let new_ubuntu = config
        .targets
        .iter()
        .find(|t| t.id.starts_with("wsl:Ubuntu#") && t.install_id.as_deref() == Some("new-install-id"))
        .unwrap();
    assert_eq!(new_ubuntu.status, TargetStatus::Ready);
    assert!(new_ubuntu.display_name.ends_with("(new)"));
    assert_eq!(new_ubuntu.detection(ToolId::Codex).and_then(|d| d.version.as_deref()), Some("0.2.0"));

    let missing_debian = config.targets.iter().find(|t| t.id == "wsl:Debian").unwrap();
    assert_eq!(missing_debian.status, TargetStatus::Missing);
    assert!(missing_debian.status_reason.as_deref().unwrap_or("").contains("not registered"));

    // Unregistered WSL distro without user state is pruned completely.
    assert!(config.targets.iter().all(|t| t.id != "wsl:Arch"));

    // Reinstalled WSL distro without user state is updated in place without creating a Missing duplicate.
    let alpine_targets: Vec<_> = config.targets.iter().filter(|t| t.distribution.as_deref() == Some("Alpine")).collect();
    assert_eq!(alpine_targets.len(), 1);
    assert_eq!(alpine_targets[0].id, "wsl:Alpine");
    assert_eq!(alpine_targets[0].install_id.as_deref(), Some("new-alpine-id"));
}

#[test]
fn recognizes_empty_wsl_distro_and_running_messages()
{
    assert!(indicates_no_wsl_distros(
        "Windows Subsystem for Linux has no installed distributions.\nUse 'wsl.exe --install'"
    ));
    assert!(indicates_no_wsl_distros("适用于 Linux 的 Windows 子系统没有已安装的分发。"));
    assert!(!indicates_no_wsl_distros("unknown fatal error"));

    assert!(indicates_no_running_wsl_distros("There are no running distributions."));
    assert!(indicates_no_running_wsl_distros("没有正在运行的分发。"));
    assert!(!indicates_no_running_wsl_distros("Ubuntu\nDebian\n"));
}

#[test]
fn parses_utf16_running_wsl_list()
{
    let text = "* NixOS\r\n  Ubuntu-24.04\r\n  stale\r\n";
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let known = BTreeSet::from(["NixOS".to_owned(), "Debian".to_owned(), "Ubuntu-24.04".to_owned()]);
    let running = parse_wsl_running_list(&bytes, &known);
    assert_eq!(running, BTreeSet::from(["NixOS".to_owned(), "Ubuntu-24.04".to_owned()]));
}

#[test]
fn parses_batched_wsl_metadata_safely()
{
    let normal = "USER=marcus\nHOME=/home/marcus\nUNAME=Linux x86_64\nMACHINE_ID=abc123\n";
    let meta = parse_wsl_metadata(normal);
    assert_eq!(meta.user.as_deref(), Some("marcus"));
    assert_eq!(meta.home.as_deref(), Some("/home/marcus"));
    assert_eq!(meta.os.as_deref(), Some("linux"));
    assert_eq!(meta.arch.as_deref(), Some("x86_64"));
    assert_eq!(meta.install_id.as_deref(), Some("abc123"));

    let spaces_and_missing = "banner line\nUSER=jane\nHOME=/home/jane doe\nUNAME=Linux aarch64\nMACHINE_ID=\n";
    let meta2 = parse_wsl_metadata(spaces_and_missing);
    assert_eq!(meta2.user.as_deref(), Some("jane"));
    assert_eq!(meta2.home.as_deref(), Some("/home/jane doe"));
    assert_eq!(meta2.os.as_deref(), Some("linux"));
    assert_eq!(meta2.arch.as_deref(), Some("aarch64"));
    assert_eq!(meta2.install_id, None);
}

#[test]
fn should_probe_wsl_distro_avoids_cold_boot_only_for_cached_stopped_distros_on_startup()
{
    let cached = BTreeSet::from(["NixOS".to_owned()]);
    let running = BTreeSet::from(["Debian".to_owned()]);
    let startup = RefreshOptions { probe_stopped_wsl: false };
    let manual = RefreshOptions { probe_stopped_wsl: true };

    assert!(!should_probe_wsl_distro("NixOS", startup, Some(&running), &cached));
    assert!(should_probe_wsl_distro("Ubuntu", startup, Some(&running), &cached));
    assert!(should_probe_wsl_distro("Debian", startup, Some(&running), &cached));
    assert!(should_probe_wsl_distro("NixOS", startup, None, &cached));
    assert!(should_probe_wsl_distro("NixOS", manual, Some(&running), &cached));
}

#[derive(Debug)]
struct StubAgyRunner;

impl CommandRunner for StubAgyRunner
{
    fn run(&self, spec: &CommandSpec) -> std::result::Result<crate::core::command::CommandOutput, crate::core::command::CommandError>
    {
        let stdout = if spec.program == "/bin/sh" && spec.args.iter().any(|a| a == "agy") {
            "__AKMUX_EXE__\n/usr/local/bin/agy\n".to_owned()
        } else if spec.program == "/usr/local/bin/agy" && spec.args.iter().any(|a| a == "--version") {
            "agy 1.0.0\n".to_owned()
        } else {
            String::new()
        };
        Ok(crate::core::command::CommandOutput {
            status: Some(0),
            stdout,
            stdout_bytes: Vec::new(),
            stderr: String::new(),
            stderr_bytes: Vec::new(),
            truncated: false,
        })
    }
}

#[test]
fn detect_tool_reports_below_minimum_and_antigravity_admin_and_acp_warnings()
{
    let target = make_wsl_target("wsl:Ubuntu", "Ubuntu", Some("id-1"));
    let paths = TargetPaths::new(&target);
    let io = crate::targets::io::MemoryTargetIo::new();
    if let Some(admin) = paths.antigravity_admin() {
        io.insert(admin.host, b"{}");
    }
    io.insert(paths.antigravity_acp_settings().host, b"{}");

    let executor = TargetExecutor::with_runner(&target, Arc::new(StubAgyRunner));
    let detection = detect_tool(&target, ToolId::Antigravity, &executor, &io);

    assert!(detection.installed);
    assert!(detection.below_minimum);
    assert_eq!(detection.version.as_deref(), Some("1.0.0"));
    assert!(detection.reason.as_deref().unwrap_or("").contains(ANTIGRAVITY_MINIMUM_CLI_VERSION));
    assert!(detection.warnings.iter().any(|w| w.contains("administrator gateway settings")));
    assert!(detection.warnings.iter().any(|w| w.contains("ACP settings exist")));
}
