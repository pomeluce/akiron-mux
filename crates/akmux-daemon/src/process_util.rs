//! Cross-platform background process helpers & Windows `PATHEXT` CLI resolution.
//!
//! Ensures:
//! - Background subprocesses spawned by `akmuxd` never flash a console window on Windows (`CREATE_NO_WINDOW`).
//! - CLI detection and spawning resolve Windows `.exe` / `.cmd` / `.bat` / `.com` shims accurately
//!   (preferring native Windows executables over extensionless POSIX npm shims).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Suppresses console window creation for a background `std::process::Command` on Windows.
pub(crate) fn configure_std_background(cmd: &mut std::process::Command)
{
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Suppresses console window creation for a background `tokio::process::Command` on Windows.
pub(crate) fn configure_tokio_background(cmd: &mut tokio::process::Command)
{
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Resolves a CLI executable on `PATH`, honoring `PATHEXT` (`.exe`, `.cmd`, `.bat`, `.com`) on Windows.
pub(crate) fn resolve_cli_executable(name: &str) -> Option<PathBuf>
{
    resolve_cli_in_env(name, std::env::var_os("PATH").as_deref(), std::env::var_os("PATHEXT").as_deref(), cfg!(windows))
}

/// Builds a `std::process::Command` with Windows `PATHEXT` resolution and `CREATE_NO_WINDOW`.
pub(crate) fn std_background_command(program: &str) -> std::process::Command
{
    let resolved = resolve_cli_executable(program);
    let mut cmd = match resolved {
        Some(path) => std::process::Command::new(path),
        None => std::process::Command::new(program),
    };
    configure_std_background(&mut cmd);
    cmd
}

/// Builds a `tokio::process::Command` with Windows `PATHEXT` resolution and `CREATE_NO_WINDOW`.
pub(crate) fn tokio_background_command(program: &str) -> tokio::process::Command
{
    let resolved = resolve_cli_executable(program);
    let mut cmd = match resolved {
        Some(path) => tokio::process::Command::new(path),
        None => tokio::process::Command::new(program),
    };
    configure_tokio_background(&mut cmd);
    cmd
}

pub(crate) fn resolve_cli_in_env(name: &str, path_var: Option<&OsStr>, pathext_var: Option<&OsStr>, windows_mode: bool) -> Option<PathBuf>
{
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let direct = Path::new(trimmed);
    if trimmed.contains('/') || trimmed.contains('\\') || direct.is_absolute() {
        if direct.is_file() {
            return Some(direct.to_path_buf());
        }
        if windows_mode && direct.extension().is_none() {
            for ext in windows_pathext_list(pathext_var) {
                let with_ext = PathBuf::from(format!("{trimmed}{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
        return None;
    }

    let path_var = path_var?;
    let dirs: Vec<PathBuf> = std::env::split_paths(path_var).filter(|d| !d.as_os_str().is_empty()).collect();
    if !windows_mode {
        return dirs.into_iter().map(|d| d.join(trimmed)).find(|p| p.is_file());
    }

    let exts = windows_pathext_list(pathext_var);
    let has_ext = direct.extension().is_some();
    let mut fallback_candidate: Option<PathBuf> = None;

    for dir in dirs {
        if has_ext {
            let p = dir.join(trimmed);
            if p.is_file() {
                return Some(p);
            }
            continue;
        }
        for ext in &exts {
            for variant in [ext.to_ascii_lowercase(), ext.clone()] {
                let candidate = dir.join(format!("{trimmed}{variant}"));
                if candidate.is_file() {
                    let lower = variant.to_ascii_lowercase();
                    if matches!(lower.as_str(), ".exe" | ".cmd" | ".bat" | ".com") {
                        return Some(candidate);
                    }
                    if fallback_candidate.is_none() {
                        fallback_candidate = Some(candidate);
                    }
                }
            }
        }
    }
    fallback_candidate
}

fn windows_pathext_list(pathext_var: Option<&OsStr>) -> Vec<String>
{
    let custom: Vec<String> = pathext_var
        .map(|raw| {
            raw.to_string_lossy()
                .split(';')
                .map(str::trim)
                .filter(|ext| ext.starts_with('.') && ext.len() > 1)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if custom.is_empty() {
        [".COM", ".EXE", ".BAT", ".CMD", ".PS1"].into_iter().map(ToOwned::to_owned).collect()
    } else {
        custom
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn windows_mode_resolves_cmd_and_ignores_extensionless_npm_shim()
    {
        let dir = tempfile::tempdir().unwrap();
        // npm installs both extensionless `codex` (POSIX shell script) and `codex.cmd` on Windows.
        std::fs::write(dir.path().join("codex"), "#!/bin/sh\n").unwrap();
        std::fs::write(dir.path().join("codex.cmd"), "@echo off\r\n").unwrap();
        std::fs::write(dir.path().join("agy.exe"), "MZ").unwrap();
        // Extensionless file without .exe/.cmd/.bat must NOT falsely count as installed on Windows.
        std::fs::write(dir.path().join("pi"), "#!/bin/sh\n").unwrap();

        let path_env = std::env::join_paths([dir.path()]).unwrap();
        let pathext = std::ffi::OsStr::new(".COM;.EXE;.BAT;.CMD");

        let codex = resolve_cli_in_env("codex", Some(&path_env), Some(pathext), true).unwrap();
        assert!(codex.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case("codex.cmd"));

        let agy = resolve_cli_in_env("agy", Some(&path_env), Some(pathext), true).unwrap();
        assert!(agy.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case("agy.exe"));

        assert!(resolve_cli_in_env("pi", Some(&path_env), Some(pathext), true).is_none());

        // Unix mode resolves exact extensionless binary cleanly.
        assert!(resolve_cli_in_env("pi", Some(&path_env), None, false).is_some());
    }
}
