//! Standalone Embedded Chromium (CEF 158) runtime lifecycle:
//! - On-demand download & SHA-1 verification of official CEF Minimal binaries (Spotify CDN)
//! - Safe pure-Rust `.tar.bz2` extraction (`Release/` + `Resources/` only)
//! - Portable non-FHS Linux (`patchelf`) ELF self-patching (zero reliance on `steam-run` or system browsers)
//! - Out-of-process `akmux-cef-host` launcher + loopback JSON-lines `CefControlClient`
//! - Manual Chromium override CDP launch fallback, extension manifest helpers, and strict validators.

mod cef_client;
mod download;
mod elf_patch;
mod fonts;
mod launch;
#[cfg(test)]
mod tests;
mod validation;

pub(crate) use cef_client::{allocate_cef_shm_path, CefControlClient};
pub use cef_client::{discover_cef_host_binary, find_cef_runtime_in_dir};
pub(crate) use download::download_and_install_cef_runtime;
#[cfg(test)]
pub(crate) use download::{extract_cef_tar_bz2, is_allowed_cef_download_url, verify_file_sha1};
pub(crate) use elf_patch::build_chromium_command;
pub(crate) use launch::{http_get_loopback, spawn_cef_chrome_window_standalone, spawn_cef_host_and_discover, spawn_chromium_and_discover_page_ws};
pub(crate) use validation::{build_cdp_key_events, ensure_private_dir, find_extension_manifest_dir, read_extension_manifest_meta};
pub use validation::{extract_chrome_web_store_id, validate_browser_proxy_url, validate_chromium_executable_path, validate_extension_dir};

/// Pinned official CEF 158.0.7 Minimal build matching `cef-dll-sys = "158.1.1+158.0.7"`.
pub const CEF_PINNED_VERSION: &str = "158.0.7+g8900448+chromium-158.0.8127.108";
pub const CEF_DISPLAY_VERSION: &str = "CEF 158.0.7 (Chromium 158.0.8127.108)";
pub(super) const CEF_CDN_BASE: &str = "https://cef-builds.spotifycdn.com";

#[derive(Clone, Copy, Debug)]
pub struct CefArtifactSpec
{
    pub filename: &'static str,
    pub sha1: &'static str,
    pub expected_bytes: u64,
}

pub fn cef_artifact_for_target(os: &str, arch: &str) -> Option<CefArtifactSpec>
{
    match (os, arch) {
        ("linux", "x86_64") => Some(CefArtifactSpec {
            filename: "cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_linux64_minimal.tar.bz2",
            sha1: "8254a68ce46a6eff19c76ad964dcab5f5d50b02d",
            expected_bytes: 339_832_832,
        }),
        ("linux", "aarch64") => Some(CefArtifactSpec {
            filename: "cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_linuxarm64_minimal.tar.bz2",
            sha1: "3631929f252895b585ed044fa4c3ee26d1d6727d",
            expected_bytes: 435_642_106,
        }),
        ("macos", "aarch64") => Some(CefArtifactSpec {
            filename: "cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_macosarm64_minimal.tar.bz2",
            sha1: "065a3f6ef3b792f634a000043e66904435a40b9f",
            expected_bytes: 140_860_980,
        }),
        ("macos", "x86_64") => Some(CefArtifactSpec {
            filename: "cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_macosx64_minimal.tar.bz2",
            sha1: "7bbdda4e68b311ad5b62aa163b64e3afbfd870c1",
            expected_bytes: 149_281_486,
        }),
        ("windows", "x86_64") => Some(CefArtifactSpec {
            filename: "cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_windows64_minimal.tar.bz2",
            sha1: "2b5634cb982bdac9463a161e009240fcb2601726",
            expected_bytes: 181_219_954,
        }),
        _ => None,
    }
}

pub fn cef_artifact_for_current_platform() -> Option<CefArtifactSpec>
{
    cef_artifact_for_target(std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RuntimeDownloadState
{
    pub downloading: bool,
    pub progress_pct: u8,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct ExtensionManifestMeta
{
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub options_page: Option<String>,
}
