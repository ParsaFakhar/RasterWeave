//! Shared checksum helpers (inventory C20): CRC-32 (IEEE 802.3, reflected,
//! poly 0xEDB88320 — PNG chunk CRC, RFC 1952) and Adler-32 (RFC 1950 zlib).
//!
//! Scalar-first and deterministic (D012/C33); table built at compile time.
//! Speed optimizations (slicing-by-8, SIMD) are deferred until measurement
//! justifies them — these run on chunk-sized inputs, not per pixel.

/// Compile-time CRC-32 lookup table.
const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

/// CRC-32 (IEEE). PNG chunks: `crc32(type_bytes ++ data_bytes)`.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        let idx = ((c ^ u32::from(b)) & 0xFF) as usize; // provably < 256
        let entry = CRC_TABLE.get(idx).copied().unwrap_or(0);
        c = entry ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

/// Incremental CRC-32 for streamed/chunked inputs (F085).
#[derive(Debug, Clone)]
pub struct Crc32 {
    state: u32,
}

impl Default for Crc32 {
    fn default() -> Self {
        Self { state: 0xFFFF_FFFF }
    }
}

impl Crc32 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, bytes: &[u8]) {
        let mut c = self.state;
        for &b in bytes {
            let idx = ((c ^ u32::from(b)) & 0xFF) as usize;
            let entry = CRC_TABLE.get(idx).copied().unwrap_or(0);
            c = entry ^ (c >> 8);
        }
        self.state = c;
    }

    pub fn finish(&self) -> u32 {
        self.state ^ 0xFFFF_FFFF
    }
}

/// Adler-32 (RFC 1950), used by zlib streams (PNG IDAT, zTXt, iCCP…).
pub fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &x in bytes {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_known_vectors() {
        // Standard check value for CRC-32/ISO-HDLC.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        // PNG IEND chunk: type only, zero data.
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn incremental_matches_oneshot() {
        let data = b"the quick brown fox jumps over the lazy dog";
        let mut inc = Crc32::new();
        inc.update(&data[..10]);
        inc.update(&data[10..]);
        assert_eq!(inc.finish(), crc32(data));
        // Splitting PNG type+data across updates matches the chunk CRC.
        let mut chunk = Crc32::new();
        chunk.update(b"IHDR");
        chunk.update(&[0u8; 13]);
        assert_eq!(chunk.finish(), crc32(b"IHDR\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00"));
    }

    #[test]
    fn adler32_known_vectors() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"abc"), 0x024D_0127);
    }
}
