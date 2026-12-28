//! Pure GPUI Browser Viewport Backends (`spec.md` §8.3 / `docs/cef-browser-design.md`):
//! - `CefShmViewportBackend`: 60 FPS zero-JPEG raw BGRA8888 shared-memory frame reader for Local Host
//!   sessions backed by `akmux-cef-host` (native GPUI `RenderImage` layout with zero R/B swap!).
//! - `CdpCanvasViewportBackend`: JPEG/PNG screencast canvas fallback for Remote / WSL Hosts and
//!   explicit Chromium binary overrides.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use akmux_protocol::BrowserViewportPreset;
use base64::Engine;

pub const CEF_SHM_MAGIC: u64 = u64::from_le_bytes(*b"AKMXCEF1");
pub const CEF_SHM_HEADER_BYTES: usize = 64;

pub fn viewport_dimensions(preset: BrowserViewportPreset, canvas_w: f64, canvas_h: f64) -> (f64, f64)
{
    match preset {
        BrowserViewportPreset::Auto => (canvas_w.clamp(320.0, 2560.0), canvas_h.clamp(240.0, 2160.0)),
        BrowserViewportPreset::Desktop => (1280.0, 800.0),
        BrowserViewportPreset::Tablet => (820.0, 1180.0),
        BrowserViewportPreset::Mobile => (390.0, 844.0),
    }
}

/// Maps a pointer position inside the rendered GPUI canvas rectangle to browser viewport coordinates,
/// matching 1:1 in `Auto` adaptive mode and accounting for `ObjectFit::Contain` letterboxing in fixed presets (`#11`).
pub fn map_canvas_point_to_viewport(canvas_x: f64, canvas_y: f64, canvas_w: f64, canvas_h: f64, preset: BrowserViewportPreset) -> (f64, f64)
{
    if canvas_w <= 1.0 || canvas_h <= 1.0 {
        return (0.0, 0.0);
    }
    if preset == BrowserViewportPreset::Auto {
        let (vw, vh) = viewport_dimensions(preset, canvas_w, canvas_h);
        let nx = (canvas_x / canvas_w).clamp(0.0, 1.0);
        let ny = (canvas_y / canvas_h).clamp(0.0, 1.0);
        return ((nx * vw).round(), (ny * vh).round());
    }
    let (vw, vh) = viewport_dimensions(preset, canvas_w, canvas_h);
    let scale = (canvas_w / vw).min(canvas_h / vh);
    let rendered_w = vw * scale;
    let rendered_h = vh * scale;
    let offset_x = (canvas_w - rendered_w) * 0.5;
    let offset_y = (canvas_h - rendered_h) * 0.5;
    let nx = ((canvas_x - offset_x) / rendered_w).clamp(0.0, 1.0);
    let ny = ((canvas_y - offset_y) / rendered_h).clamp(0.0, 1.0);
    ((nx * vw).round(), (ny * vh).round())
}

/// Maps a browser viewport DOM rect `[x, y, width, height]` back to GPUI canvas local pixels
/// so element-picker hover highlights and click confirmation boxes align 1:1 with the painted page (`#5`).
pub fn map_viewport_rect_to_canvas(rect: [f64; 4], canvas_w: f64, canvas_h: f64, preset: BrowserViewportPreset) -> Option<(f32, f32, f32, f32)>
{
    if canvas_w <= 1.0 || canvas_h <= 1.0 || rect[2] <= 0.0 || rect[3] <= 0.0 {
        return None;
    }
    let (vw, vh) = viewport_dimensions(preset, canvas_w, canvas_h);
    let (scale_x, scale_y, off_x, off_y) = if preset == BrowserViewportPreset::Auto {
        (canvas_w / vw, canvas_h / vh, 0.0, 0.0)
    } else {
        let s = (canvas_w / vw).min(canvas_h / vh);
        (s, s, (canvas_w - vw * s) * 0.5, (canvas_h - vh * s) * 0.5)
    };
    let x = (off_x + rect[0] * scale_x).clamp(0.0, canvas_w - 4.0) as f32;
    let y = (off_y + rect[1] * scale_y).clamp(0.0, canvas_h - 4.0) as f32;
    let w = (rect[2] * scale_x).clamp(6.0, canvas_w - f64::from(x)) as f32;
    let h = (rect[3] * scale_y).clamp(6.0, canvas_h - f64::from(y)) as f32;
    Some((x, y, w, h))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CefShmFrame
{
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub bgra_pixels: Vec<u8>,
}

/// Lightweight 64-byte header peek used by the 60 Hz GPUI poller to avoid waking UI repaints when idle.
pub fn peek_cef_shm_seq(path: &Path) -> Option<u64>
{
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 16];
    f.read_exact(&mut hdr).ok()?;
    let magic = u64::from_le_bytes(hdr[0..8].try_into().ok()?);
    if magic != CEF_SHM_MAGIC {
        return None;
    }
    let seq = u64::from_le_bytes(hdr[8..16].try_into().ok()?);
    (seq > 0).then_some(seq)
}

