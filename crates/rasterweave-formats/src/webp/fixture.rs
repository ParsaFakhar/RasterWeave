//! Generated WebP container fixtures (test-private, like the other formats).
//! VP8 bitstream payloads stay opaque; VP8L fixtures are real-enough
//! LSB-first bitstreams (F044) built with `BitWriter` — container tests
//! never decode pixels, but the VP8L walker reads their full structure.

/// One RIFF chunk: FourCC + u32 LE size + payload + zero pad when odd.
pub fn chunk(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(fourcc);
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        v.push(0);
    }
    v
}

/// Wrap chunk bytes in a RIFF/WEBP header with the correct declared size.
pub fn riff(body: &[u8]) -> Vec<u8> {
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    v.extend_from_slice(b"WEBP");
    v.extend_from_slice(body);
    v
}

/// VP8X payload: flags byte + 3 reserved bytes + canvas w-1/h-1 (uint24 LE).
pub fn vp8x(flags: u8, width: u32, height: u32) -> Vec<u8> {
    let mut v = vec![flags, 0, 0, 0];
    v.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    v.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    v
}

/// ANIM payload: BGRA background + u16 LE loop count.
pub fn anim(bgra: u32, loops: u16) -> Vec<u8> {
    let mut v = bgra.to_le_bytes().to_vec();
    v.extend_from_slice(&loops.to_le_bytes());
    v
}

/// ANMF payload: 16-byte frame header + padded frame-data chunks.
pub fn anmf(x2: u32, y2: u32, w: u32, h: u32, duration: u32, flags: u8, frame_data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&x2.to_le_bytes()[..3]);
    v.extend_from_slice(&y2.to_le_bytes()[..3]);
    v.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
    v.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
    v.extend_from_slice(&duration.to_le_bytes()[..3]);
    v.push(flags);
    v.extend_from_slice(frame_data);
    v
}

/// Opaque VP8 keyframe-ish payload (container tests never decode it).
pub fn vp8_data() -> Vec<u8> {
    vec![0x50, 0x01, 0x00, 0x9d, 0x01, 0x2a, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00]
}

/// LSB-first bit writer for VP8L fixtures (spec S15 §1). `finish`
/// zero-pads the final partial byte.
pub struct BitWriter {
    bytes: Vec<u8>,
    nbits: u64,
}

impl BitWriter {
    pub fn new() -> Self {
        Self { bytes: Vec::new(), nbits: 0 }
    }

