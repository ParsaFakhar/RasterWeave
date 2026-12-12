//! Generated BMP fixtures for tests (TASK 3.10: generated fixtures only).
//! All fixtures are structurally well-formed (correct sizes/offsets) unless
//! a test deliberately corrupts bytes. Pixel content is synthetic.

/// BITMAPFILEHEADER: "BM", bfSize, reserved 0/0, bfOffBits (all LE).
pub fn file_header(bf_size: u32, off_bits: u32) -> Vec<u8> {
    let mut v = b"BM".to_vec();
    v.extend_from_slice(&bf_size.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&off_bits.to_le_bytes());
    v
}

/// BITMAPINFOHEADER (40 bytes): dims, planes=1, bitcount, compression,
/// sizeimage, 2835 ppm resolution, clrused, clrimportant=0.
pub fn info_header(w: i32, h: i32, bitcount: u16, comp: u32, sizeimage: u32, clrused: u32) -> Vec<u8> {
    let mut v = 40u32.to_le_bytes().to_vec();
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&bitcount.to_le_bytes());
    v.extend_from_slice(&comp.to_le_bytes());
    v.extend_from_slice(&sizeimage.to_le_bytes());
    v.extend_from_slice(&2835u32.to_le_bytes());
    v.extend_from_slice(&2835u32.to_le_bytes());
    v.extend_from_slice(&clrused.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v
}

/// Two 24bpp bottom-up rows of a 2x2 image, each padded to 8 bytes.
pub fn pixels_2x2_24() -> Vec<u8> {
    vec![
        1, 2, 3, 4, 5, 6, 0, 0, // row 0: BGR BGR + pad
        7, 8, 9, 10, 11, 12, 0, 0, // row 1
    ]
}

/// 2x2 24bpp bottom-up BMP, no palette. 70 bytes.
pub fn bmp_24bpp() -> Vec<u8> {
    let mut out = file_header(70, 54);
    out.extend_from_slice(&info_header(2, 2, 24, 0, 16, 0));
    out.extend_from_slice(&pixels_2x2_24());
    out
}

/// 4-entry RGBQUAD palette (B, G, R, reserved).
pub fn palette_rgbquad(entries: &[[u8; 4]]) -> Vec<u8> {
    entries.concat()
}

/// 2x2 8bpp BMP with a 4-entry palette (clrused=4). 78 bytes.
pub fn bmp_8bpp() -> Vec<u8> {
    let mut out = file_header(78, 70);
    out.extend_from_slice(&info_header(2, 2, 8, 0, 8, 4));
    out.extend_from_slice(&palette_rgbquad(&[[10, 20, 30, 0], [40, 50, 60, 0], [70, 80, 90, 0], [100, 110, 120, 0]]));
    // stride 4: two index bytes + two pad bytes per row.
    out.extend_from_slice(&[0, 1, 0, 0, 2, 3, 0, 0]);
    out
}

/// 4x2 1bpp BMP, clrused=0 (default 2 entries). 70 bytes.
pub fn bmp_1bpp() -> Vec<u8> {
    let mut out = file_header(70, 62);
    out.extend_from_slice(&info_header(4, 2, 1, 0, 8, 0));
    out.extend_from_slice(&palette_rgbquad(&[[0, 0, 0, 0], [255, 255, 255, 0]]));
    out.extend_from_slice(&[0b1010_0000, 0, 0, 0, 0b0101_0000, 0, 0, 0]);
    out
}

/// 2x2 24bpp top-down (negative height). 70 bytes.
pub fn bmp_topdown() -> Vec<u8> {
    let mut out = file_header(70, 54);
    out.extend_from_slice(&info_header(2, -2, 24, 0, 16, 0));
    out.extend_from_slice(&pixels_2x2_24());
    out
}

/// 2x2 8bpp RLE8: run(2, idx1), EOL, run(2, idx2), EOF. Palette 4 entries.
pub fn bmp_rle8() -> Vec<u8> {
    let mut out = file_header(78, 70);
    out.extend_from_slice(&info_header(2, 2, 8, 1, 8, 4));
    out.extend_from_slice(&palette_rgbquad(&[[10, 20, 30, 0], [40, 50, 60, 0], [70, 80, 90, 0], [100, 110, 120, 0]]));
    out.extend_from_slice(&[0x02, 0x01, 0x00, 0x00, 0x02, 0x02, 0x00, 0x01]);
    out
}

/// 2x2 16bpp BI_BITFIELDS with the 12-byte mask block after the 40-byte
/// INFO header (5-5-5 masks). 74 bytes.
pub fn bmp_bitfields16() -> Vec<u8> {
    let mut out = file_header(74, 66);
    out.extend_from_slice(&info_header(2, 2, 16, 3, 8, 0));
    out.extend_from_slice(&0xF800u32.to_le_bytes());
    out.extend_from_slice(&0x07E0u32.to_le_bytes());
    out.extend_from_slice(&0x001Fu32.to_le_bytes());
    // stride 4: two u16 pixels per row.
    out.extend_from_slice(&[0x1F, 0x00, 0xE0, 0x07, 0x00, 0xF8, 0xFF, 0xFF]);
    out
}