/// Reads a tear-free double-buffered raw BGRA8888 frame from `akmux-cef-host`'s SHM file when `seq != last_seq`.
pub fn read_cef_shm_frame(path: &Path, last_seq: u64) -> Option<CefShmFrame>
{
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; CEF_SHM_HEADER_BYTES];
    f.read_exact(&mut hdr).ok()?;
    let magic = u64::from_le_bytes(hdr[0..8].try_into().ok()?);
    if magic != CEF_SHM_MAGIC {
        return None;
    }
    let seq = u64::from_le_bytes(hdr[8..16].try_into().ok()?);
    if seq == 0 || seq == last_seq {
        return None;
    }
    let width = u32::from_le_bytes(hdr[16..20].try_into().ok()?);
    let height = u32::from_le_bytes(hdr[20..24].try_into().ok()?);
    let active_slot = u32::from_le_bytes(hdr[28..32].try_into().ok()?);
    let slot_capacity = u64::from_le_bytes(hdr[32..40].try_into().ok()?);
    if width == 0 || height == 0 || width > 4096 || height > 4096 || active_slot > 1 {
        return None;
    }
    let byte_len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if byte_len == 0 || (byte_len as u64) > slot_capacity {
        return None;
    }
    let offset = (CEF_SHM_HEADER_BYTES as u64).checked_add((active_slot as u64).checked_mul(slot_capacity)?)?;
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut bgra_pixels = vec![0u8; byte_len];
    f.read_exact(&mut bgra_pixels).ok()?;

    // Verify tear-free double-buffer invariant before committing frame.
    let mut hdr2 = [0u8; CEF_SHM_HEADER_BYTES];
    f.seek(SeekFrom::Start(0)).ok()?;
    f.read_exact(&mut hdr2).ok()?;
    let seq2 = u64::from_le_bytes(hdr2[8..16].try_into().ok()?);
    let cap2 = u64::from_le_bytes(hdr2[32..40].try_into().ok()?);
    if cap2 != slot_capacity || seq2.wrapping_sub(seq) > 1 {
        return None;
    }
    Some(CefShmFrame { seq, width, height, bgra_pixels })
}

/// Zero-copy-layout conversion from raw CEF BGRA8888 pixels into a GPUI `RenderImage`
/// (ZERO JPEG decoding, ZERO R/B channel swizzle!).
#[cfg(feature = "gui")]
pub fn bgra_bytes_to_render_image(width: u32, height: u32, bgra: Vec<u8>) -> Result<std::sync::Arc<gpui_kit::RenderImage>, String>
{
    let buf: image::ImageBuffer<image::Rgba<u8>, Vec<u8>> =
        image::ImageBuffer::from_raw(width, height, bgra).ok_or_else(|| format!("BGRA buffer dimensions mismatch ({width}x{height})"))?;
    let frame = image::Frame::new(buf);
    Ok(std::sync::Arc::new(gpui_kit::RenderImage::new(smallvec::smallvec![frame])))
}

/// Synchronously decodes JPEG/PNG screencast bytes into a ready-to-paint GPUI `RenderImage` (BGRA),
/// completely eliminating the async decode blank-frame flicker (`#11`).
#[cfg(feature = "gui")]
pub fn decode_bytes_to_render_image(raw_bytes: &[u8]) -> Result<std::sync::Arc<gpui_kit::RenderImage>, String>
{
    let mut rgba = image::load_from_memory(raw_bytes).map_err(|e| format!("image decode failed: {e}"))?.into_rgba8();
    // GPUI RenderImage expects BGRA pixel layout
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let frame = image::Frame::new(rgba);
    Ok(std::sync::Arc::new(gpui_kit::RenderImage::new(smallvec::smallvec![frame])))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedBrowserFrame
{
    pub byte_len: usize,
    pub format: &'static str,
    pub raw_bytes: Vec<u8>,
}

pub trait BrowserViewportBackend: Send + Sync
{
    fn backend_name(&self) -> &'static str;
    fn decode_screencast_frame(&self, base64_payload: &str) -> Result<DecodedBrowserFrame, String>;
}

#[derive(Clone, Default)]
pub struct CdpCanvasViewportBackend;

impl BrowserViewportBackend for CdpCanvasViewportBackend
{
    fn backend_name(&self) -> &'static str
    {
        "gpui-cdp-canvas"
    }

    fn decode_screencast_frame(&self, base64_payload: &str) -> Result<DecodedBrowserFrame, String>
    {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(base64_payload.trim())
            .map_err(|e| format!("invalid screencast base64: {e}"))?;
        if raw.len() < 4 {
            return Err("truncated screencast frame".into());
        }
        let format = if raw.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "jpeg"
        } else if raw.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
            "png"
        } else {
            "unknown"
        };
        Ok(DecodedBrowserFrame {
            byte_len: raw.len(),
            format,
            raw_bytes: raw,
        })
    }
}

