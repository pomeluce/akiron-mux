use super::{FIND_EXECUTABLE_TIMEOUT, VERSION_TIMEOUT};
use crate::core::command::CommandSpec;

pub(super) const UNIX_PATH_BOOTSTRAP: &str = r#"if [ -z "${USER:-}" ] && [ -n "${LOGNAME:-}" ]; then USER="$LOGNAME"; fi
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

pub(super) fn find_unix_executable_spec(name: &str) -> CommandSpec
{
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
}

pub(super) fn parse_unix_executable_stdout(stdout: &str) -> Option<String>
{
    let mut lines = stdout.lines().map(str::trim);
    if lines.find(|line| *line == "__AKMUX_EXE__").is_some() {
        lines.find(|line| !line.is_empty()).map(ToOwned::to_owned)
    } else {
        stdout.lines().map(str::trim).find(|line| !line.is_empty()).map(ToOwned::to_owned)
    }
}

pub(super) fn unix_version_sh_spec(executable: &str) -> CommandSpec
{
    let script = format!(
        "{UNIX_PATH_BOOTSTRAP}_exe_dir=\"${{1%/*}}\"\nif [ -n \"$_exe_dir\" ] && [ \"$_exe_dir\" != \"$1\" ] && [ -d \"$_exe_dir\" ]; then PATH=\"$_exe_dir:$PATH\"; export PATH; fi\n\"$1\" --version"
    );
    CommandSpec::new("/bin/sh").args(["-lc", &script, "akmux", executable]).timeout(VERSION_TIMEOUT)
}
