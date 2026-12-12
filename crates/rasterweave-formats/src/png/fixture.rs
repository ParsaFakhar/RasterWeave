//! Generated PNG fixtures for tests (TASK 3.10: generated fixtures only).
//! Structural fixtures: IDAT payloads are opaque bytes here — decode-valid
//! zlib fixtures arrive with F019. CRCs are always correct unless a test
//! deliberately corrupts them.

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

/// Minimal structural PNG: signature + IHDR(2x2 RGB8) + IDAT(opaque) + IEND.
pub fn minimal_png() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"IDAT", &[0x78, 0x9C, 0x01, 0x02, 0x03]));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}

/// Palette PNG: IHDR(2x2, depth 4, color 3) + PLTE(3 entries) + tRNS(2
/// alphas) + IDAT(opaque) + IEND. Structurally valid; IDAT not decode-valid.
pub fn palette_png() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 4, 3, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"PLTE", &[10, 20, 30, 40, 50, 60, 70, 80, 90]));
    out.extend_from_slice(&chunk(b"tRNS", &[128, 255]));
    out.extend_from_slice(&chunk(b"IDAT", &[0x78, 0x9C, 0x01]));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}

/// PNG with a tEXt chunk between IHDR and IDAT (reorder/insert target).
pub fn png_with_text() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(2, 2, 8, 2, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"tEXt", b"Key\0Value"));
    out.extend_from_slice(&chunk(b"IDAT", &[0x78, 0x9C, 0x01, 0x02, 0x03]));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out
}

/// PNG with a private safe-to-copy unknown chunk and trailing bytes.
pub fn png_with_unknown_and_trailing() -> Vec<u8> {
    let mut out = SIGNATURE.to_vec();
    out.extend_from_slice(&chunk(b"IHDR", &ihdr_data(1, 1, 8, 0, 0, 0, 0)));
    out.extend_from_slice(&chunk(b"prVt", b"private payload"));
    out.extend_from_slice(&chunk(b"IDAT", &[0x78, 0x9C, 0x00]));
    out.extend_from_slice(&chunk(b"IEND", &[]));
    out.extend_from_slice(b"TRAILING-JUNK");
    out
}
