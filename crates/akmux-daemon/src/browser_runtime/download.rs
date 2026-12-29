//! Official CEF Minimal CDN download, SHA-1 verification, and safe pure-Rust `.tar.bz2` extraction.

use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bzip2::read::BzDecoder;
use sha1::{Digest, Sha1};

use super::cef_client::find_cef_runtime_in_dir;
use super::elf_patch::{ensure_linux_cef_resources_linked, ensure_linux_elf_runtime_patched, spawn_stderr_collector, summarize_stderr};
use super::validation::ensure_private_dir;
use super::{cef_artifact_for_current_platform, RuntimeDownloadState, CEF_CDN_BASE, CEF_PINNED_VERSION};

pub fn is_allowed_cef_download_url(raw: &str) -> bool
{
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    parsed.scheme() == "https" && host == "cef-builds.spotifycdn.com"
}

pub fn verify_file_sha1(path: &Path, expected_hex: &str) -> Result<(), String>
{
    let mut file = std::fs::File::open(path).map_err(|e| format!("failed to open archive for SHA-1 check: {e}"))?;
    let mut hasher = Sha1::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("failed to read archive for SHA-1 check: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = format!("{:x}", hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_hex.trim()) {
        return Err(format!("CEF archive SHA-1 mismatch: expected {expected_hex}, got {actual}"));
    }
    Ok(())
}

/// Downloads, SHA-1 verifies, safely extracts (`Release/` + `Resources/`), patches on non-FHS Linux,
/// and atomically activates the pinned official CEF 158.0.7 Minimal runtime.
pub(crate) fn download_and_install_cef_runtime(
    runtime_root: &Path,
    dl_state: &Arc<Mutex<RuntimeDownloadState>>,
    cancel: &Arc<AtomicBool>,
    install_lock: &Arc<Mutex<()>>,
) -> Result<(), String>
{
    const MAX_CEF_ARCHIVE_BYTES: u64 = 550 * 1024 * 1024;
    let spec = cef_artifact_for_current_platform().ok_or_else(|| {
        format!(
            "Embedded Chromium (CEF) does not publish prebuilt binaries for {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    ensure_private_dir(runtime_root).map_err(|e| format!("failed to create CEF runtime dir: {e}"))?;
    cleanup_stale_staging_entries(runtime_root);

    if cancel.load(Ordering::SeqCst) {
        return Err("download cancelled".into());
    }

    let download_url = format!("{CEF_CDN_BASE}/{}", spec.filename);
    if !is_allowed_cef_download_url(&download_url) {
        return Err(format!("refusing unexpected CEF download URL `{download_url}`"));
    }

    if let Ok(mut st) = dl_state.lock() {
        st.progress_pct = 5;
    }

    let archive_path = runtime_root.join(format!(".cef-{}.tar.bz2", uuid::Uuid::new_v4().simple()));
    let mut child = crate::process_util::std_background_command("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "25",
            "--speed-limit",
            "10240",
            "--speed-time",
            "60",
            "--max-redirs",
            "5",
            "--max-time",
            "900",
            "--max-filesize",
            &MAX_CEF_ARCHIVE_BYTES.to_string(),
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "-w",
            "%{url_effective}",
            "-o",
        ])
        .arg(&archive_path)
        .arg("--")
        .arg(&download_url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to launch curl for CEF runtime download: {e}"))?;
    let curl_stderr = child.stderr.take().map(spawn_stderr_collector).unwrap_or_else(|| Arc::new(Mutex::new(String::new())));

    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&archive_path);
            return Err("download cancelled".into());
        }
        if let Ok(Some(status)) = child.try_wait() {
            let mut effective_url = String::new();
            if let Some(mut out) = child.stdout.take() {
                let _ = out.read_to_string(&mut effective_url);
            }
            if !status.success() {
                let _ = std::fs::remove_file(&archive_path);
                if status.code() == Some(28) {
                    return Err("CEF runtime download timed out".into());
                }
                let detail = summarize_stderr(&curl_stderr);
                if detail.is_empty() {
                    return Err(format!("CEF runtime download failed ({status})"));
                }
                return Err(format!("CEF runtime download failed ({status}): {detail}"));
            }
            let effective_trimmed = effective_url.trim();
            if !effective_trimmed.is_empty() && !is_allowed_cef_download_url(effective_trimmed) {
                let _ = std::fs::remove_file(&archive_path);
                return Err(format!("refusing redirected CEF host `{effective_trimmed}`"));
            }
            break;
        }
        if let Ok(meta) = std::fs::metadata(&archive_path) {
            if meta.len() > MAX_CEF_ARCHIVE_BYTES {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&archive_path);
                return Err("CEF download exceeded 550 MB size cap".into());
            }
            let denom = spec.expected_bytes.max(1);
            let est = 5u64 + ((meta.len() * 68) / denom).min(68);
            if let Ok(mut st) = dl_state.lock() {
                st.progress_pct = est as u8;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    if let Ok(mut st) = dl_state.lock() {
        st.progress_pct = 75;
    }
    if let Err(err) = verify_file_sha1(&archive_path, spec.sha1) {
        let _ = std::fs::remove_file(&archive_path);
        return Err(err);
    }

    if let Ok(mut st) = dl_state.lock() {
        st.progress_pct = 80;
    }

    let staging = runtime_root.join(format!("staging-{}", uuid::Uuid::new_v4().simple()));
    if let Err(err) = extract_cef_tar_bz2_with_progress(&archive_path, &staging, cancel, Some(dl_state)) {
        let _ = std::fs::remove_file(&archive_path);
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err);
    }
    let _ = std::fs::remove_file(&archive_path);

    let Some(cef_root) = find_cef_runtime_in_dir(&staging) else {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("extracted CEF archive did not contain Release/libcef and Resources/icudtl.dat".into());
    };

    if let Ok(mut st) = dl_state.lock() {
        st.progress_pct = 92;
    }
    ensure_linux_cef_resources_linked(&cef_root)?;
    ensure_linux_elf_runtime_patched(&cef_root.join("Release"))?;
    let _ = std::fs::write(staging.join("version.txt"), format!("{CEF_PINNED_VERSION}\n"));

    if let Ok(mut st) = dl_state.lock() {
        st.progress_pct = 96;
    }

    let _install_guard = install_lock.lock().map_err(|_| "CEF runtime install lock poisoned".to_owned())?;
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("download cancelled".into());
    }
    let current = runtime_root.join("current");
    let backup = runtime_root.join(format!("old-{}", uuid::Uuid::new_v4().simple()));
    let had_current = current.exists();
    if had_current {
        std::fs::rename(&current, &backup).map_err(|err| {
            let _ = std::fs::remove_dir_all(&staging);
            format!("failed to back up existing CEF runtime: {err}")
        })?;
    }
    if let Err(err) = std::fs::rename(&staging, &current) {
        if had_current {
            let _ = std::fs::rename(&backup, &current);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("failed to activate downloaded CEF runtime: {err}"));
    }
    if backup.exists() {
        let _ = std::fs::remove_dir_all(&backup);
    }
    Ok(())
}

