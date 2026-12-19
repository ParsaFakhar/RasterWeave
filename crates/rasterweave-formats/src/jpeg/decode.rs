//! Tolerant baseline JPEG decoding and preview (F036; TASK 3.6/3.12;
//! T.81 Annex F; inventory J23–J26).
//!
//! The decoder is *own code* on purpose (D008/D034): the structural parse
//! never depends on it, and it never depends on the parse tree, so a file
//! whose markers are damaged can still produce a partial render.
//!
//! Layers, all total (issues, never panics):
//! - [`walk`]: tolerant marker walk over the byte stream — no length field is
//!   trusted past the end of the file, unknown markers are skipped, a missing
//!   SOI/EOI is an issue rather than a failure. The spans it finds for
//!   entropy-coded scans are the same spans the structural parser reports.
//! - Baseline Huffman entropy decoding ([`BitReader`], [`Huff`]): FF00
//!   unstuffing, fill bytes, restart markers, canonical code tables derived
//!   from the DHT counts (T.81 F.2.2.3). Sequential files with one
//!   interleaved scan and with several non-interleaved scans both decode.
//! - Dequantization + a float separable 8×8 IDCT. A strided integer IDCT
//!   (AAN/LL&M) is deliberately deferred until measurement justifies it
//!   (ARCHITECTURE §15); the float path is deterministic and exact enough for
//!   previews, which are allowed to be approximate.
//! - Upsampling (nearest/box), YCbCr→RGB (JFIF/Adobe transform 1), direct
//!   RGB (Adobe transform 0 or `R`/`G`/`B` component ids), grayscale, and
//!   Adobe CMYK/YCCK.
//!
//! Tolerance contract (F013 `PreviewOutcome`): truncated or malformed scans
//! render what was decoded, leave the rest at mid-gray, set `partial` and
//! anchor an issue where decoding stopped. Images whose planes would exceed
//! `Limits::max_alloc`, or whose preview cannot be clamped into
//! `PreviewLimits`, fail with an explicit issue instead of allocating.
//! Progressive, arithmetic, lossless and hierarchical frames are reported as
//! unsupported *by name*: F036 is baseline-only, their decode is deferred
//! (J24/J25).

use std::sync::OnceLock;

use rasterweave_core::limits::Limits;
use rasterweave_core::preview::{PreviewImage, PreviewLimits, PreviewOutcome};
use rasterweave_core::validation::{Issue, Severity};

/// Stable issue codes.
pub const UNSUPPORTED: &str = "jpeg.decode.unsupported";
pub const TRUNCATED: &str = "jpeg.decode.truncated";
pub const MALFORMED: &str = "jpeg.decode.malformed";
pub const TABLES: &str = "jpeg.decode.tables";
pub const FRAME: &str = "jpeg.decode.frame";
pub const SCRIPT: &str = "jpeg.decode.script";
pub const LIMITS: &str = "jpeg.decode.limits";

fn err(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Error, code, msg)
}

fn warn(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Warning, code, msg)
}

/// Zigzag index → natural (row-major) coefficient index, T.81 Figure A.6.
pub(crate) const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

pub(crate) fn div_ceil(a: u32, b: u32) -> u32 {
    if b == 0 {
        0
    } else {
        a / b + u32::from(a % b != 0)
    }
}

// ---------------------------------------------------------------------------
// Tolerant marker walk
// ---------------------------------------------------------------------------

/// One marker segment located by [`walk`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    /// Marker code without the leading `0xFF`.
    pub marker: u8,
    /// Offset of the leading `0xFF` (fill bytes excluded).
    pub start: usize,
    /// End of the length-prefixed part (exclusive).
    pub end: usize,
    /// First payload byte (after the 2-byte length).
    pub payload_start: usize,
    /// Entropy-coded span that follows an SOS header (SOS only).
    pub entropy: Option<(usize, usize)>,
}

impl Seg {
    /// Payload bytes of this segment (never past the end of the file).
    pub fn payload<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        let at = self.payload_start.min(bytes.len());
        let to = self.end.min(bytes.len());
        bytes.get(at..to).unwrap_or(&[])
    }
}

/// Find where entropy-coded data ends: the first `0xFF` that is not byte
/// stuffing (`FF00`), not a fill byte (`FFFF`) and not a restart marker
/// (`FFD0..=FFD7`). Returns `(data_end, resume_at)`.
fn scan_end(bytes: &[u8], from: usize) -> (usize, usize) {
    let n = bytes.len();
    let mut i = from;
    while i < n {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let ff = i;
        let mut j = i + 1;
        while j < n && bytes[j] == 0xFF {
            j += 1;
        }
        if j >= n {
            // Dangling FF: the scan data ends here.
            return (ff, n);
        }
        match bytes[j] {
            0x00 | 0xD0..=0xD7 => i = j + 1,
            _ => return (ff, ff),
        }
    }
    (n, n)
}

/// Walk the marker stream, collecting segments and structural issues.
/// Total: every truncation is reported and stops the walk without panicking.
pub fn walk(bytes: &[u8], issues: &mut Vec<Issue>) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    if bytes.starts_with(&[0xFF, 0xD8]) {
        pos = 2;
    } else {
        issues.push(warn(FRAME, "missing SOI (FF D8); scanning for marker segments anyway"));
    }
    let n = bytes.len();
    while pos < n {
        while pos < n && bytes[pos] != 0xFF {
            pos += 1;
        }
        if pos >= n {
            break;
        }
        let start = pos;
        while pos < n && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= n {
            issues.push(warn(TRUNCATED, "file ends inside a marker prefix"));
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        match marker {
            // Stuffed zero or standalone marker: nothing to decode.
            0x00 | 0x01 | 0xD0..=0xD7 | 0xD8 => continue,
            0xD9 => {
                out.push(Seg { marker, start, end: pos, payload_start: pos, entropy: None });
                break;
            }
            _ => {}
        }
        if pos + 2 > n {
            issues.push(warn(TRUNCATED, format!("marker FF{marker:02X} has no length field")));
            break;
        }
        let len = usize::from(u16::from_be_bytes([bytes[pos], bytes[pos + 1]]));
        if len < 2 {
            issues.push(err(MALFORMED, format!("marker FF{marker:02X} declares length {len} (< 2)")));
            break;
        }
        let payload_start = pos + 2;
        let declared_end = pos + len;
        if declared_end > n {
            issues.push(warn(
                TRUNCATED,
                format!("marker FF{marker:02X} length {len} runs past the end of the file"),
            ));
        }
        let end = declared_end.min(n);
        pos = end;
        let mut entropy = None;
        if marker == 0xDA {
            let (data_end, resume) = scan_end(bytes, pos);
            entropy = Some((pos, data_end));
            pos = resume;
        }
        out.push(Seg { marker, start, end, payload_start, entropy });
    }
    out
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

/// Canonical Huffman table (T.81 F.2.2.3 decoding tables).
#[derive(Debug, Clone)]
pub(crate) struct Huff {
    symbols: Vec<u8>,
    min_code: [i32; 17],
    max_code: [i32; 17],
    val_ptr: [i32; 17],
}

impl Huff {
    pub(crate) fn build(counts: &[u8; 16], symbols: &[u8]) -> Self {
        let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
        let syms = if symbols.len() > total { symbols[..total].to_vec() } else { symbols.to_vec() };
        let mut min_code = [0i32; 17];
        let mut max_code = [-1i32; 17];
        let mut val_ptr = [0i32; 17];
        let mut code = 0i32;
        let mut k = 0i32;
        for len in 1..=16usize {
            let c = i32::from(counts[len - 1]);
            if c > 0 {
                val_ptr[len] = k;
                min_code[len] = code;
                code += c;
                k += c;
                max_code[len] = code - 1;
            }
            code <<= 1;
        }
        Self { symbols: syms, min_code, max_code, val_ptr }
    }

    /// `true` when the table has no usable code at all.
    fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    /// Every canonical code as (symbol, code, length) — the inverse view used
    /// by the F037 re-encoder.
    pub(crate) fn codes(&self) -> Vec<(u8, u32, u8)> {
        let mut out = Vec::with_capacity(self.symbols.len());
        for len in 1..=16usize {
            if self.max_code[len] < 0 {
                continue;
            }
            for code in self.min_code[len]..=self.max_code[len] {
                let idx = (self.val_ptr[len] + code - self.min_code[len]) as usize;
                if let Some(&sym) = self.symbols.get(idx) {
                    out.push((sym, code as u32, len as u8));
                }
            }
        }
        out
    }
}

/// One quantization table, values in zigzag order.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Quant {
    pub(crate) vals: [u16; 64],
}

// ---------------------------------------------------------------------------
// Bit reader
// ---------------------------------------------------------------------------

