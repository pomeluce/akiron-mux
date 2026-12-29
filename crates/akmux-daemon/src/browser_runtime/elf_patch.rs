//! Non-FHS Linux ELF interpreter/RPATH self-patching, Chromium command construction, and stderr tail collection.

use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

/// Patches an extracted standalone CEF / Chromium runtime directory on non-FHS Linux hosts (such as NixOS,
/// where `/lib64/ld-linux-x86-64.so.2` does not exist) using `patchelf` + `AKMUX_ELF_INTERPRETER` +
/// `AKMUX_CHROMIUM_RPATH`, so the downloaded standalone runtime executes natively with zero reliance
/// on `steam-run`, `nix-ld`, or any system-installed browser.
///
/// On standard FHS Linux (Ubuntu/Debian/Fedora/Arch/Flatpak/AppImage), macOS, and Windows this is a no-op.
#[cfg(target_os = "linux")]
fn needs_linux_elf_patching() -> bool
{
    let ld_path = Path::new("/lib64/ld-linux-x86-64.so.2");
    if !ld_path.exists() {
        return true;
    }
    // NixOS ships a `stub-ld` symlink at `/lib64/ld-linux-x86-64.so.2` that intentionally fails
    // unpatched binaries; detect it and also honor explicit Nix/portable RPATH env vars.
    if let Ok(target) = std::fs::read_link(ld_path) {
        let s = target.to_string_lossy();
        if s.contains("stub-ld") || s.contains("/nix/store/") {
            return true;
        }
    }
    std::env::var("AKMUX_CHROMIUM_RPATH").ok().is_some_and(|s| !s.trim().is_empty()) || std::env::var("AKMUX_ELF_INTERPRETER").ok().is_some_and(|s| !s.trim().is_empty())
}

