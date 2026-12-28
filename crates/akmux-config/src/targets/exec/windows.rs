use std::path::{Component, Path, PathBuf};

use super::version::{extract_version_from_output, format_probe_note, is_utf16_bytes, redact_probe_string};
use super::{TargetExecutor, VersionProbe, VERSION_TIMEOUT};
use crate::core::command::CommandSpec;

pub(super) fn probe_windows_version(executor: &TargetExecutor, executable: &str) -> VersionProbe
{
    let mut notes = Vec::new();
    let home = &executor.target().home;
    let (shim_target, shim_note) = inspect_scoop_shim(executable);
    if let Some(note) = shim_note {
        notes.push(note);
    }
    if let Some((target, shim_args)) = shim_target {
        let res = executor.run(&apply_native_cwd(build_windows_version_spec(&target, &shim_args), home));
        if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
            return VersionProbe {
                version: Some(version),
                notes: Vec::new(),
            };
        }
        notes.push(format_probe_note("shim", &res));

        let resolved_target = resolve_reparse_components(Path::new(&target))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| target.clone());
        let resolved_args: Vec<String> = shim_args
            .iter()
            .map(|arg| {
                let arg_path = Path::new(arg);
                if arg_path.is_absolute() || is_windows_absolute(arg) {
                    resolve_reparse_components(arg_path)
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| arg.clone())
                } else {
                    arg.clone()
                }
            })
            .collect();
        if resolved_target != target || resolved_args != shim_args {
            let res = executor.run(&apply_native_cwd(build_windows_version_spec(&resolved_target, &resolved_args), home));
            if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
                return VersionProbe {
                    version: Some(version),
                    notes: Vec::new(),
                };
            }
            notes.push(format_probe_note("shim-resolved", &res));
        }
    }
    let res = executor.run(&apply_native_cwd(build_windows_version_spec(executable, &[]), home));
    if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
        return VersionProbe {
            version: Some(version),
            notes: Vec::new(),
        };
    }
    notes.push(format_probe_note("direct", &res));

    if let Some(resolved) = resolve_reparse_components(Path::new(executable)) {
        let resolved_str = resolved.to_string_lossy().into_owned();
        if resolved_str != executable {
            let res = executor.run(&apply_native_cwd(build_windows_version_spec(&resolved_str, &[]), home));
            if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
                return VersionProbe {
                    version: Some(version),
                    notes: Vec::new(),
                };
            }
            notes.push(format_probe_note("direct-resolved", &res));
        }
    }

    let lower = executable.to_ascii_lowercase();
    if !lower.ends_with(".cmd") && !lower.ends_with(".bat") && !lower.ends_with(".ps1") {
        let res = executor.run(&apply_native_cwd(
            CommandSpec::new("cmd.exe").args(["/D", "/C", executable, "--version"]).timeout(VERSION_TIMEOUT),
            home,
        ));
        if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
            return VersionProbe {
                version: Some(version),
                notes: Vec::new(),
            };
        }
        notes.push(format_probe_note("cmd", &res));
    }
    VersionProbe { version: None, notes }
}

fn split_windows_args(raw: &str) -> Vec<String>
{
    let mut args = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        let mut current = String::new();
        let mut in_quotes = false;
        let mut backslashes = 0usize;
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => backslashes += 1,
                '"' => {
                    for _ in 0..(backslashes / 2) {
                        current.push('\\');
                    }
                    if backslashes % 2 == 1 {
                        current.push('"');
                    } else if in_quotes && chars.peek() == Some(&'"') {
                        chars.next();
                        current.push('"');
                    } else {
                        in_quotes = !in_quotes;
                    }
                    backslashes = 0;
                }
                _ => {
                    for _ in 0..backslashes {
                        current.push('\\');
                    }
                    backslashes = 0;
                    if !in_quotes && ch.is_whitespace() {
                        break;
                    }
                    current.push(ch);
                }
            }
        }
        for _ in 0..backslashes {
            current.push('\\');
        }
        args.push(current);
    }
    args
}

pub(super) fn parse_scoop_shim(content: &str) -> Option<(String, Vec<String>)>
{
    let cleaned = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut path = None;
    let mut args = Vec::new();
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.starts_with("//") {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key.eq_ignore_ascii_case("path") {
            let unquoted = if value.len() >= 2 && ((value.starts_with('"') && value.ends_with('"')) || (value.starts_with('\'') && value.ends_with('\''))) {
                &value[1..value.len() - 1]
            } else {
                value
            };
            if !unquoted.is_empty() {
                path = Some(unquoted.to_owned());
            }
        } else if key.eq_ignore_ascii_case("args") {
            args = split_windows_args(value);
        }
    }
    path.map(|target| (target, args))
}

pub(super) fn is_windows_absolute(path: &str) -> bool
{
    let bytes = path.as_bytes();
    let has_drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    let is_unc = path.starts_with(r"\\");
    has_drive || is_unc
}

pub(super) fn strip_windows_device_prefix(raw: &str) -> String
{
    let rest = if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest
    } else if let Some(rest) = raw.strip_prefix(r"\??\") {
        rest
    } else {
        return raw.to_owned();
    };

    if let Some(unc) = rest.strip_prefix("UNC\\").or_else(|| rest.strip_prefix("unc\\")) {
        return format!(r"\\{unc}");
    }
    let bytes = rest.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        return rest.to_owned();
    }
    raw.to_owned()
}

