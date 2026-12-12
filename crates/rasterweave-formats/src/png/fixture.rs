//! Generated PNG fixtures for tests (TASK 3.10: generated fixtures only).
//! All fixtures are decode-valid (flate2 test-only oracle, D008; F018)
//! unless a test deliberately corrupts bytes. CRCs are always correct
//! unless a test deliberately corrupts them.

use rasterweave_core::checksum::crc32;

pub const SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

/// One well-formed chunk: length BE + type + data + CRC32(type+data) BE.
pub fn chunk(ty: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let mut crc_input = ty.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// IHDR data: width, height, bit depth, color type, compression, filter,
/// interlace.
pub fn ihdr_data(w: u32, h: u32, depth: u8, color: u8, comp: u8, filter: u8, interlace: u8) -> Vec<u8> {
    let mut d = Vec::with_capacity(13);
    d.extend_from_slice(&w.to_be_bytes());
    d.extend_from_slice(&h.to_be_bytes());
    d.extend_from_slice(&[depth, color, comp, filter, interlace]);
    d
}

/// Minimal valid PNG: signature + IHDR(2x2 RGB8) + IDAT(zlib) + IEND.
pub fn minimal_png() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}

/// Palette PNG: IHDR(2x2, depth 4, color 3) + PLTE(3 entries) + tRNS(2
/// alphas) + IDAT(zlib of two 4bpp scanlines) + IEND. Fully valid.
pub fn palette_png() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 4, 3, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"PLTE", &[10, 20, 30, 40, 50, 60, 70, 80, 90]));
    out.extend_from_slice(&chunk(b"tRNS", &[128, 255]));
    out.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&[0, 0x01, 0, 0x20], 6)));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}

/// PNG with a tEXt chunk between IHDR and IDAT (reorder/insert target).
pub fn png_with_text() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"tEXt", b"Key\0Value"));
    out.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&scanlines_2x2_rgb(), 6)));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}

/// PNG with a private safe-to-copy unknown chunk and trailing bytes.
pub fn png_with_unknown_and_trailing() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"prVt", b"private payload"));
    out.extend_from_slice(&chunk(b"IDAT", &zlib_stream(&[0, 42], 6)));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out.extend_from_slice(b"TRAILING-JUNK");
    out
}

/// zlib-compress `data` at `level` (flate2 rust_backend; test-only oracle).
pub fn zlib_stream(data: &[u8], level: u32) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;
    let mut e = ZlibEncoder::new(Vec::new(), Compression::new(level));
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// Filtered scanlines of a 2x2 RGB8 image, filter type 0 on every row.
pub fn scanlines_2x2_rgb() -> Vec<u8> {
    vec![0, 1, 2, 3, 4, 5, 6, 0, 7, 8, 9, 10, 11, 12]
}

/// Decode-valid 2x2 RGB8 PNG whose IDAT stream is split at `splits`
/// (byte offsets into the zlib stream; must be strictly increasing,
/// strictly inside the stream).
pub fn png_with_stream(stream: &[u8], splits: &[usize]) -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
    let mut bounds: Vec<usize> = vec![0];
    bounds.extend_from_slice(splits);
    bounds.push(stream.len());
    for w in bounds.windows(2) {
        out.extend_from_slice(&chunk(b"IDAT", &stream[w[0]..w[1]]));
    }
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}

/// Decode-valid single-IDAT 2x2 RGB8 PNG.
pub fn valid_png() -> Vec<u8> {
    png_with_stream(&zlib_stream(&scanlines_2x2_rgb(), 6), &[])
}

// --- APNG fixtures (F022) ------------------------------------------------

/// `acTL` chunk data: num_frames, num_plays (0 = loop forever).
pub fn actl_data(num_frames: u32, num_plays: u32) -> Vec<u8> {
    let mut d = Vec::with_capacity(8);
    d.extend_from_slice(&num_frames.to_be_bytes());
    d.extend_from_slice(&num_plays.to_be_bytes());
    d
}

/// `fcTL` chunk data (26 bytes): sequence, frame rectangle, delay,
/// dispose/blend operators.
pub fn fctl_data(
    seq: u32,
    width: u32,
    height: u32,
    x_offset: u32,
    y_offset: u32,
    delay_num: u16,
    delay_den: u16,
    dispose_op: u8,
    blend_op: u8,
) -> Vec<u8> {
    let mut d = Vec::with_capacity(26);
    d.extend_from_slice(&seq.to_be_bytes());
    d.extend_from_slice(&width.to_be_bytes());
    d.extend_from_slice(&height.to_be_bytes());
    d.extend_from_slice(&x_offset.to_be_bytes());
    d.extend_from_slice(&y_offset.to_be_bytes());
    d.extend_from_slice(&delay_num.to_be_bytes());
    d.extend_from_slice(&delay_den.to_be_bytes());
    d.push(dispose_op);
    d.push(blend_op);
    d
}

/// `fdAT` chunk data: sequence number + frame data bytes.
pub fn fdat_data(seq: u32, data: &[u8]) -> Vec<u8> {
    let mut d = Vec::with_capacity(4 + data.len());
    d.extend_from_slice(&seq.to_be_bytes());
    d.extend_from_slice(data);
    d
}

/// Decode-valid APNG with `frames` frames (>= 1). `default_is_frame`
/// controls whether the IDAT image is the first animation frame;
/// `multi_fdat` splits each frame's zlib stream across two fdAT chunks.
pub fn apng_png(default_is_frame: bool, frames: usize, multi_fdat: bool) -> Vec<u8> {
    assert!(frames >= 1);
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"acTL", &actl_data(frames as u32, 3)));
    let stream = zlib_stream(&scanlines_2x2_rgb(), 6);
    let mut seq = 0u32;
    if default_is_frame {
        out.extend_from_slice(&chunk(b"fcTL", &fctl_data(seq, 2, 2, 0, 0, 1, 10, 0, 0)));
        seq += 1;
        out.extend_from_slice(&chunk(b"IDAT", &stream));
    } else {
        out.extend_from_slice(&chunk(b"IDAT", &stream));
    }
    for _ in 0..frames - usize::from(default_is_frame) {
        out.extend_from_slice(&chunk(b"fcTL", &fctl_data(seq, 2, 2, 0, 0, 1, 10, 0, 0)));
        seq += 1;
        if multi_fdat {
            let split = stream.len() / 2;
            out.extend_from_slice(&chunk(b"fdAT", &fdat_data(seq, &stream[..split])));
            seq += 1;
            out.extend_from_slice(&chunk(b"fdAT", &fdat_data(seq, &stream[split..])));
            seq += 1;
        } else {
            out.extend_from_slice(&chunk(b"fdAT", &fdat_data(seq, &stream)));
            seq += 1;
        }
    }
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}
