//! VP8L lossless bitstream structural access (F044; inventory W13–W19;
//! spec S15 — WebP lossless bitstream specification).
//!
//! Walks a COMPLETE VP8L chunk payload bit-wise, LSB-first (the core
//! `BitReader` is MSB-first/right-aligned — D034 — so this module owns a
//! small LSB reader). Exposed under the VP8L chunk node:
//!
//! - header fields: `signature` (0x2F), `width_minus_one` / `height_minus_one`
//!   (14-bit cross-byte runs), `alpha_is_used`, `version` (3 bits, must be 0);
//! - `transform[i]` nodes (predictor / cross-color / subtract-green /
//!   color-indexing) with their parameter bits and an opaque `data` child
//!   spanning each nested sub-image;
//! - `color_cache_used` / `color_cache_bits` fields;
//! - `entropy_image` node when meta (spatial) prefix coding is used;
//! - `huffman[g]` nodes — one per prefix-code group — carrying the five
//!   codes (green+length+cache, red, blue, alpha, distance) as fields
//!   (`*_simple`, `*_num_symbols`, `*_code_lengths`), never node arrays;
//! - `lz77` payload span: the top-level prefix-coded pixel stream stays
//!   OPAQUE (decoding it is F046).
//!
//! Nested sub-images (transform data, entropy image) ARE entropy-walked —
//! their Huffman codes are read and their LZ77 stream is symbol-counted to
//! find its exact end (pixel budget: `limits.max_inflate / 4`). Only literal
//! green/red values are tracked (for the meta group count); no pixels are
//! stored, no transforms applied. Backward-reference distance validity is a
//! decode concern (F046), not a structural one.
//!
//! Spans are byte-rounded outward (bit structures share boundary bytes);
//! exact bit positions are recoverable from the field bit offsets. Problems
//! become `webp.vp8l.*` issues — never repairs, never panics, never dropped
//! bytes: the chunk's whole-payload `data` node always covers everything.

use rasterweave_core::limits::{to_usize, LimitError, Limits};
use rasterweave_core::tree::{Field, FieldValue, NodeFlags, NodeId, NodeKind, Span, TreeBuilder};
use rasterweave_core::validation::{Issue, Severity};

/// Why a walk stopped; the remainder stays verbatim in the `data` node.
pub(crate) enum Stop {
    Trunc,
    Bad(&'static str, String),
    Limit(LimitError),
}

pub(crate) type WRes<T> = Result<T, Stop>;

pub(crate) fn bad(code: &'static str, msg: impl Into<String>) -> Stop {
    Stop::Bad(code, msg.into())
}

// ---------------------------------------------------------------------------
// LSB-first bit reader (spec S15 §1: bits of each byte are read LSB-first)
// ---------------------------------------------------------------------------

pub(crate) struct LsbReader<'a> {
    b: &'a [u8],
    /// Bit position from the payload start.
    pub(crate) pos: u64,
}

impl<'a> LsbReader<'a> {
    pub(crate) fn new(b: &'a [u8]) -> Self {
        Self { b, pos: 0 }
    }

    pub(crate) fn total_bits(&self) -> u64 {
        self.b.len() as u64 * 8
    }

    /// Read `n` (≤ 32) bits LSB-first; `None` on truncation (pos unchanged).
    pub(crate) fn read(&mut self, n: u32) -> Option<u64> {
        let end = self.pos.checked_add(u64::from(n))?;
        if end > self.total_bits() {
            return None;
        }
        let mut v = 0u64;
        let mut got = 0u32;
        let mut p = self.pos;
        while got < n {
            let byte = u64::from(self.b[(p / 8) as usize]);
            let shift = (p % 8) as u32;
            let take = (8 - shift).min(n - got);
            v |= ((byte >> shift) & ((1u64 << take) - 1)) << got;
            got += take;
            p += u64::from(take);
        }
        self.pos = end;
        Some(v)
    }
}

/// Byte-rounded file span of a bit run (payload-relative bits → file bytes).
pub(crate) fn bspan(base: u64, start_bit: u64, end_bit: u64) -> Span {
    let s = start_bit / 8;
    let e = end_bit.div_ceil(8);
    Span::new(base + s, e.saturating_sub(s))
}

