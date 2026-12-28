use std::time::Duration;

use crate::core::command::CommandSpec;
use crate::core::model::{now_rfc3339, CapabilityState, Target, TargetKind, ToolDetection, ToolId, ANTIGRAVITY_MINIMUM_CLI_VERSION};
use crate::targets::exec::{version_at_least, TargetExecutor};
use crate::targets::io::TargetIo;
use crate::targets::paths::TargetPaths;

pub fn detect_tool(target: &Target, tool: ToolId, executor: &TargetExecutor, io: &dyn TargetIo) -> ToolDetection
{
    let paths = TargetPaths::new(target);
    let (executable_name, minimum) = match tool {
        ToolId::Antigravity => ("agy", Some(ANTIGRAVITY_MINIMUM_CLI_VERSION)),
        ToolId::Codex => ("codex", None),
        ToolId::Pi => ("pi", None),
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
        ToolId::Pi => vec![paths.pi_models.native.clone(), paths.pi_auth.native.clone(), paths.pi_settings.native.clone()],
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
