//! Generated JPEG fixtures for tests (TASK 3.10: generated fixtures only).
//! Structurally well-formed unless a test deliberately corrupts bytes.
//! Entropy-coded payloads are opaque to F031 (no real Huffman coding needed
//! for structural round-trips); they deliberately contain FF00 stuffing and
//! RSTn markers so the scan walk is exercised. F036 adds decodable streams.

/// One length-prefixed marker segment: FF xx len_hi len_lo payload.
pub fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() + 2) as u16;
    let mut v = vec![0xFF, marker];
    v.extend_from_slice(&len.to_be_bytes());
    v.extend_from_slice(payload);
    v
}

/// APP0 JFIF: version 1.2, units 1 (dpi), 96x96 density, no thumbnail.
pub fn jfif_app0() -> Vec<u8> {
    let mut p = b"JFIF\0".to_vec();
    p.extend_from_slice(&[1, 2, 1]);
    p.extend_from_slice(&96u16.to_be_bytes());
    p.extend_from_slice(&96u16.to_be_bytes());
    p.extend_from_slice(&[0, 0]);
    segment(0xE0, &p)
}

/// APP0 JFXX extension: code 0x10 (JPEG thumbnail) + opaque thumbnail bytes.
pub fn jfxx_app0() -> Vec<u8> {
    let mut p = b"JFXX\0".to_vec();
    p.push(0x10);
    p.extend_from_slice(&[0xFF, 0xD8, 0xAA, 0xBB, 0xFF, 0xD9]);
    segment(0xE0, &p)
}

/// One 8-bit DQT table (id 0..3), 64 values.
pub fn dqt(id: u8, values: &[u8; 64]) -> Vec<u8> {
    let mut p = vec![id & 0x0F];
    p.extend_from_slice(values);
    segment(0xDB, &p)
}

/// SOF0 baseline: 8-bit precision, 3 components (2x2, 1x1, 1x1 sampling).
pub fn sof0(width: u16, height: u16) -> Vec<u8> {
    let mut p = vec![8];
    p.extend_from_slice(&height.to_be_bytes());
    p.extend_from_slice(&width.to_be_bytes());
    p.push(3);
    p.extend_from_slice(&[1, 0x22, 0]);
    p.extend_from_slice(&[2, 0x11, 1]);
    p.extend_from_slice(&[3, 0x11, 1]);
    segment(0xC0, &p)
}

/// SOF2 progressive with the same component layout.
pub fn sof2(width: u16, height: u16) -> Vec<u8> {
    let mut s = sof0(width, height);
    s[1] = 0xC2;
    s
}

/// One DHT table: class (0 DC / 1 AC), id, 16 length counts, symbols.
pub fn dht(class: u8, id: u8, counts: &[u8; 16], symbols: &[u8]) -> Vec<u8> {
    let mut p = vec![(class << 4) | (id & 0x0F)];
    p.extend_from_slice(counts);
    p.extend_from_slice(symbols);
    segment(0xC4, &p)
}

/// Minimal DC table: one code of length 2, symbol 0.
pub fn dht_dc() -> Vec<u8> {
    let mut counts = [0u8; 16];
    counts[1] = 1; // one code of length 2
    dht(0, 0, &counts, &[0])
}

/// Minimal AC table: one code of length 2, symbol 0x00 (EOB).
pub fn dht_ac() -> Vec<u8> {
    let mut counts = [0u8; 16];
    counts[1] = 1;
    dht(1, 0, &counts, &[0x00])
}

/// SOS for 3 components: selectors 1/2/3, DC/AC table 0, Ss/Se/Ah/Al params.
pub fn sos3(ss: u8, se: u8, ah: u8, al: u8) -> Vec<u8> {
    let mut p = vec![3];
    p.extend_from_slice(&[1, 0x00]);
    p.extend_from_slice(&[2, 0x00]);
    p.extend_from_slice(&[3, 0x00]);
    p.extend_from_slice(&[ss, se, (ah << 4) | al]);
    segment(0xDA, &p)
}

/// Opaque scan payload with FF00 stuffing and one RST0 marker.
pub fn scan_bytes() -> Vec<u8> {
    vec![0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0x00, 0x78]
}

/// DRI: restart interval 4 MCUs.
pub fn dri() -> Vec<u8> {
    segment(0xDD, &4u16.to_be_bytes())
}

/// DNL: 64 lines.
pub fn dnl() -> Vec<u8> {
    segment(0xDC, &64u16.to_be_bytes())
}

/// DAC: one arithmetic conditioning table (DC class 0, value 1).
pub fn dac() -> Vec<u8> {
    segment(0xCC, &[0x00, 0x01])
}

/// DHP (hierarchical frame) with the SOF component layout.
pub fn dhp() -> Vec<u8> {
    let mut s = sof0(8, 8);
    s[1] = 0xDE;
    s
}

/// EXP: expand reference component, horizontal 1 / vertical 1.
pub fn exp() -> Vec<u8> {
    segment(0xDF, &[0x11])
}

/// APP1 Exif with opaque TIFF payload.
pub fn exif_app1() -> Vec<u8> {
    let mut p = b"Exif\0\0".to_vec();
    p.extend_from_slice(b"II\x2A\0\x08\0\0\0"); // opaque TIFF header bytes
    segment(0xE1, &p)
}

