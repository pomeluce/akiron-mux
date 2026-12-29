//! WSL2 non-login shell launch script builder, Python Unix socket relay, and unit tests.

/// Standard POSIX + Linux user/system PATH bootstrap for non-login `wsl.exe --exec /bin/sh -c`
/// invocations, ensuring core utilities and user-installed binaries are discoverable across distros.
pub(super) const WSL_PATH_BOOTSTRAP: &str = concat!(
    "PATH=\"$HOME/.local/share/akmux/bin:$HOME/.local/bin:$HOME/.cargo/bin:",
    "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:",
    "/run/wrappers/bin:/run/current-system/sw/bin:$HOME/.nix-profile/bin:${PATH:-}\"; export PATH; ",
    "_akmux_u=\"${USER:-$(id -un 2>/dev/null)}\"; ",
    "[ -n \"$_akmux_u\" ] && PATH=\"/etc/profiles/per-user/$_akmux_u/bin:$PATH\" && export PATH; ",
);

/// Single-line base64-encoded Python 3 stdio <-> Unix domain socket relay (`AKMXBRG1`).
/// Kept newline-free so Windows `CreateProcessW` -> `wsl.exe --exec /bin/sh -c` passes argv verbatim.
const PYTHON_UNIX_BRIDGE_B64: &str = concat!(
    "aW1wb3J0IG9zLHNvY2tldCxzeXMsdGhyZWFkaW5nCnM9c29ja2V0LnNvY2tldChzb2NrZXQuQUZfVU5JWCxzb2NrZXQuU09DS19TVFJFQU0p",
    "CnRyeToKIHMuY29ubmVjdChzeXMuYXJndlsxXSkKZXhjZXB0IEV4Y2VwdGlvbjoKIHN5cy5leGl0KDEpCmRlZiB3YShmZCxkKToKIG12PW1l",
    "bW9yeXZpZXcoZCkKIHdoaWxlIG12OgogIG49b3Mud3JpdGUoZmQsbXYpCiAgbXY9bXZbbjpdCndhKDEsYiJBS01YQlJHMSIpCmRlZiB1cCgp",
    "OgogdHJ5OgogIHdoaWxlIFRydWU6CiAgIGI9b3MucmVhZCgwLDY1NTM2KQogICBpZiBub3QgYjogYnJlYWsKICAgcy5zZW5kYWxsKGIpCiBl",
    "eGNlcHQgRXhjZXB0aW9uOiBwYXNzCiBmaW5hbGx5OgogIHRyeTogcy5zaHV0ZG93bihzb2NrZXQuU0hVVF9XUikKICBleGNlcHQgRXhjZXB0",
    "aW9uOiBwYXNzCnRocmVhZGluZy5UaHJlYWQodGFyZ2V0PXVwLGRhZW1vbj1UcnVlKS5zdGFydCgpCnRyeToKIHdoaWxlIFRydWU6CiAgYj1z",
    "LnJlY3YoNjU1MzYpCiAgaWYgbm90IGI6IGJyZWFrCiAgd2EoMSxiKQpleGNlcHQgRXhjZXB0aW9uOiBwYXNzCg==",
);

/// Builds `wsl.exe` arguments that bypass the user's default login shell (`--exec /bin/sh -c`)
/// so argument quoting is preserved verbatim and shell profiles/MOTDs never corrupt binary stdio.
pub(crate) fn build_wsl_sh_args(distro: &str, script: &str) -> Vec<String>
{
    vec![
        "-d".to_owned(),
        distro.to_owned(),
        "--exec".to_owned(),
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        script.to_owned(),
    ]
}

