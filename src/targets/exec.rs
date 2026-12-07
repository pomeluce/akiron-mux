use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::core::command::{CommandError, CommandOutput, CommandRunner, CommandSpec};
use crate::core::error::{Error, Result};
use crate::core::model::{Target, TargetKind};

const FIND_EXECUTABLE_TIMEOUT: Duration = Duration::from_secs(10);
const VERSION_TIMEOUT: Duration = Duration::from_secs(12);

const UNIX_PATH_BOOTSTRAP: &str = r#"if [ -z "${USER:-}" ] && [ -n "${LOGNAME:-}" ]; then USER="$LOGNAME"; fi
if [ -n "${USER:-}" ]; then export USER; fi
_akmux_native=""
_akmux_mnt=""
_akmux_add_native() {
  [ -n "$1" ] || return 0
  case ":$_akmux_native:" in *":$1:"*) ;; *) _akmux_native="${_akmux_native:+$_akmux_native:}$1" ;; esac
}
_akmux_add_existing() {
  [ -d "$1" ] || return 0
  _akmux_add_native "$1"
}
_akmux_had_ifs=0
if [ "${IFS+set}" = "set" ]; then _akmux_had_ifs=1; _akmux_old_ifs="$IFS"; fi
_akmux_noglob=0
case "$-" in *f*) _akmux_noglob=1 ;; esac
set -f
IFS=:
for _d in ${PATH:-}; do
  [ -n "$_d" ] || continue
  case "$_d" in
    /mnt/*)
      case ":$_akmux_mnt:" in *":$_d:"*) ;; *) _akmux_mnt="${_akmux_mnt:+$_akmux_mnt:}$_d" ;; esac
      ;;
    *)
      _akmux_add_native "$_d"
      ;;
  esac
done
if [ "$_akmux_had_ifs" -eq 1 ]; then IFS="$_akmux_old_ifs"; else unset IFS; fi
[ "$_akmux_noglob" -eq 1 ] || set +f
for _d in \
  "$HOME/.local/bin" \
  "$HOME/.npm-global/bin" \
  "$HOME/.cargo/bin" \
  "$HOME/.bun/bin" \
  "$HOME/.volta/bin" \
  "$HOME/.local/share/pnpm" \
  "$HOME/Library/pnpm" \
  "$HOME/.yarn/bin" \
  "$HOME/.config/yarn/global/node_modules/.bin" \
  "$HOME/.nvm/current/bin" \
  "$HOME/.local/share/fnm/aliases/default/bin" \
  "$HOME/.fnm/aliases/default/bin" \
  "$HOME/.local/share/mise/shims" \
  "$HOME/.mise/shims" \
  "$HOME/.asdf/shims" \
  "$HOME/.nix-profile/bin" \
  "${XDG_STATE_HOME:-$HOME/.local/state}/nix/profile/bin" \
  "$HOME/.local/state/nix/profile/bin" \
  "/etc/profiles/per-user/${USER:-__nobody__}/bin" \
  "/nix/var/nix/profiles/default/bin" \
  "/run/current-system/sw/bin" \
  "/run/wrappers/bin" \
  "/opt/homebrew/bin" \
  "/home/linuxbrew/.linuxbrew/bin" \
  "/usr/local/bin" \
  "/usr/bin" \
  "/bin"
do
  _akmux_add_existing "$_d"
done
PATH="$_akmux_native"
if [ -n "$_akmux_mnt" ]; then PATH="${PATH:+$PATH:}$_akmux_mnt"; fi
export PATH
"#;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionProbe
{
    pub version: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Clone)]
pub struct TargetExecutor
{
    target: Target,
    runner: Arc<dyn CommandRunner>,
}

impl TargetExecutor
{
    pub fn for_target(target: &Target, local: Arc<dyn CommandRunner>) -> Self
    {
        let runner: Arc<dyn CommandRunner> = if target.kind == TargetKind::Wsl && cfg!(windows) {
            Arc::new(WslCommandRunner {
                distribution: target.distribution.clone().unwrap_or_default(),
                user: target.user.clone(),
                local,
            })
        } else {
            local
        };
        Self { target: target.clone(), runner }
    }

    pub fn with_runner(target: &Target, runner: Arc<dyn CommandRunner>) -> Self
    {
        Self { target: target.clone(), runner }
    }

    pub fn target(&self) -> &Target
    {
        &self.target
    }

    pub fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
    {
        self.runner.run(spec)
    }

    pub fn run_checked(&self, spec: &CommandSpec, stage: &str) -> Result<CommandOutput>
    {
        match self.runner.run(spec) {
            Ok(output) => {
                output.ensure_success(&self.target.display_name, stage)?;
                Ok(output)
            }
            Err(CommandError::NotFound(program)) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                message: format!("{program} was not found"),
            }),
            Err(CommandError::Timeout { seconds, .. }) => Err(Error::CommandTimeout {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                seconds,
            }),
            Err(CommandError::Cancelled { .. }) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                message: "cancelled".to_owned(),
            }),
            Err(CommandError::Io { message, .. }) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: stage.to_owned(),
                message,
            }),
        }
    }

    /// Resolves an executable name with the target's own PATH environment.
    pub fn find_executable(&self, name: &str) -> Option<String>
    {
        let is_windows_native = self.target.is_windows_native();
        let spec = if is_windows_native {
            CommandSpec::new("where.exe").args([name]).timeout(FIND_EXECUTABLE_TIMEOUT)
        } else {
            let script = format!(
                "{UNIX_PATH_BOOTSTRAP}\
unalias \"$1\" 2>/dev/null || true
unset -f \"$1\" 2>/dev/null || true
_exe=$(command -v -- \"$1\" 2>/dev/null || true)
case \"$_exe\" in /*) [ -x \"$_exe\" ] || _exe=\"\" ;; *) _exe=\"\" ;; esac
if [ -z \"$_exe\" ]; then
  _sh=\"${{SHELL:-}}\"
  if [ -z \"$_sh\" ] && [ -n \"${{USER:-}}\" ]; then
    _line=$(getent passwd \"$USER\" 2>/dev/null || true)
    if [ -n \"$_line\" ]; then
      _sh=${{_line##*:}}
    elif [ -r /etc/passwd ]; then
      while IFS=: read -r _u _ _ _ _ _ _s; do
        if [ \"$_u\" = \"$USER\" ]; then _sh=\"$_s\"; break; fi
      done < /etc/passwd
    fi
  fi
  if [ -n \"$_sh\" ] && [ -x \"$_sh\" ]; then
    _akmux_first_sub() {{
      _seen=0
      while IFS= read -r _row; do
        if [ \"$_seen\" -eq 1 ] && [ -n \"$_row\" ]; then _exe=\"$_row\"; break; fi
        [ \"$_row\" = \"__AKMUX_SUB__\" ] && _seen=1
      done <<EOF
$1
EOF
    }}
    case \"$_sh\" in
      */sh) ;;
      */fish)
        _sub=$(TERM=dumb \"$_sh\" -lc 'set -l p (command -s -- $argv[1] 2>/dev/null); if test -n \"$p\"; printf \"__AKMUX_SUB__\\n%s\\n\" \"$p[1]\"; end' -- \"$1\" 2>/dev/null || true)
        _akmux_first_sub \"$_sub\"
        ;;
      *)
        _probe='unalias \"$1\" 2>/dev/null || true; unset -f \"$1\" 2>/dev/null || true; _p=$(command -v -- \"$1\" 2>/dev/null || true); case \"$_p\" in /*) [ -x \"$_p\" ] && printf \"__AKMUX_SUB__\\n%s\\n\" \"$_p\" ;; esac'
        _sub=$(TERM=dumb \"$_sh\" -lc \"$_probe\" akmux \"$1\" 2>/dev/null || true)
        _akmux_first_sub \"$_sub\"
        if [ -z \"$_exe\" ]; then
          _sub=$(TERM=dumb \"$_sh\" -lic \"$_probe\" akmux \"$1\" 2>/dev/null || true)
          _akmux_first_sub \"$_sub\"
        fi
        ;;
    esac
  fi
fi
if [ -n \"$_exe\" ]; then
  printf '__AKMUX_EXE__\\n%s\\n' \"$_exe\"
else
  exit 1
fi"
            );
            CommandSpec::new("/bin/sh").args(["-lc", &script, "akmux", name]).timeout(FIND_EXECUTABLE_TIMEOUT)
        };
        let output = self.run(&spec).ok()?;
        if !output.success() {
            return None;
        }
        if is_windows_native {
            if cfg!(windows) && output.stdout.contains('\u{FFFD}') {
                if let Some(found) = find_in_windows_path(name) {
                    return Some(found);
                }
            }
            let candidates: Vec<&str> = output.stdout.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
            let preferred = candidates.iter().copied().find(|path| {
                let lower = path.to_ascii_lowercase();
                lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat") || lower.ends_with(".com")
            });
            preferred.or_else(|| candidates.first().copied()).map(ToOwned::to_owned)
        } else {
            let mut lines = output.stdout.lines().map(str::trim);
            if lines.find(|line| *line == "__AKMUX_EXE__").is_some() {
                lines.find(|line| !line.is_empty()).map(ToOwned::to_owned)
            } else {
                output.stdout.lines().map(str::trim).find(|line| !line.is_empty()).map(ToOwned::to_owned)
            }
        }
    }

    pub fn probe_version(&self, executable: &str) -> VersionProbe
    {
        let mut notes = Vec::new();
        if self.target.is_windows_native() {
            let (shim_target, shim_note) = inspect_scoop_shim(executable);
            if let Some(note) = shim_note {
                notes.push(note);
            }
            if let Some((target, shim_args)) = shim_target {
                let res = self.run(&apply_native_cwd(build_windows_version_spec(&target, &shim_args), &self.target.home));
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
                    let res = self.run(&apply_native_cwd(build_windows_version_spec(&resolved_target, &resolved_args), &self.target.home));
                    if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
                        return VersionProbe {
                            version: Some(version),
                            notes: Vec::new(),
                        };
                    }
                    notes.push(format_probe_note("shim-resolved", &res));
                }
            }
            let res = self.run(&apply_native_cwd(build_windows_version_spec(executable, &[]), &self.target.home));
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
                    let res = self.run(&apply_native_cwd(build_windows_version_spec(&resolved_str, &[]), &self.target.home));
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
                let res = self.run(&apply_native_cwd(
                    CommandSpec::new("cmd.exe").args(["/D", "/C", executable, "--version"]).timeout(VERSION_TIMEOUT),
                    &self.target.home,
                ));
                if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
                    return VersionProbe {
                        version: Some(version),
                        notes: Vec::new(),
                    };
                }
                notes.push(format_probe_note("cmd", &res));
            }
            return VersionProbe { version: None, notes };
        }

        let res = self.run(&CommandSpec::new(executable).args(["--version"]).timeout(VERSION_TIMEOUT));
        if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
            return VersionProbe {
                version: Some(version),
                notes: Vec::new(),
            };
        }
        notes.push(format_probe_note("direct", &res));

        let script = format!(
            "{UNIX_PATH_BOOTSTRAP}_exe_dir=\"${{1%/*}}\"\nif [ -n \"$_exe_dir\" ] && [ \"$_exe_dir\" != \"$1\" ] && [ -d \"$_exe_dir\" ]; then PATH=\"$_exe_dir:$PATH\"; export PATH; fi\n\"$1\" --version"
        );
        let res = self.run(&CommandSpec::new("/bin/sh").args(["-lc", &script, "akmux", executable]).timeout(VERSION_TIMEOUT));
        if let Some(version) = res.as_ref().ok().and_then(extract_version_from_output) {
            return VersionProbe {
                version: Some(version),
                notes: Vec::new(),
            };
        }
        notes.push(format_probe_note("sh", &res));
        VersionProbe { version: None, notes }
    }

    pub fn version_of(&self, executable: &str) -> Option<String>
    {
        self.probe_version(executable).version
    }

    fn make_private_with_mode(&self, native_path: &str, mode: &str) -> Result<()>
    {
        if !cfg!(windows) || self.target.kind != TargetKind::Wsl {
            return Ok(());
        }
        let script = format!("PATH=\"$PATH:/run/current-system/sw/bin:/usr/bin:/bin\"; chmod {mode} -- \"$1\"");
        let output = self.run(&CommandSpec::new("/bin/sh").args(["-lc", &script, "akmux", native_path]).timeout(Duration::from_secs(5)));
        match output {
            Ok(output) if output.success() => Ok(()),
            Ok(output) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: "chmod".to_owned(),
                message: crate::core::redaction::redact_text(output.stderr.trim()),
            }),
            Err(error) => Err(Error::Command {
                target: self.target.display_name.clone(),
                stage: "chmod".to_owned(),
                message: error.to_string(),
            }),
        }
    }

    /// Sets Unix permissions after writing through a WSL UNC path. On native
    /// targets the atomic writer already used the right mode.
    pub fn make_private(&self, native_path: &str) -> Result<()>
    {
        self.make_private_with_mode(native_path, "600")
    }

    pub fn make_private_dir(&self, native_path: &str) -> Result<()>
    {
        self.make_private_with_mode(native_path, "700")
    }
}

