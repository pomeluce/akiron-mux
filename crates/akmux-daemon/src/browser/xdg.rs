//! XDG-compliant browser download directory resolution and Chromium profile preference seeding.
//!
//! Ensures `akmuxd` and Chromium/CEF honor `XDG_DOWNLOAD_DIR` and `$XDG_CONFIG_HOME/user-dirs.dirs`
//! (e.g. NixOS / Linux custom XDG download directories) and never eagerly create `~/Downloads`.

use std::path::{Path, PathBuf};

/// Resolves the host default browser download directory without creating any folder on disk.
///
/// Precedence on Linux/Unix:
/// 1. `XDG_DOWNLOAD_DIR` environment variable (if non-empty and absolute or `$HOME`-prefixed)
/// 2. `XDG_DOWNLOAD_DIR="..."` entry in `$XDG_CONFIG_HOME/user-dirs.dirs` (or `~/.config/user-dirs.dirs`)
/// 3. `dirs::download_dir()` (only if it already exists or on non-Linux OSes where standard)
/// 4. `<data_dir>/browser-downloads` fallback
pub(crate) fn resolve_default_download_dir(data_dir_fallback: &Path) -> PathBuf
{
    let home = dirs::home_dir();
    let xdg_env = std::env::var("XDG_DOWNLOAD_DIR").ok();
    let user_dirs_content = read_xdg_user_dirs_file(home.as_deref());
    resolve_default_download_dir_with(
        cfg!(target_os = "linux"),
        home.as_deref(),
        xdg_env.as_deref(),
        user_dirs_content.as_deref(),
        dirs::download_dir().as_deref(),
        data_dir_fallback,
    )
}

fn read_xdg_user_dirs_file(home: Option<&Path>) -> Option<String>
{
    #[cfg(target_os = "linux")]
    {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(".config")))?;
        std::fs::read_to_string(config_dir.join("user-dirs.dirs")).ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = home;
        None
    }
}

pub(crate) fn parse_xdg_user_dirs_download(content: &str, home: Option<&Path>) -> Option<PathBuf>
{
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix("XDG_DOWNLOAD_DIR=") else {
            continue;
        };
        let value = rest.trim().trim_matches('"').trim_matches('\'').trim();
        if let Some(expanded) = expand_xdg_path(value, home) {
            return Some(expanded);
        }
    }
    None
}

fn expand_xdg_path(raw: &str, home: Option<&Path>) -> Option<PathBuf>
{
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let resolved = if let Some(rest) = trimmed.strip_prefix("$HOME/").or_else(|| trimmed.strip_prefix("${HOME}/")) {
        home?.join(rest)
    } else if trimmed == "$HOME" || trimmed == "${HOME}" {
        home?.to_path_buf()
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        home?.join(rest)
    } else if trimmed == "~" {
        home?.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    };
    if resolved.is_absolute() && !resolved.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        Some(resolved)
    } else {
        None
    }
}

pub(crate) fn resolve_default_download_dir_with(
    is_linux: bool,
    home: Option<&Path>,
    xdg_download_env: Option<&str>,
    user_dirs_content: Option<&str>,
    os_download_dir: Option<&Path>,
    data_dir_fallback: &Path,
) -> PathBuf
{
    if let Some(p) = xdg_download_env.and_then(|v| expand_xdg_path(v, home)) {
        return p;
    }
    if let Some(p) = user_dirs_content.and_then(|c| parse_xdg_user_dirs_download(c, home)) {
        return p;
    }
    if let Some(dl) = os_download_dir {
        if !is_linux || dl.exists() {
            return dl.to_path_buf();
        }
    }
    data_dir_fallback.to_path_buf()
}

/// Seeds Chromium `Default/Preferences` with `download.default_directory` before CEF/Chromium launch
/// so Chromium never falls back to creating `~/Downloads`.
pub(crate) fn seed_chromium_download_preferences(profile_dir: &Path, download_dir: &Path)
{
    let default_dir = profile_dir.join("Default");
    if std::fs::create_dir_all(&default_dir).is_err() {
        return;
    }
    let prefs_path = default_dir.join("Preferences");
    let mut root: serde_json::Value = std::fs::read_to_string(&prefs_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(|v: &serde_json::Value| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));

    let dl_str = download_dir.to_string_lossy().into_owned();
    if let Some(obj) = root.as_object_mut() {
        let download_obj = obj.entry("download").or_insert_with(|| serde_json::json!({}));
        if !download_obj.is_object() {
            *download_obj = serde_json::json!({});
        }
        if let Some(dl) = download_obj.as_object_mut() {
            dl.insert("default_directory".into(), serde_json::Value::String(dl_str.clone()));
            dl.insert("directory_upgrade".into(), serde_json::Value::Bool(true));
        }
        let savefile_obj = obj.entry("savefile").or_insert_with(|| serde_json::json!({}));
        if !savefile_obj.is_object() {
            *savefile_obj = serde_json::json!({});
        }
        if let Some(sf) = savefile_obj.as_object_mut() {
            sf.insert("default_directory".into(), serde_json::Value::String(dl_str));
        }
    }
    if let Ok(bytes) = serde_json::to_vec(&root) {
        let _ = std::fs::write(&prefs_path, bytes);
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn honors_xdg_env_and_user_dirs_without_falling_back_to_missing_home_downloads()
    {
        #[cfg(windows)]
        let home = Path::new(r"C:\Users\alice");
        #[cfg(not(windows))]
        let home = Path::new("/home/alice");
        let fallback = home.join(".local/share/akmux/browser-downloads");

        let from_env = resolve_default_download_dir_with(true, Some(home), Some("$HOME/dl-custom"), Some("XDG_DOWNLOAD_DIR=\"$HOME/other\""), None, &fallback);
        assert_eq!(from_env, home.join("dl-custom"));

        let user_dirs = "# XDG user dirs\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Files/Inbox\"\n";
        let default_dl = home.join("Downloads");
        let from_file = resolve_default_download_dir_with(true, Some(home), None, Some(user_dirs), Some(&default_dl), &fallback);
        assert_eq!(from_file, home.join("Files/Inbox"));

        // Non-existent ~/Downloads on Linux falls back to XDG data dir instead of forcing ~/Downloads
        let missing_dl = home.join("nonexistent-akmux-test-home/Downloads");
        let from_fallback = resolve_default_download_dir_with(true, Some(home), None, None, Some(&missing_dl), &fallback);
        assert_eq!(from_fallback, fallback);
    }

    #[test]
    fn seeds_chromium_preferences_json_preserving_existing_keys()
    {
        let tmp = tempfile::tempdir().unwrap();
        let default_dir = tmp.path().join("Default");
        std::fs::create_dir_all(&default_dir).unwrap();
        std::fs::write(default_dir.join("Preferences"), r#"{"profile":{"name":"test"}}"#).unwrap();

        seed_chromium_download_preferences(tmp.path(), Path::new("/srv/downloads"));

        let parsed: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(default_dir.join("Preferences")).unwrap()).unwrap();
        assert_eq!(parsed["profile"]["name"], "test");
        assert_eq!(parsed["download"]["default_directory"], "/srv/downloads");
        assert_eq!(parsed["savefile"]["default_directory"], "/srv/downloads");
    }
}
