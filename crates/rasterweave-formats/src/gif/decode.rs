//! Tolerant GIF decoding (F029; inventory G10/G22/G23; TASK 3.6/3.12;
//! GIF89a spec S10, Appendix F LZW).
//!
//! Layers, all total (issues, never panics):
//! - [`decode_lzw`]: own variable-width GIF LZW decoder (LSB-first codes,
//!   clear/EOI, KwKwK, deferred clear at the 12-bit cap) producing *partial
//!   index output* on malformed/truncated streams. weezl is a differential
//!   oracle only (feature `oracle-gif`, D003); decoding never gates editing.
//! - [`decode_gif`]: block walk collecting per-frame index buffers
//!   (deinterlaced via the 4-pass order), effective palettes (LCT or GCT),
//!   and the GCE state (disposal/delay/transparency) scoping each frame.
//! - [`preview_gif`]: first-frame RGBA8 on a transparent canvas +
//!   `PreviewLimits` clamping. Full disposal/blending compositing is F030.
//! - [`read_lzw_stream`]/[`replace_lzw_stream`]: sub-block-aware raw access
//!   to an image's LZW code bytes (concatenated payloads; replacement
//!   re-chunks ≤255 and restores the terminator).
//!
//! Checked arithmetic throughout; allocations capped by `Limits`
//! (`max_inflate` for decoded indices, `max_alloc` for RGBA output).

use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationOp, OpOutcome};
use rasterweave_core::preview::{PreviewImage, PreviewLimits, PreviewOutcome};
use rasterweave_core::tree::{NodeKind, PathTarget, Span};
use rasterweave_core::validation::{Issue, Severity};

use crate::gif::edit::EditError;

fn err(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Error, code, msg)
}
fn warn(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Warning, code, msg)
}
fn info(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Info, code, msg)
}

// ---------------------------------------------------------------------------
// Tolerant LZW
// ---------------------------------------------------------------------------

/// Result of a tolerant GIF LZW decode: `indices` is the (possibly partial)
/// pixel-index sequence. `complete` means the end-of-information code was
/// reached without a fatal stream error; callers still compare the index
/// count against the image size.
#[derive(Debug, Clone, Default)]
pub struct LzwOutcome {
    pub indices: Vec<u8>,
    pub complete: bool,
    pub issues: Vec<Issue>,
}

/// LSB-first variable-width code reader over the concatenated sub-block
/// payloads. Returns `None` when fewer than `width` bits remain.
struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }
    fn remaining(&self) -> usize {
        self.data.len().saturating_mul(8).saturating_sub(self.bit)
    }
    fn read(&mut self, width: u8) -> Option<u16> {
        let w = usize::from(width);
        if self.remaining() < w {
            return None;
        }
        let byte_at = self.bit >> 3;
        let off = (self.bit & 7) as u32;
        let b0 = u32::from(*self.data.get(byte_at)?);
        let b1 = u32::from(self.data.get(byte_at + 1).copied().unwrap_or(0));
        let b2 = u32::from(self.data.get(byte_at + 2).copied().unwrap_or(0));
        let acc = (b0 | (b1 << 8) | (b2 << 16)) >> off;
        self.bit += w;
        Some((acc & ((1u32 << width) - 1)) as u16)
    }
}

