use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use akmux_protocol::{RpcError, RpcErrorCode};
use flate2::write::DeflateEncoder;
use flate2::Compression;

use super::{MAX_ARCHIVE_DEPTH, MAX_ARCHIVE_FILES, MAX_ARCHIVE_FILE_BYTES, MAX_ARCHIVE_TOTAL_BYTES};

fn crc32_ieee(bytes: &[u8]) -> u32
{
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Pure-Rust ZIP archive creator for packaging an unpacked browser extension directory (`#3`).
/// Skips symlinks and `.git`, enforces `MAX_ARCHIVE_FILES` & `MAX_ARCHIVE_TOTAL_BYTES`,
/// and produces a standard DEFLATE/CRC-32 `.zip` file re-importable by `extract_zip_or_crx_bytes`.
pub fn create_zip_from_dir(source_dir: &Path, dst_zip: &Path) -> Result<u64, RpcError>
{
    let canon_root = fs::canonicalize(source_dir).map_err(|e| RpcError::new(RpcErrorCode::InvalidRequest, format!("source directory invalid: {e}")))?;
    if !canon_root.is_dir() {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "source path is not a directory"));
    }

    let mut files: Vec<(String, PathBuf)> = Vec::new();
    fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) -> Result<(), RpcError>
    {
        if depth > MAX_ARCHIVE_DEPTH {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "directory nesting exceeds safety depth"));
        }
        let rd = fs::read_dir(dir).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let Ok(meta) = fs::symlink_metadata(&p) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name == ".git" || name == ".DS_Store" {
                continue;
            }
            if meta.is_dir() {
                walk(root, &p, depth + 1, out)?;
            } else if meta.is_file() {
                if out.len() >= MAX_ARCHIVE_FILES {
                    return Err(RpcError::new(RpcErrorCode::InvalidRequest, "directory exceeds file count limit"));
                }
                let rel = p
                    .strip_prefix(root)
                    .map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, p));
            }
        }
        Ok(())
    }
    walk(&canon_root, &canon_root, 0, &mut files)?;

    let mut buf = Vec::new();
    let mut cd = Vec::new();
    let mut total_uncomp = 0u64;

    for (rel, path) in &files {
        let raw = fs::read(path).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        if (raw.len() as u64) > MAX_ARCHIVE_FILE_BYTES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, format!("file `{rel}` exceeds size limit")));
        }
        total_uncomp = total_uncomp.saturating_add(raw.len() as u64);
        if total_uncomp > MAX_ARCHIVE_TOTAL_BYTES {
            return Err(RpcError::new(RpcErrorCode::InvalidRequest, "total package exceeds size limit"));
        }
        let crc = crc32_ieee(&raw);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let payload = enc.finish().map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let (method, data): (u16, &[u8]) = if payload.len() < raw.len() { (8, &payload) } else { (0, &raw) };
        let local_off = buf.len() as u32;
        let name_bytes = rel.as_bytes();

        buf.extend_from_slice(b"PK\x03\x04");
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        buf.extend_from_slice(&method.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(data);

        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&((3u16 << 8) | 20).to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0x0800u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&(0o100644u32 << 16).to_le_bytes());
        cd.extend_from_slice(&local_off.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_off = buf.len() as u32;
    let cd_len = cd.len() as u32;
    buf.extend_from_slice(&cd);
    buf.extend_from_slice(b"PK\x05\x06");
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&(files.len() as u16).to_le_bytes());
    buf.extend_from_slice(&(files.len() as u16).to_le_bytes());
    buf.extend_from_slice(&cd_len.to_le_bytes());
    buf.extend_from_slice(&cd_off.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());

    if let Some(parent) = dst_zip.parent() {
        fs::create_dir_all(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    }
    fs::write(dst_zip, &buf).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    Ok(buf.len() as u64)
}
