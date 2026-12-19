//! Generated WebP container fixtures (test-private, like the other formats).
//! Bitstream payloads are opaque bytes — container tests never decode.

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

/// Opaque VP8L payload starting with the 0x2F signature.
pub fn vp8l_data() -> Vec<u8> {
    vec![0x2f, 0x01, 0x00, 0x00, 0x00, 0x88, 0x88, 0x08]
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
