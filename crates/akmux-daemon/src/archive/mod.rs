//! Security-hardened pure-Rust ZIP & CRX2/CRX3 archive extractor (`#12`, `#17`).
//!
//! Security invariants:
//! - Strips CRX2/CRX3 binary headers strictly before locating ZIP EOCD.
//! - Parses ZIP Central Directory (supporting STORED = 0 and DEFLATE = 8 via `flate2`).
//! - Blocks Zip-Slip (`..`, absolute paths, drive letters, NUL bytes, control chars).
//! - Skips symlinks (Unix mode `0o120000`) and special files completely.
//! - Enforces hard limits on entry count (`512`), directory depth (`12`), per-file uncompressed
//!   size (`8 MiB`), and total extracted bytes (`32 MiB`) to prevent zip bombs.

mod create;
mod download;
#[cfg(test)]
mod tests;

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use akmux_protocol::{RpcError, RpcErrorCode};
use flate2::read::DeflateDecoder;

pub use create::create_zip_from_dir;
pub use download::{download_https_bytes, download_https_bytes_with_timeout};

pub const MAX_ARCHIVE_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_ARCHIVE_FILES: usize = 512;
pub const MAX_ARCHIVE_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_ARCHIVE_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_ARCHIVE_DEPTH: usize = 12;

/// Strips an optional Chrome CRX2 or CRX3 header and returns the underlying ZIP slice.
pub fn strip_crx_header(bytes: &[u8]) -> Result<&[u8], RpcError>
{
    if bytes.len() < 4 {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "archive is too small"));
    }
    if &bytes[..4] == b"Cr24" {
        if bytes.len() < 12 {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "truncated CRX header"));
        }
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let zip_offset = match version {
            2 => {
                if bytes.len() < 16 {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, "truncated CRX2 header"));
                }
                let pubkey_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                let sig_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
                16usize.checked_add(pubkey_len).and_then(|v| v.checked_add(sig_len))
            }
            3 => {
                let header_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                12usize.checked_add(header_len)
            }
            other => {
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("unsupported CRX version {other}")));
            }
        }
        .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "CRX header length overflow"))?;
        if zip_offset >= bytes.len() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "CRX header exceeds file size"));
        }
        return Ok(&bytes[zip_offset..]);
    }
    Ok(bytes)
}

