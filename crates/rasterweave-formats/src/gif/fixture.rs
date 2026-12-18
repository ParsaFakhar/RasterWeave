//! Generated GIF fixtures for tests (TASK 3.10: generated fixtures only).
//! All fixtures are structurally well-formed unless a test deliberately
//! corrupts bytes. LZW payload bytes are opaque to F027 (F029 decodes);
//! the 1x1 stream is a real clear/pixel/EOI sequence for later reuse.

/// Logical screen descriptor: width/height u16 LE, packed, background
/// color index, pixel aspect ratio.
pub fn lsd(w: u16, h: u16, packed: u8, bg: u8, aspect: u8) -> Vec<u8> {
    let mut v = w.to_le_bytes().to_vec();
    v.extend_from_slice(&h.to_le_bytes());
    v.push(packed);
    v.push(bg);
    v.push(aspect);
    v
}

/// Color table bytes from RGB triples (GCT and LCT share the layout).
pub fn color_table(entries: &[[u8; 3]]) -> Vec<u8> {
    entries.concat()
}

/// Graphic control extension: disposal (0–7), user-input flag,
/// transparency flag, delay in hundredths, transparent index.
pub fn gce(disposal: u8, user_input: bool, transparency: bool, delay: u16, index: u8) -> Vec<u8> {
    let packed = (disposal << 2) | (u8::from(user_input) << 1) | u8::from(transparency);
    let mut v = vec![0x21, 0xF9, 0x04, packed];
    v.extend_from_slice(&delay.to_le_bytes());
    v.push(index);
    v.push(0x00);
    v
}

/// Image descriptor: separator 0x2C, left/top/width/height u16 LE, packed.
pub fn image_descriptor(left: u16, top: u16, w: u16, h: u16, packed: u8) -> Vec<u8> {
    let mut v = vec![0x2C];
    v.extend_from_slice(&left.to_le_bytes());
    v.extend_from_slice(&top.to_le_bytes());
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    v.push(packed);
    v
}

/// Sub-block chain: ≤255-byte length-prefixed blocks + 0x00 terminator.
pub fn sub_blocks(data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    for chunk in data.chunks(255) {
        v.push(chunk.len() as u8);
        v.extend_from_slice(chunk);
    }
    v.push(0x00);
    v
}

/// LZW minimum code size + sub-block chain.
pub fn image_data(min_code_size: u8, stream: &[u8]) -> Vec<u8> {
    let mut v = vec![min_code_size];
    v.extend_from_slice(&sub_blocks(stream));
    v
}

/// NETSCAPE2.0 looping application extension (`loops` 0 = forever).
pub fn netscape(loops: u16) -> Vec<u8> {
    let mut v = vec![0x21, 0xFF, 0x0B];
    v.extend_from_slice(b"NETSCAPE2.0");
    v.push(0x03);
    v.push(0x01);
    v.extend_from_slice(&loops.to_le_bytes());
    v.push(0x00);
    v
}

/// Comment extension with one sub-block per ≤255 bytes.
pub fn comment(text: &[u8]) -> Vec<u8> {
    let mut v = vec![0x21, 0xFE];
    v.extend_from_slice(&sub_blocks(text));
    v
}

/// Plain text extension: 12-byte grid header + text sub-blocks.
pub fn plain_text(grid: (u16, u16, u16, u16), cell: (u8, u8), fg: u8, bg: u8, text: &[u8]) -> Vec<u8> {
    let mut v = vec![0x21, 0x01, 0x0C];
    v.extend_from_slice(&grid.0.to_le_bytes());
    v.extend_from_slice(&grid.1.to_le_bytes());
    v.extend_from_slice(&grid.2.to_le_bytes());
    v.extend_from_slice(&grid.3.to_le_bytes());
    v.push(cell.0);
    v.push(cell.1);
    v.push(fg);
    v.push(bg);
    v.extend_from_slice(&sub_blocks(text));
    v
}

/// 1x1 GIF87a, 2-entry GCT, one image, valid clear/pixel/EOI LZW bytes.
pub fn gif87a_minimal() -> Vec<u8> {
    let mut out = b"GIF87a".to_vec();
    out.extend_from_slice(&lsd(1, 1, 0x80, 0, 0));
    out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 255, 255]]));
    out.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
    out.extend_from_slice(&image_data(2, &[0x44, 0x01]));
    out.push(0x3B);
    out
}

