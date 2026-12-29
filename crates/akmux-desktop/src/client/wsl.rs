//! WSL2 distribution discovery, binary auto-deploy, and stdio-bridge `WslHostAdapter`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use akmux_protocol::*;
use sha2::{Digest, Sha256};

use super::framed_rpc::StdioBridgeHostAdapter;
use super::{configure_background_command, HostClient};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WslDistroInfo
{
    pub name: String,
    pub state: String,
    pub is_running: bool,
    pub version: Option<u32>,
}

/// Decodes `wsl.exe` stdout/stderr which Windows often emits as UTF-16LE.
pub fn decode_wsl_output(bytes: &[u8]) -> String
{
    let looks_utf16 = bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 2 && bytes.iter().skip(1).step_by(2).any(|&b| b == 0));
    if looks_utf16 {
        let start = if bytes.starts_with(&[0xFF, 0xFE]) { 2 } else { 0 };
        let (chunks, _) = bytes[start..].as_chunks::<2>();
        let units: Vec<u16> = chunks.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn indicates_no_wsl_distros(text: &str) -> bool
{
    let lower = text.to_ascii_lowercase();
    lower.contains("no installed distributions")
        || lower.contains("wsl.exe --install")
        || lower.contains("wsl --install")
        || lower.contains("aka.ms/wslstore")
        || text.contains("没有已安装的分发")
        || text.contains("没有已安装的发行版")
}

/// Parses `wsl.exe -l -v` output across English and localized Windows installations,
/// excluding Docker Desktop internal distributions.
pub fn parse_wsl_list_output(bytes: &[u8]) -> Vec<WslDistroInfo>
{
    let text = decode_wsl_output(bytes);
    let mut distros = Vec::new();
    let mut first_line = true;
    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('*').trim();
        if line.is_empty() {
            continue;
        }
        if first_line {
            first_line = false;
            continue;
        }
        let tokens: Vec<_> = line.split_whitespace().collect();
        if tokens.len() < 3 {
            continue;
        }
        let Some(version) = tokens.last().and_then(|tok| tok.parse::<u32>().ok()) else {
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
        if name.is_empty() || matches!(name.as_str(), "docker-desktop" | "docker-desktop-data") {
            continue;
        }
        let lower_state = state.to_ascii_lowercase();
        let is_running = lower_state == "running" || state.contains("正在运行");
        distros.push(WslDistroInfo {
            name,
            state,
            is_running,
            version: Some(version),
        });
    }
    distros
}

/// Enumerates installed WSL distributions on Windows (returns empty list on non-Windows).
pub fn discover_wsl_distros() -> Result<Vec<WslDistroInfo>, RpcError>
{
    #[cfg(windows)]
    {
        let mut cmd = Command::new("wsl.exe");
        configure_background_command(&mut cmd);
        let output = cmd
            .args(["-l", "-v"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to run wsl.exe: {e}")))?;
        if !output.status.success() {
            let combined = format!("{}\n{}", decode_wsl_output(&output.stdout), decode_wsl_output(&output.stderr));
            if indicates_no_wsl_distros(&combined) {
                return Ok(Vec::new());
            }
            let detail = combined.trim();
            let message: String = if detail.is_empty() {
                "wsl.exe returned an error".to_owned()
            } else {
                detail.chars().take(240).collect()
            };
            return Err(RpcError::new(RpcErrorCode::Internal, message));
        }
        Ok(parse_wsl_list_output(&output.stdout))
    }
    #[cfg(not(windows))]
    {
        let _ = indicates_no_wsl_distros;
        Ok(Vec::new())
    }
}

pub fn wsl_host_id_for_distro(distro: &str) -> String
{
    format!("wsl:{}", distro.trim())
}

/// WSL2 Host adapter connecting via `wsl.exe -d <distro> -- ... akmuxd bridge-stdio`
/// with automatic SHA-256 verified binary deployment when `wsl-bin/akmuxd-linux-x86_64` is bundled.
pub struct WslHostAdapter
{
    inner: StdioBridgeHostAdapter,
    wsl_info: HostInfo,
}

/// Standard POSIX + Linux user/system PATH bootstrap for non-login `wsl.exe -- sh -c`
/// invocations, ensuring core utilities and user-installed binaries are discoverable across distros.
const WSL_PATH_BOOTSTRAP: &str = concat!(
    "PATH=\"$HOME/.local/share/akmux/bin:$HOME/.local/bin:$HOME/.cargo/bin:",
    "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:",
    "/run/wrappers/bin:/run/current-system/sw/bin:$HOME/.nix-profile/bin:${PATH:-}\"; export PATH; ",
    "_akmux_u=\"${USER:-$(id -un 2>/dev/null)}\"; ",
    "[ -n \"$_akmux_u\" ] && PATH=\"/etc/profiles/per-user/$_akmux_u/bin:$PATH\" && export PATH; ",
);

/// Builds the non-login `sh -c` launch script for WSL bridge connections:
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
    script.push_str(concat!(
        "_akmux_uid=\"$(id -u 2>/dev/null)\"; ",
        "_akmux_socks=\"\"; ",
        "[ -n \"${XDG_RUNTIME_DIR:-}\" ] && _akmux_socks=\"$_akmux_socks ${XDG_RUNTIME_DIR}/akmux/akmuxd.sock\"; ",
        "[ -n \"$_akmux_uid\" ] && _akmux_socks=\"$_akmux_socks /run/user/${_akmux_uid}/akmux/akmuxd.sock\"; ",
        "_akmux_socks=\"$_akmux_socks $HOME/.local/share/akmux/akmuxd.sock\"; ",
        "if command -v python3 >/dev/null 2>&1; then ",
        "for _s in $_akmux_socks; do ",
        "[ -S \"$_s\" ] || continue; ",
        "python3 -u -c '",
        "import os,socket,sys,threading\n",
        "s=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM)\n",
        "try:\n",
        " s.connect(sys.argv[1])\n",
        "except Exception:\n",
        " sys.exit(1)\n",
        "def wa(fd,d):\n",
        " mv=memoryview(d)\n",
        " while mv:\n",
        "  n=os.write(fd,mv)\n",
        "  mv=mv[n:]\n",
        "wa(1,b\"AKMXBRG1\")\n",
        "def up():\n",
        " try:\n",
        "  while True:\n",
        "   b=os.read(0,65536)\n",
        "   if not b: break\n",
        "   s.sendall(b)\n",
        " except Exception: pass\n",
        " finally:\n",
        "  try: s.shutdown(socket.SHUT_WR)\n",
        "  except Exception: pass\n",
        "threading.Thread(target=up,daemon=True).start()\n",
        "try:\n",
        " while True:\n",
        "  b=s.recv(65536)\n",
        "  if not b: break\n",
        "  wa(1,b)\n",
        "except Exception: pass\n",
        "' \"$_s\" && exit 0; ",
        "done; ",
        "fi; ",
    ));

    // 1b. If an `akmuxd` process owned by the current user is already running,
    // invoke its executable from `/proc/<pid>/exe` in `bridge-stdio` mode (which auto-proxies to the live socket).
    script.push_str(
        "for _p in /proc/[0-9]*; do \
           [ -O \"$_p\" ] || continue; \
           [ \"$(cat \"$_p/comm\" 2>/dev/null)\" = \"akmuxd\" ] || continue; \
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

impl WslHostAdapter
{
    pub fn connect(distro: &str) -> Result<Self, RpcError>
    {
        let clean = distro.trim();
        if clean.is_empty() || clean.starts_with('-') || clean.chars().any(char::is_control) {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "invalid WSL distribution name"));
        }

        let started = Instant::now();
        // Best-effort deploy: if deployment fails or the bundled binary's libc/ABI is incompatible
        // with the target distro, fall back cleanly to attaching to an active `akmuxd.sock` or native `akmuxd`.
        let deployed_bin = ensure_wsl_binaries_deployed(clean).ok().flatten();
        let launch_script = build_wsl_launch_script(deployed_bin.as_deref());

        let host_id = wsl_host_id_for_distro(clean);
        let placeholder = HostInfo {
            host_id: host_id.clone(),
            display_name: format!("WSL {clean}"),
            kind: HostKind::Wsl,
            status: HostStatus::Connecting,
            transport: TransportMode::WslBridge,
            os: "linux".into(),
            arch: "x86_64".into(),
            home_dir: String::new(),
            general_root_dir: String::new(),
            daemon_version: String::new(),
            protocol_version: 0,
            distribution: Some(clean.to_owned()),
            latency_ms: None,
            status_reason: None,
            enabled_agents: Vec::new(),
            registered_agents: Vec::new(),
        };

        // Use non-login `sh -c` so user login profiles/MOTDs never corrupt the binary `AKMXBRG1` handshake.
        let args = vec!["-d".into(), clean.to_owned(), "--".into(), "sh".into(), "-c".into(), launch_script];
        let inner = StdioBridgeHostAdapter::spawn("wsl.exe", &args, placeholder)?;
        let mut wsl_info = inner.host_info();
        wsl_info.host_id = host_id;
        wsl_info.display_name = format!("WSL {clean}");
        wsl_info.kind = HostKind::Wsl;
        wsl_info.transport = TransportMode::WslBridge;
        wsl_info.distribution = Some(clean.to_owned());
        wsl_info.latency_ms = Some(started.elapsed().as_millis() as u32);
        Ok(Self { inner, wsl_info })
    }
}

impl HostClient for WslHostAdapter
{
    fn host_info(&self) -> HostInfo
    {
        self.wsl_info.clone()
    }

    fn call(&self, request: RpcRequest) -> Result<RpcResponse, RpcError>
    {
        self.inner.call(request)
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        self.inner.drain_events()
    }

    fn take_latest_binary_frame(&self) -> Option<Vec<u8>>
    {
        self.inner.take_latest_binary_frame()
    }
}

fn find_bundled_wsl_dir() -> Option<PathBuf>
{
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("wsl-bin");
    dir.is_dir().then_some(dir)
}

fn sha256_hex(bytes: &[u8]) -> String
{
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn ensure_wsl_binaries_deployed(distro: &str) -> Result<Option<String>, RpcError>
{
    let Some(wsl_dir) = find_bundled_wsl_dir() else {
        return Ok(None);
    };
    let daemon_src = wsl_dir.join("akmuxd-linux-x86_64");
    if !daemon_src.is_file() {
        return Ok(None);
    }
    deploy_single_wsl_binary(distro, &daemon_src, "$HOME/.local/share/akmux/bin/akmuxd")?;
    let cef_src = wsl_dir.join("akmux-cef-host-linux-x86_64");
    if cef_src.is_file() {
        let _ = deploy_single_wsl_binary(distro, &cef_src, "$HOME/.local/share/akmux/bin/akmux-cef-host");
    }
    Ok(Some("$HOME/.local/share/akmux/bin/akmuxd".to_owned()))
}

fn deploy_single_wsl_binary(distro: &str, local_path: &Path, remote_path: &str) -> Result<(), RpcError>
{
    let bytes = std::fs::read(local_path).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to read {}: {e}", local_path.display())))?;
    let expected = sha256_hex(&bytes);
    let check_script = format!(
        "{WSL_PATH_BOOTSTRAP}if [ -x \"{remote_path}\" ]; then actual=$(sha256sum \"{remote_path}\" 2>/dev/null | awk '{{print $1}}'); [ \"$actual\" = \"{expected}\" ] && echo MATCH && exit 0; fi; echo MISMATCH"
    );

    let mut check_cmd = Command::new("wsl.exe");
    configure_background_command(&mut check_cmd);
    let check_out = check_cmd
        .args(["-d", distro, "--", "sh", "-c", &check_script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("WSL check failed: {e}")))?;
    if check_out.status.success() && String::from_utf8_lossy(&check_out.stdout).trim() == "MATCH" {
        return Ok(());
    }

    let install_script = format!(
        "{WSL_PATH_BOOTSTRAP}mkdir -p \"$HOME/.local/share/akmux/bin\" && cat > \"{remote_path}.tmp\" && chmod 755 \"{remote_path}.tmp\" && mv -f \"{remote_path}.tmp\" \"{remote_path}\""
    );
    let mut push_cmd = Command::new("wsl.exe");
    configure_background_command(&mut push_cmd);
    let mut child = push_cmd
        .args(["-d", distro, "--", "sh", "-c", &install_script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to deploy akmuxd to WSL: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&bytes)
            .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to stream akmuxd to WSL: {e}")))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("WSL binary deploy failed: {e}")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(RpcError::new(RpcErrorCode::Internal, format!("WSL deploy error: {err}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests
{
    use super::*;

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
        let script = build_wsl_launch_script(Some("$HOME/.local/share/akmux/bin/akmuxd"));
        assert!(script.contains("/run/current-system/sw/bin"));
        assert!(script.contains("/etc/profiles/per-user/"));
        assert!(script.contains("/run/user/${_akmux_uid}/akmux/akmuxd.sock"));
        assert!(script.contains("/proc/[0-9]*"));
        assert!(script.contains("--version >/dev/null 2>&1"));
        assert!(script.contains("wsl_akmuxd_not_found"));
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