// Linux x86_64/arm64 `Release/libcef.so` in official CEF 158 Minimal is ~1.5–2.2 GiB uncompressed;
// the outer `.tar.bz2` archive's exact pinned SHA-1 is strictly verified before extraction.
pub(super) const MAX_CEF_ENTRY_BYTES: u64 = 3_000 * 1024 * 1024;
pub(super) const MAX_CEF_TOTAL_BYTES: u64 = 4_500 * 1024 * 1024;

fn cleanup_stale_staging_entries(runtime_root: &Path)
{
    let Ok(rd) = std::fs::read_dir(runtime_root) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.starts_with("staging-") || s.starts_with("old-") {
            let _ = std::fs::remove_dir_all(entry.path());
        } else if s.starts_with(".cef-") && s.ends_with(".tar.bz2") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Safely extracts ONLY `Release/` and `Resources/` from an official CEF Minimal `.tar.bz2`,
/// blocking path traversal, escaping symlinks, device/FIFO special entries, and unbounded archives.
#[cfg(test)]
pub fn extract_cef_tar_bz2(archive_path: &Path, dst_dir: &Path, cancel: &Arc<AtomicBool>) -> Result<(), String>
{
    extract_cef_tar_bz2_with_progress(archive_path, dst_dir, cancel, None)
}

fn extract_cef_tar_bz2_with_progress(archive_path: &Path, dst_dir: &Path, cancel: &Arc<AtomicBool>, dl_state: Option<&Arc<Mutex<RuntimeDownloadState>>>) -> Result<(), String>
{
    const EXPECTED_EXTRACTED_BYTES: u64 = 1_600 * 1024 * 1024;
    std::fs::create_dir_all(dst_dir).map_err(|e| e.to_string())?;
    let canon_dst = std::fs::canonicalize(dst_dir).map_err(|e| e.to_string())?;

    let file = std::fs::File::open(archive_path).map_err(|e| format!("failed to open CEF archive: {e}"))?;
    let decoder = BzDecoder::new(BufReader::with_capacity(256 * 1024, file));
    let mut archive = tar::Archive::new(decoder);
    let entries = archive.entries().map_err(|e| format!("invalid CEF tar.bz2 archive: {e}"))?;

    let mut total_bytes = 0u64;
    let mut last_reported_bytes = 0u64;
    let mut copy_buf = vec![0u8; 256 * 1024];
    for entry_res in entries {
        if cancel.load(Ordering::SeqCst) {
            return Err("download cancelled".into());
        }
        let mut entry = entry_res.map_err(|e| format!("corrupt CEF tar entry: {e}"))?;
        let raw_path = entry.path().map_err(|e| format!("invalid tar entry path: {e}"))?;
        let raw_str = raw_path.to_string_lossy().replace('\\', "/");

        // Strip top-level `cef_binary_.../` prefix
        let stripped = raw_str.trim_start_matches("./").split_once('/').map(|(_, rest)| rest).unwrap_or("");
        if stripped.is_empty() {
            continue;
        }
        // Only unpack runtime payloads (`Release/` and `Resources/`), skipping unused headers/cmake/tests.
        if !(stripped == "Release" || stripped.starts_with("Release/") || stripped == "Resources" || stripped.starts_with("Resources/")) {
            continue;
        }

        let rel = crate::archive::sanitize_archive_rel_path(stripped).map_err(|e| e.message)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = canon_dst.join(&rel);
        let etype = entry.header().entry_type();

        if etype.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            let canon_dir = std::fs::canonicalize(&target).map_err(|e| e.to_string())?;
            if !canon_dir.starts_with(&canon_dst) {
                return Err("CEF archive directory escapes target directory".into());
            }
            continue;
        }

        if etype.is_symlink() {
            // macOS `.framework` bundles rely on internal relative symlinks; reject symlinks elsewhere or escaping target.
            #[cfg(target_os = "macos")]
            {
                if let Ok(Some(link_target)) = entry.link_name() {
                    let link_str = link_target.to_string_lossy();
                    if !link_target.is_absolute() && !link_str.contains("..") && stripped.starts_with("Release/Chromium Embedded Framework.framework/") {
                        if let Some(parent) = target.parent() {
                            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                        }
                        let _ = std::fs::remove_file(&target);
                        std::os::unix::fs::symlink(&link_target, &target).map_err(|e| e.to_string())?;
                    }
                }
            }
            continue;
        }

        if !etype.is_file() {
            return Err(format!("refusing special tar entry type in CEF archive: {stripped}"));
        }

        let entry_size = entry.size();
        if entry_size > MAX_CEF_ENTRY_BYTES {
            return Err(format!("CEF archive entry `{stripped}` exceeds size limit"));
        }

        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            let canon_parent = std::fs::canonicalize(parent).map_err(|e| e.to_string())?;
            if !canon_parent.starts_with(&canon_dst) {
                return Err("CEF archive file escapes target directory".into());
            }
        }
        if let Ok(meta) = std::fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                return Err("CEF archive entry collides with symlink".into());
            }
        }

        #[cfg(unix)]
        let mode = entry.header().mode().unwrap_or(0o644);
        let out_file = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        let mut writer = BufWriter::with_capacity(256 * 1024, out_file);
        let mut written = 0u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err("download cancelled".into());
            }
            let n = entry.read(&mut copy_buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            written = written.saturating_add(n as u64);
            if written > MAX_CEF_ENTRY_BYTES {
                return Err(format!("CEF archive entry `{stripped}` exceeded extracted size limit"));
            }
            writer.write_all(&copy_buf[..n]).map_err(|e| e.to_string())?;
            total_bytes = total_bytes.saturating_add(n as u64);
            if total_bytes > MAX_CEF_TOTAL_BYTES {
                return Err("CEF archive exceeds 4.5 GB total extraction limit".into());
            }
            if let Some(st_arc) = dl_state {
                if total_bytes.saturating_sub(last_reported_bytes) >= 8 * 1024 * 1024 {
                    last_reported_bytes = total_bytes;
                    let est = 80u64 + ((total_bytes * 11) / EXPECTED_EXTRACTED_BYTES).min(11);
                    if let Ok(mut st) = st_arc.lock() {
                        st.progress_pct = est as u8;
                    }
                }
            }
        }
        writer.flush().map_err(|e| e.to_string())?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let name = target.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let exec_bit = (mode & 0o111) != 0
                || name.ends_with(".so")
                || name.contains(".so.")
                || matches!(name, "chrome-sandbox" | "chrome_sandbox" | "chrome_crashpad_handler" | "Chromium Embedded Framework");
            let final_mode = if exec_bit { 0o755 } else { 0o644 };
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(final_mode));
        }
    }
    Ok(())
}
