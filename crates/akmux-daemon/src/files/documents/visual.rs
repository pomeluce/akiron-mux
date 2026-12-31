//! High-fidelity native visual page renderer for PDF, Office (DOCX/DOC/XLSX/XLS/PPTX/PPT/ODT/RTF),
//! and HTML documents (`#39`).
//!
//! Pipeline priority (cached on disk by `(path, len, mtime)`):
//! - PDF: `pdftoppm` (Poppler) -> `mutool` (MuPDF) -> `gs` (Ghostscript) -> Windows built-in WinRT `Windows.Data.Pdf` -> macOS `qlmanage`
//! - Office: `soffice` (LibreOffice headless -> PDF -> pages) -> Windows MS Office / WPS Office COM (`ExportAsFixedFormat` -> PDF -> pages) -> macOS `qlmanage`
//! - HTML: Headless Chrome / Edge / Chromium `--screenshot`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use akmux_protocol::WorkspaceDocumentPage;
use base64::Engine;
use sha2::{Digest, Sha256};

pub(super) const MAX_RENDERED_PAGES: usize = 16;
const MAX_TOTAL_PAGE_BYTES: usize = 8 * 1024 * 1024;
const CMD_TIMEOUT: Duration = Duration::from_secs(14);
const CACHE_MAX_DIRS: usize = 28;

pub(crate) struct VisualDocumentRender
{
    pub pages: Vec<WorkspaceDocumentPage>,
    pub total_pages: Option<u32>,
    pub engine: String,
}

pub(crate) fn render_visual_document_pages(target: &Path, fmt: &str) -> Option<VisualDocumentRender>
{
    if cfg!(test) || !target.is_file() {
        return None;
    }
    let cache_dir = cache_dir_for_file(target)?;
    if let Some(hit) = load_cached_render(&cache_dir) {
        return Some(hit);
    }
    let _ = fs::create_dir_all(&cache_dir);
    let rendered = match fmt {
        "pdf" => render_pdf_to_dir(target, &cache_dir),
        "docx" | "doc" | "xlsx" | "xls" | "pptx" | "ppt" | "odt" | "ods" | "odp" | "rtf" => render_office_to_dir(target, fmt, &cache_dir),
        "html" => render_html_to_dir(target, &cache_dir),
        _ => None,
    };
    let Some((engine, total_pages)) = rendered else {
        let _ = fs::remove_dir_all(&cache_dir);
        return None;
    };
    let pages = collect_rendered_pngs(&cache_dir);
    if pages.is_empty() {
        let _ = fs::remove_dir_all(&cache_dir);
        return None;
    }
    let total = total_pages.or(Some(pages.len() as u32));
    let meta = serde_json::json!({ "engine": engine, "total_pages": total });
    let _ = fs::write(cache_dir.join("meta.json"), meta.to_string());
    prune_old_cache_dirs(cache_dir.parent());
    Some(VisualDocumentRender {
        pages,
        total_pages: total,
        engine,
    })
}

fn cache_dir_for_file(target: &Path) -> Option<PathBuf>
{
    let meta = fs::metadata(target).ok()?;
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(b"akmux-doc-preview-v1:");
    hasher.update(target.to_string_lossy().as_bytes());
    hasher.update(meta.len().to_le_bytes());
    hasher.update(mtime.to_le_bytes());
    let hex: String = hasher.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect();
    Some(std::env::temp_dir().join("akmux-doc-preview-v1").join(hex))
}

fn load_cached_render(cache_dir: &Path) -> Option<VisualDocumentRender>
{
    let meta_bytes = fs::read(cache_dir.join("meta.json")).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&meta_bytes).ok()?;
    let engine = val.get("engine")?.as_str()?.to_owned();
    let total_pages = val.get("total_pages").and_then(|v| v.as_u64()).map(|n| n as u32);
    let pages = collect_rendered_pngs(cache_dir);
    if pages.is_empty() {
        return None;
    }
    Some(VisualDocumentRender { pages, total_pages, engine })
}

fn prune_old_cache_dirs(root: Option<&Path>)
{
    let Some(root) = root else { return };
    let Ok(rd) = fs::read_dir(root) else { return };
    let mut dirs: Vec<(u128, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let ts = e.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
            Some((ts, p))
        })
        .collect();
    if dirs.len() <= CACHE_MAX_DIRS {
        return;
    }
    dirs.sort_by_key(|(ts, _)| *ts);
    let excess = dirs.len().saturating_sub(CACHE_MAX_DIRS);
    for (_, old_dir) in dirs.into_iter().take(excess) {
        let _ = fs::remove_dir_all(old_dir);
    }
}

pub(super) fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> bool
{
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(35));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

