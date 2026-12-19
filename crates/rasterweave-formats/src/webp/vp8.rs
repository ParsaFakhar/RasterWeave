//! VP8 lossy bitstream structural access (F045; inventory W08–W12;
//! spec S16 — RFC 6386, Annex A §19.1–19.2 syntax + §20.2 reference
//! bool decoder).
//!
//! Walks a COMPLETE `VP8 ` chunk payload:
//!
//! - raw frame tag fields: `frame_type` (0 = keyframe), `version`,
//!   `show_frame`, `first_partition_size` (19-bit cross-byte run);
//! - keyframe uncompressed header: `start_code` (9D 01 2A), `width` /
//!   `height` (14-bit cross-byte runs), `horizontal_scale` /
//!   `vertical_scale` (2 bits each);
//! - `partition[0]` is the first (header/prediction) partition;
//!   `partition[1..=n]` are the n = 1<<log2 coefficient partitions, each
//!   with an opaque `data` payload child. For n > 1 the first n-1 sizes
//!   (`partition_size_1..7`, raw uint24 LE) sit right AFTER partition 0
//!   (RFC 6386 §3/§9.5; libwebp `ParsePartitions`); the last coefficient
//!   partition is the remainder;
//! - `partition[0]/header`: the bool-coded frame header interpreted
//!   through RFC 6386 Annex A §19.2 up to `refresh_entropy_probs` /
//!   the interframe reference flags — color space, segmentation (map /
//!   feature data / tree probs), loop filter + deltas, partition count,
//!   dequantization indices. The walk STOPS before `token_prob_update()`
//!   (its 1056 context-dependent update flags need the full probability
//!   table — F046); the rest of partition 0 stays opaque in `data`.
//!
//! Bool-coded fields are INTERPRETATIONS: their spans are the byte-rounded
//! partition-0 region consumed while reading them (approximate — bool
//! coding has no byte-addressable bit positions). Typed `SetField` on them
//! is refused in every mode (`fields.rs`); raw ops on the partition payload
//! remain available. Per-element update flags are not exposed individually:
//! an absent value field means the decoder default (0 / probability 255).
//!
//! Problems become `webp.vp8.*` issues — never repairs, never panics, never
//! dropped bytes: the chunk's whole-payload `data` node always covers
//! everything. Truncation stops the walk; the remainder stays verbatim.

use rasterweave_core::limits::{to_usize, LimitError, Limits};
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, Span, TreeBuilder};
use rasterweave_core::validation::{Issue, Severity};

// ---------------------------------------------------------------------------
// Bool decoder — RFC 6386 §20.2 reference algorithm (left-aligned value).
// ---------------------------------------------------------------------------

/// Arithmetic bool decoder over one partition. `value` holds the 8-bit
/// comparison window at bits 8..15 plus `bit_count` buffered fraction bits
/// below; a fresh byte is OR-ed in every 8 renormalization shifts. Bytes
/// past the partition end zero-fill (reference behaviour) but set `eof`,
/// which stops the structural walk with a truncation issue.
struct BoolReader<'a> {
    b: &'a [u8],
    /// Next byte to load (== bytes consumed so far).
    pos: usize,
    range: u32,
    value: u32,
    bit_count: u32,
    eof: bool,
}

impl<'a> BoolReader<'a> {
    fn new(b: &'a [u8]) -> Self {
        // Reference init reads TWO bytes; a shorter partition is already
        // truncated (value zero-fills, eof latches).
        let (value, pos, eof) = if b.len() >= 2 {
            ((u32::from(b[0]) << 8) | u32::from(b[1]), 2, false)
        } else {
            (0, b.len(), true)
        };
        Self { b, pos, range: 255, value, bit_count: 0, eof }
    }