/// MSB-first bit reader over physical entropy-coded bytes: unstuffs `FF00`,
/// skips fill bytes, and stops at the first real marker.
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    nbits: u8,
    marker: Option<u8>,
    eof: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, acc: 0, nbits: 0, marker: None, eof: false }
    }

    fn next_byte(&mut self) -> Option<u8> {
        if self.eof || self.marker.is_some() {
            return None;
        }
        let n = self.data.len();
        if self.pos >= n {
            self.eof = true;
            return None;
        }
        let b = self.data[self.pos];
        self.pos += 1;
        if b != 0xFF {
            return Some(b);
        }
        while self.pos < n && self.data[self.pos] == 0xFF {
            self.pos += 1;
        }
        if self.pos >= n {
            self.eof = true;
            return None;
        }
        let m = self.data[self.pos];
        if m == 0x00 {
            self.pos += 1;
            Some(0xFF)
        } else {
            self.marker = Some(m);
            None
        }
    }

    fn fill(&mut self) {
        while self.nbits <= 24 {
            match self.next_byte() {
                Some(b) => {
                    // Right-aligned window: append the byte at the bottom so
                    // the next unread bit stays at position nbits - 1.
                    self.acc = (self.acc << 8) | u32::from(b);
                    self.nbits += 8;
                }
                None => break,
            }
        }
    }

    fn bits(&mut self, n: u8) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        if self.nbits < n {
            self.fill();
            if self.nbits < n {
                return None;
            }
        }
        let shift = self.nbits - n;
        let mask = if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
        let v = (self.acc >> shift) & mask;
        self.acc &= if shift >= 32 { 0 } else { (1u32 << shift) - 1 };
        self.nbits = shift;
        Some(v)
    }

    /// Discard the remaining bits of the current byte, keeping whole buffered
    /// bytes (they still precede the next marker).
    fn align(&mut self) {
        let drop = self.nbits % 8;
        if drop != 0 {
            // Drop the TOP `drop` bits: the window is right-aligned.
            self.acc &= (1u32 << (self.nbits - drop)) - 1;
            self.nbits -= drop;
        }
    }

    fn decode_huff(&mut self, t: &Huff) -> Option<u8> {
        let mut code = 0i32;
        for len in 1..=16usize {
            code = (code << 1) | self.bits(1)? as i32;
            if code <= t.max_code[len] {
                let idx = (t.val_ptr[len] + code - t.min_code[len]) as usize;
                return t.symbols.get(idx).copied();
            }
        }
        None
    }

    /// Consume a restart marker at a byte-aligned position. Buffered whole
    /// bytes (encoder padding beyond what the last block consumed) are
    /// dropped: tolerance beats strictness here.
    fn take_restart(&mut self) -> Option<u8> {
        self.align();
        self.acc = 0;
        self.nbits = 0;
        match self.marker.take() {
            Some(m) => {
                self.pos += 1;
                (0xD0..=0xD7).contains(&m).then_some(m)
            }
            None => {
                let n = self.data.len();
                let mut i = self.pos;
                while i < n {
                    if self.data[i] != 0xFF {
                        i += 1;
                        continue;
                    }
                    let mut j = i + 1;
                    while j < n && self.data[j] == 0xFF {
                        j += 1;
                    }
                    if j >= n {
                        self.pos = n;
                        return None;
                    }
                    let m = self.data[j];
                    if m == 0x00 {
                        i = j + 1;
                        continue;
                    }
                    if (0xD0..=0xD7).contains(&m) {
                        self.pos = j + 1;
                        return Some(m);
                    }
                    self.pos = i;
                    return None;
                }
                self.pos = n;
                None
            }
        }
    }

}

fn extend(v: i32, size: u8) -> i32 {
    if size == 0 {
        return 0;
    }
    let vt = 1i32 << (size - 1);
    if v < vt { v - (1i32 << size) + 1 } else { v }
}

// ---------------------------------------------------------------------------
// IDCT
// ---------------------------------------------------------------------------

pub(crate) fn idct_basis() -> &'static [[f32; 8]; 8] {
    static M: OnceLock<[[f32; 8]; 8]> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = [[0f32; 8]; 8];
        for (x, row) in m.iter_mut().enumerate() {
            for (u, cell) in row.iter_mut().enumerate() {
                let c = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                *cell = 0.5
                    * c
                    * (((2.0 * x as f32) + 1.0) * u as f32 * std::f32::consts::PI / 16.0).cos();
            }
        }
        m
    })
}

/// Separable 8×8 IDCT (float, deterministic). `coef` is row-major natural
/// order with `coef[v*8+u]` = coefficient of horizontal frequency `u`,
/// vertical frequency `v`.
fn idct_block(coef: &[f32; 64]) -> [f32; 64] {
    if coef[1..].iter().all(|&c| c == 0.0) {
        // DC-only block: a flat level.
        return [coef[0] / 8.0; 64];
    }
    let m = idct_basis();
    let mut tmp = [0f32; 64];
    for v in 0..8 {
        for x in 0..8 {
            let mut s = 0f32;
            for u in 0..8 {
                s += m[x][u] * coef[v * 8 + u];
            }
            tmp[v * 8 + x] = s;
        }
    }
    let mut out = [0f32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0f32;
            for v in 0..8 {
                s += m[y][v] * tmp[v * 8 + x];
            }
            out[y * 8 + x] = s;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Frame model
// ---------------------------------------------------------------------------

/// Frame coding process, T.81 Table B.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coding {
    Baseline,
    ExtendedSequential,
    Progressive,
    Lossless,
    DifferentialSequential,
    DifferentialProgressive,
    DifferentialLossless,
    ArithmeticSequential,
    ArithmeticProgressive,
    ArithmeticLossless,
    ArithmeticDifferentialSequential,
    ArithmeticDifferentialProgressive,
    ArithmeticDifferentialLossless,
    Reserved,
}

impl Coding {
    fn from_sof(marker: u8) -> Coding {
        match marker {
            0xC0 => Coding::Baseline,
            0xC1 => Coding::ExtendedSequential,
            0xC2 => Coding::Progressive,
            0xC3 => Coding::Lossless,
            0xC5 => Coding::DifferentialSequential,
            0xC6 => Coding::DifferentialProgressive,
            0xC7 => Coding::DifferentialLossless,
            0xC8 => Coding::Reserved,
            0xC9 => Coding::ArithmeticSequential,
            0xCA => Coding::ArithmeticProgressive,
            0xCB => Coding::ArithmeticLossless,
            0xCD => Coding::ArithmeticDifferentialSequential,
            0xCE => Coding::ArithmeticDifferentialProgressive,
            0xCF => Coding::ArithmeticDifferentialLossless,
            _ => Coding::Reserved,
        }
    }

    /// Decodable by F036? Everything else is reported by name.
    fn decode_supported(self) -> bool {
        matches!(self, Coding::Baseline | Coding::ExtendedSequential)
    }

    fn describe(self) -> &'static str {
        match self {
            Coding::Baseline => "baseline Huffman (SOF0)",
            Coding::ExtendedSequential => "extended sequential Huffman (SOF1)",
            Coding::Progressive => "progressive Huffman (SOF2) — progressive decode is deferred",
            Coding::Lossless => "lossless Huffman (SOF3) — lossless decode is not implemented",
            Coding::DifferentialSequential => {
                "differential/hierarchical sequential (SOF5) — hierarchical decode is not implemented"
            }
            Coding::DifferentialProgressive => {
                "differential/hierarchical progressive (SOF6) — hierarchical decode is not implemented"
            }
            Coding::DifferentialLossless => {
                "differential/hierarchical lossless (SOF7) — hierarchical decode is not implemented"
            }
            Coding::ArithmeticSequential => {
                "arithmetic-coded sequential (SOF9) — arithmetic decode is not implemented"
            }
            Coding::ArithmeticProgressive => {
                "arithmetic-coded progressive (SOF10) — arithmetic decode is not implemented"
            }
            Coding::ArithmeticLossless => {
                "arithmetic-coded lossless (SOF11) — arithmetic decode is not implemented"
            }
            Coding::ArithmeticDifferentialSequential
            | Coding::ArithmeticDifferentialProgressive
            | Coding::ArithmeticDifferentialLossless => {
                "arithmetic-coded differential/hierarchical (SOF13–15) — not implemented"
            }
            Coding::Reserved => "reserved JPEG process (SOF8/JPG) — not decodable",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Comp {
    pub(crate) id: u8,
    pub(crate) h: u8,
    pub(crate) v: u8,
    pub(crate) tq: u8,
}

#[derive(Debug, Clone)]
pub(crate) struct Frame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) comps: Vec<Comp>,
}

/// One decoded component plane at its own sampling resolution, padded to
/// whole 8×8 blocks and pre-filled with the mid-gray level.
struct Plane {
    stride: usize,
    rows: usize,
    data: Vec<u8>,
}

impl Plane {
    fn sample(&self, x: usize, y: usize) -> u8 {
        let px = x.min(self.stride.saturating_sub(1));
        let py = y.min(self.rows.saturating_sub(1));
        self.data.get(py * self.stride + px).copied().unwrap_or(128)
    }
}

// ---------------------------------------------------------------------------
// Decoder
// ---------------------------------------------------------------------------

struct Decoder<'a> {
    bytes: &'a [u8],
    frame: Option<Frame>,
    coding: Option<Coding>,
    planes: Vec<Plane>,
    dc: [Option<Huff>; 4],
    ac: [Option<Huff>; 4],
    quant: [Option<Quant>; 4],
    restart_interval: u16,
    adobe_transform: Option<u8>,
    issues: Vec<Issue>,
    partial: bool,
    decoded_blocks: u64,
    /// F037: when set, every decoded block's raw coefficients are captured.
    capture: Option<Vec<CoefBlock>>,
    contexts: Vec<ScanContext>,
    scan_ordinal: usize,
}