/// Safely extracts a ZIP or CRX byte buffer into `dst_dir`.
/// Returns the number of extracted regular files.
pub fn extract_zip_or_crx_bytes(raw_bytes: &[u8], dst_dir: &Path) -> Result<usize, RpcError>
{
    if raw_bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "archive exceeds 24 MB safety limit"));
    }
    let data = strip_crx_header(raw_bytes)?;
    let eocd_pos = find_eocd(data).ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "invalid ZIP archive (missing EOCD signature)"))?;
    if eocd_pos + 22 > data.len() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "truncated ZIP EOCD record"));
    }
    let total_entries = read_u16_le(data, eocd_pos + 10) as usize;
    let cd_size = read_u32_le(data, eocd_pos + 12) as usize;
    let cd_offset = read_u32_le(data, eocd_pos + 16) as usize;

    if total_entries > MAX_ARCHIVE_FILES {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            format!("archive contains too many entries ({total_entries} > {MAX_ARCHIVE_FILES})"),
        ));
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "ZIP central directory overflow"))?;
    if cd_end > data.len() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "ZIP central directory out of bounds"));
    }

    fs::create_dir_all(dst_dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("create extract dir failed: {e}")))?;
    let canon_dst = fs::canonicalize(dst_dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;

    let mut pos = cd_offset;
    let mut extracted_files = 0usize;
    let mut total_written = 0u64;

    for _ in 0..total_entries {
        if pos + 46 > cd_end || &data[pos..pos + 4] != b"PK\x01\x02" {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "corrupt ZIP central directory entry"));
        }
        let version_made_by = read_u16_le(data, pos + 4);
        let flags = read_u16_le(data, pos + 8);
        let method = read_u16_le(data, pos + 10);
        let comp_size = read_u32_le(data, pos + 20) as usize;
        let uncomp_size = u64::from(read_u32_le(data, pos + 24));
        let name_len = read_u16_le(data, pos + 28) as usize;
        let extra_len = read_u16_le(data, pos + 30) as usize;
        let comment_len = read_u16_le(data, pos + 32) as usize;
        let ext_attrs = read_u32_le(data, pos + 38);
        let local_header_offset = read_u32_le(data, pos + 42) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_end {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "ZIP entry metadata out of bounds"));
        }

        if flags & 0x0001 != 0 {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "encrypted ZIP archives are not supported"));
        }

        let raw_name = String::from_utf8_lossy(&data[name_start..name_end]).into_owned();
        pos = next_pos;

        // Skip Unix symlinks & special device nodes (`S_IFLNK = 0o120000`)
        let is_unix = (version_made_by >> 8) == 3;
        if is_unix {
            let mode = (ext_attrs >> 16) & 0o170000;
            if mode == 0o120000 || (mode != 0 && mode != 0o100000 && mode != 0o040000) {
                continue;
            }
        }

        // Skip macOS AppleDouble junk directories
        if raw_name.starts_with("__MACOSX/") || raw_name == "__MACOSX" {
            continue;
        }

        let is_dir_entry = raw_name.ends_with('/');
        let rel = sanitize_archive_rel_path(&raw_name)?;
        if rel.as_os_str().is_empty() {
            continue;
        }

        let target = canon_dst.join(&rel);
        if is_dir_entry {
            fs::create_dir_all(&target).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            continue;
        }

        if uncomp_size > MAX_ARCHIVE_FILE_BYTES {
            return Err(RpcError::new(
                RpcErrorCode::InvalidRequest,
                format!("archive file `{raw_name}` exceeds 8 MB per-file limit"),
            ));
        }

        if local_header_offset + 30 > data.len() || &data[local_header_offset..local_header_offset + 4] != b"PK\x03\x04" {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "corrupt ZIP local file header"));
        }
        let lh_name_len = read_u16_le(data, local_header_offset + 26) as usize;
        let lh_extra_len = read_u16_le(data, local_header_offset + 28) as usize;
        let payload_start = local_header_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(lh_name_len))
            .and_then(|v| v.checked_add(lh_extra_len))
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "ZIP local header overflow"))?;
        let payload_end = payload_start
            .checked_add(comp_size)
            .ok_or_else(|| RpcError::new(RpcErrorCode::InvalidRequest, "ZIP payload overflow"))?;
        if payload_end > data.len() {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "ZIP compressed payload out of bounds"));
        }
        let comp_slice = &data[payload_start..payload_end];

        let mut decoded = Vec::new();
        match method {
            0 => {
                if (comp_slice.len() as u64) > MAX_ARCHIVE_FILE_BYTES {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, "archive file exceeds size limit"));
                }
                decoded.extend_from_slice(comp_slice);
            }
            8 => {
                let mut decoder = DeflateDecoder::new(comp_slice);
                let cap = MAX_ARCHIVE_FILE_BYTES + 1;
                std::io::Read::take(&mut decoder, cap)
                    .read_to_end(&mut decoded)
                    .map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("DEFLATE decompression failed for `{raw_name}`: {e}")))?;
                if (decoded.len() as u64) > MAX_ARCHIVE_FILE_BYTES {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("decompressed `{raw_name}` exceeds 8 MB safety limit")));
                }
            }
            other => {
                return Err(RpcError::new(
                    RpcErrorCode::Unsupported,
                    format!("unsupported ZIP compression method {other} for `{raw_name}`"),
                ));
            }
        }

        total_written = total_written.saturating_add(decoded.len() as u64);
        if total_written > MAX_ARCHIVE_TOTAL_BYTES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "extracted archive exceeds 32 MB safety limit"));
        }

        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            let canon_parent = fs::canonicalize(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            if !canon_parent.starts_with(&canon_dst) {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, "archive path escapes target directory"));
            }
        }
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, "refusing to overwrite symlink during extraction"));
            }
        }
        fs::write(&target, &decoded).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        extracted_files += 1;
    }

    Ok(extracted_files)
}

/// Validates and normalizes an archive-relative path, rejecting traversal, absolute paths,
/// Windows drive prefixes, NUL/control characters, and excessive nesting depth.
pub fn sanitize_archive_rel_path(raw: &str) -> Result<PathBuf, RpcError>
{
    let normalized = raw.replace('\\', "/");
    if normalized.chars().any(char::is_control) {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "archive entry contains control characters"));
    }
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        return Ok(PathBuf::new());
    }
    let mut out = PathBuf::new();
    let mut depth = 0usize;
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s.contains(':') {
                    return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("unsafe archive entry `{raw}`")));
                }
                depth += 1;
                if depth > MAX_ARCHIVE_DEPTH {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, "archive nesting exceeds safety depth"));
                }
                out.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(RpcError::new(RpcErrorCode::Unauthorized, format!("archive entry escapes target: `{raw}`")));
            }
        }
    }
    Ok(out)
}

fn find_eocd(data: &[u8]) -> Option<usize>
{
    if data.len() < 22 {
        return None;
    }
    let min_start = data.len().saturating_sub(22 + 65_535);
    for i in (min_start..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" {
            let comment_len = read_u16_le(data, i + 20) as usize;
            if i + 22 + comment_len == data.len() {
                return Some(i);
            }
        }
    }
    None
}

fn read_u16_le(data: &[u8], off: usize) -> u16
{
    u16::from_le_bytes([data[off], data[off + 1]])
}

fn read_u32_le(data: &[u8], off: usize) -> u32
{
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}