    /// One bool with probability `prob` of being 0 (RFC 6386 §20.2).
    fn get(&mut self, prob: u8) -> u32 {
        let split = 1 + (((self.range - 1) * u32::from(prob)) >> 8);
        let big = split << 8;
        let bit = if self.value >= big {
            self.range -= split;
            self.value -= big;
            1
        } else {
            self.range = split;
            0
        };
        while self.range < 128 {
            self.value <<= 1;
            self.range <<= 1;
            self.bit_count += 1;
            if self.bit_count == 8 {
                self.bit_count = 0;
                if self.pos < self.b.len() {
                    self.value |= u32::from(self.b[self.pos]);
                    self.pos += 1;
                } else {
                    self.eof = true;
                }
            }
        }
        bit
    }

    fn bit(&mut self) -> u32 {
        self.get(128)
    }

    /// `n`-bit literal, MSB first (n bools at probability 128).
    fn uint(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit();
        }
        v
    }

    /// Magnitude L(n) + sign L(1); the sign bit is ALWAYS read, even for
    /// a zero magnitude (`bool_get_int`, §20.2).
    fn int(&mut self, n: u32) -> i64 {
        let mag = i64::from(self.uint(n));
        if self.bit() == 1 { -mag } else { mag }
    }

    fn consumed(&self) -> usize {
        self.pos
    }
}

// ---------------------------------------------------------------------------
// Header walk
// ---------------------------------------------------------------------------

enum Stop {
    Trunc,
    Limit(LimitError),
}

type WRes<T> = Result<T, Stop>;

/// Walk state: the reader plus the header fields collected so far. The
/// `header` node is added AFTER the walk (TreeBuilder has no `node_mut`
/// and its tree is private — D047), so fields are buffered here.
struct Ctx<'a> {
    r: BoolReader<'a>,
    p0_start: u64,
    p0_len: usize,
    fields: Vec<Field>,
}

impl Ctx<'_> {
    /// Byte-rounded partition-0 span of the element just read: the bytes
    /// consumed between `before` and now (at least one, clamped to the
    /// partition). Approximate by nature — bool-coded elements have no
    /// exact byte boundaries.
    fn span_from(&self, before: usize) -> Span {
        let s = before.min(self.p0_len.saturating_sub(1));
        let e = self.r.consumed().max(s + 1).min(self.p0_len);
        Span::new(self.p0_start + s as u64, (e - s) as u64)
    }

    fn check(&self) -> WRes<()> {
        if self.r.eof { Err(Stop::Trunc) } else { Ok(()) }
    }

    /// Read an unsigned element and record it as a Bits field.
    fn bits(&mut self, name: &str, n: u32) -> WRes<u32> {
        let before = self.r.consumed();
        let v = self.r.uint(n);
        self.fields.push(Field::new(name, self.span_from(before), FieldValue::Bits { raw: u64::from(v), width: n as u8 }));
        self.check()?;
        Ok(v)
    }

    /// Flag-gated signed element: the flag is read but not exposed; an
    /// absent field means the decoder default 0.
    fn maybe_int(&mut self, name: &str, n: u32) -> WRes<()> {
        let before = self.r.consumed();
        if self.r.bit() == 1 {
            let v = self.r.int(n);
            self.fields.push(Field::new(name, self.span_from(before), FieldValue::I64(v)));
        }
        self.check()
    }
}

