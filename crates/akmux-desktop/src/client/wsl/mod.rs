//! WSL2 distribution discovery, binary auto-deploy, and stdio-bridge `WslHostAdapter`.

mod script;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use akmux_protocol::*;
use sha2::{Digest, Sha256};

use self::script::{build_wsl_launch_script, build_wsl_sh_args, WSL_PATH_BOOTSTRAP};
use super::stdio_bridge::StdioBridgeHostAdapter;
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

/// WSL2 Host adapter connecting via `wsl.exe -d <distro> --exec /bin/sh -c ...`
/// with automatic SHA-256 verified binary deployment when `wsl-bin/akmuxd-linux-x86_64` is bundled.
pub struct WslHostAdapter
{
    inner: StdioBridgeHostAdapter,
    wsl_info: HostInfo,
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

        // Use `--exec /bin/sh -c` so `wsl.exe` bypasses the user's default login shell
        // (preserving argv verbatim and preventing login profiles/MOTDs from corrupting `AKMXBRG1`).
        let args = build_wsl_sh_args(clean, &launch_script);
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

impl WslHostAdapter
{
    fn normalize_host_info(&self, mut info: HostInfo) -> HostInfo
    {
        info.host_id = self.wsl_info.host_id.clone();
        info.display_name = self.wsl_info.display_name.clone();
        info.kind = HostKind::Wsl;
        info.transport = TransportMode::WslBridge;
        info.distribution = self.wsl_info.distribution.clone();
        if info.latency_ms.is_none() {
            info.latency_ms = self.wsl_info.latency_ms;
        }
        info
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
        match self.inner.call(request)? {
            RpcResponse::HostInfo(info) => Ok(RpcResponse::HostInfo(Box::new(self.normalize_host_info(*info)))),
            RpcResponse::ProviderSnapshots(mut snaps) => {
                for snap in &mut snaps {
                    snap.host_id = self.wsl_info.host_id.clone();
                }
                Ok(RpcResponse::ProviderSnapshots(snaps))
            }
            other => Ok(other),
        }
    }

    fn drain_events(&self) -> Vec<RpcEventEnvelope>
    {
        let mut events = self.inner.drain_events();
        for env in &mut events {
            env.host_id = self.wsl_info.host_id.clone();
        }
        events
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
    deploy_single_wsl_binary(distro, &daemon_src, "$HOME/.local/share/akmux/wsl-bin/akmuxd")?;
    let cef_src = wsl_dir.join("akmux-cef-host-linux-x86_64");
    if cef_src.is_file() {
        let _ = deploy_single_wsl_binary(distro, &cef_src, "$HOME/.local/share/akmux/wsl-bin/akmux-cef-host");
    }
    Ok(Some("$HOME/.local/share/akmux/wsl-bin/akmuxd".to_owned()))
}

fn deploy_single_wsl_binary(distro: &str, local_path: &Path, remote_path: &str) -> Result<(), RpcError>
{
    let bytes = std::fs::read(local_path).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to read {}: {e}", local_path.display())))?;
    let expected = sha256_hex(&bytes);
    let check_script = format!(
        "{WSL_PATH_BOOTSTRAP}if [ -x \"{remote_path}\" ]; then actual=$(sha256sum \"{remote_path}\" 2>/dev/null | awk '{{print $1}}'); [ \"$actual\" = \"{expected}\" ] && echo MATCH && exit 0; fi; echo MISMATCH"
    );

    let check_args = build_wsl_sh_args(distro, &check_script);
    let mut check_cmd = Command::new("wsl.exe");
    configure_background_command(&mut check_cmd);
    let check_out = check_cmd
        .args(&check_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("WSL check failed: {e}")))?;
    if check_out.status.success() && String::from_utf8_lossy(&check_out.stdout).trim() == "MATCH" {
        return Ok(());
    }

    let install_script = format!(
        "{WSL_PATH_BOOTSTRAP}mkdir -p \"$HOME/.local/share/akmux/wsl-bin\" && cat > \"{remote_path}.tmp\" && chmod 755 \"{remote_path}.tmp\" && mv -f \"{remote_path}.tmp\" \"{remote_path}\""
    );
    let install_args = build_wsl_sh_args(distro, &install_script);
    let mut push_cmd = Command::new("wsl.exe");
    configure_background_command(&mut push_cmd);
    let mut child = push_cmd
        .args(&install_args)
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
