use std::path::PathBuf;

use crate::core::model::{Target, TargetKind, ToolId};

/// A path in two forms: the form the CLI sees inside the target, and the form
/// the GUI process uses for file I/O.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPair
{
    pub native: String,
    pub host: PathBuf,
}

impl PathPair
{
    pub fn display(&self) -> &str
    {
        &self.native
    }
}

#[derive(Clone, Debug)]
pub struct TargetPaths
{
    target: Target,
    pub home: String,
    pub antigravity_settings: Vec<PathPair>,
    pub codex_config: PathPair,
    pub codex_auth: PathPair,
    pub codex_catalog: PathPair,
    pub pi_models: PathPair,
    pub pi_auth: PathPair,
    pub pi_settings: PathPair,
}

impl TargetPaths
{
    pub fn new(target: &Target) -> Self
    {
        let home = target.home.trim_end_matches(['/', '\\']).to_owned();
        let antigravity_primary = Self::pair(target, join_native(&home, ".antigravity/settings.json"));
        let antigravity_legacy = Self::pair(target, join_native(&home, ".gemini/config/config.json"));
        let codex_config = Self::pair(target, join_native(&home, ".codex/config.toml"));
        let codex_auth = Self::pair(target, join_native(&home, ".codex/auth.json"));
        let codex_catalog = Self::pair(target, join_native(&home, ".codex/akmux/models.json"));
        let pi_models = Self::pair(target, join_native(&home, ".pi/agent/models.json"));
        let pi_auth = Self::pair(target, join_native(&home, ".pi/agent/auth.json"));
        let pi_settings = Self::pair(target, join_native(&home, ".pi/agent/settings.json"));

        Self {
            target: target.clone(),
            home,
            antigravity_settings: vec![antigravity_primary, antigravity_legacy],
            codex_config,
            codex_auth,
            codex_catalog,
            pi_models,
            pi_auth,
            pi_settings,
        }
    }

    fn pair(target: &Target, native: String) -> PathPair
    {
        let host = host_path_for_native(target, &native);
        PathPair { native, host }
    }

    pub fn for_tool(&self, tool: ToolId) -> Vec<PathPair>
    {
        match tool {
            ToolId::Antigravity => self.antigravity_settings.clone(),
            ToolId::Codex => vec![self.codex_config.clone(), self.codex_auth.clone(), self.codex_catalog.clone()],
            ToolId::Pi => vec![self.pi_models.clone(), self.pi_auth.clone(), self.pi_settings.clone()],
        }
    }

    pub fn antigravity_default(&self) -> &PathPair
    {
        &self.antigravity_settings[0]
    }

    pub fn antigravity_admin(&self) -> Option<PathPair>
    {
        let native = if self.target.kind == TargetKind::Wsl {
            "/etc/antigravity/admin_settings.json".to_owned()
        } else {
            expand_windows_env(target_admin_path()?)
        };
        Some(PathPair {
            host: host_path_for_native(&self.target, &native),
            native,
        })
    }

    pub fn antigravity_acp_settings(&self) -> PathPair
    {
        let native = join_native(&self.home, ".gemini/antigravity-acp/settings.json");
        PathPair {
            host: host_path_for_native(&self.target, &native),
            native,
        }
    }
}

/// Builds a Windows UNC path for a WSL native path, rejecting traversal or backslashes.
pub fn wsl_unc_path(distro: &str, native: &str) -> Option<PathBuf>
{
    let safe_distro = !distro.is_empty() && !distro.contains('/') && !distro.contains('\\') && !distro.contains("..") && !distro.chars().any(char::is_control);
    let safe_native = native.starts_with('/') && !native.contains('\\') && !native.chars().any(char::is_control) && !native.split('/').any(|seg| seg == "..");
    if !safe_distro || !safe_native {
        return None;
    }
    Some(PathBuf::from(format!(r"\\wsl.localhost\{}{}", distro, native.replace('/', "\\"))))
}

/// The `target` argument is only needed to select the correct WSL UNC host
/// path. Callers that already have a `TargetPaths` use the helper below.
pub fn host_path_for_native(target: &Target, native: &str) -> PathBuf
{
    match target.kind {
        TargetKind::Native => PathBuf::from(native),
        TargetKind::Wsl => {
            #[cfg(windows)]
            {
                let distro = target.distribution.as_deref().unwrap_or_default();
                wsl_unc_path(distro, native).unwrap_or_default()
            }
            #[cfg(not(windows))]
            {
                // WSL targets are not discovered on non-Windows hosts. Tests
                // construct them with a normal temporary directory.
                PathBuf::from(native)
            }
        }
    }
}

pub fn join_native(home: &str, relative: &str) -> String
{
    if home == "/" {
        return format!("/{}", relative.trim_start_matches('/'));
    }
    let home = home.trim_end_matches(['/', '\\']);
    if home.is_empty() {
        relative.to_owned()
    } else if cfg!(windows) && !home.starts_with('/') {
        format!("{home}\\{}", relative.replace('/', "\\"))
    } else {
        format!("{home}/{relative}")
    }
}

pub fn native_parent(native: &str) -> String
{
    let normalized = native.replace('\\', "/");
    normalized.rsplit_once('/').map(|(parent, _)| parent.to_owned()).unwrap_or_default()
}

fn target_admin_path() -> Option<&'static str>
{
    #[cfg(target_os = "macos")]
    {
        Some("/Library/Application Support/Antigravity/admin_settings.json")
    }
    #[cfg(target_os = "linux")]
    {
        Some("/etc/antigravity/admin_settings.json")
    }
    #[cfg(target_os = "windows")]
    {
        Some(r"%ProgramData%\Antigravity\admin_settings.json")
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// Resolves `%VAR%` placeholders for the admin settings path on Windows.
pub fn expand_windows_env(components: &str) -> String
{
    let mut result = components.to_owned();
    if let Some(rest) = result.strip_prefix('%') {
        if let Some(end) = rest.find('%') {
            let variable = &rest[..end];
            if let Ok(value) = std::env::var(variable) {
                result = format!("{}{}", value, &rest[end + 1..]);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn wsl_unc_path_rejects_backslashes_traversal_and_control_chars()
    {
        assert!(wsl_unc_path("Ubuntu", "/home/dev/.codex/config.toml").is_some());
        assert!(wsl_unc_path("Ubuntu", "/home/dev/../../etc/passwd").is_none());
        assert!(wsl_unc_path("Ubuntu", r"/home/dev\..\..\etc").is_none());
        assert!(wsl_unc_path("../Ubuntu", "/home/dev").is_none());
        assert!(wsl_unc_path("Ubuntu", "relative/path").is_none());
        assert!(wsl_unc_path("Ubuntu", "/home/dev\n").is_none());
    }

    #[test]
    fn join_native_preserves_root_home()
    {
        assert_eq!(join_native("/", ".codex/config.toml"), "/.codex/config.toml");
        assert_eq!(join_native("/home/dev/", ".codex/config.toml"), "/home/dev/.codex/config.toml");
    }
}