    pub fn push(&mut self, val: u64, n: u32) {
        for i in 0..n {
            if self.nbits % 8 == 0 {
                self.bytes.push(0);
            }
            let idx = (self.nbits / 8) as usize;
            self.bytes[idx] |= (((val >> i) & 1) as u8) << (self.nbits % 8);
            self.nbits += 1;
        }
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// VP8L image header: 0x2F signature, 14-bit dims minus one, alpha hint,
/// 3-bit version.
pub fn write_header(bw: &mut BitWriter, w1: u64, h1: u64, alpha: u64, version: u64) {
    bw.push(0x2F, 8);
    bw.push(w1, 14);
    bw.push(h1, 14);
    bw.push(alpha, 1);
    bw.push(version, 3);
}

/// Simple prefix code with one 1-bit symbol (0 or 1): zero bits per
/// decoded symbol, so nested images need no LZ77 data bits.
fn single_code(bw: &mut BitWriter, sym: u64) {
    bw.push(1, 1); // simple
    bw.push(0, 1); // one symbol
    bw.push(0, 1); // first symbol coded in 1 bit
    bw.push(sym, 1);
}

/// Simple prefix code with two 8-bit symbols (1 bit per symbol; the
/// smaller symbol gets code 0).
fn two_symbol_code(bw: &mut BitWriter, s0: u64, s1: u64) {
    bw.push(1, 1); // simple
    bw.push(1, 1); // two symbols
    bw.push(1, 1); // first symbol coded in 8 bits
    bw.push(s0, 8);
    bw.push(s1, 8);
}

/// Five single-symbol codes (green/red/blue/alpha/distance all symbol 0).
fn single_group(bw: &mut BitWriter) {
    for _ in 0..5 {
        single_code(bw, 0);
    }
}

/// Minimal valid VP8L stream: 2x1 image, no transforms/cache/meta, five
/// single-symbol codes, zero-bit LZ77 data, one padding bit (8 bytes).
pub fn vp8l_data() -> Vec<u8> {
    let mut bw = BitWriter::new();
    write_header(&mut bw, 1, 0, 0, 0);
    bw.push(0, 1); // end of transforms
    bw.push(0, 1); // no color cache
    bw.push(0, 1); // no meta prefix
    single_group(&mut bw);
    bw.finish()
}

/// 4x4 VP8L with subtract-green + color-indexing(4) + predictor(size_bits
/// 2) transforms; nested sub-images use single-symbol codes. After
/// color-indexing the width bundles to 1, so the predictor image is 1x1.
pub fn vp8l_transforms() -> Vec<u8> {
    let mut bw = BitWriter::new();
    write_header(&mut bw, 3, 3, 0, 0);
    bw.push(1, 1); bw.push(2, 2); // subtract-green
    bw.push(1, 1); bw.push(3, 2); // color-indexing
    bw.push(3, 8); // color_table_size - 1 = 3 -> 4 colors
    bw.push(0, 1); // palette image: no cache
    single_group(&mut bw); // 4x1 palette, zero data bits
    bw.push(1, 1); bw.push(0, 2); // predictor
    bw.push(0, 3); // size_bits raw 0 -> 2
    bw.push(0, 1); // predictor image: no cache
    single_group(&mut bw); // 1x1, zero data bits
    bw.push(0, 1); // end of transforms
    bw.push(0, 1); // no color cache
    bw.push(0, 1); // no meta prefix
    single_group(&mut bw);
    bw.push(0xAA, 8); bw.push(0xBB, 8); // opaque LZ77 tail
    bw.finish()
}

/// 2x1 VP8L whose green code is a NORMAL code-length tree (two symbols,
/// max_symbol = 2); the two literal pixels are coded as bits 0 then 1.
pub fn vp8l_normal() -> Vec<u8> {
    let mut bw = BitWriter::new();
    write_header(&mut bw, 1, 0, 0, 0);
    bw.push(0, 1); // end of transforms
    bw.push(0, 1); // no color cache
    bw.push(0, 1); // no meta prefix
    bw.push(0, 1); // normal code
    bw.push(0, 4); // num_code_lengths = 4
    // kCodeLengthCodeOrder[0..4] = 17, 18, 0, 1 -> lengths 0, 0, 1, 1
    bw.push(0, 3); bw.push(0, 3); bw.push(1, 3); bw.push(1, 3);
    bw.push(1, 1); // max_symbol present
    bw.push(0, 3); // length_nbits = 2
    bw.push(0, 2); // max_symbol = 2
    bw.push(0, 1); // code-length symbol 0 -> length 1 for symbol 0
    bw.push(1, 1); // code-length symbol 1 -> length 1 for symbol 1
    single_code(&mut bw, 0); // red
    single_code(&mut bw, 0); // blue
    single_code(&mut bw, 0); // alpha
    single_code(&mut bw, 0); // distance
    bw.push(0, 1); bw.push(1, 1); // two literal pixels (green 0, green 1)
    bw.push(0xCC, 8); // opaque tail
    bw.finish()
}

/// 2x1 VP8L with meta prefix coding: the 1x1 entropy image codes green 1,
/// so there are two prefix-code groups.
pub fn vp8l_meta2() -> Vec<u8> {
    let mut bw = BitWriter::new();
    write_header(&mut bw, 1, 0, 0, 0);
    bw.push(0, 1); // end of transforms
    bw.push(0, 1); // no color cache
    bw.push(1, 1); // meta prefix present
    bw.push(0, 3); // prefix_bits raw 0 -> 2
    bw.push(0, 1); // entropy image: no cache
    two_symbol_code(&mut bw, 0, 1); // green
    single_code(&mut bw, 0); // red
    single_code(&mut bw, 0); // blue
    single_code(&mut bw, 0); // alpha
    single_code(&mut bw, 0); // distance
    bw.push(1, 1); // the entropy pixel: green = 1 -> meta value 1
    single_group(&mut bw); // group 0
    single_group(&mut bw); // group 1
    bw.push(0xDD, 8); // opaque tail
    bw.finish()
}

/// 2x1 VP8L with a color cache (cache_bits 4 -> green alphabet 296).
pub fn vp8l_cache() -> Vec<u8> {
    let mut bw = BitWriter::new();
    write_header(&mut bw, 1, 0, 0, 0);
    bw.push(0, 1); // end of transforms
    bw.push(1, 1); bw.push(4, 4); // color cache, bits 4
    bw.push(0, 1); // no meta prefix
    single_group(&mut bw);
    bw.push(0xEE, 8); // opaque tail
    bw.finish()
}

/// Simple lossy file: RIFF/WEBP + one 'VP8 ' chunk.
pub fn simple_lossy() -> Vec<u8> {
    riff(&chunk(b"VP8 ", &vp8_data()))
}

/// Simple lossless file: RIFF/WEBP + one 'VP8L' chunk.
pub fn simple_lossless() -> Vec<u8> {
    riff(&chunk(b"VP8L", &vp8l_data()))
}

/// Extended still: VP8X (alpha+exif) + ALPH + VP8 + EXIF.
pub fn extended_still() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(chunk(b"VP8X", &vp8x(0b0001_1000, 2, 2))); // L (alpha) + E (exif)
    body.extend(chunk(b"ALPH", &[0x00, 0x11, 0x22, 0x33, 0x44])); // odd size → pad
    body.extend(chunk(b"VP8 ", &vp8_data()));
    body.extend(chunk(b"EXIF", b"II*\x00fake-exif"));
    riff(&body)
}

/// Animated: VP8X (animation) + ANIM + two ANMF frames with sub-chunks.
pub fn animated() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(chunk(b"VP8X", &vp8x(0b0000_0010, 4, 4))); // A (animation)
    body.extend(chunk(b"ANIM", &anim(0xFF00_0000, 0)));
    let f1 = {
        let mut fd = Vec::new();
        fd.extend(chunk(b"ALPH", &[0x00, 0xAA, 0xBB]));
        fd.extend(chunk(b"VP8L", &vp8l_data()));
        fd
    };
    body.extend(chunk(b"ANMF", &anmf(0, 0, 4, 4, 100, 0b0000_0001, &f1)));
    let f2 = chunk(b"VP8 ", &vp8_data());
    body.extend(chunk(b"ANMF", &anmf(1, 1, 2, 2, 80, 0b0000_0010, &f2)));
    riff(&body)
}

/// Unknown chunk + trailing bytes after the declared RIFF body.
pub fn with_unknown_and_trailing() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(chunk(b"VP8L", &vp8l_data()));
    body.extend(chunk(b"JUNK", &[1, 2, 3])); // odd → pad
    let mut v = riff(&body);
    v.extend_from_slice(b"trailing-garbage");
    v
}
