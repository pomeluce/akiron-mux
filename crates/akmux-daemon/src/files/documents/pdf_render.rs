//! 100% pure-Rust in-process PDF rasterizer powered by `hayro` (`#43`).
//!
//! Renders PDF pages directly into crisp RGBA/PNG images inside the daemon process without
//! spawning any external tool (`pdftoppm`, Ghostscript, WinRT, etc.). Supports embedded PDF
//! fonts, standard PDF fonts, CJK CMaps, and optional read-only OS CJK font fallback for PDFs
//! that reference unembedded CID fonts.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

use akmux_protocol::WorkspaceDocumentPage;
use base64::Engine;
use hayro::hayro_interpret::font::{FontData, FontQuery};
use hayro::hayro_interpret::hayro_cmap::CidFamily;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use sha2::{Digest, Sha256};

const MAX_PDF_RENDER_PAGES: usize = 16;
/// Keep raw PNG bytes <= 9 MiB so base64 (+33% ≈ 12 MiB) + JSON envelope always fits inside `MAX_FRAME_LEN` (16 MiB).
const MAX_TOTAL_PAGE_BYTES: usize = 9 * 1024 * 1024;
const MAX_PDF_PAGE_DIM_PX: f32 = 2400.0;
const MAX_PDF_PAGE_AREA_PX: f32 = 4_000_000.0;
const CACHE_MAX_DIRS: usize = 24;
const CACHE_NS: &str = "akmux-builtin-pdf-v1";
static CACHE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) struct BuiltinPdfRender
{
    pub pages: Vec<WorkspaceDocumentPage>,
    pub total_pages: u32,
}

fn cjk_fallback_font_sc() -> Option<(FontData, u32)>
{
    static FONT: OnceLock<Option<(FontData, u32)>> = OnceLock::new();
    FONT.get_or_init(|| {
        let candidates: &[&str] = &[
            // Windows
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\simsun.ttc",
            // macOS
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            // Linux / NixOS
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/run/current-system/sw/share/X11/fonts/NotoSansCJK-Regular.ttc",
        ];
        for path in candidates {
            if let Ok(bytes) = fs::read(path) {
                if !bytes.is_empty() {
                    return Some((Arc::new(bytes), 0));
                }
            }
        }
        None
    })
    .clone()
}

fn build_interpreter_settings() -> InterpreterSettings
{
    InterpreterSettings {
        font_resolver: Arc::new(|query| match query {
            FontQuery::Standard(s) => Some(s.get_font_data()),
            FontQuery::Fallback(f) => {
                if let Some(cc) = &f.character_collection {
                    if matches!(cc.family, CidFamily::AdobeGB1 | CidFamily::AdobeCNS1 | CidFamily::AdobeJapan1 | CidFamily::AdobeKorea1) {
                        if let Some(cjk) = cjk_fallback_font_sc() {
                            return Some(cjk);
                        }
                    }
                }
                Some(f.pick_standard_font().get_font_data())
            }
        }),
        ..Default::default()
    }
}

/// Renders a PDF byte buffer directly into crisp PNG pages in pure Rust (cached on disk by content hash).
pub(crate) fn render_pdf_bytes_builtin(bytes: &[u8]) -> Option<BuiltinPdfRender>
{
    if bytes.len() < 8 || !bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        return None;
    }

    let cache_dir = (!cfg!(test)).then(|| cache_dir_for_pdf(bytes));
    if let Some(dir) = cache_dir.as_deref() {
        if let Some(hit) = load_cached_pdf(dir) {
            return Some(hit);
        }
    }

    let pdf = Pdf::new(bytes.to_vec()).ok()?;
    let all_pages = pdf.pages();
    let total_pages = all_pages.len() as u32;
    if total_pages == 0 {
        return None;
    }

    let cache = RenderCache::new();
    let interp = build_interpreter_settings();
    let render_settings = RenderSettings::default();

    let mut out_pages = Vec::new();
    let mut total_bytes = 0usize;
    let staging_dir = cache_dir.as_deref().and_then(create_staging_cache_dir);

    for (idx, page) in all_pages.iter().take(MAX_PDF_RENDER_PAGES).enumerate() {
        let (pw, ph) = page.render_dimensions();
        let scale = compute_safe_pdf_scale(pw, ph);
        let pixmap_settings = PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        };
        let pixmap = render(page, &cache, &interp, &render_settings, &pixmap_settings);
        let width_px = u32::from(pixmap.width());
        let height_px = u32::from(pixmap.height());
        let Ok(png_bytes) = pixmap.into_png() else {
            continue;
        };
        if total_bytes + png_bytes.len() > MAX_TOTAL_PAGE_BYTES && !out_pages.is_empty() {
            break;
        }
        total_bytes += png_bytes.len();
        if let Some(dir) = staging_dir.as_deref() {
            let _ = fs::write(dir.join(format!("page-{:03}.png", idx + 1)), &png_bytes);
        }
        out_pages.push(WorkspaceDocumentPage {
            page_number: (idx + 1) as u32,
            width_px: width_px.max(1),
            height_px: height_px.max(1),
            mime_type: "image/png".into(),
            base64_data: base64::engine::general_purpose::STANDARD.encode(&png_bytes),
        });
    }

    if out_pages.is_empty() {
        if let Some(dir) = staging_dir.as_deref() {
            let _ = fs::remove_dir_all(dir);
        }
        return None;
    }

    if let (Some(tmp_dir), Some(final_dir)) = (staging_dir.as_deref(), cache_dir.as_deref()) {
        let meta = serde_json::json!({ "total_pages": total_pages });
        if fs::write(tmp_dir.join("meta.json"), meta.to_string()).is_ok() {
            if fs::rename(tmp_dir, final_dir).is_err() {
                let _ = fs::remove_dir_all(tmp_dir);
            }
            prune_old_cache_dirs(final_dir.parent());
        } else {
            let _ = fs::remove_dir_all(tmp_dir);
        }
    }

    Some(BuiltinPdfRender { pages: out_pages, total_pages })
}

