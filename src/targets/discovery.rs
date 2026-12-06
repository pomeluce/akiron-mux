use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use crate::core::command::{CommandRunner, CommandSpec};
use crate::core::model::{now_rfc3339, AppConfig, CapabilityState, Target, TargetKind, TargetStatus, ToolDetection, ToolId, ANTIGRAVITY_MINIMUM_CLI_VERSION};
use crate::targets::exec::{version_at_least, TargetExecutor};
use crate::targets::io::TargetIo;
use crate::targets::paths::TargetPaths;

pub struct DiscoveryResult
{
    pub targets: Vec<Target>,
    pub warnings: Vec<String>,
    pub wsl_distros: Option<BTreeSet<String>>,
}

pub fn refresh_targets(config: &mut AppConfig, local_runner: Arc<dyn CommandRunner>, io: &dyn TargetIo) -> Vec<String>
{
    let discovered = discover_host_targets(local_runner.clone(), io);
    let mut warnings = merge_discovered_targets(config, discovered);

    // Detect tools after target metadata has been refreshed.
    let indexes: Vec<usize> = config
        .targets
        .iter()
        .enumerate()
        .filter(|(_, target)| target.status == TargetStatus::Ready)
        .map(|(index, _)| index)
        .collect();
    for index in indexes {
        let target = config.targets[index].clone();
        let executor = TargetExecutor::for_target(&target, local_runner.clone());
        for tool in ToolId::ALL {
            let detection = detect_tool(&target, tool, &executor, io);
            warnings.extend(detection.warnings.iter().cloned());
            config.targets[index].set_detection(detection);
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
            if target.kind == TargetKind::Wsl && !discovered_ids.contains(target.distribution.as_deref().unwrap_or("")) && target.status != TargetStatus::Missing {
                target.status = TargetStatus::Missing;
                target.status_reason = Some("The WSL distribution is not registered.".to_owned());
            }
        }
    }

    warnings
}

pub fn discover_host_targets(local_runner: Arc<dyn CommandRunner>, _io: &dyn TargetIo) -> DiscoveryResult
{
    let mut targets = Vec::new();
    #[allow(unused_mut)]
    let mut warnings = Vec::new();

    let native = native_target();
    targets.push(native);

    #[cfg(windows)]
    let wsl_distros = {
        let (wsl_targets, wsl_warnings, distros) = discover_wsl_targets(local_runner.clone());
        targets.extend(wsl_targets);
        warnings.extend(wsl_warnings);
        distros
    };
    #[cfg(not(windows))]
    let wsl_distros = {
        let _ = &local_runner;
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
    // Keep tools and applied state; they are owned by the user.
}

fn short_hash(value: &str) -> String
{
    crate::core::fingerprint::sha256_hex(value.as_bytes())[..8].to_owned()
}

#[cfg(windows)]
fn discover_wsl_targets(local_runner: Arc<dyn CommandRunner>) -> (Vec<Target>, Vec<String>, Option<BTreeSet<String>>)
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
        let decoded_stderr = decode_wsl_output(&output.stderr_bytes);
        let stderr = crate::core::redaction::redact_text(&decoded_stderr);
        if !stderr.contains("no installed distributions") && !stderr.contains("没有已安装的分发") && !stderr.contains("WSL") {
            warnings.push(format!("WSL discovery returned an error: {stderr}"));
        }
        return (targets, warnings, None);
    }

    let distros: Vec<WslDistro> = parse_wsl_list(&output.stdout_bytes)
        .into_iter()
        .filter(|distro| !matches!(distro.name.as_str(), "docker-desktop" | "docker-desktop-data"))
        .collect();
    let distro_names: BTreeSet<String> = distros.iter().map(|distro| distro.name.clone()).collect();
    for distro in distros {
        let user = run_wsl(
            &local_runner,
            &[
                "-d",
                &distro.name,
                "--exec",
                "/bin/sh",
                "-c",
                "PATH=\"$PATH:/run/current-system/sw/bin:/usr/bin:/bin\"; id -un",
            ],
        )
        .ok()
        .filter(|output| output.success())
        .map(|output| output.stdout.trim().to_owned())
        .filter(|user| !user.is_empty());
        let home = run_wsl(&local_runner, &["-d", &distro.name, "--exec", "/bin/sh", "-c", "printf %s \"$HOME\""])
            .ok()
            .filter(|output| output.success())
            .map(|output| output.stdout.trim().to_owned())
            .filter(|home| home.starts_with('/'));

        let (os_name, arch) = run_wsl(
            &local_runner,
            &[
                "-d",
                &distro.name,
                "--exec",
                "/bin/sh",
                "-c",
                "PATH=\"$PATH:/run/current-system/sw/bin:/usr/bin:/bin\"; uname -sm",
            ],
        )
        .ok()
        .filter(|output| output.success())
        .map(|output| {
            let mut parts = output.stdout.split_whitespace();
            (parts.next().map(str::to_lowercase), parts.next().map(ToOwned::to_owned))
        })
        .unwrap_or((None, None));

        let install_id = run_wsl(
            &local_runner,
            &[
                "-d",
                &distro.name,
                "--exec",
                "/bin/sh",
                "-c",
                "PATH=\"$PATH:/run/current-system/sw/bin:/usr/bin:/bin\"; cat /etc/machine-id 2>/dev/null || cat /var/lib/dbus/machine-id 2>/dev/null",
            ],
        )
        .ok()
        .filter(|output| output.success())
        .map(|output| output.stdout.trim().to_owned())
        .filter(|value| !value.is_empty());

        let (status, status_reason) = if let Some(home) = &home {
            if user.is_none() {
                (TargetStatus::NeedsAttention, Some("The default WSL user could not be resolved.".to_owned()))
            } else {
                let _ = home;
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
            user,
            home: home.unwrap_or_default(),
            os: os_name,
            arch,
            status,
            status_reason,
            tools: Default::default(),
            detections: Default::default(),
            install_id,
            extra: Default::default(),
        });
    }

    (targets, warnings, Some(distro_names))
}