/// RFC 6386 Annex A §19.2 through `refresh_entropy_probs` / the interframe
/// reference flags. Returns `log2_nbr_of_dct_partitions`.
fn walk_header(ctx: &mut Ctx<'_>, key: bool, issues: &mut Vec<Issue>) -> WRes<u32> {
    if key {
        let cs = ctx.bits("color_space", 1)?;
        if cs == 1 {
            issues.push(Issue::new(Severity::Warning, "webp.vp8.color_space", "color_space 1 is reserved (spec defines 0 = BT.601-like YUV); preserved").at_span(ctx.fields.last().unwrap().span));
        }
        ctx.bits("clamping_type", 1)?;
    }
    // §19.2 update_segmentation(): map flag, data flag, feature values,
    // THEN the three tree probabilities (Annex A order).
    if ctx.bits("segmentation_enabled", 1)? == 1 {
        let update_map = ctx.bits("segment_update_map", 1)?;
        let update_data = ctx.bits("segment_update_data", 1)?;
        if update_data == 1 {
            ctx.bits("segment_feature_mode", 1)?;
            for s in 0..4 {
                ctx.maybe_int(&format!("segment_quantizer_{s}"), 7)?;
            }
            for s in 0..4 {
                ctx.maybe_int(&format!("segment_filter_strength_{s}"), 6)?;
            }
        }
        if update_map == 1 {
            for i in 0..3 {
                let before = ctx.r.consumed();
                if ctx.r.bit() == 1 {
                    let p = ctx.r.uint(8);
                    ctx.fields.push(Field::new(format!("segment_prob_{i}"), ctx.span_from(before), FieldValue::Bits { raw: u64::from(p), width: 8 }));
                }
                ctx.check()?;
            }
        }
    }
    ctx.bits("filter_type", 1)?;
    ctx.bits("loop_filter_level", 6)?;
    ctx.bits("sharpness_level", 3)?;
    // mb_lf_adjustments()
    if ctx.bits("lf_adjust_enabled", 1)? == 1 && ctx.bits("lf_delta_update", 1)? == 1 {
        for i in 0..4 {
            ctx.maybe_int(&format!("ref_lf_delta_{i}"), 6)?;
        }
        for i in 0..4 {
            ctx.maybe_int(&format!("mode_lf_delta_{i}"), 6)?;
        }
    }
    let log2 = ctx.bits("log2_partitions", 2)?;
    // quant_indices(): baseline + five flag-gated deltas, Annex A order.
    ctx.bits("y_ac_qi", 7)?;
    for name in ["y_dc_delta", "y2_dc_delta", "y2_ac_delta", "uv_dc_delta", "uv_ac_delta"] {
        ctx.maybe_int(name, 4)?;
    }
    if key {
        ctx.bits("refresh_entropy_probs", 1)?;
    } else {
        let gf = ctx.bits("refresh_golden_frame", 1)?;
        let ar = ctx.bits("refresh_alternate_frame", 1)?;
        if gf == 0 {
            ctx.bits("copy_buffer_to_golden", 2)?;
        }
        if ar == 0 {
            ctx.bits("copy_buffer_to_alternate", 2)?;
        }
        ctx.bits("sign_bias_golden", 1)?;
        ctx.bits("sign_bias_alternate", 1)?;
        ctx.bits("refresh_entropy_probs", 1)?;
        ctx.bits("refresh_last", 1)?;
    }
    // token_prob_update() + mb_no_skip_coeff + prediction data stay opaque
    // (the 1056-entry coefficient-update probability table is F046).
    Ok(log2)
}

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
    let id = b.add_node(parent, kind, label, span, NodeFlags::default()).map_err(|_| Stop::Trunc)?;
    *node_count += 1;
    Ok(id)
}

fn le24(bytes: &[u8], at: u64) -> u32 {
    let i = to_usize(at).unwrap_or(usize::MAX);
    match bytes.get(i..i + 3) {
        Some(b) => u32::from(b[0]) | (u32::from(b[1]) << 8) | (u32::from(b[2]) << 16),
        None => 0,
    }
}