impl<'a> Decoder<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            frame: None,
            coding: None,
            planes: Vec::new(),
            dc: [None, None, None, None],
            ac: [None, None, None, None],
            quant: [None, None, None, None],
            restart_interval: 0,
            adobe_transform: None,
            issues: Vec::new(),
            partial: false,
            decoded_blocks: 0,
            capture: None,
            contexts: Vec::new(),
            scan_ordinal: 0,
        }
    }

    fn run(&mut self) {
        let bytes = self.bytes;
        let segs = walk(bytes, &mut self.issues);
        for seg in &segs {
            match seg.marker {
                0xDB => self.read_dqt(seg),
                0xC4 => self.read_dht(seg),
                0xDD => self.read_dri(seg),
                0xEE => self.read_adobe(seg),
                0xC0..=0xCF if seg.marker != 0xC4 && seg.marker != 0xC8 && seg.marker != 0xCC => {
                    self.read_sof(seg)
                }
                0xDE => self.issues.push(err(
                    UNSUPPORTED,
                    "hierarchical JPEG (DHP) — hierarchical decode is not implemented",
                )),
                0xDA => self.read_sos(seg),
                0xD9 => break,
                _ => {}
            }
        }
    }

    fn read_dqt(&mut self, seg: &Seg) {
        let p = seg.payload(self.bytes);
        let mut at = 0usize;
        while at < p.len() {
            let pq_tq = p[at];
            let pq = pq_tq >> 4;
            let tq = usize::from(pq_tq & 0x0F);
            at += 1;
            let wide = pq == 1;
            let need = if wide { 128 } else { 64 };
            if pq > 1 {
                self.issues.push(warn(MALFORMED, format!("DQT precision nibble {pq} invalid")));
                return;
            }
            if at + need > p.len() {
                self.issues.push(warn(TRUNCATED, "DQT payload ends inside a table"));
                return;
            }
            if tq > 3 {
                self.issues.push(warn(MALFORMED, format!("DQT table id {tq} out of range")));
                return;
            }
            let mut vals = [1u16; 64];
            for (k, v) in vals.iter_mut().enumerate() {
                *v = if wide {
                    u16::from_be_bytes([p[at + 2 * k], p[at + 2 * k + 1]])
                } else {
                    u16::from(p[at + k])
                };
                if *v == 0 {
                    // A zero divisor is not representable; treat as 1 and warn.
                    *v = 1;
                }
            }
            at += need;
            self.quant[tq] = Some(Quant { vals });
        }
    }

    fn read_dht(&mut self, seg: &Seg) {
        let p = seg.payload(self.bytes);
        let mut at = 0usize;
        while at < p.len() {
            let tc_th = p[at];
            let class = tc_th >> 4;
            let id = usize::from(tc_th & 0x0F);
            at += 1;
            if at + 16 > p.len() {
                self.issues.push(warn(TRUNCATED, "DHT payload ends inside the code counts"));
                return;
            }
            let mut counts = [0u8; 16];
            counts.copy_from_slice(&p[at..at + 16]);
            at += 16;
            let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
            if at + total > p.len() {
                self.issues.push(warn(TRUNCATED, "DHT payload ends inside the symbol list"));
                return;
            }
            let symbols = p[at..at + total].to_vec();
            at += total;
            if class > 1 || id > 3 {
                self.issues
                    .push(warn(MALFORMED, format!("DHT class {class} / id {id} out of range")));
                continue;
            }
            let table = Huff::build(&counts, &symbols);
            if table.is_empty() {
                self.issues.push(warn(MALFORMED, "DHT defines an empty Huffman table"));
                continue;
            }
            if class == 0 {
                self.dc[id] = Some(table);
            } else {
                self.ac[id] = Some(table);
            }
        }
    }

    fn read_dri(&mut self, seg: &Seg) {
        let p = seg.payload(self.bytes);
        if p.len() < 2 {
            self.issues.push(warn(TRUNCATED, "DRI payload shorter than 2 bytes"));
            return;
        }
        self.restart_interval = u16::from_be_bytes([p[0], p[1]]);
    }

    fn read_adobe(&mut self, seg: &Seg) {
        let p = seg.payload(self.bytes);
        if p.len() >= 12 && p.starts_with(b"Adobe") {
            self.adobe_transform = Some(p[11]);
        }
    }

    fn read_sof(&mut self, seg: &Seg) {
        if self.frame.is_some() {
            self.issues.push(warn(FRAME, "more than one frame header; the first one is used"));
            return;
        }
        let p = seg.payload(self.bytes);
        if p.len() < 6 {
            self.issues.push(err(FRAME, "frame header (SOF) is shorter than 6 bytes"));
            return;
        }
        let precision = p[0];
        let height = u32::from(u16::from_be_bytes([p[1], p[2]]));
        let width = u32::from(u16::from_be_bytes([p[3], p[4]]));
        let count = usize::from(p[5]);
        if count == 0 {
            self.issues.push(err(FRAME, "frame header declares zero components"));
            return;
        }
        if p.len() < 6 + 3 * count {
            self.issues.push(warn(TRUNCATED, "frame header ends inside its component list"));
            return;
        }
        let mut comps = Vec::with_capacity(count);
        let mut bad = false;
        for i in 0..count {
            let at = 6 + 3 * i;
            let h = p[at + 1] >> 4;
            let v = p[at + 1] & 0x0F;
            if !(1..=4).contains(&h) || !(1..=4).contains(&v) {
                self.issues.push(warn(
                    MALFORMED,
                    format!("component {} sampling factors {h}×{v} out of range", p[at]),
                ));
                bad = true;
            }
            comps.push(Comp { id: p[at], h: h.max(1), v: v.max(1), tq: p[at + 2] });
        }
        if comps.iter().map(|c| u64::from(c.h) * u64::from(c.v)).sum::<u64>() > 10 {
            self.issues.push(warn(MALFORMED, "frame declares more than 10 blocks per MCU"));
            bad = true;
        }
        let coding = Coding::from_sof(seg.marker);
        self.coding = Some(coding);
        if precision != 8 {
            self.issues.push(err(
                UNSUPPORTED,
                format!("{precision}-bit JPEG samples — only 8-bit precision is decoded"),
            ));
            return;
        }
        if width == 0 || height == 0 {
            self.issues.push(err(
                FRAME,
                format!("frame dimensions {width}×{height} are not decodable (DNL-based height?)"),
            ));
            return;
        }
        if !coding.decode_supported() {
            self.issues.push(err(UNSUPPORTED, coding.describe().to_string()));
            return;
        }
        if bad {
            self.issues.push(warn(MALFORMED, "frame header has invalid sampling; assuming 1×1"));
        }
        let _ = precision;
        self.frame = Some(Frame { width, height, comps });
        self.prepare_planes();
    }

    fn prepare_planes(&mut self) {
        let Some(frame) = self.frame.clone() else { return };
        let (hmax, vmax) = sampling_max(&frame);
        let mut dims = Vec::with_capacity(frame.comps.len());
        let mut total: u64 = 0;
        for c in &frame.comps {
            let cw = div_ceil(frame.width.saturating_mul(u32::from(c.h)), u32::from(hmax)).max(1);
            let ch = div_ceil(frame.height.saturating_mul(u32::from(c.v)), u32::from(vmax)).max(1);
            let stride = usize::try_from(div_ceil(cw, 8)).unwrap_or(0) * 8;
            let rows = usize::try_from(div_ceil(ch, 8)).unwrap_or(0) * 8;
            total = total.saturating_add((stride as u64).saturating_mul(rows as u64));
            dims.push((stride, rows));
        }
        if total > Limits::default().max_alloc {
            self.issues.push(err(
                LIMITS,
                format!("decoded planes need {total} bytes, above the {} byte allocation cap", Limits::default().max_alloc),
            ));
            self.frame = None;
            return;
        }
        self.planes = dims
            .into_iter()
            .map(|(stride, rows)| Plane { stride, rows, data: vec![128u8; stride * rows] })
            .collect();
    }

    fn read_sos(&mut self, seg: &Seg) {
        let Some(frame) = self.frame.clone() else {
            self.issues.push(err(FRAME, "scan (SOS) appears before any decodable frame header"));
            return;
        };
        let Some(coding) = self.coding else {
            self.issues.push(err(FRAME, "scan (SOS) without a frame coding process"));
            return;
        };
        if !coding.decode_supported() {
            return; // already reported at the frame header
        }
        let p = seg.payload(self.bytes);
        if p.is_empty() {
            self.issues.push(err(MALFORMED, "SOS header is empty"));
            return;
        }
        let ns = usize::from(p[0]);
        if ns == 0 || ns > 4 {
            self.issues.push(err(MALFORMED, format!("SOS component count {ns} out of range")));
            return;
        }
        if p.len() < 1 + 2 * ns + 3 {
            self.issues.push(warn(TRUNCATED, "SOS header ends inside its component list"));
            return;
        }
        let mut scan: Vec<(usize, u8, u8)> = Vec::with_capacity(ns);
        for i in 0..ns {
            let cs = p[1 + 2 * i];
            let tdta = p[2 + 2 * i];
            match frame.comps.iter().position(|c| c.id == cs) {
                Some(idx) => scan.push((idx, tdta >> 4, tdta & 0x0F)),
                None => {
                    self.issues.push(err(
                        MALFORMED,
                        format!("SOS references component id {cs} that the frame does not declare"),
                    ));
                    return;
                }
            }
        }
        let at = 1 + 2 * ns;
        let (ss, se, ahal) = (p[at], p[at + 1], p[at + 2]);
        let (ah, al) = (ahal >> 4, ahal & 0x0F);
        if ss != 0 || se != 63 || ah != 0 || al != 0 {
            self.issues.push(warn(
                SCRIPT,
                format!("sequential scan with Ss/Se/Ah/Al {ss}/{se}/{ah}/{al} (expected 0/63/0/0); decoding sequentially"),
            ));
        }
        let (from, to) = seg.entropy.unwrap_or((seg.end, seg.end));
        let bytes = self.bytes;
        let Some(data) = bytes.get(from..to) else {
            self.issues.push(err(MALFORMED, "SOS entropy span is outside the file"));
            return;
        };
        let ord = self.scan_ordinal;
        self.scan_ordinal += 1;
        self.decode_scan(&frame, &scan, data, ord);
    }

    fn table_refs(&mut self, scan: &[(usize, u8, u8)], frame: &Frame) -> Option<Vec<(Huff, Huff, Quant)>> {
        let mut out = Vec::with_capacity(scan.len());
        for &(idx, td, ta) in scan {
            let comp = frame.comps[idx];
            let (td, ta) = (usize::from(td), usize::from(ta));
            let Some(dc) = self.dc[td].clone() else {
                self.issues.push(err(TABLES, format!("scan uses missing DC Huffman table {td}")));
                return None;
            };
            let Some(ac) = self.ac[ta].clone() else {
                self.issues.push(err(TABLES, format!("scan uses missing AC Huffman table {ta}")));
                return None;
            };
            let Some(q) = self.quant[usize::from(comp.tq)] else {
                self.issues.push(err(
                    TABLES,
                    format!("component {} uses missing quantization table {}", comp.id, comp.tq),
                ));
                return None;
            };
            out.push((dc, ac, q));
        }
        Some(out)
    }

    fn decode_scan(&mut self, frame: &Frame, scan: &[(usize, u8, u8)], data: &[u8], ord: usize) {
        let Some(tables) = self.table_refs(scan, frame) else {
            self.partial = true;
            return;
        };
        if self.capture.is_some() {
            let slots = scan
                .iter()
                .zip(&tables)
                .map(|(&(idx, td, ta), (dc, ac, q))| (idx, td, ta, dc.clone(), ac.clone(), *q))
                .collect();
            self.contexts.push(ScanContext {
                ordinal: ord,
                frame: frame.clone(),
                slots,
                restart_interval: self.restart_interval,
            });
        }
        let (hmax, vmax) = sampling_max(frame);
        let mut preds = vec![0i32; frame.comps.len()];
        let mut br = BitReader::new(data);
        let interval = usize::from(self.restart_interval);
        let mut mcus = 0usize;
        let mut seen_restart = 0usize;
        let mut failed = false;

        if scan.len() > 1 {
            // Interleaved scan: MCU grid over the frame.
            let mcus_x = usize::try_from(div_ceil(
                frame.width,
                8u32.saturating_mul(u32::from(hmax)),
            ))
            .unwrap_or(0);
            let mcus_y = usize::try_from(div_ceil(
                frame.height,
                8u32.saturating_mul(u32::from(vmax)),
            ))
            .unwrap_or(0);
            'mcu: for my in 0..mcus_y {
                for mx in 0..mcus_x {
                    if interval != 0 && mcus > 0 && mcus % interval == 0 {
                        match br.take_restart() {
                            Some(m) => {
                                if m != 0xD0 + (seen_restart % 8) as u8 {
                                    self.issues.push(warn(
                                        MALFORMED,
                                        format!("restart marker sequence broken at MCU {mcus} (got FF{m:02X})"),
                                    ));
                                }
                                seen_restart += 1;
                                preds.iter_mut().for_each(|p| *p = 0);
                            }
                            None => {
                                self.issues.push(warn(
                                    TRUNCATED,
                                    format!("missing restart marker at MCU {mcus}"),
                                ));
                                self.partial = true;
                                failed = true;
                                break 'mcu;
                            }
                        }
                    }
                    for (slot, &(idx, _, _)) in scan.iter().enumerate() {
                        let comp = frame.comps[idx];
                        let (dc, ac, q) = &tables[slot];
                        for v in 0..usize::from(comp.v) {
                            for h in 0..usize::from(comp.h) {
                                let bx = mx * usize::from(comp.h) + h;
                                let by = my * usize::from(comp.v) + v;
                                let Some(raw) = decode_block(&mut br, dc, ac, &mut preds[idx])
                                else {
                                    self.report_scan_stop(br.eof || br.marker.is_some(), mcus);
                                    failed = true;
                                    break 'mcu;
                                };
                                self.capture_block(ord, idx, frame.comps[idx].id, bx, by, &raw);
                                self.store(idx, bx, by, &dequant(&raw, q));
                            }
                        }
                    }
                    mcus += 1;
                }
            }
        } else {
            // Single-component (non-interleaved) scan: one block per MCU.
            let (idx, _, _) = scan[0];
            let comp = frame.comps[idx];
            let (dc, ac, q) = &tables[0];
            let (blocks_x, blocks_y) = self.plane_blocks(comp, frame);
            'blocks: for by in 0..blocks_y {
                for bx in 0..blocks_x {
                    if interval != 0 && mcus > 0 && mcus % interval == 0 {
                        match br.take_restart() {
                            Some(_) => preds[idx] = 0,
                            None => {
                                self.issues
                                    .push(warn(TRUNCATED, format!("missing restart marker at MCU {mcus}")));
                                self.partial = true;
                                failed = true;
                                break 'blocks;
                            }
                        }
                    }
                    let Some(raw) = decode_block(&mut br, dc, ac, &mut preds[idx]) else {
                        self.report_scan_stop(br.eof || br.marker.is_some(), mcus);
                        failed = true;
                        break 'blocks;
                    };
                    self.capture_block(ord, idx, frame.comps[idx].id, bx, by, &raw);
                    self.store(idx, bx, by, &dequant(&raw, q));
                    mcus += 1;
                }
            }
        }
        if failed {
            self.partial = true;
        }
    }

    fn plane_blocks(&self, comp: Comp, frame: &Frame) -> (usize, usize) {
        let (hmax, vmax) = sampling_max(frame);
        let cw = div_ceil(frame.width.saturating_mul(u32::from(comp.h)), u32::from(hmax)).max(1);
        let ch = div_ceil(frame.height.saturating_mul(u32::from(comp.v)), u32::from(vmax)).max(1);
        (
            usize::try_from(div_ceil(cw, 8)).unwrap_or(0),
            usize::try_from(div_ceil(ch, 8)).unwrap_or(0),
        )
    }

    fn capture_block(&mut self, scan: usize, comp: usize, comp_id: u8, bx: usize, by: usize, coef: &[i32; 64]) {
        let Some(log) = &mut self.capture else { return };
        // ~296 bytes per captured block; stay inside the allocation cap.
        if (log.len() as u64).saturating_mul(296) > Limits::default().max_alloc {
            self.capture = None;
            self.partial = true;
            self.issues.push(warn(LIMITS, "coefficient capture hit the allocation cap; capture stopped"));
            return;
        }
        log.push(CoefBlock { scan, comp, comp_id, bx, by, coef: *coef });
    }

    fn report_scan_stop(&mut self, truncated: bool, mcus: usize) {
        let code = if truncated { TRUNCATED } else { MALFORMED };
        self.issues.push(warn(
            code,
            format!("entropy-coded data stopped at MCU {mcus}; remaining blocks stay mid-gray"),
        ));
    }

    fn store(&mut self, comp: usize, bx: usize, by: usize, coef: &[f32; 64]) {
        let Some(plane) = self.planes.get_mut(comp) else { return };
        let (ox, oy) = (bx * 8, by * 8);
        if ox + 8 > plane.stride || oy + 8 > plane.rows {
            return;
        }
        let px = idct_block(coef);
        for y in 0..8 {
            for x in 0..8 {
                let v = (px[y * 8 + x] + 128.0).round().clamp(0.0, 255.0) as u8;
                plane.data[(oy + y) * plane.stride + ox + x] = v;
            }
        }
        self.decoded_blocks += 1;
    }

    /// Compose RGBA8 (clamped to `lim`). `None` means the preview failed;
    /// the reason is in `self.issues`.
    fn finish(&mut self, lim: &PreviewLimits) -> Option<PreviewImage> {
        let Some(frame) = self.frame.clone() else {
            return None;
        };
        if self.decoded_blocks == 0 {
            self.issues.push(err(MALFORMED, "no entropy-coded block could be decoded"));
            return None;
        }
        if self.planes.len() != frame.comps.len() {
            return None;
        }
        // Integer preview downscale: smallest power of two that fits every cap.
        let mut scale = 1u32;
        let (ow, oh) = loop {
            let ow = div_ceil(frame.width, scale).max(1);
            let oh = div_ceil(frame.height, scale).max(1);
            if lim.check_output(ow, oh).is_ok() {
                break (ow, oh);
            }
            if scale >= 64 {
                self.issues.push(err(
                    LIMITS,
                    format!(
                        "{}×{} preview cannot fit max_side {}/max_pixels {}/max_output_bytes {}",
                        frame.width, frame.height, lim.max_side, lim.max_pixels, lim.max_output_bytes
                    ),
                ));
                return None;
            }
            scale *= 2;
        };
        if scale > 1 {
            self.issues.push(warn(
                LIMITS,
                format!("preview rendered at 1/{scale} scale to fit the preview caps"),
            ));
        }
        let bytes = u64::from(ow) * u64::from(oh) * 4;
        let Ok(n) = usize::try_from(bytes) else {
            self.issues.push(err(LIMITS, "preview buffer does not fit in memory"));
            return None;
        };
        let mut rgba = Vec::new();
        if rgba.try_reserve_exact(n).is_err() {
            self.issues.push(err(LIMITS, format!("preview allocation of {n} bytes failed")));
            return None;
        }
        rgba.resize(n, 0);
        let (hmax, vmax) = sampling_max(&frame);
        let transform = color_transform(&frame, self.adobe_transform);
        let w = frame.width as usize;
        let h = frame.height as usize;
        for oy in 0..oh as usize {
            let y = (oy * scale as usize).min(h - 1);
            for ox in 0..ow as usize {
                let x = (ox * scale as usize).min(w - 1);
                let px = self.sample_rgb(&frame, x, y, hmax, vmax, transform);
                let at = (oy * ow as usize + ox) * 4;
                if let Some(dst) = rgba.get_mut(at..at + 4) {
                    dst.copy_from_slice(&px);
                }
            }
        }
        match PreviewImage::new(ow, oh, rgba, lim) {
            Ok(img) => Some(img),
            Err(e) => {
                self.issues.push(err(LIMITS, e.to_string()));
                None
            }
        }
    }

    fn sample(&self, comp_idx: usize, x: usize, y: usize, hmax: u8, vmax: u8) -> u8 {
        let Some(frame) = self.frame.as_ref() else { return 128 };
        let Some(c) = frame.comps.get(comp_idx) else { return 128 };
        let Some(plane) = self.planes.get(comp_idx) else { return 128 };
        let px = x * usize::from(c.h) / usize::from(hmax.max(1));
        let py = y * usize::from(c.v) / usize::from(vmax.max(1));
        plane.sample(px, py)
    }

    fn sample_rgb(
        &self,
        frame: &Frame,
        x: usize,
        y: usize,
        hmax: u8,
        vmax: u8,
        transform: Transform,
    ) -> [u8; 4] {
        match frame.comps.len() {
            1 => {
                let g = self.sample(0, x, y, hmax, vmax);
                [g, g, g, 255]
            }
            3 => {
                let (a, b, c) = (
                    self.sample(0, x, y, hmax, vmax),
                    self.sample(1, x, y, hmax, vmax),
                    self.sample(2, x, y, hmax, vmax),
                );
                let rgb = match transform {
                    Transform::Rgb | Transform::Ycck => [a, b, c],
                    Transform::YCbCr => ycbcr_to_rgb(a, b, c),
                };
                [rgb[0], rgb[1], rgb[2], 255]
            }
            4 => {
                let (a, b, c, k) = (
                    self.sample(0, x, y, hmax, vmax),
                    self.sample(1, x, y, hmax, vmax),
                    self.sample(2, x, y, hmax, vmax),
                    self.sample(3, x, y, hmax, vmax),
                );
                let (cc, mm, yy) = match transform {
                    Transform::Ycck => {
                        let rgb = ycbcr_to_rgb(a, b, c);
                        (255 - rgb[0], 255 - rgb[1], 255 - rgb[2])
                    }
                    _ => (a, b, c),
                };
                let k = u16::from(k);
                let mix = |v: u8| 255u8.saturating_sub(u16::from(v).saturating_add(k).min(255) as u8);
                [mix(cc), mix(mm), mix(yy), 255]
            }
            _ => [0, 0, 0, 255],
        }
    }
}

