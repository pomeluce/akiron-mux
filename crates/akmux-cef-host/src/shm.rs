//! Double-buffered raw BGRA8888 shared-memory frame channel (`akmux-cef-host` -> `akmux-desktop`).
//!
//! Layout (all little-endian, 64-byte header at offset 0):
//! - `[0..8]`   : `SHM_MAGIC` (`b"AKMXCEF1"`)
//! - `[8..16]`  : `seq: u64` (monotonically incremented AFTER writing pixels to inactive slot)
//! - `[16..20]` : `width: u32`
//! - `[20..24]` : `height: u32`
//! - `[24..28]` : `stride: u32` (`width * 4`)
//! - `[28..32]` : `active_slot: u32` (`0` or `1`)
//! - `[32..40]` : `slot_capacity: u64` (bytes per pixel slot)
//! - `[40..64]` : reserved zeros
//! - `[64 .. 64 + slot_capacity]`                 : Slot 0 BGRA8888 pixels
//! - `[64 + slot_capacity .. 64 + 2*slot_capacity]` : Slot 1 BGRA8888 pixels

use std::fs::{File, OpenOptions};
#[cfg(test)]
use std::io::Read;
use std::io::{Seek, SeekFrom, Write};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

pub const SHM_MAGIC: u64 = u64::from_le_bytes(*b"AKMXCEF1");
pub const SHM_HEADER_BYTES: usize = 64;
const INITIAL_SLOT_CAPACITY: usize = 1600 * 1200 * 4;
const MAX_SLOT_CAPACITY: usize = 2560 * 2160 * 4;

pub struct ShmFrameWriter
{
    path: PathBuf,
    file: Option<File>,
    seq: u64,
    active_slot: u32,
    slot_capacity: usize,
}

impl ShmFrameWriter
{
    pub fn create(path: impl Into<PathBuf>) -> std::io::Result<Self>
    {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut opts = OpenOptions::new();
        opts.create(true).read(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        let slot_capacity = INITIAL_SLOT_CAPACITY;
        file.set_len((SHM_HEADER_BYTES + 2 * slot_capacity) as u64)?;
        let header = encode_header(0, 0, 0, 0, 0, slot_capacity as u64);
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;
        Ok(Self {
            path,
            file: Some(file),
            seq: 0,
            active_slot: 0,
            slot_capacity,
        })
    }

    pub fn write_bgra_frame(&mut self, width: u32, height: u32, bgra: &[u8]) -> std::io::Result<u64>
    {
        if width == 0 || height == 0 {
            return Ok(self.seq);
        }
        let stride = width.checked_mul(4).ok_or_else(|| std::io::Error::other("frame stride overflow"))?;
        let expected_len = (stride as usize).checked_mul(height as usize).ok_or_else(|| std::io::Error::other("frame size overflow"))?;
        if bgra.len() < expected_len || expected_len > MAX_SLOT_CAPACITY {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "BGRA buffer size mismatch or exceeds limit"));
        }

        let file = self.file.as_mut().ok_or_else(|| std::io::Error::other("shm writer already closed"))?;
        let next_slot = if expected_len > self.slot_capacity {
            let grown = expected_len.min(MAX_SLOT_CAPACITY);
            self.slot_capacity = grown;
            file.set_len((SHM_HEADER_BYTES + 2 * grown) as u64)?;
            0u32
        } else {
            1 - self.active_slot
        };

        let slot_offset = (SHM_HEADER_BYTES as u64) + (next_slot as u64) * (self.slot_capacity as u64);
        file.seek(SeekFrom::Start(slot_offset))?;
        file.write_all(&bgra[..expected_len])?;

        let next_seq = self.seq.wrapping_add(1).max(1);
        let header = encode_header(next_seq, width, height, stride, next_slot, self.slot_capacity as u64);
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;

        self.seq = next_seq;
        self.active_slot = next_slot;
        Ok(next_seq)
    }
}

impl Drop for ShmFrameWriter
{
    fn drop(&mut self)
    {
        // Close the file handle before unlinking so Windows does not leave STATUS_DELETE_PENDING.
        self.file.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

fn encode_header(seq: u64, width: u32, height: u32, stride: u32, active_slot: u32, slot_capacity: u64) -> [u8; SHM_HEADER_BYTES]
{
    let mut buf = [0u8; SHM_HEADER_BYTES];
    buf[0..8].copy_from_slice(&SHM_MAGIC.to_le_bytes());
    buf[8..16].copy_from_slice(&seq.to_le_bytes());
    buf[16..20].copy_from_slice(&width.to_le_bytes());
    buf[20..24].copy_from_slice(&height.to_le_bytes());
    buf[24..28].copy_from_slice(&stride.to_le_bytes());
    buf[28..32].copy_from_slice(&active_slot.to_le_bytes());
    buf[32..40].copy_from_slice(&slot_capacity.to_le_bytes());
    buf
}

#[cfg(test)]
pub fn read_shm_frame(path: &Path, last_seq: u64) -> Option<(u64, u32, u32, Vec<u8>)>
{
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; SHM_HEADER_BYTES];
    f.read_exact(&mut hdr).ok()?;
    let magic = u64::from_le_bytes(hdr[0..8].try_into().ok()?);
    if magic != SHM_MAGIC {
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
    let byte_len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if byte_len == 0 || (byte_len as u64) > slot_capacity || active_slot > 1 {
        return None;
    }
    let offset = (SHM_HEADER_BYTES as u64) + (active_slot as u64) * slot_capacity;
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut pixels = vec![0u8; byte_len];
    f.read_exact(&mut pixels).ok()?;

    // Verify tear-free double buffer invariant: writer only overwrites active_slot after >=2 increments.
    let mut hdr2 = [0u8; SHM_HEADER_BYTES];
    f.seek(SeekFrom::Start(0)).ok()?;
    f.read_exact(&mut hdr2).ok()?;
    let seq2 = u64::from_le_bytes(hdr2[8..16].try_into().ok()?);
    let cap2 = u64::from_le_bytes(hdr2[32..40].try_into().ok()?);
    if cap2 != slot_capacity || seq2.wrapping_sub(seq) > 1 {
        return None;
    }
    Some((seq, width, height, pixels))
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn double_buffered_shm_roundtrip_and_resize_work()
    {
        let dir = tempfile::tempdir().unwrap();
        let shm_path = dir.path().join("frame.shm");
        let mut writer = ShmFrameWriter::create(&shm_path).unwrap();
        assert!(read_shm_frame(&shm_path, 0).is_none());

        let px1 = vec![0xAAu8; 4 * 2 * 4];
        let s1 = writer.write_bgra_frame(4, 2, &px1).unwrap();
        assert_eq!(s1, 1);
        let (r_seq, w, h, data) = read_shm_frame(&shm_path, 0).unwrap();
        assert_eq!((r_seq, w, h), (1, 4, 2));
        assert_eq!(data, px1);
        assert!(read_shm_frame(&shm_path, 1).is_none());

        let px2 = vec![0x55u8; 8 * 4 * 4];
        let s2 = writer.write_bgra_frame(8, 4, &px2).unwrap();
        assert_eq!(s2, 2);
        let (r_seq2, w2, h2, data2) = read_shm_frame(&shm_path, 1).unwrap();
        assert_eq!((r_seq2, w2, h2), (2, 8, 4));
        assert_eq!(data2, px2);

        let path_copy = shm_path.clone();
        drop(writer);
        assert!(!path_copy.exists());
    }
}