fn render_pdf_to_dir(pdf_path: &Path, out_dir: &Path) -> Option<(String, Option<u32>)>
{
    // 1. Poppler `pdftoppm`
    let prefix = out_dir.join("page");
    let mut cmd = crate::process_util::std_background_command("pdftoppm");
    cmd.args(["-png", "-r", "144", "-f", "1", "-l", &MAX_RENDERED_PAGES.to_string()]).arg(pdf_path).arg(&prefix);
    if run_with_timeout(&mut cmd, CMD_TIMEOUT) && has_png_files(out_dir) {
        return Some(("Poppler".into(), None));
    }

    // 2. MuPDF `mutool`
    let mut cmd = crate::process_util::std_background_command("mutool");
    cmd.args(["draw", "-r", "144", "-o"])
        .arg(out_dir.join("page-%03d.png"))
        .arg(pdf_path)
        .arg(format!("1-{MAX_RENDERED_PAGES}"));
    if run_with_timeout(&mut cmd, CMD_TIMEOUT) && has_png_files(out_dir) {
        return Some(("MuPDF".into(), None));
    }

    // 3. Ghostscript `gs` / `gswin64c`
    let gs_bin = if cfg!(target_os = "windows") { "gswin64c" } else { "gs" };
    let mut cmd = crate::process_util::std_background_command(gs_bin);
    cmd.args([
        "-dNOPAUSE",
        "-dBATCH",
        "-dSAFER",
        "-sDEVICE=png16m",
        "-r144",
        "-dFirstPage=1",
        &format!("-dLastPage={MAX_RENDERED_PAGES}"),
        &format!("-sOutputFile={}", out_dir.join("page-%03d.png").to_string_lossy()),
    ])
    .arg(pdf_path);
    if run_with_timeout(&mut cmd, CMD_TIMEOUT) && has_png_files(out_dir) {
        return Some(("Ghostscript".into(), None));
    }

    // 4. Windows 10/11 built-in WinRT `Windows.Data.Pdf.PdfDocument` (zero external dependencies)
    #[cfg(target_os = "windows")]
    if let Some(total) = super::visual_win::render_pdf_winrt(pdf_path, out_dir, CMD_TIMEOUT) {
        return Some(("WinRT PDF".into(), Some(total)));
    }

    // 5. macOS built-in QuickLook
    #[cfg(target_os = "macos")]
    if render_quicklook_macos(pdf_path, out_dir) {
        return Some(("QuickLook".into(), None));
    }

    None
}

fn render_office_to_dir(src_path: &Path, fmt: &str, out_dir: &Path) -> Option<(String, Option<u32>)>
{
    let pdf_dir = out_dir.join("_pdf");
    let _ = fs::create_dir_all(&pdf_dir);

    // 1. LibreOffice (`soffice` / `libreoffice`) headless conversion to PDF
    let profile_dir = out_dir.join("_lo_profile");
    let profile_uri = format!("file:///{}", profile_dir.to_string_lossy().replace('\\', "/").trim_start_matches('/'));
    for bin in office_libreoffice_candidates() {
        let mut cmd = crate::process_util::std_background_command(bin);
        cmd.args([
            "--headless",
            "--nologo",
            "--nodefault",
            "--nofirststartwizard",
            &format!("-env:UserInstallation={profile_uri}"),
            "--convert-to",
            "pdf",
            "--outdir",
        ])
        .arg(&pdf_dir)
        .arg(src_path);
        if run_with_timeout(&mut cmd, CMD_TIMEOUT) {
            if let Some(pdf_path) = first_pdf_in(&pdf_dir) {
                let res = render_pdf_to_dir(&pdf_path, out_dir);
                let _ = fs::remove_dir_all(&pdf_dir);
                let _ = fs::remove_dir_all(&profile_dir);
                if let Some((_, total)) = res {
                    return Some(("LibreOffice".into(), total));
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&profile_dir);

    // 2. Windows MS Office / WPS Office COM automation headless export -> PDF -> WinRT PDF pages
    #[cfg(target_os = "windows")]
    if let Some((engine_label, pdf_path)) = super::visual_win::convert_office_via_windows_com(src_path, fmt, &pdf_dir, CMD_TIMEOUT) {
        let res = render_pdf_to_dir(&pdf_path, out_dir);
        let _ = fs::remove_dir_all(&pdf_dir);
        if let Some((_, total)) = res {
            return Some((engine_label, total));
        }
    }

    // 3. macOS QuickLook native Office preview
    #[cfg(target_os = "macos")]
    {
        let _ = fs::remove_dir_all(&pdf_dir);
        if render_quicklook_macos(src_path, out_dir) {
            return Some(("QuickLook".into(), None));
        }
    }

    let _ = (fmt, fs::remove_dir_all(&pdf_dir));
    None
}

fn render_html_to_dir(html_path: &Path, out_dir: &Path) -> Option<(String, Option<u32>)>
{
    let bin = discover_headless_browser_bin()?;
    let png_out = out_dir.join("page-001.png");
    let url = url::Url::from_file_path(html_path).ok()?;
    let mut cmd = crate::process_util::std_background_command(&bin);
    cmd.args([
        "--headless=new",
        "--disable-gpu",
        "--no-sandbox",
        "--hide-scrollbars",
        "--window-size=1120,1600",
        &format!("--screenshot={}", png_out.to_string_lossy()),
        url.as_str(),
    ]);
    if run_with_timeout(&mut cmd, CMD_TIMEOUT) && png_out.is_file() {
        return Some(("Chromium".into(), Some(1)));
    }
    None
}

fn office_libreoffice_candidates() -> Vec<&'static str>
{
    #[cfg(target_os = "windows")]
    {
        vec![
            "soffice",
            r"C:\Program Files\LibreOffice\program\soffice.exe",
            r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
        ]
    }
    #[cfg(target_os = "macos")]
    {
        vec!["soffice", "/Applications/LibreOffice.app/Contents/MacOS/soffice", "libreoffice"]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        vec!["soffice", "libreoffice"]
    }
}

fn discover_headless_browser_bin() -> Option<String>
{
    #[cfg(target_os = "windows")]
    let candidates: &[&str] = &[
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        "msedge",
        "chrome",
    ];
    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "chromium",
    ];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates: &[&str] = &["chromium", "chromium-browser", "google-chrome", "google-chrome-stable", "microsoft-edge"];

    for &cand in candidates {
        if cand.contains('/') || cand.contains('\\') {
            if Path::new(cand).is_file() {
                return Some(cand.to_owned());
            }
        } else if which_in_path(cand) {
            return Some(cand.to_owned());
        }
    }
    None
}

fn which_in_path(bin: &str) -> bool
{
    let Some(paths) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&paths).any(|dir| {
        if dir.join(bin).is_file() {
            return true;
        }
        #[cfg(target_os = "windows")]
        if !bin.to_ascii_lowercase().ends_with(".exe") && dir.join(format!("{bin}.exe")).is_file() {
            return true;
        }
        false
    })
}

#[cfg(target_os = "macos")]
fn render_quicklook_macos(src_path: &Path, out_dir: &Path) -> bool
{
    let mut cmd = crate::process_util::std_background_command("qlmanage");
    cmd.args(["-t", "-s", "1600", "-o"]).arg(out_dir).arg(src_path);
    run_with_timeout(&mut cmd, CMD_TIMEOUT) && has_png_files(out_dir)
}

fn first_pdf_in(dir: &Path) -> Option<PathBuf>
{
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
}

pub(super) fn has_png_files(dir: &Path) -> bool
{
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("png")))
}