/// Computes a safe rasterization scale targeting ~1240px width while bounding both
/// dimensions (`<= 2400px`) and pixel area (`<= 4M px`) so huge PDF MediaBoxes cannot OOM.
pub(super) fn compute_safe_pdf_scale(pw: f32, ph: f32) -> f32
{
    if !pw.is_finite() || !ph.is_finite() || pw <= 1.0 || ph <= 1.0 {
        return 1.8;
    }
    let mut scale = (1240.0 / pw).clamp(0.05, 2.25);
    let max_dim = pw.max(ph);
    if max_dim * scale > MAX_PDF_PAGE_DIM_PX {
        scale = (MAX_PDF_PAGE_DIM_PX / max_dim).min(scale);
    }
    let area = (pw * scale) * (ph * scale);
    if area > MAX_PDF_PAGE_AREA_PX {
        scale *= (MAX_PDF_PAGE_AREA_PX / area).sqrt();
    }
    scale.clamp(0.05, 2.25)
}

fn create_staging_cache_dir(final_dir: &Path) -> Option<PathBuf>
{
    let parent = final_dir.parent()?;
    fs::create_dir_all(parent).ok()?;
    let seq = CACHE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = final_dir.file_name()?.to_string_lossy();
    let tmp = parent.join(format!(".{name}.tmp-{}-{seq}", std::process::id()));
    fs::create_dir_all(&tmp).ok()?;
    Some(tmp)
}

fn cache_dir_for_pdf(bytes: &[u8]) -> PathBuf
{
    let mut hasher = Sha256::new();
    hasher.update(CACHE_NS.as_bytes());
    hasher.update(b":");
    hasher.update(bytes);
    let hex: String = hasher.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect();
    std::env::temp_dir().join(CACHE_NS).join(hex)
}

fn load_cached_pdf(dir: &Path) -> Option<BuiltinPdfRender>
{
    let meta_raw = fs::read(dir.join("meta.json")).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&meta_raw).ok()?;
    let total_pages = val.get("total_pages")?.as_u64()? as u32;
    let Ok(rd) = fs::read_dir(dir) else { return None };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("png")))
        .collect();
    files.sort();
    let mut pages = Vec::new();
    for (idx, path) in files.into_iter().take(MAX_PDF_RENDER_PAGES).enumerate() {
        let Ok(png) = fs::read(&path) else { continue };
        let (w, h) = png_dimensions(&png).unwrap_or((1190, 1684));
        pages.push(WorkspaceDocumentPage {
            page_number: (idx + 1) as u32,
            width_px: w,
            height_px: h,
            mime_type: "image/png".into(),
            base64_data: base64::engine::general_purpose::STANDARD.encode(&png),
        });
    }
    (!pages.is_empty()).then_some(BuiltinPdfRender { pages, total_pages })
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)>
{
    if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w > 0 && h > 0).then_some((w, h))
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
    for (_, old) in dirs.into_iter().take(excess) {
        let _ = fs::remove_dir_all(old);
    }
}

#[cfg(test)]
mod tests
{
    use super::{compute_safe_pdf_scale, render_pdf_bytes_builtin, MAX_PDF_PAGE_AREA_PX, MAX_PDF_PAGE_DIM_PX};

    #[test]
    fn compute_safe_pdf_scale_bounds_huge_mediabox()
    {
        let s = compute_safe_pdf_scale(10_000.0, 10_000.0);
        assert!(10_000.0 * s <= MAX_PDF_PAGE_DIM_PX + 1.0);
        assert!((10_000.0 * s) * (10_000.0 * s) <= MAX_PDF_PAGE_AREA_PX + 100.0);

        let tall = compute_safe_pdf_scale(600.0, 12_000.0);
        assert!(12_000.0 * tall <= MAX_PDF_PAGE_DIM_PX + 1.0);

        let a4 = compute_safe_pdf_scale(595.0, 842.0);
        assert!((1.5..=2.25).contains(&a4));
        assert_eq!(compute_safe_pdf_scale(f32::NAN, 800.0), 1.8);
    }

    #[test]
    fn renders_minimal_pdf_page_in_pure_rust()
    {
        let raw_pdf = b"%PDF-1.4\n\
1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 260]/Contents 4 0 R>>endobj\n\
4 0 obj<</Length 28>>stream\n0.2 0.4 0.8 rg 20 20 160 40 re f\nendstream\nendobj\n\
xref\n0 5\n0000000000 65535 f \n0000000009 00000 n \n0000000054 00000 n \n0000000105 00000 n \n0000000180 00000 n \n\
trailer<</Size 5/Root 1 0 R>>\nstartxref\n259\n%%EOF\n";
        let rendered = render_pdf_bytes_builtin(raw_pdf).expect("hayro should rasterize valid PDF");
        assert_eq!(rendered.total_pages, 1);
        assert_eq!(rendered.pages.len(), 1);
        assert!(rendered.pages[0].width_px >= 200);
        assert!(rendered.pages[0].height_px >= 260);
        assert!(!rendered.pages[0].base64_data.is_empty());
    }
}