/// BITMAPV5HEADER (124 bytes) for a 2x2 32bpp image: RGBA masks, sRGB
/// color space, graphics intent, zero endpoints/gamma/profile.
pub fn v5_header(w: i32, h: i32) -> Vec<u8> {
    let mut v = info_header(w, h, 32, 3, 16, 0);
    v.truncate(40);
    v[0..4].copy_from_slice(&124u32.to_le_bytes());
    v.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // red
    v.extend_from_slice(&0x0000_FF00u32.to_le_bytes()); // green
    v.extend_from_slice(&0x0000_00FFu32.to_le_bytes()); // blue
    v.extend_from_slice(&0xFF00_0000u32.to_le_bytes()); // alpha
    v.extend_from_slice(&0x7352_4742u32.to_le_bytes()); // LCS_sRGB
    v.extend_from_slice(&[0u8; 36]); // CIEXYZTRIPLE endpoints
    v.extend_from_slice(&[0u8; 12]); // gamma RGB
    v.extend_from_slice(&2u32.to_le_bytes()); // intent: graphics
    v.extend_from_slice(&0u32.to_le_bytes()); // profile_data
    v.extend_from_slice(&0u32.to_le_bytes()); // profile_size
    v.extend_from_slice(&0u32.to_le_bytes()); // reserved
    v
}

/// 2x2 32bpp V5 BMP. 154 bytes.
pub fn bmp_v5() -> Vec<u8> {
    let mut out = file_header(154, 138);
    out.extend_from_slice(&v5_header(2, 2));
    out.extend_from_slice(&[
        1, 2, 3, 255, 4, 5, 6, 255, // row 0 BGRA
        7, 8, 9, 255, 10, 11, 12, 255, // row 1
    ]);
    out
}

/// BITMAPCOREHEADER (12 bytes): u16 dims, planes, bitcount.
pub fn core_header(w: u16, h: u16, bitcount: u16) -> Vec<u8> {
    let mut v = 12u32.to_le_bytes().to_vec();
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&bitcount.to_le_bytes());
    v
}

/// 2x2 1bpp CORE BMP with a 2-entry RGBTRIPLE palette. 40 bytes.
pub fn bmp_core() -> Vec<u8> {
    let mut out = file_header(40, 32);
    out.extend_from_slice(&core_header(2, 2, 1));
    out.extend_from_slice(&[0, 0, 0, 255, 255, 255]); // RGBTRIPLE x2
    out.extend_from_slice(&[0b1000_0000, 0, 0, 0, 0b0100_0000, 0, 0, 0]);
    out
}

/// OS22X short-form header (16 bytes) + 24bpp pixels. 46 bytes.
pub fn bmp_os22x() -> Vec<u8> {
    let mut out = file_header(46, 30);
    let mut h = 16u32.to_le_bytes().to_vec();
    h.extend_from_slice(&2i32.to_le_bytes());
    h.extend_from_slice(&2i32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(&pixels_2x2_24());
    out
}

/// 24bpp BMP with a 6-byte gap between header and pixel array. 76 bytes.
pub fn bmp_with_gap() -> Vec<u8> {
    let mut out = file_header(76, 60);
    out.extend_from_slice(&info_header(2, 2, 24, 0, 16, 0));
    out.extend_from_slice(b"GAPGAP");
    out.extend_from_slice(&pixels_2x2_24());
    out
}

/// 24bpp BMP whose bfSize (70) is smaller than the actual file (74):
/// 4 trailing bytes preserved verbatim.
pub fn bmp_with_trailing() -> Vec<u8> {
    let mut out = bmp_24bpp();
    out.extend_from_slice(b"JUNK");
    out
}

/// BMP with an unrecognized DIB header size (200): header verbatim,
/// pixels located via bfOffBits best-effort. 230 bytes.
pub fn bmp_unknown_dib() -> Vec<u8> {
    let mut out = file_header(230, 214);
    out.extend_from_slice(&200u32.to_le_bytes());
    out.extend_from_slice(std::iter::repeat_n(0xABu8, 196));
    out.extend_from_slice(&pixels_2x2_24());
    out
}

/// Headerless DIB (INFO header + pixels, no BITMAPFILEHEADER). 56 bytes.
pub fn bmp_headerless() -> Vec<u8> {
    let mut out = info_header(2, 2, 24, 0, 16, 0);
    out.extend_from_slice(&pixels_2x2_24());
    out
}

/// Embedded-PNG BMP (BI_PNG): payload opaque, preserved verbatim.
pub fn bmp_embedded_png() -> Vec<u8> {
    let payload = crate::png::fixture::valid_png();
    let size = 54 + payload.len() as u32;
    let mut out = file_header(size, 54);
    out.extend_from_slice(&info_header(2, 2, 0, 5, payload.len() as u32, 0));
    out.extend_from_slice(&payload);
    out
}