#[cfg(windows)]
fn run_wsl(local_runner: &Arc<dyn CommandRunner>, args: &[&str]) -> std::result::Result<crate::core::command::CommandOutput, crate::core::command::CommandError>
{
    local_runner.run(&CommandSpec::new("wsl.exe").args(args.iter().copied()).timeout(Duration::from_secs(12)))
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
        let Some(version) = tokens.last().and_then(|token| token.parse::<u32>().ok()) else {
            continue;
        };
        let without_version = line[..line.len() - tokens.last().unwrap().len()].trim_end();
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

pub fn detect_tool(target: &Target, tool: ToolId, executor: &TargetExecutor, io: &dyn TargetIo) -> ToolDetection
{
    let paths = TargetPaths::new(target);
    let (executable_name, minimum) = match tool {
        ToolId::Antigravity => ("agy", Some(ANTIGRAVITY_MINIMUM_CLI_VERSION)),
        ToolId::Codex => ("codex", None),
        ToolId::ClaudeCode => ("claude", None),
    };
    let executable = executor.find_executable(executable_name);
    let probe = executable.as_deref().map(|path| executor.probe_version(path));
    let version = probe.as_ref().and_then(|result| result.version.clone());
    let installed = executable.is_some();
    let probe_notes = if installed && version.is_none() {
        probe.map(|result| result.notes).unwrap_or_default()
    } else {
        Vec::new()
    };
    let below_minimum = minimum.zip(version.as_deref()).is_some_and(|(minimum, version)| !version_at_least(version, minimum));

    let mut warnings = Vec::new();
    let mut reason = None;
    let mut capability = CapabilityState::Unknown;
    let version_unknown = installed && version.is_none();
    if version_unknown {
        warnings.push("The CLI version could not be parsed; check the installation.".to_owned());
    }
    if tool == ToolId::Antigravity {
        if !installed {
            reason = Some("agy CLI was not found".to_owned());
        } else if below_minimum {
            reason = Some(format!("agy CLI is older than the required version {}", minimum.unwrap_or_default()));
        } else if version_unknown {
            reason = Some("The agy CLI version could not be parsed; gateway capability is unknown.".to_owned());
        } else if target.is_windows_native() {
            capability = CapabilityState::Unsupported;
            reason = Some("The Windows-native agy CLI is not documented as supporting enterprise gateways.".to_owned());
        } else {
            capability = CapabilityState::Supported;
        }
        if let Some(admin) = paths.antigravity_admin() {
            if io.exists(&admin.host) {
                warnings.push(format!("{} has administrator gateway settings that take precedence over user settings", admin.native));
            }
        }
        if io.exists(&paths.antigravity_acp_settings().host) {
            warnings.push("Antigravity ACP settings exist; IDE integrations may require separate gateway configuration.".to_owned());
        }
        if let Some(override_value) = antigravity_env_override(executor) {
            warnings.push(format!("Environment variable {override_value} overrides the user settings file."));
        }
    }

    let config_paths = match tool {
        ToolId::Antigravity => paths.antigravity_settings.iter().map(|path| path.native.clone()).collect(),
        ToolId::Codex => vec![paths.codex_config.native.clone(), paths.codex_auth.native.clone(), paths.codex_catalog.native.clone()],
        ToolId::ClaudeCode => vec![paths.claude_settings.native.clone()],
    };

    ToolDetection {
        tool,
        installed,
        version,
        executable,
        below_minimum,
        minimum_version: minimum.map(ToOwned::to_owned),
        capability,
        reason,
        config_paths,
        warnings,
        probe_notes,
        checked_at: Some(now_rfc3339()),
        extra: Default::default(),
    }
}

fn antigravity_env_override(executor: &TargetExecutor) -> Option<String>
{
    const KEYS: [&str; 4] = ["AGY_LLM_GATEWAY_URL", "AGY_LLM_GATEWAY_API_KEY", "AGY_LLM_GATEWAY_WIRE_PROTOCOL", "AGY_LLM_GATEWAY_MODELS"];
    if executor.target().kind == TargetKind::Native {
        return KEYS.into_iter().find(|key| std::env::var(key).is_ok_and(|value| !value.is_empty())).map(ToOwned::to_owned);
    }
    let script = "for k in AGY_LLM_GATEWAY_URL AGY_LLM_GATEWAY_API_KEY AGY_LLM_GATEWAY_WIRE_PROTOCOL AGY_LLM_GATEWAY_MODELS; do eval \"v=\\${$k:-}\"; if [ -n \"$v\" ]; then printf '%s\\n' \"$k\"; break; fi; done";
    if let Ok(output) = executor.run(&CommandSpec::new("/bin/sh").args(["-lc", script]).timeout(Duration::from_secs(3))) {
        if output.success() {
            let found = output.stdout.lines().map(str::trim).find(|line| KEYS.contains(line));
            if let Some(key) = found {
                return Some(key.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests
{
    use super::*;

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
    fn merges_wsl_reinstall_and_marks_vanished_distros_missing()
    {
        let mut config = AppConfig::default();
        let mut ubuntu = make_wsl_target("wsl:Ubuntu", "Ubuntu", Some("old-install-id"));
        ubuntu.tools.codex.active_profile_id = Some("saved-prof".to_owned());
        let debian = make_wsl_target("wsl:Debian", "Debian", Some("deb-id"));
        config.targets.push(ubuntu);
        config.targets.push(debian);

        let discovered = DiscoveryResult {
            targets: vec![make_wsl_target("wsl:Ubuntu", "Ubuntu", Some("new-install-id"))],
            warnings: Vec::new(),
            wsl_distros: Some(BTreeSet::from(["Ubuntu".to_owned()])),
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

        let missing_debian = config.targets.iter().find(|t| t.id == "wsl:Debian").unwrap();
        assert_eq!(missing_debian.status, TargetStatus::Missing);
        assert!(missing_debian.status_reason.as_deref().unwrap_or("").contains("not registered"));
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
}