/// 2x2 GIF89a animation: NETSCAPE loop, two frames (second with a 2-entry
/// LCT + interlace flag), GCE delays/transparency, comment, trailer.
/// Both LZW streams are deliberately imperfect so tolerant-decode tests see
/// partial frames: frame 0 decodes four literal pixels then runs past the
/// expected count without an EOI; frame 1 decodes four pixels but its code
/// stream ends before an EOI can be read.
pub fn gif89a_animated() -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&lsd(2, 2, 0x81, 0, 0)); // GCT flag, size 1 -> 4 entries
    out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]]));
    out.extend_from_slice(&netscape(0));
    out.extend_from_slice(&gce(1, false, false, 10, 0));
    out.extend_from_slice(&image_descriptor(0, 0, 2, 2, 0x00));
    out.extend_from_slice(&image_data(2, &[0x44, 0x34, 0xFF, 0xFF]));
    out.extend_from_slice(&gce(2, false, true, 20, 3));
    out.extend_from_slice(&image_descriptor(0, 0, 2, 2, 0xC0)); // LCT + interlace, size 0
    out.extend_from_slice(&color_table(&[[10, 20, 30], [40, 50, 60]]));
    out.extend_from_slice(&image_data(2, &[0x44, 0x02]));
    out.extend_from_slice(&comment(b"hi"));
    out.push(0x3B);
    out
}

/// 87a with a plain-text extension before the trailer.
pub fn gif_plain_text() -> Vec<u8> {
    let mut out = b"GIF87a".to_vec();
    out.extend_from_slice(&lsd(8, 8, 0x80, 0, 0));
    out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 255, 255]]));
    out.extend_from_slice(&plain_text((0, 0, 8, 8), (1, 1), 1, 0, b"hello"));
    out.push(0x3B);
    out
}

/// Unknown extension label 0x77 with opaque sub-blocks.
pub fn gif_unknown_ext() -> Vec<u8> {
    let mut out = gif87a_minimal();
    out.pop(); // remove trailer
    out.extend_from_slice(&[0x21, 0x77, 0x02, 0xAB, 0xCD, 0x00]);
    out.push(0x3B);
    out
}

/// Minimal GIF with 4 trailing bytes after the trailer.
pub fn gif_trailing() -> Vec<u8> {
    let mut out = gif87a_minimal();
    out.extend_from_slice(b"JUNK");
    out
}

/// Minimal GIF without the trailer byte.
pub fn gif_no_trailer() -> Vec<u8> {
    let mut out = gif87a_minimal();
    out.pop();
    out
}

/// Bad version suffix ("GIF89b"): signature issue, walk continues.
pub fn gif_bad_magic() -> Vec<u8> {
    let mut out = gif87a_minimal();
    out[5] = b'b';
    out
}

/// GCE with a wrong block size (5 instead of 4): flagged, preserved.
pub fn gif_bad_gce_size() -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&lsd(1, 1, 0x80, 0, 0));
    out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 255, 255]]));
    out.extend_from_slice(&[0x21, 0xF9, 0x05, 0x04, 0x0A, 0x00, 0x00, 0xFF, 0x00]);
    out.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
    out.extend_from_slice(&image_data(2, &[0x44, 0x01]));
    out.push(0x3B);
    out
}

/// Image whose LZW min code size is 9 (invalid: must be 2..=8).
pub fn gif_bad_code_size() -> Vec<u8> {
    let mut out = b"GIF87a".to_vec();
    out.extend_from_slice(&lsd(1, 1, 0x80, 0, 0));
    out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 255, 255]]));
    out.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
    out.extend_from_slice(&image_data(9, &[0x44, 0x01]));
    out.push(0x3B);
    out
}

/// Long comment spanning three sub-blocks (255 + 255 + 10 bytes).
pub fn gif_long_comment() -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&lsd(1, 1, 0x80, 0, 0));
    out.extend_from_slice(&color_table(&[[0, 0, 0], [255, 255, 255]]));
    out.extend_from_slice(&comment(&[b'x'; 520]));
    out.push(0x3B);
    out
}