#[cfg(test)]
mod tests
{
    use std::io::Write;

    use super::*;

    #[test]
    fn cdp_canvas_backend_decodes_jpeg_and_png_headers()
    {
        let backend = CdpCanvasViewportBackend;
        assert_eq!(backend.backend_name(), "gpui-cdp-canvas");
        let jpeg_b64 = base64::engine::general_purpose::STANDARD.encode([0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]);
        let frame = backend.decode_screencast_frame(&jpeg_b64).unwrap();
        assert_eq!(frame.format, "jpeg");
        assert_eq!(frame.byte_len, 6);
        assert!(backend.decode_screencast_frame("not-valid!!!").is_err());

        assert_eq!(map_canvas_point_to_viewport(320.0, 200.0, 640.0, 400.0, BrowserViewportPreset::Desktop), (640.0, 400.0));
        assert_eq!(map_canvas_point_to_viewport(195.0, 422.0, 390.0, 844.0, BrowserViewportPreset::Mobile), (195.0, 422.0));
        assert_eq!(map_canvas_point_to_viewport(500.0, 400.0, 1000.0, 800.0, BrowserViewportPreset::Desktop), (640.0, 400.0));
        assert_eq!(map_canvas_point_to_viewport(0.0, 87.5, 1000.0, 800.0, BrowserViewportPreset::Desktop), (0.0, 0.0));
        assert_eq!(map_canvas_point_to_viewport(240.0, 310.0, 520.0, 740.0, BrowserViewportPreset::Auto), (240.0, 310.0));
    }

    #[test]
    fn cef_shm_reader_parses_double_buffered_bgra_frame_and_skips_duplicate_seq()
    {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("test-cef.shm");
        let slot_cap: u64 = 64;
        let pixels = vec![0x33u8; 2 * 2 * 4];
        let mut raw = vec![0u8; CEF_SHM_HEADER_BYTES + (slot_cap as usize) * 2];
        raw[0..8].copy_from_slice(&CEF_SHM_MAGIC.to_le_bytes());
        raw[8..16].copy_from_slice(&7u64.to_le_bytes());
        raw[16..20].copy_from_slice(&2u32.to_le_bytes());
        raw[20..24].copy_from_slice(&2u32.to_le_bytes());
        raw[24..28].copy_from_slice(&8u32.to_le_bytes());
        raw[28..32].copy_from_slice(&1u32.to_le_bytes());
        raw[32..40].copy_from_slice(&slot_cap.to_le_bytes());
        let slot1 = CEF_SHM_HEADER_BYTES + (slot_cap as usize);
        raw[slot1..slot1 + pixels.len()].copy_from_slice(&pixels);
        std::fs::File::create(&p).unwrap().write_all(&raw).unwrap();

        assert_eq!(peek_cef_shm_seq(&p), Some(7));
        let frame = read_cef_shm_frame(&p, 0).expect("should read fresh SHM frame");
        assert_eq!(frame.seq, 7);
        assert_eq!((frame.width, frame.height), (2, 2));
        assert_eq!(frame.bgra_pixels, pixels);
        assert!(read_cef_shm_frame(&p, 7).is_none());

        #[cfg(feature = "gui")]
        assert!(bgra_bytes_to_render_image(frame.width, frame.height, frame.bgra_pixels).is_ok());
    }

    #[cfg(feature = "gui")]
    #[test]
    fn synchronous_render_image_decoder_handles_valid_png_and_rejects_corrupt_bytes()
    {
        use image::{ImageBuffer, Rgba};
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_pixel(2, 2, Rgba([10, 20, 30, 255]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).unwrap();
        assert!(decode_bytes_to_render_image(&png_bytes).is_ok());
        assert!(decode_bytes_to_render_image(b"corrupt").is_err());
    }
}