/// Walk a complete VP8 payload and attach its structure to the chunk node.
/// The whole-payload `data` node is added by the caller afterwards, so every
/// byte stays covered no matter where the walk stops.
#[allow(clippy::too_many_arguments)]
pub(crate) fn attach_vp8(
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
    let trunc = |issues: &mut Vec<Issue>, msg: &str, span: Span| {
        issues.push(Issue::new(Severity::Error, "webp.vp8.truncated", msg).at_span(span));
    };
    if size < 3 {
        trunc(issues, "VP8 payload shorter than the 3-byte frame tag; kept verbatim", Span::new(at, size));
        return;
    }
    // Frame tag (Annex A §19.1): LE24, bit0 frame_type (0 = keyframe).
    let tag = le24(payload, 0);
    let frame_type = tag & 1;
    let version = (tag >> 1) & 7;
    let show = (tag >> 4) & 1;
    let p0_size = u64::from(tag >> 5);
    let _ = b.add_field(node, Field::new("frame_type", Span::new(at, 1), FieldValue::Bits { raw: u64::from(frame_type), width: 1 }).with_bit_offset(0));
    let _ = b.add_field(node, Field::new("version", Span::new(at, 1), FieldValue::Bits { raw: u64::from(version), width: 3 }).with_bit_offset(1));
    let _ = b.add_field(node, Field::new("show_frame", Span::new(at, 1), FieldValue::Bits { raw: u64::from(show), width: 1 }).with_bit_offset(4));
    let _ = b.add_field(node, Field::new("first_partition_size", Span::new(at, 3), FieldValue::Bits { raw: p0_size, width: 19 }).with_bit_offset(5));
    if version > 3 {
        issues.push(Issue::new(Severity::Warning, "webp.vp8.version", format!("VP8 version {version} is reserved (spec defines 0-3); preserved")).at_span(Span::new(at, 1)));
    }
    let key = frame_type == 0;
    let header_off: u64 = if key {
        if size < 10 {
            trunc(issues, "VP8 keyframe payload shorter than the 10-byte uncompressed header; kept verbatim", Span::new(at, size));
            return;
        }
        let sc = &payload[3..6];
        let _ = b.add_field(node, Field::new("start_code", Span::new(at + 3, 3), FieldValue::Bytes(sc.to_vec())));
        if sc != [0x9d, 0x01, 0x2a] {
            issues.push(Issue::new(Severity::Error, "webp.vp8.start_code", format!("VP8 keyframe start code {sc:02x?} != 9d 01 2a; payload kept verbatim")).at_span(Span::new(at + 3, 3)));
            return;
        }
        let w16 = u16::from_le_bytes([payload[6], payload[7]]);
        let h16 = u16::from_le_bytes([payload[8], payload[9]]);
        let w = u32::from(w16 & 0x3FFF);
        let h = u32::from(h16 & 0x3FFF);
        let _ = b.add_field(node, Field::new("width", Span::new(at + 6, 2), FieldValue::Bits { raw: u64::from(w), width: 14 }).with_bit_offset(0));
        let _ = b.add_field(node, Field::new("horizontal_scale", Span::new(at + 7, 1), FieldValue::Bits { raw: u64::from(w16 >> 14), width: 2 }).with_bit_offset(6));
        let _ = b.add_field(node, Field::new("height", Span::new(at + 8, 2), FieldValue::Bits { raw: u64::from(h), width: 14 }).with_bit_offset(0));
        let _ = b.add_field(node, Field::new("vertical_scale", Span::new(at + 9, 1), FieldValue::Bits { raw: u64::from(h16 >> 14), width: 2 }).with_bit_offset(6));
        if w == 0 || h == 0 {
            issues.push(Issue::new(Severity::Error, "webp.vp8.dimensions", format!("VP8 keyframe dimensions {w}x{h} include a zero side; preserved")).at_span(Span::new(at + 6, 4)));
        }
        10
    } else {
        3
    };
    let remaining = size - header_off;
    if p0_size == 0 {
        issues.push(Issue::new(Severity::Error, "webp.vp8.first_partition", "first_partition_size is 0; no frame header to walk, payload kept verbatim").at_span(Span::new(at, 3)));
        return;
    }
    if p0_size > remaining {
        trunc(issues, &format!("first_partition_size {p0_size} exceeds the {remaining} payload bytes after the uncompressed header; kept verbatim"), Span::new(at, 3));
        return;
    }
    let p0_start = at + header_off;
    let p0_len = to_usize(p0_size).unwrap_or(usize::MAX);
    let Some(p0) = payload.get(header_off as usize..header_off as usize + p0_len) else { return };
    let mut ctx = Ctx { r: BoolReader::new(p0), p0_start, p0_len, fields: Vec::new() };
    let walked = walk_header(&mut ctx, key, issues);
    let consumed = ctx.r.consumed().min(p0_len) as u64;

    // Partition 0 node + interpreted header prefix + opaque whole-partition
    // data child (sibling overlap is legal — vp8l precedent). Added even
    // when the header walk stopped early: everything read so far is honest.
    let p0n = match add_node(b, node, NodeKind::Structure, "partition", Span::new(p0_start, p0_size), node_count, limits) {
        Ok(id) => id,
        Err(Stop::Limit(e)) => { issues.push(e.into()); return }
        Err(Stop::Trunc) => return,
    };
    if !ctx.fields.is_empty() {
        match add_node(b, p0n, NodeKind::Structure, "header", Span::new(p0_start, consumed.max(1)), node_count, limits) {
            Ok(hn) => {
                for f in ctx.fields {
                    let _ = b.add_field(hn, f);
                }
            }
            Err(Stop::Limit(e)) => { issues.push(e.into()); return }
            Err(Stop::Trunc) => return,
        }
    }
    if let Err(e) = add_node(b, p0n, NodeKind::Payload, "data", Span::new(p0_start, p0_size), node_count, limits) {
        match e { Stop::Limit(le) => issues.push(le.into()), Stop::Trunc => {} }
        return;
    }
    let Ok(log2) = walked else {
        trunc(issues, "VP8 frame header ends mid-structure (bool decoder past the partition end); remainder preserved verbatim", Span::new(p0_start + consumed, p0_size - consumed));
        return;
    };

    // Token partition layout (RFC 6386 §3/§9.5; libwebp ParsePartitions):
    // n = 1<<log2 COEFFICIENT partitions follow partition 0. For n > 1 the
    // first n-1 sizes (raw uint24 LE) sit right AFTER partition 0; the last
    // coefficient partition is the remainder of the payload.
    let n = 1usize << log2;
    let table = 3 * (n as u64 - 1);
    let after_p0 = remaining - p0_size;
    if table > after_p0 {
        trunc(issues, &format!("partition-size table ({table} bytes) exceeds the {after_p0} payload bytes after partition 0; layout kept verbatim"), Span::new(p0_start + p0_size, after_p0));
        return;
    }
    let mut sizes = Vec::with_capacity(n - 1);
    for i in 1..n {
        let off = p0_start + p0_size + 3 * (i as u64 - 1);
        let v = le24(bytes, off);
        let _ = b.add_field(node, Field::new(format!("partition_size_{i}"), Span::new(off, 3), FieldValue::U32(v)).with_endian(Endian::Little));
        sizes.push(u64::from(v));
    }
    let avail = after_p0 - table;
    let sum: u64 = sizes.iter().sum();
    if sum > avail {
        issues.push(Issue::new(Severity::Error, "webp.vp8.partition_layout", format!("declared partition sizes sum to {sum} but only {avail} payload bytes follow the size table; layout kept verbatim")).at_span(Span::new(p0_start + p0_size, table)));
        return;
    }
    let mut cur = p0_start + p0_size + table;
    for i in 1..=n {
        let len = if i == n { avail - sum } else { sizes[i - 1] };
        let pn = match add_node(b, node, NodeKind::Structure, "partition", Span::new(cur, len), node_count, limits) {
            Ok(id) => id,
            Err(Stop::Limit(e)) => { issues.push(e.into()); return }
            Err(Stop::Trunc) => return,
        };
        if let Err(e) = add_node(b, pn, NodeKind::Payload, "data", Span::new(cur, len), node_count, limits) {
            match e { Stop::Limit(le) => issues.push(le.into()), Stop::Trunc => {} }
            return;
        }
        cur += len;
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webp::fixture::{chunk, riff, simple_lossy, vp8_data, vp8_data_inter, vp8_data_multipart, vp8_data_segmented, BoolWriter};
    use crate::webp::parse::{parse_webp, WebpAdapter};
    use rasterweave_core::adapter::FormatAdapter;
    use rasterweave_core::limits::Limits;
    use rasterweave_core::tree::PathTarget;

    fn parse(bytes: &[u8]) -> rasterweave_core::adapter::ParseOutcome {
        parse_webp(bytes, &Limits::default())
    }

    fn codes(out: &rasterweave_core::adapter::ParseOutcome) -> Vec<String> {
        out.issues.iter().map(|i| i.code.clone()).collect()
    }

    fn field(out: &rasterweave_core::adapter::ParseOutcome, path: &str) -> FieldValue {
        let Some(PathTarget::Field(n, fi)) = out.tree.resolve_path(path) else { panic!("field {path}") };
        out.tree.node(n).unwrap().fields[fi].value.clone()
    }

    /// Differential round-trip: the fixture writer is an independent big-int
    /// interval encoder; the reader is the RFC 6386 §20.2 shift algorithm.
    #[test]
    fn bool_writer_reader_round_trip() {
        let mut state = 0x1234_5678_9abc_def0u64;
        let mut next = move || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as u32
        };
        let mut bw = BoolWriter::new();
        let mut expect = Vec::new();
        for _ in 0..4000 {
            let prob = (next() % 256) as u8;
            let bit = next() & 1;
            bw.put(bit, prob);
            expect.push((bit, prob));
        }
        // Literals and signed values on top.
        bw.uint(0x2AB, 12);
        bw.int(37, 7, true);
        bw.int(0, 4, false);
        let bytes = bw.finish();
        let mut r = BoolReader::new(&bytes);
        for (bit, prob) in expect {
            assert_eq!(r.get(prob), bit, "prob {prob}");
        }
        assert_eq!(r.uint(12), 0x2AB);
        assert_eq!(r.int(7), -37);
        assert_eq!(r.int(4), 0);
        assert!(!r.eof);
    }

    #[test]
    fn keyframe_header_fields() {
        let out = parse(&simple_lossy());
        assert_eq!(field(&out, "webp/VP8 [0]/frame_type"), FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, "webp/VP8 [0]/version"), FieldValue::Bits { raw: 0, width: 3 });
        assert_eq!(field(&out, "webp/VP8 [0]/show_frame"), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, "webp/VP8 [0]/first_partition_size"), FieldValue::Bits { raw: 16, width: 19 });
        assert_eq!(field(&out, "webp/VP8 [0]/start_code"), FieldValue::Bytes(vec![0x9d, 0x01, 0x2a]));
        assert_eq!(field(&out, "webp/VP8 [0]/width"), FieldValue::Bits { raw: 2, width: 14 });
        assert_eq!(field(&out, "webp/VP8 [0]/height"), FieldValue::Bits { raw: 2, width: 14 });
        assert_eq!(field(&out, "webp/VP8 [0]/horizontal_scale"), FieldValue::Bits { raw: 0, width: 2 });
        let h = "webp/VP8 [0]/partition[0]/header";
        assert_eq!(field(&out, &format!("{h}/color_space")), FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, &format!("{h}/segmentation_enabled")), FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, &format!("{h}/filter_type")), FieldValue::Bits { raw: 0, width: 1 });
        assert_eq!(field(&out, &format!("{h}/loop_filter_level")), FieldValue::Bits { raw: 0, width: 6 });
        assert_eq!(field(&out, &format!("{h}/log2_partitions")), FieldValue::Bits { raw: 0, width: 2 });
        assert_eq!(field(&out, &format!("{h}/y_ac_qi")), FieldValue::Bits { raw: 0, width: 7 });
        assert_eq!(field(&out, &format!("{h}/refresh_entropy_probs")), FieldValue::Bits { raw: 0, width: 1 });
        assert!(out.tree.resolve_path("webp/VP8 [0]/partition[0]/data").is_some());
        // log2 = 0: one coefficient partition covers the remainder (here 0 bytes).
        assert!(out.tree.resolve_path("webp/VP8 [0]/partition[1]/data").is_some());
        assert_eq!(out.status(), rasterweave_core::validation::ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn segmented_header_signed_values_and_probs() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data_segmented()));
        let out = parse(&bytes);
        let h = "webp/VP8 [0]/partition[0]/header";
        assert_eq!(field(&out, &format!("{h}/segmentation_enabled")), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, &format!("{h}/segment_update_map")), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, &format!("{h}/segment_feature_mode")), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, &format!("{h}/segment_quantizer_0")), FieldValue::I64(37));
        assert_eq!(field(&out, &format!("{h}/segment_quantizer_2")), FieldValue::I64(-12));
        assert_eq!(field(&out, &format!("{h}/segment_filter_strength_1")), FieldValue::I64(-5));
        assert_eq!(field(&out, &format!("{h}/segment_prob_0")), FieldValue::Bits { raw: 200, width: 8 });
        assert_eq!(field(&out, &format!("{h}/segment_prob_1")), FieldValue::Bits { raw: 100, width: 8 });
        // Absent flags expose no field (decoder defaults).
        assert!(out.tree.resolve_path(&format!("{h}/segment_quantizer_1")).is_none());
        assert!(out.tree.resolve_path(&format!("{h}/segment_prob_2")).is_none());
        assert_eq!(field(&out, &format!("{h}/loop_filter_level")), FieldValue::Bits { raw: 9, width: 6 });
        assert_eq!(field(&out, &format!("{h}/sharpness_level")), FieldValue::Bits { raw: 3, width: 3 });
        assert_eq!(field(&out, &format!("{h}/ref_lf_delta_0")), FieldValue::I64(7));
        assert_eq!(field(&out, &format!("{h}/y_ac_qi")), FieldValue::Bits { raw: 4, width: 7 });
        assert_eq!(field(&out, &format!("{h}/y_dc_delta")), FieldValue::I64(-2));
        assert_eq!(out.status(), rasterweave_core::validation::ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn multipart_layout_and_size_fields() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data_multipart()));
        let out = parse(&bytes);
        assert_eq!(field(&out, "webp/VP8 [0]/partition_size_1"), FieldValue::U32(4));
        assert_eq!(field(&out, "webp/VP8 [0]/partition_size_2"), FieldValue::U32(6));
        assert_eq!(field(&out, "webp/VP8 [0]/partition_size_3"), FieldValue::U32(8));
        let h = "webp/VP8 [0]/partition[0]/header";
        assert_eq!(field(&out, &format!("{h}/log2_partitions")), FieldValue::Bits { raw: 2, width: 2 });
        // Payload: 10-byte uncompressed header + 15-byte partition 0 +
        // 9-byte size table + coefficient partitions 4 + 6 + 8 + 5.
        for (i, len) in [(1u64, 4u64), (2, 6), (3, 8), (4, 5)] {
            let Some(PathTarget::Node(n)) = out.tree.resolve_path(&format!("webp/VP8 [0]/partition[{i}]")) else { panic!("partition {i}") };
            let node = out.tree.node(n).unwrap();
            assert_eq!(node.span.len, len);
        }
        // Last coefficient partition is the remainder; its data child covers it.
        assert!(out.tree.resolve_path("webp/VP8 [0]/partition[4]/data").is_some());
        assert_eq!(out.status(), rasterweave_core::validation::ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn interframe_header_skips_uncompressed_chunk() {
        let bytes = riff(&chunk(b"VP8 ", &vp8_data_inter()));
        let out = parse(&bytes);
        assert_eq!(field(&out, "webp/VP8 [0]/frame_type"), FieldValue::Bits { raw: 1, width: 1 });
        assert!(out.tree.resolve_path("webp/VP8 [0]/start_code").is_none());
        assert!(out.tree.resolve_path("webp/VP8 [0]/width").is_none());
        let h = "webp/VP8 [0]/partition[0]/header";
        assert!(out.tree.resolve_path(&format!("{h}/color_space")).is_none());
        assert_eq!(field(&out, &format!("{h}/refresh_golden_frame")), FieldValue::Bits { raw: 1, width: 1 });
        assert_eq!(field(&out, &format!("{h}/refresh_last")), FieldValue::Bits { raw: 1, width: 1 });
        assert!(out.tree.resolve_path(&format!("{h}/copy_buffer_to_golden")).is_none());
        assert_eq!(out.status(), rasterweave_core::validation::ValidationStatus::Valid, "{:?}", out.issues);
    }

    #[test]
    fn bad_start_code_zero_dims_version_audits() {
        let mut bad = vp8_data();
        bad[3] = 0x9e;
        let out = parse(&riff(&chunk(b"VP8 ", &bad)));
        assert!(codes(&out).contains(&"webp.vp8.start_code".to_string()));
        assert!(out.tree.resolve_path("webp/VP8 [0]/partition[0]").is_none());
        let mut zero = vp8_data();
        zero[6] = 0;
        zero[7] = 0;
        let out = parse(&riff(&chunk(b"VP8 ", &zero)));
        assert!(codes(&out).contains(&"webp.vp8.dimensions".to_string()));
        let mut ver = vp8_data();
        ver[0] |= 5 << 1; // version 5
        let out = parse(&riff(&chunk(b"VP8 ", &ver)));
        assert!(codes(&out).contains(&"webp.vp8.version".to_string()));
        assert_eq!(field(&out, "webp/VP8 [0]/version"), FieldValue::Bits { raw: 5, width: 3 });
    }

    #[test]
    fn partition_layout_overflow_is_an_issue_not_a_repair() {
        let mut bad = vp8_data_multipart();
        // partition_size_1 sits at payload offset 10 + 15 = 25 (right after p0).
        let at = 25;
        bad[at..at + 3].copy_from_slice(&999u32.to_le_bytes()[..3]);
        let bytes = riff(&chunk(b"VP8 ", &bad));
        let out = parse(&bytes);
        assert!(codes(&out).contains(&"webp.vp8.partition_layout".to_string()));
        assert_eq!(WebpAdapter.serialize(&rasterweave_core::ops::Editor::new(std::sync::Arc::from(bytes.clone())).with_tree(out.tree.clone())).unwrap(), bytes);
    }

    #[test]
    fn every_truncation_cut_is_byte_preserving() {
        for base in [vp8_data(), vp8_data_segmented(), vp8_data_multipart(), vp8_data_inter()] {
            let bytes = riff(&chunk(b"VP8 ", &base));
            for cut in 0..=bytes.len() {
                let out = parse(&bytes[..cut]);
                let ed = rasterweave_core::ops::Editor::new(std::sync::Arc::from(bytes[..cut].to_vec())).with_tree(out.tree.clone());
                assert_eq!(WebpAdapter.serialize(&ed).unwrap(), &bytes[..cut], "cut {cut}");
            }
        }
    }

    #[test]
    fn nested_anmf_vp8_gets_structure() {
        let mut fd = Vec::new();
        fd.extend(chunk(b"VP8 ", &vp8_data()));
        let body = {
            let mut b = chunk(b"VP8X", &crate::webp::fixture::vp8x(0b0000_0010, 4, 4));
            b.extend(chunk(b"ANMF", &crate::webp::fixture::anmf(0, 0, 4, 4, 100, 0, &fd)));
            b
        };
        let out = parse(&riff(&body));
        assert_eq!(field(&out, "webp/ANMF[0]/VP8 [0]/width"), FieldValue::Bits { raw: 2, width: 14 });
        assert!(out.tree.resolve_path("webp/ANMF[0]/VP8 [0]/partition[0]/header/filter_type").is_some());
    }
}