/// Ensures CEF Linux runtime resources (`icudtl.dat`, `*.pak`, `locales/`) are accessible
/// beside `Release/libcef.so` (`DIR_ASSETS` on Linux), healing both freshly extracted and
/// previously downloaded runtimes without re-downloading.
pub(crate) fn ensure_linux_cef_resources_linked(cef_dir: &Path) -> Result<(), String>
{
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cef_dir;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let release_dir = cef_dir.join("Release");
        let resources_dir = cef_dir.join("Resources");
        if !release_dir.is_dir() || !resources_dir.is_dir() {
            return Ok(());
        }
        let entries = std::fs::read_dir(&resources_dir).map_err(|e| format!("failed to read CEF Resources dir {}: {e}", resources_dir.display()))?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let dst = release_dir.join(&name);
            if std::fs::symlink_metadata(&dst).is_ok() {
                continue;
            }
            let rel_target = Path::new("..").join("Resources").join(&name);
            if std::os::unix::fs::symlink(&rel_target, &dst).is_err() {
                let src = entry.path();
                if src.is_file() {
                    let _ = std::fs::copy(&src, &dst);
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn ensure_linux_elf_runtime_patched(runtime_dir: &Path) -> Result<(), String>
{
    #[cfg(not(target_os = "linux"))]
    {
        let _ = runtime_dir;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        if !needs_linux_elf_patching() {
            return Ok(());
        }
        if runtime_dir.starts_with("/nix/store/") || runtime_dir.starts_with("/run/current-system/") {
            return Ok(());
        }

        let interpreter = std::env::var("AKMUX_ELF_INTERPRETER")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty() && Path::new(s).is_file())
            .or_else(detect_self_elf_interpreter);
        let rpath_env = std::env::var("AKMUX_CHROMIUM_RPATH").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());

        let Some(interp) = interpreter else {
            return Err("non-FHS Linux detected without AKMUX_ELF_INTERPRETER or patchelf; cannot patch standalone CEF Chromium runtime".into());
        };
        let rpath_value = match &rpath_env {
            Some(extra) => format!("$ORIGIN:{extra}"),
            None => "$ORIGIN".to_owned(),
        };

        let stamp_path = runtime_dir.join(".akmux-elf-patched");
        let expected_stamp = format!("{interp}\n{rpath_value}\n");
        if std::fs::read_to_string(&stamp_path).ok().as_deref() == Some(expected_stamp.as_str()) {
            return Ok(());
        }

        patch_elf_tree(runtime_dir, &interp, &rpath_value, 0)?;
        let _ = std::fs::write(&stamp_path, expected_stamp);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn detect_self_elf_interpreter() -> Option<String>
{
    let out = Command::new("patchelf").args(["--print-interpreter", "/proc/self/exe"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let interp = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !interp.is_empty() && Path::new(&interp).is_file() {
        Some(interp)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn is_elf_file(path: &Path) -> bool
{
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && magic == *b"\x7fELF"
}

#[cfg(target_os = "linux")]
fn patch_elf_tree(dir: &Path, interp: &str, rpath: &str, depth: usize) -> Result<(), String>
{
    if depth > 4 {
        return Ok(());
    }
    let rd = std::fs::read_dir(dir).map_err(|e| format!("failed to scan runtime dir {}: {e}", dir.display()))?;
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            patch_elf_tree(&p, interp, rpath, depth + 1)?;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let is_exe_bin = matches!(
            name,
            "chrome" | "chrome_crashpad_handler" | "nacl_helper" | "chrome-headless-shell" | "chrome_sandbox" | "chrome-sandbox"
        );
        let is_shared_lib = name.ends_with(".so") || name.contains(".so.");
        if !is_exe_bin && !is_shared_lib {
            continue;
        }
        // Skip huge shared libraries (e.g. 1.5 GiB `libcef.so`): rewriting them via patchelf is slow
        // and unnecessary because `build_cef_host_command` / `build_chromium_command` supply `LD_LIBRARY_PATH`.
        if is_shared_lib && !is_exe_bin && meta.len() > 256 * 1024 * 1024 {
            continue;
        }
        if !is_elf_file(&p) {
            continue;
        }

        let mut cmd = Command::new("patchelf");
        if is_exe_bin {
            cmd.args(["--set-interpreter", interp]);
        }
        cmd.args(["--force-rpath", "--set-rpath", rpath]).arg(&p);
        let out = cmd.output().map_err(|e| format!("failed to run patchelf on {}: {e}", p.display()))?;
        if !out.status.success() {
            let err_s = String::from_utf8_lossy(&out.stderr);
            return Err(format!("patchelf failed on {}: {}", p.display(), err_s.trim()));
        }
    }
    Ok(())
}

/// Builds a `Command` for executing a standalone Chromium override binary directly (never wrapping with
/// machine-specific runners like `steam-run`), ensuring non-FHS Linux ELF patching & runtime RPATH.
pub(crate) fn build_chromium_command(exe: &Path) -> Command
{
    if let Some(parent) = exe.parent() {
        let _ = ensure_linux_elf_runtime_patched(parent);
    }
    let mut cmd = Command::new(exe);
    crate::process_util::configure_std_background(&mut cmd);
    #[cfg(target_os = "linux")]
    if let Ok(extra_rpath) = std::env::var("AKMUX_CHROMIUM_RPATH") {
        let extra_rpath = extra_rpath.trim();
        if !extra_rpath.is_empty() {
            let mut parts = Vec::new();
            if let Some(parent) = exe.parent() {
                parts.push(parent.to_string_lossy().into_owned());
            }
            parts.push(extra_rpath.to_owned());
            if let Ok(existing) = std::env::var("LD_LIBRARY_PATH") {
                if !existing.trim().is_empty() {
                    parts.push(existing);
                }
            }
            cmd.env("LD_LIBRARY_PATH", parts.join(":"));
        }
    }
    cmd
}

/// Captures a bounded redacted stderr tail while continuously draining the child pipe until EOF
/// so Chromium/CEF can never deadlock on a full stderr pipe.
pub(super) fn spawn_stderr_collector(mut stderr: std::process::ChildStderr) -> Arc<Mutex<String>>
{
    let buf = Arc::new(Mutex::new(String::new()));
    let shared = buf.clone();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 1024];
        loop {
            match stderr.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut guard) = shared.lock() {
                        if guard.len() < 4096 {
                            let remaining = 4096 - guard.len();
                            let slice = &chunk[..n.min(remaining)];
                            guard.push_str(&String::from_utf8_lossy(slice));
                        }
                    }
                }
            }
        }
    });
    buf
}

pub(super) fn summarize_stderr(stderr_buf: &Arc<Mutex<String>>) -> String
{
    let raw = stderr_buf.lock().map(|g| g.clone()).unwrap_or_default();
    let lines: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("DevTools listening on")).collect();
    if lines.is_empty() {
        return String::new();
    }
    let start = lines.len().saturating_sub(3);
    let snippet = lines[start..].join(" | ");
    akmux_config::core::redaction::redact_text(&snippet)
}