pub(crate) fn div_round_up(n: u64, d: u64) -> u64 {
    n.div_ceil(d)
}

// ---------------------------------------------------------------------------
// Canonical prefix codes (spec S15 §6.2.1)
// ---------------------------------------------------------------------------

pub(crate) struct HuffCode {
    counts: [u16; 16],
    symbols: Vec<u16>,
    /// Single-leaf tree: decodes with zero bits.
    single: Option<u16>,
}

impl HuffCode {
    /// Build from code lengths. The tree must be full (Kraft sum == 1),
    /// except the single-leaf case (one length of 1, the rest 0).
    pub(crate) fn build(lengths: &[u8]) -> WRes<Self> {
        let mut counts = [0u16; 16];
        let mut nonzero = 0usize;
        let mut kraft = 0u32;
        for &l in lengths {
            if l > 15 {
                return Err(bad("code_length", "prefix code length exceeds 15"));
            }
            if l > 0 {
                counts[l as usize] += 1;
                nonzero += 1;
                kraft += 1 << (15 - l);
            }
        }
        if nonzero == 0 {
            return Err(bad("code_length", "empty prefix code (no coded symbols)"));
        }
        if nonzero == 1 && counts[1] == 1 {
            let sym = lengths.iter().position(|&l| l == 1).unwrap_or(0) as u16;
            return Ok(Self { counts, symbols: vec![sym], single: Some(sym) });
        }
        if kraft != 1 << 15 {
            return Err(bad("code_length", "prefix code is not a full binary tree (Kraft sum != 1)"));
        }
        let mut offs = [0u16; 16];
        for i in 1..15 {
            offs[i + 1] = offs[i] + counts[i];
        }
        let mut symbols = vec![0u16; nonzero];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                symbols[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Ok(Self { counts, symbols, single: None })
    }

    /// Canonical incremental decode (counts/first-code per length).
    pub(crate) fn decode(&self, r: &mut LsbReader<'_>) -> Option<u16> {
        if let Some(s) = self.single {
            return Some(s);
        }
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=15usize {
            code |= r.read(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - first < count {
                return self.symbols.get((index + (code - first)) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

const CODE_LENGTH_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

pub(crate) struct CodeInfo {
    start_bit: u64,
    end_bit: u64,
    simple: bool,
    lengths: Vec<u8>,
    num_symbols: u64,
}

struct Group {
    codes: [HuffCode; 5],
}

const CODE_NAMES: [&str; 5] = ["green", "red", "blue", "alpha", "distance"];

pub(crate) struct Ctx<'a> {
    pub(crate) r: LsbReader<'a>,
    pub(crate) base: u64,
    pub(crate) limits: &'a Limits,
    /// Remaining nested-image pixels (inflation-style work budget).
    pub(crate) pixel_budget: u64,
    /// Cumulative derived code-length bytes (allocation budget).
    pub(crate) derived_alloc: u64,
}

impl Ctx<'_> {
    pub(crate) fn bits(&mut self, n: u32) -> WRes<u64> {
        self.r.read(n).ok_or(Stop::Trunc)
    }

    pub(crate) fn charge_lengths(&mut self, n: usize) -> WRes<()> {
        self.derived_alloc = self.derived_alloc.saturating_add(n as u64);
        if self.derived_alloc > self.limits.max_alloc {
            return Err(Stop::Limit(LimitError::AllocationTooLarge { requested: self.derived_alloc, max: self.limits.max_alloc }));
        }
        Ok(())
    }

    /// One prefix code (simple or normal), spec §6.2.1.
    pub(crate) fn prefix_code(&mut self, alphabet: usize) -> WRes<(HuffCode, CodeInfo)> {
        let start_bit = self.r.pos;
        let simple = self.bits(1)? == 1;
        let mut lengths = vec![0u8; alphabet];
        let code = if simple {
            let num_symbols = self.bits(1)? + 1;
            let is_first_8bits = self.bits(1)? == 1;
            let sym0 = self.bits(if is_first_8bits { 8 } else { 1 })? as usize;
            if sym0 >= alphabet {
                return Err(bad("symbol_range", format!("simple-code symbol {sym0} outside alphabet {alphabet}")));
            }
            lengths[sym0] = 1;
            if num_symbols == 2 {
                let sym1 = self.bits(8)? as usize;
                if sym1 >= alphabet {
                    return Err(bad("symbol_range", format!("simple-code symbol {sym1} outside alphabet {alphabet}")));
                }
                if sym1 == sym0 {
                    // Duplicate symbols are allowed (spec: inefficient but
                    // legal): both 1-bit codes map to the same symbol.
                    let mut counts = [0u16; 16];
                    counts[1] = 2;
                    HuffCode { counts, symbols: vec![sym0 as u16, sym0 as u16], single: None }
                } else {
                    lengths[sym1] = 1;
                    HuffCode::build(&lengths)?
                }
            } else {
                HuffCode::build(&lengths)?
            }
        } else {
            let num_code_lengths = 4 + self.bits(4)? as usize;
            let mut cl_lengths = [0u8; 19];
            for &slot in CODE_LENGTH_ORDER.iter().take(num_code_lengths) {
                cl_lengths[slot] = self.bits(3)? as u8;
            }
            let cl_code = HuffCode::build(&cl_lengths)?;
            let max_symbol = if self.bits(1)? == 1 {
                let length_nbits = 2 + 2 * self.bits(3)? as u32;
                2 + self.bits(length_nbits)?
            } else {
                alphabet as u64
            };
            if max_symbol > alphabet as u64 {
                return Err(bad("max_symbol", format!("max_symbol {max_symbol} exceeds alphabet {alphabet}")));
            }
            let mut sym = 0usize;
            let mut prev_code_len = 8u8;
            while sym < alphabet {
                let cl = cl_code.decode(&mut self.r).ok_or(Stop::Trunc)?;
                if cl < 16 {
                    lengths[sym] = cl as u8;
                    sym += 1;
                    if cl != 0 {
                        prev_code_len = cl as u8;
                    }
                } else {
                    let (extra, offset, use_prev) = match cl {
                        16 => (2u32, 3usize, true),
                        17 => (3, 3, false),
                        _ => (7, 11, false), // 18
                    };
                    let repeat = offset + self.bits(extra)? as usize;
                    if sym + repeat > alphabet {
                        return Err(bad("code_length_repeat", "code-length repeat runs past the alphabet"));
                    }
                    let len = if use_prev { prev_code_len } else { 0 };
                    for _ in 0..repeat {
                        lengths[sym] = len;
                        sym += 1;
                    }
                }
                if sym as u64 >= max_symbol {
                    break;
                }
            }
            HuffCode::build(&lengths)?
        };
        self.charge_lengths(lengths.len())?;
        let num_symbols = lengths.iter().filter(|&&l| l > 0).count() as u64;
        let info = CodeInfo { start_bit, end_bit: self.r.pos, simple, lengths, num_symbols };
        Ok((code, info))
    }

    /// Color-cache info (spec §5.2.3): flag, then 4 bits in [1..11].
    pub(crate) fn color_cache(&mut self) -> WRes<Option<u64>> {
        if self.bits(1)? == 0 {
            return Ok(None);
        }
        let bits = self.bits(4)?;
        if !(1..=11).contains(&bits) {
            return Err(bad("cache_bits", format!("color_cache_code_bits {bits} outside the allowed range 1..=11")));
        }
        Ok(Some(bits))
    }

    /// LZ77 prefix value (spec §5.2.2): prefix code + extra bits.
    pub(crate) fn prefix_value(&mut self, prefix_code: u64) -> WRes<u64> {
        if prefix_code < 4 {
            return Ok(prefix_code + 1);
        }
        let extra_bits = ((prefix_code - 2) >> 1) as u32;
        let offset = (2 + (prefix_code & 1)) << extra_bits;
        Ok(offset + self.bits(extra_bits)? + 1)
    }

    /// Symbol-count a nested image's LZ77 stream to its exact end. Returns
    /// the largest literal meta value (red << 8 | green) when `track_meta`.
    fn nested_pixels(&mut self, group: &Group, total: u64, track_meta: bool) -> WRes<u64> {
        let [green, red, blue, alpha, dist] = &group.codes;
        let mut pixels = 0u64;
        let mut max_meta = 0u64;
        while pixels < total {
            if self.pixel_budget == 0 {
                return Err(Stop::Limit(LimitError::InflateTooLarge { total: self.limits.max_inflate / 4, max: self.limits.max_inflate / 4 }));
            }
            let s = green.decode(&mut self.r).ok_or(Stop::Trunc)?;
            if s < 256 {
                let rv = red.decode(&mut self.r).ok_or(Stop::Trunc)?;
                let _bv = blue.decode(&mut self.r).ok_or(Stop::Trunc)?;
                let _av = alpha.decode(&mut self.r).ok_or(Stop::Trunc)?;
                pixels += 1;
                self.pixel_budget -= 1;
                if track_meta {
                    max_meta = max_meta.max((u64::from(rv) << 8) | u64::from(s));
                }
            } else if s < 256 + 24 {
                let length = self.prefix_value(u64::from(s) - 256)?;
                let dsym = dist.decode(&mut self.r).ok_or(Stop::Trunc)?;
                let _distance = self.prefix_value(u64::from(dsym))?;
                if pixels + length > total {
                    return Err(bad("lz77_overshoot", "backward reference runs past the image's pixel count"));
                }
                pixels += length;
                self.pixel_budget = self.pixel_budget.saturating_sub(length);
            } else {
                pixels += 1; // color-cache code
                self.pixel_budget -= 1;
            }
        }
        Ok(max_meta)
    }

    /// One nested entropy-coded image (no transforms, no meta prefix):
    /// color-cache info + one prefix-code group + LZ77 pixel walk.
    fn nested_image(&mut self, xsize: u64, ysize: u64, track_meta: bool) -> WRes<u64> {
        let total = xsize.checked_mul(ysize).ok_or(Stop::Limit(LimitError::Overflow { what: "vp8l nested image size" }))?;
        let cache_bits = self.color_cache()?;
        let green_alpha = 256 + 24 + cache_bits.map_or(0, |b| 1usize << b);
        let mut codes = Vec::with_capacity(5);
        for i in 0..5 {
            let alphabet = if i == 0 { green_alpha } else if i == 4 { 40 } else { 256 };
            let (c, _info) = self.prefix_code(alphabet)?;
            codes.push(c);
        }
        let group = Group { codes: [codes.remove(0), codes.remove(0), codes.remove(0), codes.remove(0), codes.remove(0)] };
        self.nested_pixels(&group, total, track_meta)
    }
}

// ---------------------------------------------------------------------------
// Tree attachment
// ---------------------------------------------------------------------------

fn add_node(
    b: &mut TreeBuilder,
    parent: NodeId,
    kind: NodeKind,
    label: &str,
    span: Span,
    node_count: &mut u64,
    limits: &Limits,
) -> WRes<NodeId> {
    if *node_count + 1 > limits.max_nodes {
        return Err(Stop::Limit(LimitError::TooManyNodes { count: *node_count + 1, max: limits.max_nodes }));
    }
    let id = b.add_node(parent, kind, label, span, NodeFlags::default()).map_err(|_| bad("tree", "node insertion failed"))?;
    *node_count += 1;
    Ok(id)
}

fn bits_field(name: &str, base: u64, start_bit: u64, raw: u64, width: u8) -> Field {
    Field::new(name, bspan(base, start_bit, start_bit + u64::from(width)), FieldValue::Bits { raw, width })
        .with_bit_offset((start_bit % 8) as u8)
}

/// Walk a complete VP8L payload and attach its structure to the chunk node.
/// The whole-payload `data` node is added by the caller afterwards, so every
/// byte stays covered no matter where the walk stops.
pub(crate) fn attach_vp8l(
    b: &mut TreeBuilder,
    node: NodeId,
    bytes: &[u8],
    at: u64,
    size: u64,
    limits: &Limits,
    issues: &mut Vec<Issue>,
    node_count: &mut u64,
) {
    let Ok(start) = to_usize(at) else { return };
    let Ok(end) = to_usize(at + size) else { return };
    let Some(payload) = bytes.get(start..end) else { return };
    let mut ctx = Ctx {
        r: LsbReader::new(payload),
        base: at,
        limits,
        pixel_budget: limits.max_inflate / 4,
        derived_alloc: 0,
    };
    if let Err(stop) = walk_top(b, node, &mut ctx, issues, node_count) {
        report(issues, &ctx, stop);
    }
}

fn report(issues: &mut Vec<Issue>, ctx: &Ctx<'_>, stop: Stop) {
    let pos = ctx.r.pos.min(ctx.r.total_bits());
    let span = bspan(ctx.base, pos, (pos + 1).min(ctx.r.total_bits()));
    match stop {
        Stop::Trunc => issues.push(Issue::new(Severity::Error, "webp.vp8l.truncated", "VP8L bitstream ends mid-structure; remainder preserved verbatim").at_span(span)),
        Stop::Bad(code, msg) => issues.push(Issue::new(Severity::Error, &format!("webp.vp8l.{code}"), msg).at_span(span)),
        Stop::Limit(e) => issues.push(e.into()),
    }
}

fn walk_top(b: &mut TreeBuilder, node: NodeId, ctx: &mut Ctx<'_>, issues: &mut Vec<Issue>, node_count: &mut u64) -> WRes<()> {
    let base = ctx.base;
    // Header (spec §3): signature, 14-bit dims minus one, alpha hint, version.
    let sig = ctx.bits(8)?;
    let _ = b.add_field(node, Field::new("signature", Span::new(base, 1), FieldValue::U8(sig as u8)));
    if sig != 0x2F {
        return Err(bad("signature", format!("VP8L signature {sig:#04x} != 0x2F; payload kept verbatim")));
    }
    let w1 = ctx.bits(14)?;
    let h1 = ctx.bits(14)?;
    let alpha = ctx.bits(1)?;
    let version = ctx.bits(3)?;
    let _ = b.add_field(node, bits_field("width_minus_one", base, 8, w1, 14));
    let _ = b.add_field(node, bits_field("height_minus_one", base, 22, h1, 14));
    let _ = b.add_field(node, bits_field("alpha_is_used", base, 36, alpha, 1));
    let _ = b.add_field(node, bits_field("version", base, 37, version, 3));
    if version != 0 {
        issues.push(Issue::new(Severity::Error, "webp.vp8l.version", format!("VP8L version_number {version} != 0 (spec requires 0); preserved")).at_span(bspan(base, 37, 40)));
    }
    let mut xsize = w1 + 1;
    let ysize = h1 + 1;

    // Transform list (spec §4): each type at most once, max four. The
    // data is walked first so the node span is known when it is added.
    let mut seen = 0u8;
    while ctx.bits(1)? == 1 {
        if seen.count_ones() >= 4 {
            return Err(bad("transform_count", "more than four transforms (each type is allowed only once)"));
        }
        let t = ctx.bits(2)?;
        if seen & (1 << t) != 0 {
            return Err(bad("transform_duplicate", format!("transform type {t} appears twice (each type is allowed only once)")));
        }
        seen |= 1 << t;
        let type_bit = ctx.r.pos - 2;
        let mut param: Option<(u64, u8)> = None; // (raw bits, width)
        let mut img_start = ctx.r.pos;
        let mut has_data = false;
        match t {
            0 | 1 => {
                let sb_raw = ctx.bits(3)?;
                param = Some((sb_raw, 3));
                img_start = ctx.r.pos;
                has_data = true;
                let sb = sb_raw + 2;
                let tw = div_round_up(xsize, 1 << sb);
                let th = div_round_up(ysize, 1 << sb);
                ctx.nested_image(tw, th, false)?;
            }
            2 => {} // subtract-green carries no data
            _ => {
                let n_raw = ctx.bits(8)?;
                param = Some((n_raw, 8));
                img_start = ctx.r.pos;
                has_data = true;
                let n = n_raw + 1;
                ctx.nested_image(n, 1, false)?;
                let width_bits = if n <= 2 { 3 } else if n <= 4 { 2 } else if n <= 16 { 1 } else { 0 };
                xsize = div_round_up(xsize, 1 << width_bits);
            }
        }
        let tn = add_node(b, node, NodeKind::Structure, "transform", bspan(base, type_bit, ctx.r.pos), node_count, ctx.limits)?;
        let _ = b.add_field(tn, bits_field("transform_type", base, type_bit, t, 2));
        if let Some((raw, width)) = param {
            let name = if width == 3 { "size_bits" } else { "color_table_size" };
            let _ = b.add_field(tn, bits_field(name, base, type_bit + 2, raw, width));
        }
        if has_data {
            let _ = add_node(b, tn, NodeKind::Payload, "data", bspan(base, img_start, ctx.r.pos), node_count, ctx.limits)?;
        }
    }

    // Color cache, then meta prefix codes (spec §5.2.3 / §6.2.2).
    let cache_bit = ctx.r.pos;
    let cache_bits = ctx.color_cache()?;
    let _ = b.add_field(node, bits_field("color_cache_used", base, cache_bit, u64::from(cache_bits.is_some()), 1));
    if let Some(cb) = cache_bits {
        let _ = b.add_field(node, bits_field("color_cache_bits", base, cache_bit + 1, cb, 4));
    }
    let mut num_groups = 1u64;
    if ctx.bits(1)? == 1 {
        let pb_raw = ctx.bits(3)?;
        let pb = pb_raw + 2;
        let e_start = ctx.r.pos - 3;
        let ew = div_round_up(xsize, 1 << pb);
        let eh = div_round_up(ysize, 1 << pb);
        let data_start = ctx.r.pos;
        let max_meta = ctx.nested_image(ew, eh, true)?;
        num_groups = max_meta + 1;
        let en = add_node(b, node, NodeKind::Structure, "entropy_image", bspan(base, e_start, ctx.r.pos), node_count, ctx.limits)?;
        let _ = b.add_field(en, bits_field("prefix_bits", base, e_start, pb_raw, 3));
        let _ = add_node(b, en, NodeKind::Payload, "data", bspan(base, data_start, ctx.r.pos), node_count, ctx.limits)?;
    }

    // Prefix-code groups: five codes each (spec §6.2).
    let green_alpha = 256 + 24 + cache_bits.map_or(0, |cb| 1usize << cb);
    for _g in 0..num_groups {
        let g_start = ctx.r.pos;
        let mut infos = Vec::with_capacity(5);
        for i in 0..5 {
            let alphabet = if i == 0 { green_alpha } else if i == 4 { 40 } else { 256 };
            let (_code, info) = ctx.prefix_code(alphabet)?;
            infos.push(info);
        }
        let hn = add_node(b, node, NodeKind::Structure, "huffman", bspan(base, g_start, ctx.r.pos), node_count, ctx.limits)?;
        for (name, info) in CODE_NAMES.iter().zip(&infos) {
            let span = bspan(base, info.start_bit, info.end_bit);
            let _ = b.add_field(hn, bits_field(&format!("{name}_simple"), base, info.start_bit, u64::from(info.simple), 1));
            let _ = b.add_field(hn, Field::new(format!("{name}_num_symbols"), span, FieldValue::U64(info.num_symbols)));
            let _ = b.add_field(hn, Field::new(format!("{name}_code_lengths"), span, FieldValue::Bytes(info.lengths.clone())));
        }
    }

    // The top-level LZ77 pixel stream stays opaque (F046 decodes it).
    if ctx.r.pos < ctx.r.total_bits() {
        let ln = add_node(b, node, NodeKind::Payload, "lz77", bspan(base, ctx.r.pos, ctx.r.total_bits()), node_count, ctx.limits)?;
        let _ = b.add_field(ln, Field::new("start_bit", bspan(base, ctx.r.pos, ctx.r.pos + 1), FieldValue::U64(ctx.r.pos)));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webp::fixture::{animated, chunk, riff, vp8l_cache, vp8l_data, vp8l_meta2, vp8l_normal, vp8l_transforms};
    use crate::webp::parse::{parse_webp, WebpAdapter};
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::ops::Editor;
    use rasterweave_core::tree::PathTarget;
    use std::sync::Arc;

    /// Parse + serialize must reproduce the input byte-for-byte.
    fn parse(bytes: &[u8]) -> rasterweave_core::adapter::ParseOutcome {
        let out = parse_webp(bytes, &Limits::default());
        let ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree.clone());
        assert_eq!(WebpAdapter.serialize(&ed).unwrap(), bytes, "round trip lost bytes");
        out
    }

    fn codes(out: &rasterweave_core::adapter::ParseOutcome) -> Vec<String> {
        out.issues.iter().map(|i| i.code.clone()).collect()
    }

    fn field(out: &rasterweave_core::adapter::ParseOutcome, path: &str) -> FieldValue {
        let Some(PathTarget::Field(n, i)) = out.tree.resolve_path(path) else { panic!("no field {path}") };
        out.tree.node(n).unwrap().fields[i].value.clone()
    }

    #[test]
    fn minimal_valid_stream_structure() {
        let bytes = riff(&chunk(b"VP8L", &vp8l_data()));
        let out = parse(&bytes);
        assert!(codes(&out).is_empty(), "{:?}", codes(&out));
        assert_eq!(field(&out, "webp/VP8L[0]/signature"), FieldValue::U8(0x2F));
        assert_eq!(field(&out, "webp/VP8L[0]/width_minus_one"), FieldValue::Bits { raw: 1, width: 14 });
        assert_eq!(field(&out, "webp/VP8L[0]/height_minus_one"), FieldValue::Bits { raw: 0, width: 14 });
        assert_eq!(field(&out, "webp/VP8L[0]/alpha_is_used"), FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, "webp/VP8L[0]/version"), FieldValue::Bits { raw: 0, width: 3 });
        assert_eq!(field(&out, "webp/VP8L[0]/color_cache_used"), FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, "webp/VP8L[0]/huffman[0]/green_simple"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, "webp/VP8L[0]/huffman[0]/green_num_symbols"), FieldValue::U64(1));
        assert_eq!(field(&out, "webp/VP8L[0]/huffman[0]/distance_num_symbols"), FieldValue::U64(1));
        // whole-payload data node still present; lz77 tail is opaque
        let Some(PathTarget::Node(d)) = out.tree.resolve_path("webp/VP8L[0]/data") else { panic!("data") };
        assert_eq!(out.tree.node(d).unwrap().span.len, vp8l_data().len() as u64);
        assert!(out.tree.resolve_path("webp/VP8L[0]/lz77").is_some());
    }

    #[test]
    fn transform_list_walks_nested_images() {
        let bytes = riff(&chunk(b"VP8L", &vp8l_transforms()));
        let out = parse(&bytes);
        assert!(codes(&out).is_empty(), "{:?}", codes(&out));
        assert_eq!(field(&out, "webp/VP8L[0]/transform[0]/transform_type"), FieldValue::Bits { raw: 2, width: 2 });
        assert_eq!(field(&out, "webp/VP8L[0]/transform[1]/transform_type"), FieldValue::Bits { raw: 3, width: 2 });
        assert_eq!(field(&out, "webp/VP8L[0]/transform[1]/color_table_size"), FieldValue::Bits { raw: 3, width: 8 });
        assert_eq!(field(&out, "webp/VP8L[0]/transform[2]/transform_type"), FieldValue::Bits { raw: 0, width: 2 });
        assert_eq!(field(&out, "webp/VP8L[0]/transform[2]/size_bits"), FieldValue::Bits { raw: 0, width: 3 });
        assert!(out.tree.resolve_path("webp/VP8L[0]/transform[1]/data").is_some());
        assert!(out.tree.resolve_path("webp/VP8L[0]/huffman[0]").is_some());
    }

    #[test]
    fn normal_code_length_tree() {
        let bytes = riff(&chunk(b"VP8L", &vp8l_normal()));
        let out = parse(&bytes);
        assert!(codes(&out).is_empty(), "{:?}", codes(&out));
        assert_eq!(field(&out, "webp/VP8L[0]/huffman[0]/green_simple"), FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, "webp/VP8L[0]/huffman[0]/green_num_symbols"), FieldValue::U64(2));
        let FieldValue::Bytes(lengths) = field(&out, "webp/VP8L[0]/huffman[0]/green_code_lengths") else { panic!("lengths") };
        assert_eq!(lengths[0], 1);
        assert_eq!(lengths[1], 1);
    }

    #[test]
    fn meta_prefix_two_groups() {
        let bytes = riff(&chunk(b"VP8L", &vp8l_meta2()));
        let out = parse(&bytes);
        assert!(codes(&out).is_empty(), "{:?}", codes(&out));
        assert!(out.tree.resolve_path("webp/VP8L[0]/entropy_image").is_some());
        assert_eq!(field(&out, "webp/VP8L[0]/entropy_image/prefix_bits"), FieldValue::Bits { raw: 0, width: 3 });
        assert!(out.tree.resolve_path("webp/VP8L[0]/huffman[0]").is_some());
        assert!(out.tree.resolve_path("webp/VP8L[0]/huffman[1]").is_some());
        assert!(out.tree.resolve_path("webp/VP8L[0]/huffman[2]").is_none());
    }

    #[test]
    fn color_cache_fields() {
        let bytes = riff(&chunk(b"VP8L", &vp8l_cache()));
        let out = parse(&bytes);
        assert!(codes(&out).is_empty(), "{:?}", codes(&out));
        assert_eq!(field(&out, "webp/VP8L[0]/color_cache_used"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, "webp/VP8L[0]/color_cache_bits"), FieldValue::Bits { raw: 4, width: 4 });
        let FieldValue::Bytes(lengths) = field(&out, "webp/VP8L[0]/huffman[0]/green_code_lengths") else { panic!("lengths") };
        assert_eq!(lengths.len(), 256 + 24 + 16);
    }

    #[test]
    fn bad_signature_version_cache_are_issues_not_repairs() {
        let mut p = vp8l_data();
        p[0] = 0x2E;
        let bytes = riff(&chunk(b"VP8L", &p));
        let out = parse(&bytes);
        assert!(codes(&out).contains(&"webp.vp8l.signature".to_string()));
        assert!(out.tree.resolve_path("webp/VP8L[0]/huffman[0]").is_none());

        let mut p = vp8l_data();
        p[4] |= 0b1010_0000; // version = 5
        let bytes = riff(&chunk(b"VP8L", &p));
        let out = parse(&bytes);
        assert!(codes(&out).contains(&"webp.vp8l.version".to_string()));
        assert_eq!(field(&out, "webp/VP8L[0]/version"), FieldValue::Bits { raw: 5, width: 3 });

        // cache flag set with cache_bits = 0 (invalid)
        let mut p = vp8l_data();
        p[5] = (p[5] | 0b0000_0010) & !0b0000_1000;
        let bytes = riff(&chunk(b"VP8L", &p));
        let out = parse(&bytes);
        assert!(codes(&out).contains(&"webp.vp8l.cache_bits".to_string()));
    }

    #[test]
    fn every_truncation_cut_is_byte_preserving() {
        for fixture in [vp8l_data(), vp8l_transforms(), vp8l_normal(), vp8l_meta2(), vp8l_cache()] {
            let full = riff(&chunk(b"VP8L", &fixture));
            for cut in 0..full.len() {
                let bytes = &full[..cut];
                let out = parse(bytes);
                if cut >= 20 && cut < 20 + fixture.len() {
                    // inside the declared payload region the walk must complain
                    // (a cut removing only the parity pad leaves a complete chunk)
                    let cs = codes(&out);
                    assert!(cs.iter().any(|c| c.starts_with("webp.vp8l.") || c == "webp.chunk_size" || c == "webp.truncated"), "cut {cut}: {cs:?}");
                }
            }
        }
    }

    #[test]
    fn nested_anmf_vp8l_gets_structure() {
        let out = parse(&animated());
        assert!(out.tree.resolve_path("webp/ANMF[0]/VP8L[0]/huffman[0]").is_some());
        assert_eq!(field(&out, "webp/ANMF[0]/VP8L[0]/signature"), FieldValue::U8(0x2F));
    }

    #[test]
    fn duplicate_transform_is_an_issue() {
        // two subtract-green transforms: present, type 2, present, type 2, end
        let mut bw = crate::webp::fixture::BitWriter::new();
        crate::webp::fixture::write_header(&mut bw, 1, 0, 0, 0);
        bw.push(1, 1); bw.push(2, 2);
        bw.push(1, 1); bw.push(2, 2);
        bw.push(0, 1);
        let bytes = riff(&chunk(b"VP8L", &bw.finish()));
        let out = parse(&bytes);
        assert!(codes(&out).contains(&"webp.vp8l.transform_duplicate".to_string()));
    }
}