/// Decode one GIF LZW stream. `expected` is the image's pixel count
/// (width × height); output is capped there and by `limits.max_inflate`.
/// `min_code_size` outside 2..=8 is reported; 1 is tolerated, 0 or >8 abort.
pub fn decode_lzw(min_code_size: u8, data: &[u8], expected: u64, limits: &Limits) -> LzwOutcome {
    let mut out = LzwOutcome::default();
    if min_code_size == 0 || min_code_size > 8 {
        out.issues.push(err("gif.lzw_code_size", format!("LZW minimum code size {min_code_size} outside 1..=8; stream not decodable")));
        return out;
    }
    if !(2..=8).contains(&min_code_size) {
        out.issues.push(warn("gif.lzw_code_size", format!("LZW minimum code size {min_code_size} outside the GIF range 2..=8; decoding anyway")));
    }
    if expected == 0 {
        out.complete = true;
        return out;
    }
    if let Err(e) = limits.check_inflate(expected) {
        out.issues.push(e.into());
        return out;
    }
    let cap = usize::try_from(expected).unwrap_or(usize::MAX);
    out.indices.try_reserve(cap.min(1 << 20)).ok(); // best-effort prealloc; growth stays capped below

    let cc = 1u16 << min_code_size;
    let eoi = cc + 1;
    let mut width = min_code_size + 1;
    let mut next = cc + 2;
    // Dictionary as prefix/suffix pairs (codes < cc are literals). Chains
    // always point at earlier codes, so reconstruction is acyclic.
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    let mut defined = [false; 4096];
    let mut prev: Option<u16> = None;
    let mut prev_first = 0u8;
    let mut scratch: Vec<u8> = Vec::with_capacity(64);
    let mut br = BitReader::new(data);

    // Reconstruct the string for a defined code; returns its first byte.
    fn string_of(code: u16, cc: u16, prefix: &[u16; 4096], suffix: &[u8; 4096], scratch: &mut Vec<u8>) -> u8 {
        scratch.clear();
        let mut cur = code;
        let mut hops = 0u32;
        while cur >= cc && hops < 4096 {
            scratch.push(suffix[cur as usize]);
            cur = prefix[cur as usize];
            hops += 1;
        }
        scratch.push(cur as u8);
        scratch.reverse();
        scratch[0]
    }

    loop {
        if out.indices.len() >= cap {
            // Output full: only an EOI may legitimately follow.
            match br.read(width) {
                Some(c) if c == eoi => out.complete = true,
                Some(_) => out.issues.push(warn("gif.lzw_extra", "LZW data continues past the expected pixel count")),
                None => out.issues.push(warn("gif.lzw_eoi", "LZW stream ended without an end-of-information code")),
            }
            break;
        }
        let Some(code) = br.read(width) else {
            out.issues.push(warn("gif.lzw_truncated", format!("LZW stream truncated mid-code at bit {} ({}/{} pixels decoded)", br.bit, out.indices.len(), expected)));
            break;
        };
        if code == cc {
            width = min_code_size + 1;
            next = cc + 2;
            defined = [false; 4096];
            prev = None;
            continue;
        }
        if code == eoi {
            out.complete = true;
            if (out.indices.len() as u64) < expected {
                out.issues.push(warn("gif.lzw_short", format!("end-of-information reached with {} of {expected} pixels", out.indices.len())));
            }
            break;
        }
        // Resolve the code's string.
        let first: u8;
        if code < cc {
            scratch.clear();
            scratch.push(code as u8);
            first = code as u8;
        } else if defined[code as usize] {
            first = string_of(code, cc, &prefix, &suffix, &mut scratch);
        } else if code == next && prev.is_some() {
            // KwKwK: the code about to be defined.
            let p = prev.unwrap_or(0);
            first = string_of(p, cc, &prefix, &suffix, &mut scratch);
            scratch.push(prev_first);
        } else {
            out.issues.push(err("gif.lzw_invalid", format!("invalid LZW code {code} (next {next}, width {width}) at bit {}; {} of {expected} pixels decoded", br.bit - usize::from(width), out.indices.len())));
            break;
        }
        // Append, capped at the expected pixel count.
        let room = cap - out.indices.len();
        let take = scratch.len().min(room);
        if let Err(e) = limits.check_inflate(out.indices.len() as u64 + take as u64) {
            out.issues.push(e.into());
            break;
        }
        out.indices.extend_from_slice(&scratch[..take]);
        if take < scratch.len() {
            out.issues.push(warn("gif.lzw_extra", "decoded pixels exceed the image size; output truncated"));
            break;
        }
        // Add the next dictionary entry (deferred clear: stop growing at
        // 4096 but keep reading 12-bit codes until a clear arrives).
        if let Some(p) = prev {
            if next < 4096 {
                prefix[next as usize] = p;
                suffix[next as usize] = first;
                defined[next as usize] = true;
                next += 1;
                if next == (1u16 << width) && width < 12 {
                    width += 1;
                }
            }
        }
        prev = Some(code);
        prev_first = first;
    }
    out
}

// ---------------------------------------------------------------------------
// Frame walk
// ---------------------------------------------------------------------------

/// One decoded image block: deinterlaced row-major indices plus the state
/// needed to render or re-encode it (F030).
#[derive(Debug, Clone, Default)]
pub struct GifFrame {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
    pub interlace: bool,
    pub min_code_size: u8,
    /// Row-major pixel indices, `width * height` when complete; missing
    /// pixels stay zero (partial-render contract).
    pub indices: Vec<u8>,
    /// Effective palette: the LCT when present, else the GCT. Empty when
    /// neither exists (indices remain usable).
    pub palette: Vec<[u8; 3]>,
    /// GCE transparent index when the transparency flag was set.
    pub transparent: Option<u8>,
    pub disposal: u8,
    pub delay_cs: u16,
    pub user_input: bool,
    /// LZW reached EOI and every pixel was decoded.
    pub complete: bool,
    pub issues: Vec<Issue>,
}

/// A decoded GIF document: canvas, global palette and every image block.
#[derive(Debug, Clone, Default)]
pub struct DecodedGif {
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub background_index: u8,
    pub global_palette: Vec<[u8; 3]>,
    pub frames: Vec<GifFrame>,
    pub issues: Vec<Issue>,
}