/// One APP2 ICC_PROFILE chunk (number, total, opaque profile bytes).
pub fn icc_app2(number: u8, total: u8, data: &[u8]) -> Vec<u8> {
    let mut p = b"ICC_PROFILE\0".to_vec();
    p.extend_from_slice(&[number, total]);
    p.extend_from_slice(data);
    segment(0xE2, &p)
}

/// APP14 Adobe: version 101, flags 0, color transform 1 (YCbCr).
pub fn adobe_app14() -> Vec<u8> {
    let mut p = b"Adobe".to_vec();
    p.extend_from_slice(&101u16.to_be_bytes());
    p.extend_from_slice(&0u16.to_be_bytes());
    p.extend_from_slice(&0u16.to_be_bytes());
    p.push(1);
    segment(0xEE, &p)
}

/// APP13 Photoshop 3.0 with opaque 8BIM bytes.
pub fn photoshop_app13() -> Vec<u8> {
    let mut p = b"Photoshop 3.0\0".to_vec();
    p.extend_from_slice(b"8BIM\x04\x04\0\0\0\0");
    segment(0xED, &p)
}

/// COM comment.
pub fn com(text: &[u8]) -> Vec<u8> {
    segment(0xFE, text)
}

/// Minimal baseline JPEG: SOI, JFIF, DQT, SOF0 8x8, DHT DC+AC, SOS, scan, EOI.
pub fn jpeg_baseline() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&jfif_app0());
    out.extend_from_slice(&dqt(0, &[16; 64]));
    out.extend_from_slice(&sof0(8, 8));
    out.extend_from_slice(&dht_dc());
    out.extend_from_slice(&dht_ac());
    out.extend_from_slice(&sos3(0, 63, 0, 0));
    out.extend_from_slice(&scan_bytes());
    out.push(0xFF);
    out.push(0xD9);
    out
}

/// Progressive JPEG: SOF2 + two SOS scans (spectral selection 0-0 then 1-63).
pub fn jpeg_progressive() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&jfif_app0());
    out.extend_from_slice(&dqt(0, &[16; 64]));
    out.extend_from_slice(&sof2(8, 8));
    out.extend_from_slice(&dht_dc());
    out.extend_from_slice(&sos3(0, 0, 0, 0));
    out.extend_from_slice(&[0x11, 0x22, 0xFF, 0x00, 0x33]);
    out.extend_from_slice(&dht_ac());
    out.extend_from_slice(&sos3(1, 63, 0, 0));
    out.extend_from_slice(&[0x44, 0xFF, 0xD1, 0x55]);
    out.push(0xFF);
    out.push(0xD9);
    out
}

/// Baseline + EXIF APP1 + two ICC APP2 chunks + Adobe APP14 + COM.
pub fn jpeg_metadata() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&jfif_app0());
    out.extend_from_slice(&exif_app1());
    out.extend_from_slice(&icc_app2(1, 2, &[0xAA; 8]));
    out.extend_from_slice(&icc_app2(2, 2, &[0xBB; 8]));
    out.extend_from_slice(&adobe_app14());
    out.extend_from_slice(&photoshop_app13());
    out.extend_from_slice(&com(b"hello"));
    out.extend_from_slice(&dqt(0, &[16; 64]));
    out.extend_from_slice(&sof0(8, 8));
    out.extend_from_slice(&dht_dc());
    out.extend_from_slice(&sos3(0, 63, 0, 0));
    out.extend_from_slice(&scan_bytes());
    out.push(0xFF);
    out.push(0xD9);
    out
}

/// Unknown marker 0xC8 (reserved) with a length-prefixed payload.
pub fn jpeg_unknown_marker() -> Vec<u8> {
    let mut out = jpeg_baseline();
    out.pop(); // EOI
    out.pop();
    out.extend_from_slice(&segment(0xC8, &[1, 2, 3]));
    out.push(0xFF);
    out.push(0xD9);
    out
}

/// Baseline + 4 trailing bytes after EOI.
pub fn jpeg_trailing() -> Vec<u8> {
    let mut out = jpeg_baseline();
    out.extend_from_slice(b"JUNK");
    out
}

/// Baseline without the EOI marker.
pub fn jpeg_no_eoi() -> Vec<u8> {
    let mut out = jpeg_baseline();
    out.pop();
    out.pop();
    out
}

/// DRI + RST-bearing scan + DNL after the scan.
pub fn jpeg_restart_dnl() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&jfif_app0());
    out.extend_from_slice(&dqt(0, &[16; 64]));
    out.extend_from_slice(&sof0(8, 8));
    out.extend_from_slice(&dri());
    out.extend_from_slice(&dht_dc());
    out.extend_from_slice(&sos3(0, 63, 0, 0));
    out.extend_from_slice(&scan_bytes());
    out.extend_from_slice(&dnl());
    out.push(0xFF);
    out.push(0xD9);
    out
}

/// Hierarchical DHP + EXP + arithmetic DAC (structural only).
pub fn jpeg_hierarchical() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&dhp());
    out.extend_from_slice(&exp());
    out.extend_from_slice(&dac());
    out.push(0xFF);
    out.push(0xD9);
    out
}
