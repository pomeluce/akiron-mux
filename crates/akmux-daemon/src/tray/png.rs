//! Pure-Rust PNG decoder to network-byte-order ARGB32 for Linux SNI `IconPixmap`.

pub(crate) type IconPixmap = (i32, i32, Vec<u8>);

/// Decodes 8-bit or 16-bit RGB/RGBA PNG bytes to network-byte-order ARGB32 for SNI `IconPixmap`.
pub(crate) fn decode_png_to_sni_argb32(png: &[u8]) -> Option<IconPixmap>
{
    if png.len() < 33 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut idat = Vec::new();
    while pos + 12 <= png.len() {
        let len = u32::from_be_bytes([png[pos], png[pos + 1], png[pos + 2], png[pos + 3]]) as usize;
        let chunk = &png[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > png.len() {
            break;
        }
        let data = &png[data_start..data_end];
        match chunk {
            b"IHDR" if data.len() >= 13 => {
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                bit_depth = data[8];
                color_type = data[9];
                let interlace = data[12];
                if (bit_depth != 8 && bit_depth != 16) || (color_type != 6 && color_type != 2) || interlace != 0 || width == 0 || height == 0 || width > 256 || height > 256 {
                    return None;
                }
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        pos = data_end + 4;
    }
    if width == 0 || height == 0 {
        return None;
    }
    let channels: usize = if color_type == 6 { 4 } else { 3 };
    let bytes_per_sample: usize = if bit_depth == 16 { 2 } else { 1 };
    let bpp: usize = channels * bytes_per_sample;
    let stride = (width as usize) * bpp;
    let mut dec = flate2::read::ZlibDecoder::new(idat.as_slice());
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut dec, &mut raw).ok()?;
    if raw.len() < (height as usize) * (stride + 1) {
        return None;
    }
    let mut prev_row = vec![0u8; stride];
    let mut argb = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..(height as usize) {
        let row_start = y * (stride + 1);
        let filter = raw[row_start];
        let src = &raw[row_start + 1..row_start + 1 + stride];
        let mut cur = vec![0u8; stride];
        for i in 0..stride {
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let b = prev_row[i];
            let c = if i >= bpp { prev_row[i - bpp] } else { 0 };
            let recon = match filter {
                0 => src[i],
                1 => src[i].wrapping_add(a),
                2 => src[i].wrapping_add(b),
                3 => src[i].wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => src[i].wrapping_add(paeth(a, b, c)),
                _ => return None,
            };
            cur[i] = recon;
        }
        for x in 0..(width as usize) {
            let off = x * bpp;
            // For 16-bit big-endian samples, the high byte at offset + 0 is the 8-bit sample.
            let r = cur[off];
            let g = cur[off + bytes_per_sample];
            let b_ch = cur[off + 2 * bytes_per_sample];
            let a_ch = if channels == 4 { cur[off + 3 * bytes_per_sample] } else { 255 };
            argb.extend_from_slice(&[a_ch, r, g, b_ch]);
        }
        prev_row = cur;
    }
    Some((width as i32, height as i32, argb))
}

fn paeth(a: u8, b: u8, c: u8) -> u8
{
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let pa = (p - ia).abs();
    let pb = (p - ib).abs();
    let pc = (p - ic).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

pub(crate) fn fallback_argb32_icon() -> IconPixmap
{
    let size = 24usize;
    let mut buf = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - 11.5;
            let dy = y as f32 - 11.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= 10.5 {
                buf.extend_from_slice(&[0xFF, 0x17, 0x17, 0x17]);
            } else {
                buf.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
            }
        }
    }
    (size as i32, size as i32, buf)
}