fn u16_le(bytes: &[u8], at: usize) -> Option<u16> {
    let b = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Walk a sub-block chain; offset just past the 0x00 terminator, or `None`
/// when it runs off the file.
fn walk_chain(bytes: &[u8], start: usize) -> Option<usize> {
    let mut at = start;
    loop {
        let len = usize::from(*bytes.get(at)?);
        if len == 0 {
            return at.checked_add(1);
        }
        at = at.checked_add(1 + len)?;
        if at > bytes.len() {
            return None;
        }
    }
}

/// Concatenate a chain's sub-block payloads. Returns the data and the end
/// offset (`None` when truncated — the data collected so far is returned).
fn concat_chain(bytes: &[u8], start: usize) -> (Vec<u8>, Option<usize>) {
    let mut data = Vec::new();
    let mut at = start;
    loop {
        let Some(&l) = bytes.get(at) else { return (data, None) };
        let len = usize::from(l);
        if len == 0 {
            return (data, Some(at + 1));
        }
        match bytes.get(at + 1..at + 1 + len) {
            Some(d) => data.extend_from_slice(d),
            None => return (data, None),
        }
        at += 1 + len;
    }
}

fn triples(bytes: &[u8], at: usize, count: usize) -> Vec<[u8; 3]> {
    (0..count)
        .filter_map(|i| {
            let b = bytes.get(at + i * 3..at + i * 3 + 3)?;
            Some([b[0], b[1], b[2]])
        })
        .collect()
}

/// Scatter interlaced source rows into row-major order (GIF89a Appendix E:
/// passes start 0/step 8, start 4/step 8, start 2/step 4, start 1/step 2).
/// Missing source rows stay zero.
pub fn deinterlace(src: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut out = vec![0u8; w.saturating_mul(h)];
    let mut row = 0usize;
    for (start, step) in [(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
        let mut y = start;
        while y < h {
            let Some(s) = src.get(row * w..(row + 1) * w) else { return out };
            let Some(d) = out.get_mut(y * w..(y + 1) * w) else { return out };
            d.copy_from_slice(s);
            row += 1;
            y += step;
        }
    }
    out
}

#[derive(Default, Clone, Copy)]
struct GceState {
    disposal: u8,
    user_input: bool,
    transparent: Option<u8>,
    delay_cs: u16,
}

/// Total tolerant GIF decode. Structural problems become issues; frames
/// decoded before a fatal walk error are kept.
pub fn decode_gif(bytes: &[u8], limits: &Limits) -> DecodedGif {
    let mut img = DecodedGif::default();
    let len = bytes.len();
    if len < 13 || !bytes.starts_with(b"GIF8") {
        img.issues.push(err("gif.signature", "not a GIF header + logical screen descriptor; decode aborted"));
        return img;
    }
    if &bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a" {
        img.issues.push(warn("gif.signature", format!("unknown version {:?}; decoding anyway", String::from_utf8_lossy(&bytes[0..6]))));
    }
    img.canvas_width = u32::from(u16_le(bytes, 6).unwrap_or(0));
    img.canvas_height = u32::from(u16_le(bytes, 8).unwrap_or(0));
    let packed = bytes[10];
    img.background_index = bytes[11];
    let mut cursor = 13usize;
    if packed & 0x80 != 0 {
        let count = 2usize << (packed & 7);
        match bytes.get(cursor..cursor + count * 3) {
            Some(t) => img.global_palette = triples(t, 0, count),
            None => {
                img.issues.push(err("gif.truncated", "global color table truncated; decode aborted"));
                return img;
            }
        }
        cursor += count * 3;
    }
    let mut pending_gce: Option<GceState> = None;
    loop {
        if cursor >= len {
            img.issues.push(warn("gif.trailer", "file ended without a trailer byte"));
            break;
        }
        match bytes[cursor] {
            0x3B => break,
            0x2C => {
                let Some(desc) = bytes.get(cursor..cursor + 10) else {
                    img.issues.push(err("gif.truncated", "image descriptor truncated"));
                    break;
                };
                let left = u32::from(u16::from_le_bytes([desc[1], desc[2]]));
                let top = u32::from(u16::from_le_bytes([desc[3], desc[4]]));
                let w = u32::from(u16::from_le_bytes([desc[5], desc[6]]));
                let h = u32::from(u16::from_le_bytes([desc[7], desc[8]]));
                let dpacked = desc[9];
                let interlace = dpacked & 0x40 != 0;
                let mut palette = img.global_palette.clone();
                let mut at = cursor + 10;
                if dpacked & 0x80 != 0 {
                    let count = 2usize << (dpacked & 7);
                    match bytes.get(at..at + count * 3) {
                        Some(t) => palette = triples(t, 0, count),
                        None => {
                            img.issues.push(err("gif.truncated", "local color table truncated"));
                            break;
                        }
                    }
                    at += count * 3;
                }
                let Some(&mcs) = bytes.get(at) else {
                    img.issues.push(err("gif.truncated", "image data truncated before the LZW minimum code size"));
                    break;
                };
                let (stream, chain_end) = concat_chain(bytes, at + 1);
                let truncated = chain_end.is_none();
                if truncated {
                    img.issues.push(warn("gif.truncated", "LZW sub-block chain runs off the file; decoding the truncated stream"));
                }
                let mut frame = GifFrame {
                    left, top, width: w, height: h, interlace,
                    min_code_size: mcs,
                    palette,
                    ..GifFrame::default()
                };
                if let Some(g) = pending_gce.take() {
                    frame.disposal = g.disposal;
                    frame.user_input = g.user_input;
                    frame.transparent = g.transparent;
                    frame.delay_cs = g.delay_cs;
                }
                let expected = u64::from(w) * u64::from(h);
                if w == 0 || h == 0 {
                    frame.issues.push(warn("gif.geometry", format!("zero image dimension ({w}x{h}); no pixels decoded")));
                } else {
                    let lzw = decode_lzw(mcs, &stream, expected, limits);
                    frame.issues.extend(lzw.issues);
                    frame.indices = if interlace { deinterlace(&lzw.indices, w, h) } else { lzw.indices };
                    frame.complete = lzw.complete && frame.indices.len() as u64 == expected;
                }
                if frame.palette.is_empty() {
                    frame.issues.push(err("gif.palette", "image has neither a local nor a global color table; indices decoded without colors"));
                }
                if u64::from(left) + u64::from(w) > u64::from(img.canvas_width)
                    || u64::from(top) + u64::from(h) > u64::from(img.canvas_height)
                {
                    frame.issues.push(warn("gif.geometry", format!("image {w}x{h} at ({left},{top}) exceeds the {}x{} canvas", img.canvas_width, img.canvas_height)));
                }
                img.frames.push(frame);
                match chain_end {
                    Some(end) => cursor = end,
                    None => break,
                }
            }
            0x21 => {
                let Some(&label) = bytes.get(cursor + 1) else {
                    img.issues.push(err("gif.truncated", "extension introducer without a label"));
                    break;
                };
                let chain_start = match label {
                    0x01 | 0xFF => {
                        let fixed = if label == 0x01 { 12usize } else { 11 };
                        let Some(&size) = bytes.get(cursor + 2) else {
                            img.issues.push(err("gif.truncated", "extension block size missing"));
                            break;
                        };
                        let fixed_end = cursor + 3 + usize::from(size);
                        if fixed_end > len {
                            img.issues.push(err("gif.truncated", "extension fixed header runs off the file"));
                            break;
                        }
                        let _ = fixed;
                        fixed_end
                    }
                    _ => cursor + 2,
                };
                let Some(end) = walk_chain(bytes, chain_start) else {
                    img.issues.push(err("gif.truncated", format!("extension 0x{label:02X} sub-block chain runs off the file")));
                    break;
                };
                if label == 0xF9 {
                    // Well-formed GCE: 21 F9 04 <packed> <delay u16> <idx> 00.
                    if bytes.get(cursor + 2) == Some(&4) && end == cursor + 8 {
                        let gp = bytes[cursor + 3];
                        let g = GceState {
                            disposal: (gp >> 2) & 7,
                            user_input: gp & 2 != 0,
                            transparent: if gp & 1 != 0 { Some(bytes[cursor + 6]) } else { None },
                            delay_cs: u16_le(bytes, cursor + 4).unwrap_or(0),
                        };
                        if pending_gce.is_some() {
                            img.issues.push(warn("gif.gce_scope", "graphic control extension not followed by an image; replaced by the next one"));
                        }
                        pending_gce = Some(g);
                    } else {
                        img.issues.push(warn("gif.gce_size", "irregular graphic control block shape; ignored for decoding"));
                    }
                }
                cursor = end;
            }
            other => {
                img.issues.push(warn("gif.unknown_block", format!("unrecognized block introducer 0x{other:02X} at {cursor}; decode stops")));
                break;
            }
        }
    }
    img
}

// ---------------------------------------------------------------------------
// Preview (first frame; full compositing is F030)
// ---------------------------------------------------------------------------

/// Best-effort first-frame preview on a transparent canvas. Partial renders
/// zero-fill undecoded pixels; issues anchor every disagreement.
pub fn preview_gif(bytes: &[u8], lim: &PreviewLimits) -> PreviewOutcome {
    let limits = Limits::default();
    let img = decode_gif(bytes, &limits);
    let mut issues = img.issues.clone();
    let Some(frame) = img.frames.first() else {
        issues.push(err("gif.decode", "no decodable image block"));
        return PreviewOutcome::failed(issues);
    };
    issues.extend(frame.issues.clone());
    let (cw, ch) = (img.canvas_width, img.canvas_height);
    if cw == 0 || ch == 0 {
        issues.push(err("gif.geometry", "zero canvas dimensions; nothing to render"));
        return PreviewOutcome::failed(issues);
    }
    let out_bytes = u64::from(cw) * u64::from(ch) * 4;
    if let Err(e) = limits.check_alloc(out_bytes) {
        issues.push(e.into());
        return PreviewOutcome::failed(issues);
    }
    let n = usize::try_from(out_bytes).unwrap_or(usize::MAX);
    let mut rgba = Vec::new();
    if rgba.try_reserve_exact(n).is_err() {
        issues.push(err("gif.preview", format!("RGBA8 allocation of {n} bytes failed")));
        return PreviewOutcome::failed(issues);
    }
    rgba.resize(n, 0);
    let mut oob_palette = 0u64;
    let mut clipped = false;
    for y in 0..frame.height {
        for x in 0..frame.width {
            let (dx, dy) = (frame.left + x, frame.top + y);
            if dx >= cw || dy >= ch {
                clipped = true;
                continue;
            }
            let idx = frame.indices.get((y * frame.width + x) as usize).copied().unwrap_or(0);
            if frame.transparent == Some(idx) {
                continue; // transparent canvas pixel
            }
            let Some(color) = frame.palette.get(usize::from(idx)) else {
                oob_palette += 1;
                continue;
            };
            let at = (dy as usize * cw as usize + dx as usize) * 4;
            if let Some(d) = rgba.get_mut(at..at + 4) {
                d.copy_from_slice(&[color[0], color[1], color[2], 255]);
            }
        }
    }
    if clipped {
        issues.push(warn("gif.geometry", "frame extends beyond the canvas; out-of-canvas pixels clipped in preview"));
    }
    if oob_palette > 0 {
        issues.push(warn("gif.palette", format!("{oob_palette} pixel index/indices outside the palette; rendered transparent")));
    }
    if img.frames.len() > 1 {
        issues.push(info("gif.preview", "preview renders the first frame only; disposal/blending compositing arrives with F030"));
    }
    let full = PreviewImage { width: cw, height: ch, rgba };
    let image = match full.downscaled(lim) {
        Ok(i) => i,
        Err(e) => {
            issues.push(err("gif.preview", e.to_string()));
            return PreviewOutcome::failed(issues);
        }
    };
    // Structural truncation makes the render partial even when the first
    // frame itself decoded fully: later frames or data may have been lost.
    let partial = !frame.complete
        || issues.iter().any(|i| {
            i.severity == Severity::Error || i.code == "gif.truncated" || i.code == "gif.trailer"
        });
    if partial {
        PreviewOutcome::partial(image, issues)
    } else {
        PreviewOutcome { image: Some(image), partial: false, issues }
    }
}

// ---------------------------------------------------------------------------
// Sub-block-aware LZW stream access (G22/G23)
// ---------------------------------------------------------------------------

pub(crate) fn lzw_data_span(editor: &Editor, image: &str) -> Result<Span, EditError> {
    let tree = editor.tree().ok_or(EditError::NoTree)?;
    let path = format!("{image}/image_data/lzw_data");
    let Some(PathTarget::Node(nid)) = tree.resolve_path(&path) else {
        return Err(EditError::Unsupported(format!("{path} did not resolve to a payload node")));
    };
    let node = tree.node(nid).ok_or(EditError::NoTree)?;
    if node.kind != NodeKind::Payload {
        return Err(EditError::Unsupported(format!("{path} is malformed; raw editing only")));
    }
    Ok(node.span)
}

/// Re-chunk raw code bytes into a GIF sub-block chain: <=255-byte blocks
/// with length prefixes and a 0x00 terminator.
pub(crate) fn chunk_sub_blocks(codes: &[u8]) -> Vec<u8> {
    let mut chain = Vec::with_capacity(codes.len() + codes.len() / 255 + 1);
    for chunk in codes.chunks(255) {
        chain.push(chunk.len() as u8);
        chain.extend_from_slice(chunk);
    }
    chain.push(0x00);
    chain
}

/// Read an image's LZW code bytes: the concatenated sub-block payloads of
/// its `lzw_data` chain (length prefixes and terminator excluded).
pub fn read_lzw_stream(editor: &Editor, image: &str) -> Result<Vec<u8>, EditError> {
    let span = lzw_data_span(editor, image)?;
    let bytes = editor.materialize()?;
    let start = usize::try_from(span.start)
        .map_err(|_| EditError::Unsupported("stream offset out of range".into()))?;
    let (data, end) = concat_chain(&bytes, start);
    if end.is_none() {
        return Err(EditError::Unsupported("LZW sub-block chain runs off the file".into()));
    }
    Ok(data)
}

/// Replace an image's LZW code bytes, re-chunking into ≤255-byte sub-blocks
/// with a 0x00 terminator (G23). One logged op; the tree is re-parsed (D015).
/// The minimum code size is *not* changed — edit it via `SetField` on
/// `image_data/lzw_header/min_code_size` when the stream requires it.
pub fn replace_lzw_stream(editor: &mut Editor, image: &str, codes: &[u8]) -> Result<OpOutcome, EditError> {
    let span = lzw_data_span(editor, image)?;
    let chain = chunk_sub_blocks(codes);
    let out = editor.apply(&MutationOp::RawReplace { range: span, bytes: chain })?;
    crate::gif::edit::resync_tree(editor)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::fixture::*;
    use crate::gif::parse::{parse_gif, GifAdapter};
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::document::Document;
    use rasterweave_core::ops::Editor;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_gif(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    /// Pack codes LSB-first at a fixed width (test helper for hand-built
    /// literal streams).
    fn pack_codes(codes: &[u16], width: u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut acc = 0u32;
        let mut bits = 0u32;
        for &c in codes {
            acc |= u32::from(c) << bits;
            bits += u32::from(width);
            while bits >= 8 {
                out.push((acc & 0xFF) as u8);
                acc >>= 8;
                bits -= 8;
            }
        }
        if bits > 0 {
            out.push((acc & 0xFF) as u8);
        }
        out
    }

    /// Pack codes LSB-first with the GIF variable-width schedule: width
    /// starts at mcs+1, resets on clear, and grows after a dictionary entry
    /// is added when the next code reaches 2^width (12-bit cap). Mirrors
    /// `decode_lzw`, so hand-built literal streams stay readable across
    /// width boundaries.
    fn pack_codes_gif(codes: &[u16], mcs: u8) -> Vec<u8> {
        let cc = 1u16 << mcs;
        let eoi = cc + 1;
        let mut width = mcs + 1;
        let mut next = cc + 2;
        let mut prev = false;
        let mut out = Vec::new();
        let mut acc = 0u32;
        let mut bits = 0u32;
        for &c in codes {
            acc |= u32::from(c) << bits;
            bits += u32::from(width);
            while bits >= 8 {
                out.push((acc & 0xFF) as u8);
                acc >>= 8;
                bits -= 8;
            }
            if c == cc {
                width = mcs + 1;
                next = cc + 2;
                prev = false;
            } else if c != eoi {
                if prev && next < 4096 {
                    next += 1;
                    if next == (1u16 << width) && width < 12 {
                        width += 1;
                    }
                }
                prev = true;
            }
        }
        if bits > 0 {
            out.push((acc & 0xFF) as u8);
        }
        out
    }

    fn lcg(seed: &mut u64) -> u8 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 33) as u8
    }

    // --- LZW layer ---------------------------------------------------------

    #[test]
    fn lzw_1x1_fixture_clear_pixel_eoi() {
        let out = decode_lzw(2, &[0x44, 0x01], 1, &Limits::default());
        assert_eq!(out.indices, vec![0]);
        assert!(out.complete);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
    }

    #[test]
    fn lzw_literal_stream_width_growth() {
        // mcs=2: literals + dictionary codes across the 3->4 bit boundary.
        // Codes: CC, 0, 1, 0, 1, 0, 1, ... dictionary builds 6,7,8...
        let mut codes = vec![4u16, 0, 1];
        for _ in 0..20 {
            codes.push(0);
            codes.push(1);
        }
        codes.push(5);
        // Decode with a reference: build expected indices by simulating
        // the dictionary on literal-only input (all codes < cc here).
        let expected: Vec<u8> = codes[1..codes.len() - 1].iter().map(|&c| c as u8).collect();
        let data = pack_codes_gif(&codes, 2);
        let out = decode_lzw(2, &data, expected.len() as u64, &Limits::default());
        assert_eq!(out.indices, expected);
        assert!(out.complete, "{:?}", out.issues);
    }

    #[test]
    fn lzw_invalid_code_yields_partial() {
        // CC(4), literal 0, then code 7 while next is 6 -> invalid.
        let data = pack_codes(&[4, 0, 7], 3);
        let out = decode_lzw(2, &data, 4, &Limits::default());
        assert_eq!(out.indices, vec![0]);
        assert!(!out.complete);
        assert!(out.issues.iter().any(|i| i.code == "gif.lzw_invalid"));
    }

    #[test]
    fn lzw_truncated_and_missing_eoi() {
        // CC + literal 0, no EOI, 2 spare bits: output full but no EOI.
        let out = decode_lzw(2, &[0x04], 1, &Limits::default());
        assert_eq!(out.indices, vec![0]);
        assert!(!out.complete);
        assert!(out.issues.iter().any(|i| i.code == "gif.lzw_eoi" || i.code == "gif.lzw_truncated"));
        // Mid-code truncation with pixels still missing.
        let out = decode_lzw(2, &[0x44], 4, &Limits::default());
        assert_eq!(out.indices, vec![0]);
        assert!(!out.complete);
        assert!(out.issues.iter().any(|i| i.code == "gif.lzw_truncated"));
        // EOI before the expected count.
        let out = decode_lzw(2, &[0x44, 0x01], 4, &Limits::default());
        assert_eq!(out.indices, vec![0]);
        assert!(out.complete);
        assert!(out.issues.iter().any(|i| i.code == "gif.lzw_short"));
    }

    #[test]
    fn lzw_bad_code_sizes_and_caps() {
        for mcs in [0u8, 9, 255] {
            let out = decode_lzw(mcs, &[0x44, 0x01], 1, &Limits::default());
            assert!(out.indices.is_empty());
            assert!(out.issues.iter().any(|i| i.code == "gif.lzw_code_size"));
        }
        let small = Limits { max_inflate: 2, ..Limits::default() };
        let out = decode_lzw(2, &[0x44, 0x01], 4, &small);
        assert!(out.indices.is_empty());
        assert!(!out.issues.is_empty());
        // mcs=1 tolerated with a warning.
        let out = decode_lzw(1, &pack_codes(&[2, 0, 3], 2), 1, &Limits::default());
        assert_eq!(out.indices, vec![0]);
        assert!(out.issues.iter().any(|i| i.code == "gif.lzw_code_size" && i.severity == Severity::Warning));
    }

    #[test]
    fn lzw_extra_data_beyond_image() {
        // Two pixels offered for a 1-pixel image: capped + warned.
        let data = pack_codes(&[4, 0, 1, 5], 3);
        let out = decode_lzw(2, &data, 1, &Limits::default());
        assert_eq!(out.indices, vec![0]);
        assert!(out.issues.iter().any(|i| i.code == "gif.lzw_extra"));
    }

    // --- Frame walk --------------------------------------------------------

    #[test]
    fn decode_minimal_complete() {
        let img = decode_gif(&gif87a_minimal(), &Limits::default());
        assert_eq!((img.canvas_width, img.canvas_height), (1, 1));
        assert_eq!(img.frames.len(), 1);
        let f = &img.frames[0];
        assert_eq!(f.indices, vec![0]);
        assert!(f.complete, "{:?}", f.issues);
        assert_eq!(f.palette, vec![[0, 0, 0], [255, 255, 255]]);
        assert_eq!(f.min_code_size, 2);
        assert!(f.transparent.is_none());
    }

    #[test]
    fn decode_animated_tolerant_partial() {
        let img = decode_gif(&gif89a_animated(), &Limits::default());
        assert_eq!(img.frames.len(), 2);
        // Frame 0 stream decodes to four pixels but lacks EOI (fixture is
        // intentionally opaque garbage after the first codes).
        let f0 = &img.frames[0];
        assert_eq!(f0.indices.len(), 4);
        assert!(!f0.complete);
        assert_eq!(f0.delay_cs, 10);
        assert_eq!(f0.disposal, 1);
        assert!(f0.transparent.is_none());
        // Frame 1: LCT + interlace + GCE transparency.
        let f1 = &img.frames[1];
        assert_eq!(f1.palette, vec![[10, 20, 30], [40, 50, 60]]);
        assert!(f1.interlace);
        assert_eq!(f1.transparent, Some(3));
        assert_eq!(f1.disposal, 2);
        assert_eq!(f1.delay_cs, 20);
        assert!(!f1.complete);
    }

    #[test]
    fn decode_interlace_pass_order() {
        // 4x4, indices 0..15 row-major; interlaced source row order is
        // row0, row2, row1, row3. Literal-only stream at mcs=8 (width 9).
        let mut codes = vec![256u16];
        for row in [0usize, 2, 1, 3] {
            for x in 0..4 {
                codes.push((row * 4 + x) as u16);
            }
        }
        codes.push(257);
        let stream = pack_codes(&codes, 9);
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&lsd(4, 4, 0x83, 0, 0)); // GCT size 3 -> 16 entries
        let entries: Vec<[u8; 3]> = (0..16).map(|i| [i as u8, 0, 0]).collect();
        gif.extend_from_slice(&color_table(&entries));
        gif.extend_from_slice(&image_descriptor(0, 0, 4, 4, 0x40));
        gif.extend_from_slice(&image_data(8, &stream));
        gif.push(0x3B);
        let img = decode_gif(&gif, &Limits::default());
        let f = &img.frames[0];
        assert!(f.complete, "{:?}", f.issues);
        assert_eq!(f.indices, (0..16).collect::<Vec<u8>>());
    }

    #[test]
    fn decode_no_palette_and_truncation() {
        // No GCT, no LCT: indices decode, palette error reported.
        let mut gif = b"GIF87a".to_vec();
        gif.extend_from_slice(&lsd(1, 1, 0x00, 0, 0));
        gif.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
        gif.extend_from_slice(&image_data(2, &[0x44, 0x01]));
        gif.push(0x3B);
        let img = decode_gif(&gif, &Limits::default());
        assert_eq!(img.frames[0].indices, vec![0]);
        assert!(img.frames[0].issues.iter().any(|i| i.code == "gif.palette"));
        // Every truncation of the minimal fixture: total, never panics.
        let full = gif87a_minimal();
        for cut in 0..full.len() {
            let img = decode_gif(&full[..cut], &Limits::default());
            let _ = img.frames.len();
        }
    }

    #[test]
    fn decode_garbage_never_panics() {
        let mut seed = 0x5EEDu64;
        for _ in 0..60 {
            let n = (lcg(&mut seed) as usize) % 96 + 13;
            let mut bytes = b"GIF89a".to_vec();
            for _ in 13..n {
                bytes.push(lcg(&mut seed));
            }
            let img = decode_gif(&bytes, &Limits::default());
            let _ = preview_gif(&bytes, &PreviewLimits::default());
            assert!(img.canvas_width <= 65535);
        }
    }

    // --- Preview -----------------------------------------------------------

    #[test]
    fn preview_minimal_success() {
        let out = preview_gif(&gif87a_minimal(), &PreviewLimits::default());
        assert!(out.succeeded() && !out.partial, "{:?}", out.issues);
        let img = out.image.unwrap();
        assert_eq!((img.width, img.height), (1, 1));
        assert_eq!(img.rgba, vec![0, 0, 0, 255]);
    }

    #[test]
    fn preview_transparent_index_and_partial() {
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&lsd(1, 1, 0x80, 0, 0));
        gif.extend_from_slice(&color_table(&[[9, 8, 7], [255, 255, 255]]));
        gif.extend_from_slice(&gce(0, false, true, 0, 0));
        gif.extend_from_slice(&image_descriptor(0, 0, 1, 1, 0x00));
        gif.extend_from_slice(&image_data(2, &[0x44, 0x01]));
        gif.push(0x3B);
        let out = preview_gif(&gif, &PreviewLimits::default());
        assert!(out.succeeded());
        assert_eq!(out.image.unwrap().rgba, vec![0, 0, 0, 0]); // transparent
        // Truncated stream -> partial preview, still an image.
        let full = gif87a_minimal();
        let cut = full.len() - 2;
        let out = preview_gif(&full[..cut], &PreviewLimits::default());
        assert!(out.succeeded() && out.partial);
    }

    #[test]
    fn preview_downscale_and_adapter_dispatch() {
        // 4x4 canvas under a 2-side cap -> deterministic 2x2 downscale.
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&lsd(4, 4, 0x80, 0, 0));
        gif.extend_from_slice(&color_table(&[[10, 20, 30], [200, 100, 50]]));
        let codes: Vec<u16> = std::iter::once(256u16)
            .chain((0..16).map(|i| (i % 2) as u16))
            .chain(std::iter::once(257))
            .collect();
        gif.extend_from_slice(&image_descriptor(0, 0, 4, 4, 0x00));
        gif.extend_from_slice(&image_data(8, &pack_codes(&codes, 9)));
        gif.push(0x3B);
        let lim = PreviewLimits { max_side: 2, ..PreviewLimits::default() };
        let out = preview_gif(&gif, &lim);
        let img = out.image.as_ref().unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        // Adapter entry point agrees with the free function.
        let doc = Document::new(Arc::from(gif.clone()));
        let via = GifAdapter.preview(&doc, &lim);
        assert_eq!(via.image, out.image);
        // Animated preview notes the first-frame limitation.
        let out = preview_gif(&gif89a_animated(), &PreviewLimits::default());
        assert!(out.issues.iter().any(|i| i.code == "gif.preview" && i.message.contains("first frame")));
    }

    // --- Stream raw access ---------------------------------------------------

    #[test]
    fn stream_read_replace_roundtrip() {
        let bytes = gif87a_minimal();
        let mut ed = editor_for(&bytes);
        assert_eq!(read_lzw_stream(&ed, "gif/image").unwrap(), vec![0x44, 0x01]);
        // CC, literal 1, EOI at width 3 -> pixel index 1.
        let new_stream = pack_codes(&[4, 1, 5], 3);
        replace_lzw_stream(&mut ed, "gif/image", &new_stream).unwrap();
        let fresh = ed.materialize().unwrap();
        let img = decode_gif(&fresh, &Limits::default());
        assert_eq!(img.frames[0].indices, vec![1]);
        assert!(img.frames[0].complete);
        // Tree was resynced: the payload node still resolves.
        assert_eq!(read_lzw_stream(&ed, "gif/image").unwrap(), new_stream);
        // One undo restores the pristine file.
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn stream_replace_rechunks_over_255() {
        let mut ed = editor_for(&gif87a_minimal());
        let codes = vec![0xABu8; 300];
        replace_lzw_stream(&mut ed, "gif/image", &codes).unwrap();
        let fresh = ed.materialize().unwrap();
        let out = parse_gif(&fresh, &Limits::default());
        // lzw_data now holds two sub-blocks (255 + 45) + terminator.
        let Some(PathTarget::Node(nid)) = out.tree.resolve_path("gif/image/image_data/lzw_data") else { panic!() };
        let node = out.tree.node(nid).unwrap();
        assert_eq!(node.span.len, 1 + 255 + 1 + 45 + 1);
        assert_eq!(read_lzw_stream(&editor_for(&fresh), "gif/image").unwrap(), codes);
        // Empty stream is a bare terminator (valid, decodes to nothing).
        replace_lzw_stream(&mut ed, "gif/image", &[]).unwrap();
        assert_eq!(read_lzw_stream(&ed, "gif/image").unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn stream_access_refusals() {
        let mut ed = editor_for(&gif87a_minimal());
        assert!(read_lzw_stream(&ed, "gif/nonexistent").is_err());
        assert!(replace_lzw_stream(&mut ed, "gif/image[3]", &[0x44]).is_err());
        // Truncated chain: read refuses instead of guessing.
        let full = gif87a_minimal();
        let cut = &full[..full.len() - 2]; // drop the terminator and trailer
        let ed2 = editor_for(cut);
        assert!(read_lzw_stream(&ed2, "gif/image").is_err());
    }

    // --- Differential oracles (feature oracle-gif) ---------------------------

    #[cfg(feature = "oracle-gif")]
    #[test]
    fn oracle_weezl_lzw_agreement() {
        for mcs in 2u8..=8 {
            for len in [1usize, 2, 100, 1000, 5000] {
                let mut seed = 0xC0FFEEu64 ^ u64::from(mcs) ^ len as u64;
                let mask = ((1u32 << mcs.min(8)) - 1) as u8;
                let indices: Vec<u8> = (0..len).map(|_| lcg(&mut seed) & mask).collect();
                let encoded = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, mcs)
                    .encode(&indices)
                    .expect("weezl encodes valid indices");
                let out = decode_lzw(mcs, &encoded, len as u64, &Limits::default());
                assert_eq!(out.indices, indices, "mcs {mcs} len {len}");
                assert!(out.complete, "mcs {mcs} len {len}: {:?}", out.issues);
                // And weezl decodes what it encoded (sanity on the fixture).
                let back = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, mcs)
                    .decode(&encoded)
                    .expect("weezl round-trip");
                assert_eq!(back, indices);
            }
        }
    }

    #[cfg(feature = "oracle-gif")]
    #[test]
    fn oracle_gif_crate_frame_agreement() {
        // Build a fully valid 2-frame GIF with weezl-encoded streams.
        let mut seed = 42u64;
        let f0: Vec<u8> = (0..16).map(|_| lcg(&mut seed) % 4).collect();
        let f1: Vec<u8> = (0..16).map(|_| lcg(&mut seed) % 2).collect();
        let s0 = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 2).encode(&f0).unwrap();
        let s1 = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 2).encode(&f1).unwrap();
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&lsd(4, 4, 0x81, 0, 0));
        gif.extend_from_slice(&color_table(&[[0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]]));
        gif.extend_from_slice(&netscape(0));
        gif.extend_from_slice(&gce(1, false, false, 10, 0));
        gif.extend_from_slice(&image_descriptor(0, 0, 4, 4, 0x00));
        gif.extend_from_slice(&image_data(2, &s0));
        gif.extend_from_slice(&gce(2, false, true, 20, 3));
        gif.extend_from_slice(&image_descriptor(0, 0, 4, 4, 0x80));
        gif.extend_from_slice(&color_table(&[[10, 20, 30], [40, 50, 60]]));
        gif.extend_from_slice(&image_data(2, &s1));
        gif.push(0x3B);

        let ours = decode_gif(&gif, &Limits::default());
        assert_eq!(ours.frames.len(), 2);
        assert!(ours.frames.iter().all(|f| f.complete), "{:?}", ours.issues);
        assert_eq!(ours.frames[0].indices, f0);
        assert_eq!(ours.frames[1].indices, f1);

        let mut decoder = gif::DecodeOptions::new().read_info(&gif[..]).expect("gif crate accepts the fixture");
        let mut theirs = Vec::new();
        while let Some(frame) = decoder.read_next_frame().expect("gif crate frame") {
            theirs.push(frame.buffer.to_vec());
        }
        assert_eq!(theirs, vec![f0, f1]);
        // Preview of a valid animation succeeds (first frame).
        let out = preview_gif(&gif, &PreviewLimits::default());
        assert!(out.succeeded() && !out.partial, "{:?}", out.issues);
    }
}