pub struct WslCommandRunner
{
    distribution: String,
    user: Option<String>,
    local: Arc<dyn CommandRunner>,
}

impl CommandRunner for WslCommandRunner
{
    fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
    {
        let mut args = vec!["-d".to_owned(), self.distribution.clone()];
        if let Some(user) = &self.user {
            if !user.trim().is_empty() {
                args.push("-u".to_owned());
                args.push(user.clone());
            }
        }
        if let Some(cwd) = &spec.cwd {
            args.push("--cd".to_owned());
            args.push(cwd.to_string_lossy().into_owned());
        }
        args.push("--exec".to_owned());
        args.push(spec.program.clone());
        args.extend(spec.args.iter().cloned());

        let mut wrapped = CommandSpec::new("wsl.exe").args(args).timeout(spec.timeout).max_output(spec.max_output);
        if let Some(cancel) = &spec.cancel {
            wrapped = wrapped.cancel(cancel.clone());
        }
        self.local.run(&wrapped)
    }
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

fn parse_scoop_shim(content: &str) -> Option<(String, Vec<String>)>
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

fn is_windows_absolute(path: &str) -> bool
{
    let bytes = path.as_bytes();
    let has_drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    let is_unc = path.starts_with(r"\\");
    has_drive || is_unc
}

fn strip_windows_device_prefix(raw: &str) -> String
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

fn resolve_reparse_components(input: &Path) -> Option<PathBuf>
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

fn find_in_windows_path(name: &str) -> Option<String>
{
    find_in_path_env(name, std::env::var_os("PATH").as_deref(), std::env::var_os("PATHEXT").as_deref())
}

fn find_in_path_env(name: &str, path_var: Option<&std::ffi::OsStr>, pathext_var: Option<&std::ffi::OsStr>) -> Option<String>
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

fn redact_probe_string(raw: &str) -> String
{
    crate::core::redaction::redact_user_segments_in_text(&crate::core::redaction::redact_text(raw))
}

fn format_probe_preview(raw: &str) -> String
{
    let redacted = redact_probe_string(raw);
    let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut count = collapsed.chars();
    let preview: String = count.by_ref().take(120).collect();
    if count.next().is_some() {
        format!("{preview}...")
    } else {
        preview
    }
}

fn format_probe_note(label: &str, result: &std::result::Result<CommandOutput, CommandError>) -> String
{
    match result {
        Err(error) => redact_probe_string(&format!("{label}: error={error}")),
        Ok(output) => {
            let stdout_text = decode_output_text(&output.stdout, &output.stdout_bytes);
            let stderr_text = decode_output_text(&output.stderr, &output.stderr_bytes);
            let stdout_preview = format_probe_preview(&stdout_text);
            let stderr_preview = format_probe_preview(&stderr_text);
            let stdout_len = if !output.stdout_bytes.is_empty() {
                output.stdout_bytes.len()
            } else {
                output.stdout.len()
            };
            let stderr_len = if !output.stderr_bytes.is_empty() {
                output.stderr_bytes.len()
            } else {
                output.stderr.len()
            };
            format!(
                "{label}: status={:?}, stdout_bytes={stdout_len}, stderr_bytes={stderr_len}, stdout={stdout_preview:?}, stderr={stderr_preview:?}",
                output.status
            )
        }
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
fn resolve_scoop_shim(executable: &str) -> Option<(String, Vec<String>)>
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

fn is_utf16_bytes(bytes: &[u8]) -> bool
{
    bytes.starts_with(&[0xff, 0xfe]) || (bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).any(|byte| *byte == 0))
}

fn decode_output_text(text: &str, bytes: &[u8]) -> String
{
    if bytes.is_empty() {
        return text.to_owned();
    }
    if is_utf16_bytes(bytes) {
        crate::targets::discovery::decode_wsl_output(bytes)
    } else {
        text.to_owned()
    }
}

fn strip_ansi_sequences(input: &str) -> String
{
    let mut cleaned = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else {
            cleaned.push(ch);
        }
    }
    cleaned
}

fn extract_version_from_output(output: &CommandOutput) -> Option<String>
{
    if !output.success() {
        return None;
    }
    let stdout = decode_output_text(&output.stdout, &output.stdout_bytes);
    if let Some(version) = parse_version(&stdout) {
        return Some(version);
    }
    let stderr = decode_output_text(&output.stderr, &output.stderr_bytes);
    parse_version(&stderr)
}

pub fn parse_version(output: &str) -> Option<String>
{
    let clean = strip_ansi_sequences(output);
    for token in clean.split(|ch: char| !(ch.is_ascii_digit() || ch == '.')) {
        let trimmed = token.trim_matches('.');
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<_> = trimmed.split('.').collect();
        if parts.len() >= 2 && parts.iter().all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit())) {
            return Some(trimmed.to_owned());
        }
    }
    None
}