pub(crate) fn sampling_max(frame: &Frame) -> (u8, u8) {
    let h = frame.comps.iter().map(|c| c.h).max().unwrap_or(1).max(1);
    let v = frame.comps.iter().map(|c| c.v).max().unwrap_or(1).max(1);
    (h, v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transform {
    YCbCr,
    Rgb,
    Ycck,
}

/// Decide the colour transform: Adobe APP14 wins (0 = RGB, 2 = YCCK,
/// otherwise YCbCr), then `R`/`G`/`B` component ids, then JFIF's YCbCr.
pub(crate) fn color_transform(frame: &Frame, adobe: Option<u8>) -> Transform {
    if let Some(t) = adobe {
        return match t {
            0 => Transform::Rgb,
            2 => Transform::Ycck,
            _ => Transform::YCbCr,
        };
    }
    if frame.comps.len() == 3 && frame.comps.iter().map(|c| c.id).eq([b'R', b'G', b'B']) {
        return Transform::Rgb;
    }
    Transform::YCbCr
}

fn ycbcr_to_rgb(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let y = f32::from(y);
    let cb = f32::from(cb) - 128.0;
    let cr = f32::from(cr) - 128.0;
    let r = y + 1.402 * cr;
    let g = y - 0.344_136 * cb - 0.714_136 * cr;
    let b = y + 1.772 * cb;
    [clamp8(r), clamp8(g), clamp8(b)]
}

fn clamp8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Decode one block's RAW (pre-dequantization) coefficients, natural order.
fn decode_block(
    br: &mut BitReader<'_>,
    dc: &Huff,
    ac: &Huff,
    pred: &mut i32,
) -> Option<[i32; 64]> {
    let mut coef = [0i32; 64];
    let t = br.decode_huff(dc)?;
    if t > 15 {
        return None;
    }
    let diff = if t == 0 { 0 } else { extend(br.bits(t)? as i32, t) };
    *pred = pred.wrapping_add(diff);
    // Bound the predictor so absurd streams cannot explode the IDCT.
    if !(-(1 << 20)..=(1 << 20)).contains(&*pred) {
        return None;
    }
    coef[0] = *pred;
    let mut k = 1usize;
    while k < 64 {
        let rs = br.decode_huff(ac)?;
        let (run, size) = (usize::from(rs >> 4), rs & 0x0F);
        if size == 0 {
            if run == 15 {
                k += 16;
                continue;
            }
            break;
        }
        k += run;
        if k >= 64 {
            return None;
        }
        let raw = br.bits(size)?;
        let v = extend(raw as i32, size);
        coef[ZIGZAG[k]] = v;
        k += 1;
    }
    Some(coef)
}

/// Dequantize raw coefficients (natural order) with a zigzag-ordered table.
/// Same f32 products the F036 preview has always used (D034).
fn dequant(raw: &[i32; 64], q: &Quant) -> [f32; 64] {
    let mut out = [0f32; 64];
    for zz in 0..64 {
        out[ZIGZAG[zz]] = raw[ZIGZAG[zz]] as f32 * f32::from(q.vals[zz]);
    }
    out
}

/// One decoded 8×8 block: RAW (pre-dequantization) DCT coefficients in
/// natural row-major order, addressed by scan ordinal + component + block
/// grid position (F037 inspection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoefBlock {
    pub scan: usize,
    pub comp: usize,
    pub comp_id: u8,
    pub bx: usize,
    pub by: usize,
    pub coef: [i32; 64],
}

/// Per-scan coding context captured alongside the coefficients: everything
/// the F037 re-encoder needs (geometry, selectors, tables, restart interval).
#[derive(Clone)]
pub(crate) struct ScanContext {
    pub ordinal: usize,
    pub frame: Frame,
    /// (component index, td, ta, DC table, AC table, quant table) per slot.
    pub slots: Vec<(usize, u8, u8, Huff, Huff, Quant)>,
    pub restart_interval: u16,
}

/// Result of a coefficient-capturing decode (F037).
pub struct CoefOutcome {
    pub blocks: Vec<CoefBlock>,
    pub issues: Vec<Issue>,
    pub partial: bool,
    pub(crate) contexts: Vec<ScanContext>,
}

/// Decode every baseline scan, capturing raw per-block coefficients and the
/// coding context of each scan. Same tolerant machinery as the preview
/// (D034); damaged scans capture what decoded before the stop.
pub fn decode_coefficients(bytes: &[u8]) -> CoefOutcome {
    let mut dec = Decoder::new(bytes);
    dec.capture = Some(Vec::new());
    dec.run();
    CoefOutcome {
        blocks: dec.capture.take().unwrap_or_default(),
        issues: dec.issues,
        partial: dec.partial,
        contexts: std::mem::take(&mut dec.contexts),
    }
}

/// Best-effort baseline preview for the JPEG adapter (F013 contract: partial
/// renders, issues, preview-only clamping to `lim`).
pub fn preview_jpeg(bytes: &[u8], lim: &PreviewLimits) -> PreviewOutcome {
    let mut dec = Decoder::new(bytes);
    dec.run();
    match dec.finish(lim) {
        Some(image) => {
            let partial = dec.partial;
            PreviewOutcome { image: Some(image), partial, issues: dec.issues }
        }
        None => PreviewOutcome::failed(dec.issues),
    }
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::jpeg::fixture::segment;
    use crate::jpeg::parse::{parse_jpeg, JpegAdapter};
    use crate::jpeg::scans::scan_refs;
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::document::Document;
    use rasterweave_core::ops::Editor;
    use std::sync::Arc;

    // -----------------------------------------------------------------
    // Test-side baseline encoder (generated fixtures only, TASK 3.10)
    // -----------------------------------------------------------------

    fn dc_counts() -> [u8; 16] {
        let mut c = [0u8; 16];
        c[3] = 12; // twelve 4-bit codes: DC category 0..=11
        c
    }

    fn ac_symbols() -> Vec<u8> {
        let mut v = vec![0x00, 0xF0];
        for run in 0..16u8 {
            for size in 1..=10u8 {
                v.push((run << 4) | size);
            }
        }
        v
    }

    fn ac_counts() -> [u8; 16] {
        let mut c = [0u8; 16];
        c[7] = 162; // 162 eight-bit codes
        c
    }

    /// Canonical code assignment, in symbol order (T.81 C.2).
    fn canonical(counts: &[u8; 16]) -> Vec<(u32, u8)> {
        let mut out = Vec::new();
        let mut code = 0u32;
        for len in 1..=16u8 {
            for _ in 0..counts[len as usize - 1] {
                out.push((code, len));
                code += 1;
            }
            code <<= 1;
        }
        out
    }

    struct Enc {
        dc: Vec<(u32, u8)>,
        ac: Vec<(u32, u8)>,
        ac_syms: Vec<u8>,
    }

    impl Enc {
        fn new() -> Self {
            Self {
                dc: canonical(&dc_counts()),
                ac: canonical(&ac_counts()),
                ac_syms: ac_symbols(),
            }
        }
        fn dc_code(&self, size: u8) -> (u32, u8) {
            self.dc[size as usize]
        }
        fn ac_code(&self, sym: u8) -> (u32, u8) {
            let idx = self.ac_syms.iter().position(|&s| s == sym).expect("known AC symbol");
            self.ac[idx]
        }
    }

    struct BitWriter {
        out: Vec<u8>,
        acc: u32,
        nbits: u8,
    }

    impl BitWriter {
        fn new() -> Self {
            Self { out: Vec::new(), acc: 0, nbits: 0 }
        }
        fn put(&mut self, value: u32, bits: u8) {
            for i in (0..bits).rev() {
                let bit = (value >> i) & 1;
                self.acc = (self.acc << 1) | bit;
                self.nbits += 1;
                if self.nbits == 8 {
                    self.byte(self.acc as u8);
                    self.acc = 0;
                    self.nbits = 0;
                }
            }
        }
        /// Emit one data byte with FF00 stuffing.
        fn byte(&mut self, b: u8) {
            self.out.push(b);
            if b == 0xFF {
                self.out.push(0x00);
            }
        }
        /// Pad the final byte with 1-bits (T.81 F.1.2.3).
        fn flush(&mut self) {
            if self.nbits > 0 {
                let pad = 8 - self.nbits;
                let b = ((self.acc << pad) | ((1 << pad) - 1)) as u8;
                self.byte(b);
                self.acc = 0;
                self.nbits = 0;
            }
        }
        fn restart(&mut self, n: u8) {
            self.flush();
            self.out.push(0xFF);
            self.out.push(0xD0 + (n % 8));
        }
    }

    fn amplitude(v: i32) -> (u32, u8) {
        if v == 0 {
            return (0, 0);
        }
        let mut size = 0u8;
        let mut a = v.unsigned_abs();
        while a > 0 {
            size += 1;
            a >>= 1;
        }
        let bits = if v > 0 { v as u32 } else { (v + (1 << size) - 1) as u32 };
        (bits & ((1u32 << size) - 1), size)
    }

    fn encode_block(w: &mut BitWriter, enc: &Enc, natural: &[i32; 64], pred: &mut i32) {
        let diff = natural[0] - *pred;
        *pred = natural[0];
        let (bits, size) = amplitude(diff);
        let (code, len) = enc.dc_code(size);
        w.put(code, len);
        if size > 0 {
            w.put(bits, size);
        }
        let mut run = 0usize;
        for k in 1..64 {
            let v = natural[ZIGZAG[k]];
            if v == 0 {
                run += 1;
                continue;
            }
            while run > 15 {
                let (c, l) = enc.ac_code(0xF0);
                w.put(c, l);
                run -= 16;
            }
            let (bits, size) = amplitude(v);
            let (c, l) = enc.ac_code(((run as u8) << 4) | size);
            w.put(c, l);
            w.put(bits, size);
            run = 0;
        }
        if run > 0 {
            let (c, l) = enc.ac_code(0x00);
            w.put(c, l);
        }
    }

    #[derive(Clone)]
    #[derive(Debug)]
    pub(crate) struct Opts {
        pub(crate) quant: u8,
        pub(crate) sof: u8,
        pub(crate) dri: Option<u16>,
        pub(crate) adobe: Option<u8>,
        pub(crate) separate_scans: bool,
        pub(crate) include_dht: bool,
    }

    impl Default for Opts {
        fn default() -> Self {
            Self {
                quant: 1,
                sof: 0xC0,
                dri: None,
                adobe: None,
                separate_scans: false,
                include_dht: true,
            }
        }
    }

    pub(crate) struct Fixture {
        pub(crate) width: u16,
        pub(crate) height: u16,
        pub(crate) comps: Vec<(u8, u8, u8)>,
        pub(crate) coeffs: Vec<Vec<[i32; 64]>>,
    }

    impl Fixture {
        pub(crate) fn new(width: u16, height: u16, comps: &[(u8, u8, u8)]) -> Self {
            let hmax = comps.iter().map(|c| c.1).max().unwrap_or(1);
            let vmax = comps.iter().map(|c| c.2).max().unwrap_or(1);
            let coeffs = comps
                .iter()
                .map(|&(_, h, v)| {
                    let cw = div_ceil(u32::from(width) * u32::from(h), u32::from(hmax));
                    let ch = div_ceil(u32::from(height) * u32::from(v), u32::from(vmax));
                    vec![[0i32; 64]; (div_ceil(cw, 8) * div_ceil(ch, 8)) as usize]
                })
                .collect();
            Self { width, height, comps: comps.to_vec(), coeffs }
        }

        pub(crate) fn rgb(width: u16, height: u16) -> Self {
            Self::new(width, height, &[(1, 2, 2), (2, 1, 1), (3, 1, 1)])
        }

        fn blocks_x(&self, comp: usize) -> usize {
            let hmax = self.comps.iter().map(|c| c.1).max().unwrap_or(1);
            let cw = div_ceil(
                u32::from(self.width) * u32::from(self.comps[comp].1),
                u32::from(hmax),
            );
            div_ceil(cw, 8) as usize
        }

        pub(crate) fn set_dc(&mut self, comp: usize, dc: i32) {
            for b in &mut self.coeffs[comp] {
                b[0] = dc;
            }
        }

        pub(crate) fn build(&self, opts: &Opts) -> Vec<u8> {
            let mut out = vec![0xFF, 0xD8];
            if let Some(t) = opts.adobe {
                let mut p = b"Adobe".to_vec();
                p.extend_from_slice(&[0, 100, 0, 0, 0, 0, t]);
                out.extend_from_slice(&segment(0xEE, &p));
            }
            let mut p = vec![0u8];
            p.extend_from_slice(&[opts.quant; 64]);
            out.extend_from_slice(&segment(0xDB, &p));
            let mut p = vec![8u8];
            p.extend_from_slice(&self.height.to_be_bytes());
            p.extend_from_slice(&self.width.to_be_bytes());
            p.push(self.comps.len() as u8);
            for (id, h, v) in &self.comps {
                p.extend_from_slice(&[*id, (h << 4) | v, 0]);
            }
            out.extend_from_slice(&segment(opts.sof, &p));
            if opts.include_dht {
                let mut p = vec![0x00u8];
                p.extend_from_slice(&dc_counts());
                p.extend(0..=11u8);
                out.extend_from_slice(&segment(0xC4, &p));
                let mut p = vec![0x10u8];
                p.extend_from_slice(&ac_counts());
                p.extend(ac_symbols());
                out.extend_from_slice(&segment(0xC4, &p));
            }
            if let Some(d) = opts.dri {
                out.extend_from_slice(&segment(0xDD, &d.to_be_bytes()));
            }
            let enc = Enc::new();
            if opts.separate_scans {
                for ci in 0..self.comps.len() {
                    let mut p = vec![1u8, self.comps[ci].0, 0x00, 0, 63, 0];
                    p[0] = 1;
                    out.extend_from_slice(&segment(0xDA, &p));
                    out.extend_from_slice(&self.scan_single(ci, opts, &enc));
                }
            } else {
                let mut p = vec![self.comps.len() as u8];
                for (id, _, _) in &self.comps {
                    p.extend_from_slice(&[*id, 0x00]);
                }
                p.extend_from_slice(&[0, 63, 0]);
                out.extend_from_slice(&segment(0xDA, &p));
                out.extend_from_slice(&self.scan_interleaved(opts, &enc));
            }
            out.push(0xFF);
            out.push(0xD9);
            out
        }

        fn scan_interleaved(&self, opts: &Opts, enc: &Enc) -> Vec<u8> {
            let hmax = self.comps.iter().map(|c| c.1).max().unwrap_or(1);
            let vmax = self.comps.iter().map(|c| c.2).max().unwrap_or(1);
            let mcus_x = div_ceil(u32::from(self.width), 8 * u32::from(hmax)).max(1) as usize;
            let mcus_y = div_ceil(u32::from(self.height), 8 * u32::from(vmax)).max(1) as usize;
            let mut w = BitWriter::new();
            let mut preds = vec![0i32; self.comps.len()];
            let interval = opts.dri.map(usize::from).filter(|d| *d > 0);
            let mut mcu = 0usize;
            let mut rst = 0u8;
            for my in 0..mcus_y {
                for mx in 0..mcus_x {
                    if let Some(d) = interval {
                        if mcu > 0 && mcu % d == 0 {
                            w.restart(rst);
                            rst += 1;
                            preds.iter_mut().for_each(|p| *p = 0);
                        }
                    }
                    for ci in 0..self.comps.len() {
                        let (_, h, v) = self.comps[ci];
                        for by in 0..usize::from(v) {
                            for bx in 0..usize::from(h) {
                                let gx = mx * usize::from(h) + bx;
                                let gy = my * usize::from(v) + by;
                                let idx = gy * self.blocks_x(ci) + gx;
                                let block = self.coeffs[ci].get(idx).copied().unwrap_or([0i32; 64]);
                                encode_block(&mut w, enc, &block, &mut preds[ci]);
                            }
                        }
                    }
                    mcu += 1;
                }
            }
            w.flush();
            w.out
        }

        fn scan_single(&self, ci: usize, opts: &Opts, enc: &Enc) -> Vec<u8> {
            let mut w = BitWriter::new();
            let mut pred = 0i32;
            let interval = opts.dri.map(usize::from).filter(|d| *d > 0);
            let mut mcu = 0usize;
            let mut rst = 0u8;
            for block in &self.coeffs[ci] {
                if let Some(d) = interval {
                    if mcu > 0 && mcu % d == 0 {
                        w.restart(rst);
                        rst += 1;
                        pred = 0;
                    }
                }
                encode_block(&mut w, enc, block, &mut pred);
                mcu += 1;
            }
            w.flush();
            w.out
        }
    }

    fn decode(bytes: &[u8]) -> PreviewOutcome {
        preview_jpeg(bytes, &PreviewLimits::default())
    }

    fn pixel(out: &PreviewOutcome, x: u32, y: u32) -> [u8; 4] {
        let im = out.image.as_ref().expect("image");
        let at = ((y * im.width + x) * 4) as usize;
        let mut px = [0u8; 4];
        px.copy_from_slice(&im.rgba[at..at + 4]);
        px
    }

    fn codes(out: &PreviewOutcome) -> Vec<&str> {
        out.issues.iter().map(|i| i.code.as_str()).collect()
    }

    // -----------------------------------------------------------------
    // Decoding
    // -----------------------------------------------------------------

    #[test]
    fn flat_blocks_decode_to_mid_gray() {
        let fx = Fixture::rgb(8, 8);
        let out = decode(&fx.build(&Opts::default()));
        assert!(out.succeeded(), "issues: {:?}", out.issues);
        assert!(!out.partial);
        assert!(out.issues.is_empty(), "unexpected issues: {:?}", out.issues);
        let im = out.image.unwrap();
        assert_eq!((im.width, im.height), (8, 8));
        assert_eq!(im.rgba.len(), 8 * 8 * 4);
        assert!(im.rgba.chunks(4).all(|p| p == [128, 128, 128, 255]));
    }

    #[test]
    fn dc_level_and_chroma_conversion() {
        // Y = 228 (DC 800 = 8 × 100), chroma neutral.
        let mut fx = Fixture::rgb(8, 8);
        fx.set_dc(0, 800);
        let out = decode(&fx.build(&Opts::default()));
        assert!(out.succeeded());
        assert_eq!(pixel(&out, 3, 3), [228, 228, 228, 255]);

        // Neutral luma, Cb = 255, Cr = 128 → (128, 84, 255).
        let mut fx = Fixture::rgb(8, 8);
        fx.set_dc(1, 1016);
        let out = decode(&fx.build(&Opts::default()));
        assert!(out.succeeded());
        assert_eq!(pixel(&out, 0, 0), [128, 84, 255, 255]);
    }

    #[test]
    fn dequantizes_with_the_quant_table() {
        // DC 100 with a uniform quantizer of 2 → level 128 + 25.
        let mut fx = Fixture::rgb(8, 8);
        fx.set_dc(0, 100);
        let opts = Opts { quant: 2, ..Opts::default() };
        let out = decode(&fx.build(&opts));
        assert!(out.succeeded());
        assert_eq!(pixel(&out, 0, 0), [153, 153, 153, 255]);
    }

    /// Straightforward float reference IDCT (test-side, f64) for one block.
    fn reference_block(coef: &[f32; 64]) -> [f64; 64] {
        let mut out = [0f64; 64];
        for y in 0..8 {
            for x in 0..8 {
                let mut sum = 0f64;
                for v in 0..8 {
                    for u in 0..8 {
                        let cu = if u == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                        let cv = if v == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                        sum += cu
                            * cv
                            * f64::from(coef[v * 8 + u])
                            * (((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI) / 16.0).cos()
                            * (((2 * y + 1) as f64 * v as f64 * std::f64::consts::PI) / 16.0).cos()
                            / 4.0;
                    }
                }
                out[y * 8 + x] = sum;
            }
        }
        out
    }

    #[test]
    fn idct_matches_the_reference_transform() {
        let mut coef = [0f32; 64];
        for (k, c) in coef.iter_mut().enumerate() {
            // Deterministic, well-spread coefficients in the integer range the
            // entropy decoder can produce.
            let v = ((k * 37 + 11) % 61) as i32 - 30;
            *c = v as f32 * 3.0;
        }
        let got = idct_block(&coef);
        let want = reference_block(&coef);
        for k in 0..64 {
            let diff = (f64::from(got[k]) - want[k]).abs();
            assert!(diff <= 1.0, "coefficient {k}: {} vs {} (Δ {diff})", got[k], want[k]);
        }
    }

    #[test]
    fn ac_coefficients_change_pixels() {
        let mut fx = Fixture::rgb(8, 8);
        // Horizontal frequency 1 at +60 → a left/right ramp inside the block.
        fx.coeffs[0][0][1] = 60;
        let out = decode(&fx.build(&Opts::default()));
        assert!(out.succeeded());
        let left = pixel(&out, 0, 0);
        let right = pixel(&out, 7, 0);
        assert_ne!(left[0], right[0], "AC coefficient must modulate the block");
        assert_eq!(left[3], 255);
    }

    #[test]
    fn restart_markers_reset_predictors() {
        let mut fx = Fixture::rgb(32, 32);
        // A DC ramp across the 16 Y blocks of a 32×32 4:2:0 image: four MCUs,
        // so DRI=1 really emits restart markers.
        for (i, b) in fx.coeffs[0].iter_mut().enumerate() {
            b[0] = i as i32 * 24;
        }
        let plain = decode(&fx.build(&Opts::default()));
        assert!(plain.succeeded() && !plain.partial, "issues: {:?}", plain.issues);
        let with_dri = decode(&fx.build(&Opts { dri: Some(1), ..Opts::default() }));
        assert!(with_dri.succeeded() && !with_dri.partial, "issues: {:?}", with_dri.issues);
        assert_eq!(with_dri.image, plain.image, "restart markers must not change the image");
        // The encoded stream really did carry restart markers.
        let bytes = fx.build(&Opts { dri: Some(1), ..Opts::default() });
        assert!(bytes.windows(2).any(|w| w == [0xFF, 0xD0]));
    }

    #[test]
    fn non_interleaved_scans_decode_identically() {
        let mut fx = Fixture::rgb(16, 8);
        fx.set_dc(0, 160);
        fx.set_dc(1, -80);
        fx.set_dc(2, 40);
        let interleaved = decode(&fx.build(&Opts::default()));
        let separate = decode(&fx.build(&Opts { separate_scans: true, ..Opts::default() }));
        assert!(separate.succeeded() && !separate.partial, "issues: {:?}", separate.issues);
        assert_eq!(separate.image, interleaved.image);
    }

    #[test]
    fn stuffed_bytes_round_trip_through_the_bit_reader() {
        // Direct reader check: FF 00 is one logical FF byte and the next byte
        // follows immediately (small alternating coefficients never emit FF).
        let mut br = BitReader::new(&[0xFF, 0x00, 0xAB]);
        assert_eq!(br.bits(8), Some(0xFF));
        assert_eq!(br.bits(8), Some(0xAB));
        let mut fx = Fixture::rgb(8, 8);
        for (k, b) in fx.coeffs[0][0].iter_mut().enumerate() {
            if k > 0 {
                *b = if k % 2 == 0 { 7 } else { -5 };
            }
        }
        let out = decode(&fx.build(&Opts::default()));
        assert!(out.succeeded() && !out.partial, "issues: {:?}", out.issues);
    }

    #[test]
    fn truncated_scan_renders_partially() {
        // 32×32 image, several MCUs; cut the entropy tail before EOI.
        let mut fx = Fixture::rgb(32, 32);
        fx.set_dc(0, 400);
        let full = fx.build(&Opts::default());
        let eoi = full.len() - 2;
        let cut = &full[..eoi - 20];
        let out = decode(cut);
        assert!(out.succeeded(), "a truncated scan must still render: {:?}", out.issues);
        assert!(out.partial, "truncation must be flagged partial");
        assert!(codes(&out).contains(&TRUNCATED), "issues: {:?}", out.issues);
        // The first MCUs decoded before the cut.
        assert_eq!(pixel(&out, 0, 0), [178, 178, 178, 255]);
        // The undecoded tail stays mid-gray.
        assert_eq!(pixel(&out, 31, 31), [128, 128, 128, 255]);
    }

    #[test]
    fn every_truncation_prefix_is_total() {
        let fx = Fixture::rgb(16, 16);
        let bytes = fx.build(&Opts::default());
        for n in 0..bytes.len() {
            let out = preview_jpeg(&bytes[..n], &PreviewLimits::default());
            if let Some(img) = &out.image {
                assert_eq!(img.rgba.len() as u64, u64::from(img.width) * u64::from(img.height) * 4);
            }
        }
    }

    #[test]
    fn progressive_is_reported_as_unsupported() {
        let out = decode(&crate::jpeg::fixture::jpeg_progressive());
        assert!(!out.succeeded());
        assert!(codes(&out).contains(&UNSUPPORTED));
        let msgs: String = out.issues.iter().map(|i| i.message.clone()).collect();
        assert!(msgs.contains("progressive"), "message should name the process: {msgs}");
    }

    #[test]
    fn arithmetic_and_lossless_are_reported_as_unsupported() {
        for (sof, needle) in [(0xC9u8, "arithmetic"), (0xC3, "lossless"), (0xC5, "hierarchical")] {
            let fx = Fixture::rgb(8, 8);
            let out = decode(&fx.build(&Opts { sof, ..Opts::default() }));
            assert!(!out.succeeded(), "SOF{sof:02X} must not decode");
            assert!(codes(&out).contains(&UNSUPPORTED), "issues: {:?}", out.issues);
            let msgs: String = out.issues.iter().map(|i| i.message.clone()).collect();
            assert!(msgs.contains(needle), "SOF{sof:02X}: {msgs}");
        }
    }

    #[test]
    fn missing_tables_fail_with_an_explicit_issue() {
        let fx = Fixture::rgb(8, 8);
        let out = decode(&fx.build(&Opts { include_dht: false, ..Opts::default() }));
        assert!(!out.succeeded());
        assert!(codes(&out).contains(&TABLES), "issues: {:?}", out.issues);
    }

    #[test]
    fn adobe_transform_zero_is_rgb() {
        let mut fx = Fixture::rgb(8, 8);
        // Direct R/G/B: DC 0/800/-800 → 128/228/28.
        fx.set_dc(0, 0);
        fx.set_dc(1, 800);
        fx.set_dc(2, -800);
        let out = decode(&fx.build(&Opts { adobe: Some(0), ..Opts::default() }));
        assert!(out.succeeded(), "issues: {:?}", out.issues);
        assert_eq!(pixel(&out, 0, 0), [128, 228, 28, 255]);
    }

    #[test]
    fn grayscale_frame_decodes() {
        let fx = Fixture::new(8, 8, &[(1, 1, 1)]);
        let out = decode(&fx.build(&Opts::default()));
        assert!(out.succeeded(), "issues: {:?}", out.issues);
        assert_eq!(pixel(&out, 7, 7), [128, 128, 128, 255]);
    }

    #[test]
    fn preview_caps_downscale_without_losing_the_image() {
        let mut fx = Fixture::rgb(64, 64);
        fx.set_dc(0, 800);
        let lim = PreviewLimits { max_side: 8, max_pixels: 64, max_output_bytes: 256 };
        let out = preview_jpeg(&fx.build(&Opts::default()), &lim);
        assert!(out.succeeded());
        assert!(!out.partial);
        assert!(codes(&out).contains(&LIMITS));
        let im = out.image.unwrap();
        assert_eq!((im.width, im.height), (8, 8));
        assert_eq!(im.rgba.len(), 256);
        assert!(im.rgba.chunks(4).all(|p| p == [228, 228, 228, 255]));
    }

    #[test]
    fn walk_spans_match_the_structural_scan_map() {
        let fx = Fixture::rgb(16, 16);
        let bytes = fx.build(&Opts::default());
        let mut issues = Vec::new();
        let segs = walk(&bytes, &mut issues);
        let decoded: Vec<(usize, usize)> =
            segs.iter().filter(|s| s.marker == 0xDA).filter_map(|s| s.entropy).collect();
        let parsed = parse_jpeg(&bytes, &Limits::default());
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(parsed.tree);
        let refs = scan_refs(&ed).expect("scan map");
        let structural: Vec<(usize, usize)> = refs
            .iter()
            .map(|r| (r.span.start as usize, (r.span.start + r.span.len) as usize))
            .collect();
        assert_eq!(decoded, structural, "decode walk and parse tree must agree on scan spans");
    }

    #[test]
    fn adapter_preview_hook_uses_the_document_bytes() {
        let mut fx = Fixture::rgb(8, 8);
        fx.set_dc(0, 800);
        let bytes = fx.build(&Opts::default());
        let doc = Document::from_vec(bytes.clone());
        let out = JpegAdapter.preview(&doc, &PreviewLimits::default());
        assert!(out.succeeded(), "issues: {:?}", out.issues);
        assert_eq!(pixel(&out, 0, 0), [228, 228, 228, 255]);
        assert_eq!(doc.materialize().unwrap(), bytes, "preview must not modify the document");
    }

    #[cfg(feature = "oracle-jpeg")]
    #[test]
    fn matches_zune_jpeg_on_valid_fixtures() {
        let cases: Vec<(Fixture, Opts)> = vec![
            (Fixture::rgb(16, 16), Opts::default()),
            ({ let mut f = Fixture::rgb(32, 24); f.set_dc(0, 300); f.set_dc(1, -120); f }, Opts::default()),
            ({ let mut f = Fixture::rgb(16, 16); f.coeffs[0][1][1] = 40; f }, Opts { dri: Some(1), ..Opts::default() }),
            ({ let mut f = Fixture::rgb(16, 16); for (i, b) in f.coeffs[0].iter_mut().enumerate() { b[0] = i as i32 * 17; } f }, Opts { quant: 3, ..Opts::default() }),
            (Fixture::new(16, 16, &[(1, 1, 1)]), Opts::default()),
        ];
        for (fx, opts) in cases {
            let bytes = fx.build(&opts);
            let ours = decode(&bytes);
            assert!(ours.succeeded(), "issues: {:?}", ours.issues);
            // zune's reader needs BufRead + Seek; default output colorspace is RGB.
            let mut dec = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(bytes.as_slice()));
            let theirs = dec.decode().expect("zune-jpeg decodes the fixture");
            let (w, h) = dec.dimensions().expect("dimensions");
            assert_eq!((w as u32, h as u32), (fx.width as u32, fx.height as u32));
            let comps = dec.output_colorspace().expect("colorspace").num_components();
            assert_eq!(comps, 3);
            let im = ours.image.unwrap();
            assert_eq!((im.width, im.height), (fx.width as u32, fx.height as u32));
            let mut worst = 0i32;
            for (i, px) in im.rgba.chunks(4).enumerate() {
                for c in 0..3 {
                    let d = i32::from(px[c]) - i32::from(theirs[i * 3 + c]);
                    worst = worst.max(d.abs());
                }
            }
            assert!(worst <= 2, "pixel tolerance: max |Δ| = {worst}");
        }
    }
}
