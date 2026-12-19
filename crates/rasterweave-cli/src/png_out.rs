//! Minimal PNG writer for `preview` output (F041). Encodes RGBA8 as an
//! 8-bit truecolor+alpha PNG with filter 0 and zlib STORED deflate blocks —
//! no compression dependency; previews are inspection artifacts, not
//! size-optimized exports. CRC32/Adler32 come from the core checksum module.

use rasterweave_core::checksum::{adler32, crc32};

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let mut crc_input = ty.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

/// Encode RGBA8 (`rgba.len() == width*height*4`) as a PNG. Zero dimensions,
/// a mismatched buffer or arithmetic overflow are explicit errors.
pub(crate) fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("cannot encode a 0-dimension preview image".into());
    }
    let expected = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|p| p.checked_mul(4))
        .ok_or("preview dimensions overflow")?;
    if rgba.len() as u64 != expected {
        return Err(format!(
            "RGBA buffer {} bytes does not match {width}x{height} ({expected} expected)",
            rgba.len()
        ));
    }
    let stride = (width as usize).checked_mul(4).ok_or("preview stride overflow")?;
    let row = stride.checked_add(1).ok_or("preview row overflow")?;
    let total = (height as usize).checked_mul(row).ok_or("preview size overflow")?;

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    // depth 8, color type 6 (RGBA), deflate, filter 0, no interlace.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);

    // Raw scanlines: one filter byte (0 = None) per row.
    let mut raw = Vec::with_capacity(total);
    for y in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }

    // zlib stream (RFC 1950) with stored deflate blocks (RFC 1951 §3.2.4):
    // CMF/FLG check bits, then ≤65535-byte blocks with LEN/NLEN, Adler32.
    let mut zlib = vec![0x78, 0x01];
    let mut pos = 0usize;
    loop {
        let n = (raw.len() - pos).min(65535);
        let last = pos + n == raw.len();
        zlib.push(u8::from(last)); // BFINAL = last, BTYPE = 00 (stored)
        zlib.extend_from_slice(&(n as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(n as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + n]);
        pos += n;
        if last {
            break;
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(8 + 25 + zlib.len() + 24);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}