pub fn version_at_least(found: &str, minimum: &str) -> bool
{
    let parse = |value: &str| -> Vec<u64> { value.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect() };
    let found = parse(found);
    let minimum = parse(minimum);
    let length = found.len().max(minimum.len());
    for index in 0..length {
        let found_part = found.get(index).copied().unwrap_or(0);
        let minimum_part = minimum.get(index).copied().unwrap_or(0);
        if found_part != minimum_part {
            return found_part > minimum_part;
        }
    }
    true
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn parses_versions_from_common_cli_output()
    {
        assert_eq!(parse_version("codex-cli 0.52.0"), Some("0.52.0".to_owned()));
        assert_eq!(parse_version("2.15.0 (build 4)"), Some("2.15.0".to_owned()));
        assert_eq!(parse_version("no version here"), None);
    }

    #[test]
    fn compares_versions_numerically()
    {
        assert!(version_at_least("1.2.15", "1.2.15"));
        assert!(version_at_least("1.10.0", "1.2.15"));
        assert!(!version_at_least("1.2.9", "1.2.15"));
    }

    #[derive(Debug)]
    struct RecordingRunner
    {
        recorded: Mutex<Option<CommandSpec>>,
        stdout: String,
    }

    use std::sync::Mutex;

    impl CommandRunner for RecordingRunner
    {
        fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
        {
            *self.recorded.lock().unwrap() = Some(spec.clone());
            Ok(CommandOutput {
                status: Some(0),
                stdout: self.stdout.clone(),
                stdout_bytes: Vec::new(),
                stderr: String::new(),
                stderr_bytes: Vec::new(),
                truncated: false,
            })
        }
    }

    #[test]
    fn wsl_command_runner_passes_distro_user_and_cd_args()
    {
        let recorder = Arc::new(RecordingRunner {
            recorded: Mutex::new(None),
            stdout: String::new(),
        });
        let runner = WslCommandRunner {
            distribution: "Ubuntu".to_owned(),
            user: Some("alice".to_owned()),
            local: recorder.clone(),
        };
        runner.run(&CommandSpec::new("sh").args(["-c", "echo hi"]).cwd("/home/alice")).unwrap();

        let captured = recorder.recorded.lock().unwrap().clone().unwrap();
        assert_eq!(captured.program, "wsl.exe");
        assert_eq!(captured.args, vec!["-d", "Ubuntu", "-u", "alice", "--cd", "/home/alice", "--exec", "sh", "-c", "echo hi"]);
    }

    #[test]
    fn find_executable_skips_shell_login_banner_before_sentinel()
    {
        let recorder = Arc::new(RecordingRunner {
            recorded: Mutex::new(None),
            stdout: "Welcome to Ubuntu!\nLast login: Mon Jan 1\n__AKMUX_EXE__\n/usr/local/bin/codex\n".to_owned(),
        });
        let target = sample_wsl_target();
        let executor = TargetExecutor::with_runner(&target, recorder.clone());
        assert_eq!(executor.find_executable("codex").as_deref(), Some("/usr/local/bin/codex"));

        let captured = recorder.recorded.lock().unwrap().clone().unwrap();
        assert_eq!(captured.program, "/bin/sh");
        let script = captured.args.get(1).map(String::as_str).unwrap_or("");
        assert!(script.contains("$HOME/.nix-profile/bin"));
        assert!(script.contains("/etc/profiles/per-user/"));
        assert!(script.contains("/run/current-system/sw/bin"));
        assert!(script.contains("/opt/homebrew/bin"));
        assert!(script.contains("/home/linuxbrew/.linuxbrew/bin"));
        assert!(script.contains("$HOME/.nvm/current/bin"));
        assert!(script.contains("$HOME/.local/share/fnm/aliases/default/bin"));
        assert!(script.contains("/mnt/*"));
        assert!(script.contains("command -s -- $argv[1]"));
        assert!(script.contains("-lic"));
        assert!(!script.contains("grep -E"));

        #[cfg(unix)]
        {
            let syntax = std::process::Command::new("/bin/sh").args(["-n", "-c", script]).output().unwrap();
            assert!(syntax.status.success(), "sh -n stderr: {}", String::from_utf8_lossy(&syntax.stderr));
        }
    }

    fn sample_wsl_target() -> Target
    {
        Target {
            id: "wsl:Ubuntu".to_owned(),
            kind: TargetKind::Wsl,
            display_name: "WSL Ubuntu".to_owned(),
            distribution: Some("Ubuntu".to_owned()),
            user: Some("alice".to_owned()),
            home: "/home/alice".to_owned(),
            os: Some("linux".to_owned()),
            arch: Some("x86_64".to_owned()),
            status: crate::core::model::TargetStatus::Ready,
            status_reason: None,
            tools: Default::default(),
            detections: Default::default(),
            install_id: None,
            extra: Default::default(),
        }
    }

    fn sample_windows_native_target() -> Target
    {
        Target {
            id: "native:local".to_owned(),
            kind: TargetKind::Native,
            display_name: "Windows 本机".to_owned(),
            distribution: None,
            user: Some("alice".to_owned()),
            home: r"C:\Users\alice".to_owned(),
            os: Some("windows".to_owned()),
            arch: Some("x86_64".to_owned()),
            status: crate::core::model::TargetStatus::Ready,
            status_reason: None,
            tools: Default::default(),
            detections: Default::default(),
            install_id: None,
            extra: Default::default(),
        }
    }

    #[derive(Default)]
    struct ScriptedRunner
    {
        calls: Mutex<Vec<CommandSpec>>,
        responses: Mutex<std::collections::VecDeque<std::result::Result<CommandOutput, CommandError>>>,
    }

    impl ScriptedRunner
    {
        fn push_ok(&self, stdout: &str, stderr: &str)
        {
            self.responses.lock().unwrap().push_back(Ok(CommandOutput {
                status: Some(0),
                stdout: stdout.to_owned(),
                stdout_bytes: Vec::new(),
                stderr: stderr.to_owned(),
                stderr_bytes: Vec::new(),
                truncated: false,
            }));
        }

        fn push_fail(&self)
        {
            self.responses.lock().unwrap().push_back(Ok(CommandOutput {
                status: Some(1),
                stdout: String::new(),
                stdout_bytes: Vec::new(),
                stderr: "failed".to_owned(),
                stderr_bytes: Vec::new(),
                truncated: false,
            }));
        }
    }

    impl CommandRunner for ScriptedRunner
    {
        fn run(&self, spec: &CommandSpec) -> std::result::Result<CommandOutput, CommandError>
        {
            self.calls.lock().unwrap().push(spec.clone());
            self.responses.lock().unwrap().pop_front().unwrap_or_else(|| {
                Ok(CommandOutput {
                    status: Some(1),
                    stdout: String::new(),
                    stdout_bytes: Vec::new(),
                    stderr: String::new(),
                    stderr_bytes: Vec::new(),
                    truncated: false,
                })
            })
        }
    }

    #[test]
    fn parses_scoop_shim_variants()
    {
        let quoted = "path = \"C:\\Users\\Alice Smith\\scoop\\apps\\codex\\current\\codex.exe\"\n";
        assert_eq!(
            parse_scoop_shim(quoted),
            Some((r"C:\Users\Alice Smith\scoop\apps\codex\current\codex.exe".to_owned(), Vec::new()))
        );

        let unquoted = "path = C:\\scoop\\apps\\claude\\current\\claude.exe\n";
        assert_eq!(parse_scoop_shim(unquoted), Some((r"C:\scoop\apps\claude\current\claude.exe".to_owned(), Vec::new())));

        let node_with_args = "\u{feff}path = C:\\scoop\\apps\\nodejs\\current\\node.exe\nargs = \"C:\\scoop\\apps\\tool\\cli.js\" --flag \"a \\\"b\\\" c\"\n";
        assert_eq!(
            parse_scoop_shim(node_with_args),
            Some((
                r"C:\scoop\apps\nodejs\current\node.exe".to_owned(),
                vec![r"C:\scoop\apps\tool\cli.js".to_owned(), "--flag".to_owned(), "a \"b\" c".to_owned(),]
            ))
        );
    }

    #[test]
    fn version_of_resolves_scoop_shim_before_fallback()
    {
        let dir = tempfile::tempdir().unwrap();
        let exe_path = dir.path().join("codex.exe");
        let shim_path = dir.path().join("codex.shim");
        let real_bin = dir.path().join("apps").join("codex").join("real-codex.exe");
        std::fs::write(&exe_path, b"").unwrap();
        std::fs::write(&shim_path, format!("path = {}\nargs = --shim-flag\n", real_bin.display())).unwrap();

        let runner = Arc::new(ScriptedRunner::default());
        runner.push_ok("codex-cli 0.172.0\n", "");

        let target = sample_windows_native_target();
        let executor = TargetExecutor::with_runner(&target, runner.clone());
        let version = executor.version_of(&exe_path.to_string_lossy());

        assert_eq!(version.as_deref(), Some("0.172.0"));
        let calls = runner.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].program, real_bin.to_string_lossy());
        assert_eq!(calls[0].args, vec!["--shim-flag", "--version"]);
    }

    #[test]
    fn version_of_windows_falls_back_to_cmd_and_reads_stderr_ansi_and_utf16()
    {
        let runner = Arc::new(ScriptedRunner::default());
        runner.push_fail();
        runner.push_ok("", "\x1b[32m2.1.332 (Claude Code)\x1b[0m\n");

        let target = sample_windows_native_target();
        let executor = TargetExecutor::with_runner(&target, runner.clone());
        assert_eq!(executor.version_of(r"C:\missing\claude.exe").as_deref(), Some("2.1.332"));

        let calls = runner.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].program, r"C:\missing\claude.exe");
        assert_eq!(calls[1].program, "cmd.exe");
        assert_eq!(calls[1].args, vec!["/D", "/C", r"C:\missing\claude.exe", "--version"]);

        let mut utf16 = vec![0xff, 0xfe];
        for unit in "codex-cli 0.172.0\r\n".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        let utf16_out = CommandOutput {
            status: Some(0),
            stdout: String::new(),
            stdout_bytes: utf16,
            stderr: String::new(),
            stderr_bytes: Vec::new(),
            truncated: false,
        };
        assert_eq!(extract_version_from_output(&utf16_out).as_deref(), Some("0.172.0"));
    }

    #[test]
    fn version_of_unix_falls_back_to_sh_when_direct_call_fails()
    {
        let runner = Arc::new(ScriptedRunner::default());
        runner.push_fail();
        runner.push_ok("1.5.23\n", "");

        let target = sample_wsl_target();
        let executor = TargetExecutor::with_runner(&target, runner.clone());
        assert_eq!(executor.version_of("/home/alice/.nix-profile/bin/agy").as_deref(), Some("1.5.23"));

        let calls = runner.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].program, "/home/alice/.nix-profile/bin/agy");
        assert_eq!(calls[0].args, vec!["--version"]);
        assert_eq!(calls[1].program, "/bin/sh");
        assert_eq!(calls[1].args.first().map(String::as_str), Some("-lc"));
        assert!(calls[1].args[1].contains("$HOME/.nix-profile/bin"));
        assert!(calls[1].args[1].contains("_exe_dir=\"${1%/*}\""));
        assert_eq!(calls[1].args[3], "/home/alice/.nix-profile/bin/agy");
    }

    #[test]
    fn version_of_windows_does_not_fallback_to_cmd_for_ps1()
    {
        let runner = Arc::new(ScriptedRunner::default());
        runner.push_fail();

        let target = sample_windows_native_target();
        let executor = TargetExecutor::with_runner(&target, runner.clone());
        assert_eq!(executor.version_of(r"C:\Users\alice\scoop\shims\codex.ps1"), None);

        let calls = runner.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].program, "powershell.exe");
    }

    #[test]
    fn find_in_path_env_prefers_executable_extensions_with_unicode_paths()
    {
        let dir = tempfile::tempdir().unwrap();
        let unicode_dir = dir.path().join("用户目录");
        std::fs::create_dir_all(&unicode_dir).unwrap();
        let ps1 = unicode_dir.join("codex.ps1");
        let cmd = unicode_dir.join("codex.cmd");
        std::fs::write(&ps1, b"").unwrap();
        std::fs::write(&cmd, b"").unwrap();

        let path_var = std::env::join_paths([&unicode_dir]).unwrap();
        let pathext_var = std::ffi::OsString::from(".PS1;.CMD;.EXE");
        let found = find_in_path_env("codex", Some(&path_var), Some(&pathext_var));
        assert_eq!(found, Some(cmd.to_string_lossy().into_owned()));

        std::fs::remove_file(&cmd).unwrap();
        let fallback = find_in_path_env("codex", Some(&path_var), Some(&pathext_var));
        assert_eq!(fallback, Some(ps1.to_string_lossy().into_owned()));
    }

    #[test]
    fn is_windows_absolute_recognizes_drive_unc_and_relative()
    {
        assert!(is_windows_absolute(r"C:\Users\alice\codex.exe"));
        assert!(is_windows_absolute("D:/tools/claude.exe"));
        assert!(is_windows_absolute(r"\\server\share\tool.exe"));
        assert!(!is_windows_absolute(r"apps\codex\codex.exe"));
        assert!(!is_windows_absolute("relative/tool.exe"));
    }

    #[cfg(unix)]
    #[test]
    fn unix_path_bootstrap_preserves_native_order_and_syntax()
    {
        let dir = tempfile::tempdir().unwrap();
        let custom_dir = dir.path().join("custom-bin");
        let local_bin = dir.path().join("home").join(".local").join("bin");
        std::fs::create_dir_all(&custom_dir).unwrap();
        std::fs::create_dir_all(&local_bin).unwrap();
        let mnt_dir = "/mnt/c/Windows/System32";

        let script = format!("{UNIX_PATH_BOOTSTRAP}printf '%s' \"$PATH\"");
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .env("HOME", dir.path().join("home"))
            .env("PATH", format!("{mnt_dir}:{}", custom_dir.display()))
            .output()
            .unwrap();
        assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
        let final_path = String::from_utf8_lossy(&output.stdout);
        let parts: Vec<&str> = final_path.split(':').collect();

        let custom_pos = parts.iter().position(|p| *p == custom_dir.to_string_lossy()).unwrap();
        let local_pos = parts.iter().position(|p| *p == local_bin.to_string_lossy()).unwrap();
        let mnt_pos = parts.iter().position(|p| *p == mnt_dir).unwrap();
        assert!(custom_pos < local_pos);
        assert!(local_pos < mnt_pos);
    }

    #[test]
    fn resolve_scoop_shim_decodes_utf16le_with_bom()
    {
        let dir = tempfile::tempdir().unwrap();
        let exe_path = dir.path().join("claude.exe");
        let shim_path = dir.path().join("claude.shim");
        std::fs::write(&exe_path, b"").unwrap();
        let content = "path = \"C:\\Users\\alice\\scoop\\apps\\claude-code\\current\\claude.exe\"\r\nargs = --test\r\n";
        let mut bytes = vec![0xff, 0xfe];
        for unit in content.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        std::fs::write(&shim_path, bytes).unwrap();

        assert_eq!(
            resolve_scoop_shim(&exe_path.to_string_lossy()),
            Some((r"C:\Users\alice\scoop\apps\claude-code\current\claude.exe".to_owned(), vec!["--test".to_owned()]))
        );
    }

    #[test]
    fn probe_version_captures_redacted_notes_on_failure_and_clears_on_success()
    {
        let runner = Arc::new(ScriptedRunner::default());
        runner.responses.lock().unwrap().push_back(Ok(CommandOutput {
            status: Some(1),
            stdout: "Authorization: Bearer sk-secret-123456".to_owned(),
            stdout_bytes: Vec::new(),
            stderr: r"C:\Users\alice\broken".to_owned(),
            stderr_bytes: Vec::new(),
            truncated: false,
        }));
        runner.responses.lock().unwrap().push_back(Err(CommandError::Timeout {
            stage: "cmd.exe".to_owned(),
            seconds: 12,
        }));

        let target = sample_windows_native_target();
        let executor = TargetExecutor::with_runner(&target, runner.clone());
        let failed = executor.probe_version(r"C:\missing\codex.exe");
        assert_eq!(failed.version, None);
        assert_eq!(failed.notes.len(), 2);
        assert!(failed.notes[0].starts_with("direct: status=Some(1)"));
        assert!(!failed.notes[0].contains("sk-secret-123456"));
        assert!(!failed.notes[0].contains("alice"));
        assert!(failed.notes[1].contains("cmd: error="));
        assert!(failed.notes[1].contains("12 seconds"));

        runner.push_ok("codex-cli 0.174.0\n", "");
        let ok = executor.probe_version(r"C:\missing\codex.exe");
        assert_eq!(ok.version.as_deref(), Some("0.174.0"));
        assert!(ok.notes.is_empty());
    }

    #[test]
    fn strip_windows_device_prefix_handles_drive_unc_and_volume_paths()
    {
        assert_eq!(strip_windows_device_prefix(r"\\?\C:\Users\alice\codex.exe"), r"C:\Users\alice\codex.exe");
        assert_eq!(strip_windows_device_prefix(r"\??\D:/tools/claude.exe"), "D:/tools/claude.exe");
        assert_eq!(strip_windows_device_prefix(r"\\?\UNC\server\share\tool.exe"), r"\\server\share\tool.exe");
        assert_eq!(strip_windows_device_prefix(r"\??\unc\server\share\tool.exe"), r"\\server\share\tool.exe");
        assert_eq!(
            strip_windows_device_prefix(r"\\?\Volume{12345678-1234-1234-1234-1234567890ab}\tool.exe"),
            r"\\?\Volume{12345678-1234-1234-1234-1234567890ab}\tool.exe"
        );
        assert_eq!(strip_windows_device_prefix(r"C:\Users\alice\codex.exe"), r"C:\Users\alice\codex.exe");
    }

    #[cfg(unix)]
    #[test]
    fn resolve_reparse_components_handles_nested_relative_and_cyclic_links()
    {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();

        let real_bin = root.join("apps").join("codex").join("0.174.0").join("bin");
        std::fs::create_dir_all(&real_bin).unwrap();
        let real_exe = real_bin.join("codex.exe");
        std::fs::write(&real_exe, b"").unwrap();

        let current_link = root.join("apps").join("codex").join("current");
        symlink("0.174.0", &current_link).unwrap();

        let via_current = current_link.join("bin").join("codex.exe");
        assert_eq!(resolve_reparse_components(&via_current), Some(real_exe.clone()));

        // Relative link with `..` + nested symlink
        let alias_dir = root.join("aliases");
        std::fs::create_dir_all(&alias_dir).unwrap();
        let rel_link = alias_dir.join("codex_home");
        symlink("../apps/codex/current", &rel_link).unwrap();
        assert_eq!(resolve_reparse_components(&rel_link.join("bin").join("codex.exe")), Some(real_exe));

        // Non-link path returns None
        let plain_file = root.join("plain.exe");
        std::fs::write(&plain_file, b"").unwrap();
        assert_eq!(resolve_reparse_components(&plain_file), None);

        // Symlink cycle terminates cleanly without hanging
        let loop_a = root.join("loop_a");
        let loop_b = root.join("loop_b");
        symlink(&loop_b, &loop_a).unwrap();
        symlink(&loop_a, &loop_b).unwrap();
        assert_eq!(resolve_reparse_components(&loop_a.join("file")), None);
    }

    #[cfg(unix)]
    #[test]
    fn probe_version_windows_falls_back_to_reparse_resolved_shim_and_direct_paths()
    {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();

        let real_bin = root.join("apps").join("codex").join("0.174.0").join("bin");
        std::fs::create_dir_all(&real_bin).unwrap();
        let real_exe = real_bin.join("codex.exe");
        let real_cli_js = real_bin.join("cli.js");
        std::fs::write(&real_exe, b"").unwrap();
        std::fs::write(&real_cli_js, b"").unwrap();

        let current_link = root.join("apps").join("codex").join("current");
        symlink("0.174.0", &current_link).unwrap();

        let shims_dir = root.join("shims");
        std::fs::create_dir_all(&shims_dir).unwrap();
        let shim_exe = shims_dir.join("codex.exe");
        let shim_file = shims_dir.join("codex.shim");
        let target_via_current = current_link.join("bin").join("codex.exe");
        let arg_via_current = current_link.join("bin").join("cli.js");
        std::fs::write(&shim_exe, b"").unwrap();
        std::fs::write(
            &shim_file,
            format!("path = \"{}\"\nargs = \"{}\" --flag\n", target_via_current.display(), arg_via_current.display()),
        )
        .unwrap();

        let runner = Arc::new(ScriptedRunner::default());
        runner.responses.lock().unwrap().push_back(Err(CommandError::Io {
            stage: target_via_current.to_string_lossy().into_owned(),
            message: "无法遍历该路径，因为它包含不受信任的装入点。 (os error 448)".to_owned(),
        }));
        runner.push_ok("codex-cli 0.174.0\n", "");

        let target = sample_windows_native_target();
        let executor = TargetExecutor::with_runner(&target, runner.clone());
        let probed = executor.probe_version(&shim_exe.to_string_lossy());
        assert_eq!(probed.version.as_deref(), Some("0.174.0"));
        assert!(probed.notes.is_empty());

        let calls = runner.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].program, target_via_current.to_string_lossy());
        assert_eq!(calls[1].program, real_exe.to_string_lossy());
        assert_eq!(calls[1].args, vec![real_cli_js.to_string_lossy().into_owned(), "--flag".to_owned(), "--version".to_owned()]);
        drop(calls);

        // Direct symlinked executable fallback (`direct` fails with Io error -> `direct-resolved` succeeds)
        let direct_link = root.join("direct-codex.exe");
        symlink(&target_via_current, &direct_link).unwrap();
        let runner2 = Arc::new(ScriptedRunner::default());
        runner2.responses.lock().unwrap().push_back(Err(CommandError::Io {
            stage: direct_link.to_string_lossy().into_owned(),
            message: "os error 448".to_owned(),
        }));
        runner2.push_ok("codex-cli 0.174.0\n", "");

        let executor2 = TargetExecutor::with_runner(&target, runner2.clone());
        let probed2 = executor2.probe_version(&direct_link.to_string_lossy());
        assert_eq!(probed2.version.as_deref(), Some("0.174.0"));
        assert!(probed2.notes.is_empty());

        let calls2 = runner2.calls.lock().unwrap();
        assert_eq!(calls2.len(), 2);
        assert_eq!(calls2[0].program, direct_link.to_string_lossy());
        assert_eq!(calls2[1].program, real_exe.to_string_lossy());
        assert_eq!(calls2[1].args, vec!["--version"]);
    }
}