pub(super) fn resolve_reparse_components(input: &Path) -> Option<PathBuf>
{
    const MAX_HOPS: usize = 16;
    let mut candidate = input.to_path_buf();
    let mut changed = false;

    for _ in 0..MAX_HOPS {
        let mut prefix = PathBuf::new();
        let mut replaced: Option<PathBuf> = None;
        let mut components = candidate.components();

        while let Some(component) = components.next() {
            match component {
                Component::Prefix(_) | Component::RootDir => {
                    prefix.push(component.as_os_str());
                }
                Component::CurDir => {}
                Component::ParentDir => {
                    prefix.pop();
                }
                Component::Normal(part) => {
                    prefix.push(part);
                    if let Ok(raw_target) = std::fs::read_link(&prefix) {
                        let cleaned_target = raw_target.to_str().map(strip_windows_device_prefix).map(PathBuf::from).unwrap_or(raw_target);
                        let mut next_path = if cleaned_target.is_absolute() || cleaned_target.to_str().is_some_and(is_windows_absolute) {
                            cleaned_target
                        } else if let Some(parent) = prefix.parent() {
                            parent.join(cleaned_target)
                        } else {
                            cleaned_target
                        };
                        for remaining in components {
                            next_path.push(remaining.as_os_str());
                        }
                        replaced = Some(next_path);
                        break;
                    }
                }
            }
        }

        if let Some(next) = replaced {
            if next != candidate {
                candidate = next;
                changed = true;
                continue;
            }
            return None;
        }
        return changed.then_some(prefix);
    }

    None
}

pub(super) fn find_in_windows_path(name: &str) -> Option<String>
{
    find_in_path_env(name, std::env::var_os("PATH").as_deref(), std::env::var_os("PATHEXT").as_deref())
}

pub(super) fn find_in_path_env(name: &str, path_var: Option<&std::ffi::OsStr>, pathext_var: Option<&std::ffi::OsStr>) -> Option<String>
{
    let path_var = path_var?;
    let default_exts = [".COM", ".EXE", ".BAT", ".CMD", ".VBS", ".VBE", ".JS", ".JSE", ".WSF", ".WSH", ".MSC", ".PS1"];
    let custom_exts: Vec<String> = pathext_var
        .map(|raw| {
            raw.to_string_lossy()
                .split(';')
                .map(str::trim)
                .filter(|ext| !ext.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let exts: Vec<&str> = if custom_exts.is_empty() {
        default_exts.to_vec()
    } else {
        custom_exts.iter().map(String::as_str).collect()
    };

    let has_extension = Path::new(name).extension().is_some();
    let mut first_candidate: Option<String> = None;
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let mut candidates = Vec::new();
        if has_extension {
            candidates.push(dir.join(name));
        } else {
            for ext in &exts {
                let lower = ext.to_ascii_lowercase();
                if lower != *ext {
                    candidates.push(dir.join(format!("{name}{lower}")));
                }
                candidates.push(dir.join(format!("{name}{ext}")));
            }
            candidates.push(dir.join(name));
        }
        for candidate in candidates {
            if !candidate.is_file() {
                continue;
            }
            let text = candidate.to_string_lossy().into_owned();
            let lower = text.to_ascii_lowercase();
            if lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat") || lower.ends_with(".com") {
                return Some(text);
            }
            if first_candidate.is_none() {
                first_candidate = Some(text);
            }
        }
    }
    first_candidate
}

fn apply_native_cwd(spec: CommandSpec, home: &str) -> CommandSpec
{
    if !home.trim().is_empty() && Path::new(home).is_dir() {
        spec.cwd(home)
    } else {
        spec
    }
}

fn inspect_scoop_shim(executable: &str) -> (Option<(String, Vec<String>)>, Option<String>)
{
    let exe_path = Path::new(executable);
    if !exe_path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) {
        return (None, None);
    }
    let shim_path = exe_path.with_extension("shim");
    let bytes = match std::fs::read(&shim_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (None, None),
        Err(error) => return (None, Some(redact_probe_string(&format!("shim-file: read error={error}")))),
    };
    let contents = if is_utf16_bytes(&bytes) {
        crate::targets::discovery::decode_wsl_output(&bytes)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let Some((target, args)) = parse_scoop_shim(&contents) else {
        return (None, Some("shim-file: unparseable".to_owned()));
    };
    let target_path = Path::new(&target);
    let resolved = if !is_windows_absolute(&target) && target_path.is_relative() {
        shim_path.parent().map(|dir| dir.join(target_path).to_string_lossy().into_owned()).unwrap_or(target)
    } else {
        target
    };
    let note = redact_probe_string(&format!("shim-file: target={resolved} args_count={}", args.len()));
    (Some((resolved, args)), Some(note))
}

#[cfg(test)]
pub(super) fn resolve_scoop_shim(executable: &str) -> Option<(String, Vec<String>)>
{
    inspect_scoop_shim(executable).0
}

fn build_windows_version_spec(program: &str, extra_args: &[String]) -> CommandSpec
{
    let lower = program.to_ascii_lowercase();
    if lower.ends_with(".ps1") {
        let mut args = vec![
            "-NoProfile".to_owned(),
            "-NonInteractive".to_owned(),
            "-ExecutionPolicy".to_owned(),
            "Bypass".to_owned(),
            "-File".to_owned(),
            program.to_owned(),
        ];
        args.extend(extra_args.iter().cloned());
        args.push("--version".to_owned());
        CommandSpec::new("powershell.exe").args(args).timeout(VERSION_TIMEOUT)
    } else if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        let mut args = vec!["/D".to_owned(), "/C".to_owned(), program.to_owned()];
        args.extend(extra_args.iter().cloned());
        args.push("--version".to_owned());
        CommandSpec::new("cmd.exe").args(args).timeout(VERSION_TIMEOUT)
    } else {
        let mut args = extra_args.to_vec();
        args.push("--version".to_owned());
        CommandSpec::new(program).args(args).timeout(VERSION_TIMEOUT)
    }
}