/// Builds the non-login `/bin/sh -c` launch script for WSL bridge connections:
/// 1. If a local `akmuxd` Unix socket (`$XDG_RUNTIME_DIR/akmux/akmuxd.sock`,
///    `/run/user/<uid>/akmux/akmuxd.sock`, or `$HOME/.local/share/akmux/akmuxd.sock`) is already
///    listening (e.g. systemd service or manual `akmuxd serve`), attach directly to it via a
///    binary stdio-to-socket relay or the running daemon's own executable (`/proc/<pid>/exe`).
/// 2. Otherwise search runnable `akmuxd` binaries (verifying `--version` so a binary whose libc/ABI
///    does not match the target distro is skipped cleanly in favor of a native installation).
pub(crate) fn build_wsl_launch_script(deployed_bin: Option<&str>) -> String
{
    let mut script = String::from(WSL_PATH_BOOTSTRAP);

    // 1a. If an `akmuxd` Unix socket is already listening and `python3` is available,
    // bridge stdio directly to the running socket to reuse the active daemon instance.
    script.push_str("_akmux_uid=\"$(id -u 2>/dev/null)\"; ");
    script.push_str("_akmux_socks=\"\"; ");
    script.push_str("[ -n \"${XDG_RUNTIME_DIR:-}\" ] && _akmux_socks=\"$_akmux_socks ${XDG_RUNTIME_DIR}/akmux/akmuxd.sock\"; ");
    script.push_str("[ -n \"$_akmux_uid\" ] && _akmux_socks=\"$_akmux_socks /run/user/${_akmux_uid}/akmux/akmuxd.sock\"; ");
    script.push_str("_akmux_socks=\"$_akmux_socks $HOME/.local/share/akmux/akmuxd.sock\"; ");
    script.push_str("if command -v python3 >/dev/null 2>&1; then ");
    script.push_str("for _s in $_akmux_socks; do ");
    script.push_str("[ -S \"$_s\" ] || continue; ");
    script.push_str("python3 -u -c \"import base64;exec(base64.b64decode('");
    script.push_str(PYTHON_UNIX_BRIDGE_B64);
    script.push_str("'))\" \"$_s\" && exit 0; ");
    script.push_str("done; ");
    script.push_str("fi; ");

    // 1b. If an `akmuxd` process owned by the current user is already running (including wrapped binaries),
    // invoke its executable from `/proc/<pid>/exe` in `bridge-stdio` mode (which auto-proxies to the live socket).
    script.push_str(
        "for _p in /proc/[0-9]*; do \
           [ -O \"$_p\" ] || continue; \
           case \"$(cat \"$_p/comm\" 2>/dev/null)\" in akmuxd|.akmuxd-wrapped) ;; *) continue ;; esac; \
           _exe=\"$(readlink -f \"$_p/exe\" 2>/dev/null)\"; \
           if [ -n \"$_exe\" ] && [ -x \"$_exe\" ] && \"$_exe\" --version >/dev/null 2>&1; then \
             exec \"$_exe\" bridge-stdio; \
           fi; \
         done; ",
    );

    // 2. Fall back to runnable installed/deployed `akmuxd` binaries (testing `--version` first so
    // an ABI-incompatible bundled binary does not shadow a natively installed `akmuxd`).
    let mut candidates = Vec::<String>::new();
    if let Some(remote_path) = deployed_bin {
        candidates.push(format!("\"{remote_path}\""));
    }
    candidates.extend([
        "\"$HOME/.local/share/akmux/bin/akmuxd\"".to_owned(),
        "\"$HOME/.cargo/bin/akmuxd\"".to_owned(),
        "\"/run/current-system/sw/bin/akmuxd\"".to_owned(),
        "\"/etc/profiles/per-user/$_akmux_u/bin/akmuxd\"".to_owned(),
        "\"$HOME/.nix-profile/bin/akmuxd\"".to_owned(),
        "\"/usr/local/bin/akmuxd\"".to_owned(),
        "\"/usr/bin/akmuxd\"".to_owned(),
        "\"$(command -v akmuxd 2>/dev/null)\"".to_owned(),
    ]);
    script.push_str("for _b in ");
    script.push_str(&candidates.join(" "));
    script.push_str(
        "; do \
           [ -n \"$_b\" ] && [ -x \"$_b\" ] && \"$_b\" --version >/dev/null 2>&1 && exec \"$_b\" bridge-stdio; \
         done; \
         echo 'wsl_akmuxd_not_found: no runnable akmuxd binary or active akmuxd.sock found in WSL' >&2; \
         exit 127",
    );
    script
}

#[cfg(test)]
mod tests
{
    use std::io::Write;
    use std::process::{Command, Stdio};

    use akmux_protocol::BRIDGE_MAGIC;

    use super::*;
    use crate::client::wsl::parse_wsl_list_output;

    #[test]
    fn parses_utf16_and_localized_wsl_list_and_filters_docker()
    {
        let text = "  名称              状态            版本\n* Ubuntu-24.04    正在运行        2\n  NixOS           Stopped         2\n  docker-desktop  Running         2\n";
        let mut utf16 = vec![0xFFu8, 0xFEu8];
        for u in text.encode_utf16() {
            utf16.extend_from_slice(&u.to_le_bytes());
        }
        let parsed = parse_wsl_list_output(&utf16);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "Ubuntu-24.04");
        assert!(parsed[0].is_running);
        assert_eq!(parsed[0].version, Some(2));
        assert_eq!(parsed[1].name, "NixOS");
        assert!(!parsed[1].is_running);
    }

    #[test]
    fn wsl_launch_script_bootstraps_standard_paths_and_probes_running_socket_and_proc()
    {
        let script = build_wsl_launch_script(Some("$HOME/.local/share/akmux/wsl-bin/akmuxd"));
        assert!(!script.contains('\n'), "WSL launch script must stay single-line for Windows argv");
        assert!(script.contains("/run/current-system/sw/bin"));
        assert!(script.contains("/etc/profiles/per-user/"));
        assert!(script.contains("/run/user/${_akmux_uid}/akmux/akmuxd.sock"));
        assert!(script.contains("/proc/[0-9]*"));
        assert!(script.contains(".akmuxd-wrapped"));
        assert!(script.contains("--version >/dev/null 2>&1"));
        assert!(script.contains("wsl_akmuxd_not_found"));

        let args = build_wsl_sh_args("NixOS", &script);
        assert_eq!(&args[..5], &["-d", "NixOS", "--exec", "/bin/sh", "-c"]);
    }

    #[cfg(unix)]
    #[test]
    fn wsl_launch_script_attaches_directly_to_live_unix_socket_and_relays_frames()
    {
        use std::io::Read;
        use std::os::unix::net::UnixListener;

        if Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let runtime_dir = dir.path().join("run");
        let sock_dir = runtime_dir.join("akmux");
        std::fs::create_dir_all(&sock_dir).unwrap();
        let sock_path = sock_dir.join("akmuxd.sock");
        let listener = UnixListener::bind(&sock_path).unwrap();

        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4];
            conn.read_exact(&mut buf).unwrap();
            assert_eq!(&buf, b"PING");
            conn.write_all(b"PONG").unwrap();
        });

        let script = build_wsl_launch_script(None);
        let mut child = Command::new("sh")
            .args(["-c", &script])
            .env("XDG_RUNTIME_DIR", &runtime_dir)
            .env("HOME", dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let mut stdout = child.stdout.take().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut magic = [0u8; 8];
        stdout.read_exact(&mut magic).unwrap();
        assert_eq!(&magic, BRIDGE_MAGIC);

        stdin.write_all(b"PING").unwrap();
        stdin.flush().unwrap();
        drop(stdin);

        let mut reply = [0u8; 4];
        stdout.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"PONG");
        let status = child.wait().unwrap();
        assert!(status.success());
        server.join().unwrap();
    }
}