fn page_file_sort_key(path: &Path) -> (u32, String)
{
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let digits: String = stem.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
    let num = digits.parse::<u32>().unwrap_or(u32::MAX);
    (num, stem.to_owned())
}

fn collect_rendered_pngs(dir: &Path) -> Vec<WorkspaceDocumentPage>
{
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("png")))
        .collect();
    files.sort_by_key(|p| page_file_sort_key(p));
    let mut pages = Vec::new();
    let mut total_bytes = 0usize;
    for (idx, path) in files.into_iter().take(MAX_RENDERED_PAGES).enumerate() {
        let Ok(bytes) = fs::read(&path) else { continue };
        if total_bytes + bytes.len() > MAX_TOTAL_PAGE_BYTES && !pages.is_empty() {
            break;
        }
        total_bytes += bytes.len();
        let (width_px, height_px) = png_dimensions(&bytes).unwrap_or((1190, 1684));
        pages.push(WorkspaceDocumentPage {
            page_number: (idx + 1) as u32,
            width_px,
            height_px,
            mime_type: "image/png".into(),
            base64_data: base64::engine::general_purpose::STANDARD.encode(&bytes),
        });
    }
    pages
}

/// Parses PNG `(width, height)` directly from the 24-byte IHDR header without external image crates.
pub(super) fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)>
{
    if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

#[cfg(test)]
mod tests
{
    use super::{page_file_sort_key, png_dimensions};

    #[test]
    fn parses_png_ihdr_dimensions_and_sorts_pages_numerically()
    {
        let mut fake_png = Vec::new();
        fake_png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        fake_png.extend_from_slice(&13u32.to_be_bytes());
        fake_png.extend_from_slice(b"IHDR");
        fake_png.extend_from_slice(&1240u32.to_be_bytes());
        fake_png.extend_from_slice(&1754u32.to_be_bytes());
        assert_eq!(png_dimensions(&fake_png), Some((1240, 1754)));
        assert_eq!(png_dimensions(b"not a png"), None);

        let mut names = [
            std::path::PathBuf::from("page-10.png"),
            std::path::PathBuf::from("page-2.png"),
            std::path::PathBuf::from("page-1.png"),
        ];
        names.sort_by_key(|p| page_file_sort_key(p));
        assert_eq!(
            names.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            vec!["page-1.png", "page-2.png", "page-10.png"]
        );
    }
}
