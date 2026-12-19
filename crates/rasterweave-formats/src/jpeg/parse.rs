//! JPEG total marker-segment parse (F031; inventory J01–J28/J36/J37;
//! ITU-T T.81 S08, JFIF 1.02 S09).
//!
//! Lossless structural walk: SOI, length-prefixed marker segments (APPn with
//! JFIF/JFXX/Exif/XMP/ICC/FPXR/Photoshop/Adobe identification, COM, DQT, DHT,
//! DAC, DRI, DNL, SOF0–15, DHP, EXP, SOS), entropy-coded scan spans with
//! FF00 byte-stuffing awareness and RSTn restart children, standalone
//! markers (TEM/RSTn/nested SOI), EOI and verbatim trailing data. Unknown
//! markers are preserved verbatim; truncated/malformed segments become
//! malformed nodes that keep every byte. Every disagreement is an issue,
//! never a silent repair.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input; root
//! children cover the whole file; parse is total (never panics). Field
//! editing/recalc policies arrive with F032; tolerant decode with F036 —
//! decoding never gates editing (TASK 3.12).

use rasterweave_core::adapter::{AdapterId, Confidence, FormatAdapter, ParseOutcome, SerializeError, Sniff};
use rasterweave_core::document::Document;
use rasterweave_core::limits::Limits;
use rasterweave_core::preview::{PreviewLimits, PreviewOutcome};
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, Span, StructureTree, TreeBuilder};
use rasterweave_core::validation::{Issue, Severity};

/// The JPEG format adapter (`jpeg@1`).
pub struct JpegAdapter;

impl FormatAdapter for JpegAdapter {
    fn id(&self) -> AdapterId {
        "jpeg@1".into()
    }

    fn extensions(&self) -> &[&'static str] {
        &["jpg", "jpeg", "jfif", "jpe"]
    }

    fn sniff(&self, head: &[u8]) -> Sniff {
        if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Sniff::new(Confidence::Certain, "JPEG SOI followed by a marker");
        }
        if head.starts_with(&[0xFF, 0xD8]) {
            return Sniff::new(Confidence::Probable, "JPEG SOI signature");
        }
        Sniff::none()
    }

    fn parse(&self, bytes: &[u8], limits: &Limits) -> ParseOutcome {
        parse_jpeg(bytes, limits)
    }

    /// F032: Preserve-mode size-changing payload edits rebuild the segment
    /// length in-transaction (D024/D026); SOS structural ops move the whole
    /// SOS+scan unit; T.81 ordering guards the rest. Other modes fall through
    /// to the generic engine (controlled inconsistencies, D021).
    fn apply(&self, editor: &mut Editor, op: &MutationOp) -> Result<Option<OpOutcome>, MutationError> {
        crate::jpeg::edit::apply_hook(editor, op)
    }

    /// Export with the requested `jpeg.segment_length` policy fixups
    /// (Recalculate/Preserve/Explicit; mode defaults: Preserve recalculates,
    /// Structural/Raw preserve). Fixups touch only the materialized copy —
    /// the document and its history are never rewritten (D021).
    fn serialize(&self, editor: &Editor) -> Result<Vec<u8>, SerializeError> {
        let mut bytes = editor.materialize()?;
        let Some(tree) = editor.tree() else { return Ok(bytes) };
        crate::jpeg::policy::apply_policies(&mut bytes, tree, editor.policies())?;
        Ok(bytes)
    }

    /// Best-effort tolerant preview (F036): own baseline Huffman decode +
    /// dequant + IDCT + upsampling + colour conversion; partial renders and
    /// issues per the F013 contract. Progressive/arithmetic/lossless frames
    /// report an explicit unsupported issue.
    fn preview(&self, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome {
        match doc.materialize() {
            Ok(bytes) => crate::jpeg::decode::preview_jpeg(&bytes, lim),
            Err(e) => {
                PreviewOutcome::failed(vec![Issue::new(Severity::Error, "jpeg.preview", e.to_string())])
            }
        }
    }
}

fn err(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Error, code, msg)
}
fn warn(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Warning, code, msg)
}
fn info(code: &str, msg: impl Into<String>) -> Issue {
    Issue::new(Severity::Info, code, msg)
}

fn u16_be(bytes: &[u8], at: u64) -> Option<u16> {
    let i = usize::try_from(at).ok()?;
    let b = bytes.get(i..i + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

/// Node-budgeted add (same pattern as gif/bmp). `None` means the caller must
/// cover the remaining bytes verbatim and finish.
fn add_node(
    b: &mut TreeBuilder,
    nodes: &mut u64,
    limits: &Limits,
    issues: &mut Vec<Issue>,
    parent: NodeId,
    kind: NodeKind,
    label: &str,
    span: Span,
    flags: NodeFlags,
) -> Option<NodeId> {
    *nodes += 1;
    if let Err(e) = limits.check_nodes(*nodes) {
        issues.push(e.into());
        return None;
    }
    match b.add_node(parent, kind, label, span, flags) {
        Ok(id) => Some(id),
        Err(e) => {
            issues.push(err("jpeg.tree", e.to_string()));
            None
        }
    }
}

fn finish(b: TreeBuilder, issues: Vec<Issue>) -> ParseOutcome {
    match b.build() {
        Ok(tree) => ParseOutcome::new(tree, issues),
        Err(e) => {
            let mut issues = issues;
            issues.push(err("jpeg.tree", e.to_string()));
            ParseOutcome::new(verbatim_tree(0, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues)
        }
    }
}

fn bail_verbatim(mut b: TreeBuilder, root: NodeId, from: u64, file_len: u64, issues: Vec<Issue>) -> ParseOutcome {
    if from < file_len {
        let _ = b.add_node(root, NodeKind::Opaque, "unknown", Span::new(from, file_len - from), NodeFlags { unknown: true, ..NodeFlags::default() });
    }
    finish(b, issues)
}

fn verbatim_tree(len: u64, kind: NodeKind, label: &str, flags: NodeFlags) -> StructureTree {
    let mut b = TreeBuilder::new("jpeg", Span::new(0, len)).expect("constant valid root label");
    let root = b.root_id();
    let _ = b.add_node(root, kind, label, Span::new(0, len), flags);
    b.build().expect("two-node tree integrity")
}

/// One interpreted bit-run field of a packed byte (JPEG convention: high
/// nibble first).
fn add_bits(b: &mut TreeBuilder, node: NodeId, name: &str, at: u64, packed: u8, shift: u8, width: u8) {
    let mask = (1u16 << width) - 1;
    let raw = u64::from((packed >> shift) & mask as u8);
    let _ = b.add_field(node, Field::new(name, Span::new(at, 1), FieldValue::Bits { raw, width }).with_bit_offset(shift));
}

fn u8_field(b: &mut TreeBuilder, node: NodeId, name: &str, bytes: &[u8], at: u64) {
    if let Some(&v) = bytes.get(usize::try_from(at).unwrap_or(usize::MAX)) {
        let _ = b.add_field(node, Field::new(name, Span::new(at, 1), FieldValue::U8(v)).with_endian(Endian::Big));
    }
}

fn u16_field(b: &mut TreeBuilder, node: NodeId, name: &str, bytes: &[u8], at: u64) {
    if let Some(v) = u16_be(bytes, at) {
        let _ = b.add_field(node, Field::new(name, Span::new(at, 2), FieldValue::U16(v)).with_endian(Endian::Big));
    }
}

fn bytes_field(b: &mut TreeBuilder, node: NodeId, name: &str, bytes: &[u8], start: u64, len: u64) {
    let s = usize::try_from(start).unwrap_or(usize::MAX);
    let e = usize::try_from(start.saturating_add(len)).unwrap_or(usize::MAX);
    let data = bytes.get(s..e).unwrap_or_default().to_vec();
    let _ = b.add_field(node, Field::new(name, Span::new(start, len), FieldValue::Bytes(data)));
}

/// Segment label for a marker byte (T.81 Table B.1).
fn segment_label(marker: u8) -> Option<&'static str> {
    Some(match marker {
        0xC0 => "sof0", 0xC1 => "sof1", 0xC2 => "sof2", 0xC3 => "sof3",
        0xC5 => "sof5", 0xC6 => "sof6", 0xC7 => "sof7",
        0xC9 => "sof9", 0xCA => "sof10", 0xCB => "sof11",
        0xCD => "sof13", 0xCE => "sof14", 0xCF => "sof15",
        0xC4 => "dht", 0xCC => "dac", 0xDB => "dqt",
        0xDC => "dnl", 0xDD => "dri", 0xDE => "dhp", 0xDF => "exp",
        0xDA => "sos", 0xFE => "com",
        0xE0..=0xEF => return Some(app_label(marker)),
        _ => return None,
    })
}

fn app_label(marker: u8) -> &'static str {
    const LABELS: [&str; 16] = [
        "app0", "app1", "app2", "app3", "app4", "app5", "app6", "app7",
        "app8", "app9", "app10", "app11", "app12", "app13", "app14", "app15",
    ];
    LABELS[usize::from(marker - 0xE0)]
}

/// Shared context for segment decoration.
struct Ctx<'a> {
    bytes: &'a [u8],
    nodes: u64,
    limits: &'a Limits,
}

impl Ctx<'_> {
    fn add(
        &mut self,
        b: &mut TreeBuilder,
        issues: &mut Vec<Issue>,
        parent: NodeId,
        kind: NodeKind,
        label: &str,
        span: Span,
        flags: NodeFlags,
    ) -> Option<NodeId> {
        add_node(b, &mut self.nodes, self.limits, issues, parent, kind, label, span, flags)
    }
}

/// APP0 JFIF / JFXX (J06/J07). Returns nothing; fields land on the segment.
fn decorate_app0(b: &mut TreeBuilder, ctx: &mut Ctx, issues: &mut Vec<Issue>, seg: NodeId, start: u64, len: u64) {
    let end = start + len;
    let s = usize::try_from(start).unwrap_or(usize::MAX);
    let payload = ctx.bytes.get(s..usize::try_from(end).unwrap_or(usize::MAX)).unwrap_or_default();
    if payload.starts_with(b"JFIF\0") {
        let _ = b.add_field(seg, Field::new("identifier", Span::new(start, 5), FieldValue::Text("JFIF".into())));
        if len < 14 {
            issues.push(err("jpeg.truncated", format!("JFIF header needs 14 payload bytes, segment has {len}")).at_span(Span::new(start, len)));
            return;
        }
        u8_field(b, seg, "version_major", ctx.bytes, start + 5);
        u8_field(b, seg, "version_minor", ctx.bytes, start + 6);
        u8_field(b, seg, "units", ctx.bytes, start + 7);
        u16_field(b, seg, "x_density", ctx.bytes, start + 8);
        u16_field(b, seg, "y_density", ctx.bytes, start + 10);
        u8_field(b, seg, "x_thumbnail", ctx.bytes, start + 12);
        u8_field(b, seg, "y_thumbnail", ctx.bytes, start + 13);
        let tx = u64::from(payload[12]);
        let ty = u64::from(payload[13]);
        let thumb_len = tx.saturating_mul(ty).saturating_mul(3);
        if thumb_len > 0 {
            let avail = end.saturating_sub(start + 14);
            let take = thumb_len.min(avail);
            if take < thumb_len {
                issues.push(warn("jpeg.truncated", format!("JFIF thumbnail declares {thumb_len} bytes, {avail} present")).at_span(Span::new(start + 14, avail)));
            }
            if let Some(t) = ctx.add(b, issues, seg, NodeKind::Payload, "thumbnail", Span::new(start + 14, take), NodeFlags::default()) {
                bytes_field(b, t, "data", ctx.bytes, start + 14, take);
            }
        }
    } else if payload.starts_with(b"JFXX\0") {
        let _ = b.add_field(seg, Field::new("identifier", Span::new(start, 5), FieldValue::Text("JFXX".into())));
        if len < 6 {
            issues.push(err("jpeg.truncated", "JFXX header needs an extension code byte").at_span(Span::new(start, len)));
            return;
        }
        u8_field(b, seg, "extension_code", ctx.bytes, start + 5);
        if len > 6 {
            if let Some(t) = ctx.add(b, issues, seg, NodeKind::Payload, "thumbnail", Span::new(start + 6, len - 6), NodeFlags { unknown: true, ..NodeFlags::default() }) {
                bytes_field(b, t, "data", ctx.bytes, start + 6, len - 6);
            }
        }
    } else {
        bytes_field(b, seg, "data", ctx.bytes, start, len);
    }
}

/// APP1/APP2/APP13/APP14 identification (J08–J13); payload stays opaque
/// until the metadata features (F052–F054) land.
fn decorate_app(b: &mut TreeBuilder, ctx: &mut Ctx, issues: &mut Vec<Issue>, seg: NodeId, marker: u8, start: u64, len: u64) {
    let s = usize::try_from(start).unwrap_or(usize::MAX);
    let payload = ctx.bytes.get(s..usize::try_from(start + len).unwrap_or(usize::MAX)).unwrap_or_default();
    let ident: Option<(&[u8], &str)> = match marker {
        0xE1 if payload.starts_with(b"Exif\0\0") => Some((b"Exif\0\0", "exif")),
        0xE1 if payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0") => Some((b"http://ns.adobe.com/xap/1.0/\0", "xmp")),
        0xE1 if payload.starts_with(b"http://ns.adobe.com/xmp/extension/\0") => Some((b"http://ns.adobe.com/xmp/extension/\0", "extended_xmp")),
        0xE2 if payload.starts_with(b"ICC_PROFILE\0") => Some((b"ICC_PROFILE\0", "icc_profile")),
        0xE2 if payload.starts_with(b"FPXR\0") => Some((b"FPXR\0", "fpxr")),
        0xED if payload.starts_with(b"Photoshop 3.0\0") => Some((b"Photoshop 3.0\0", "photoshop")),
        _ => None,
    };
    if let Some((id, label)) = ident {
        let id_len = id.len() as u64;
        let _ = b.add_field(seg, Field::new("identifier", Span::new(start, id_len), FieldValue::Text(String::from_utf8_lossy(&id[..id_len.saturating_sub(1) as usize]).into_owned())));
        let mut data_start = start + id_len;
        if label == "icc_profile" {
            if len >= id_len + 2 {
                u8_field(b, seg, "chunk_number", ctx.bytes, start + id_len);
                u8_field(b, seg, "chunk_count", ctx.bytes, start + id_len + 1);
                data_start += 2;
            } else {
                issues.push(err("jpeg.truncated", "ICC_PROFILE segment missing chunk numbers").at_span(Span::new(start, len)));
            }
        }
        if data_start < start + len {
            if let Some(p) = ctx.add(b, issues, seg, NodeKind::Payload, label, Span::new(data_start, start + len - data_start), NodeFlags::default()) {
                bytes_field(b, p, "data", ctx.bytes, data_start, start + len - data_start);
            }
        }
        return;
    }
    if marker == 0xEE && payload.starts_with(b"Adobe") && len >= 12 {
        let _ = b.add_field(seg, Field::new("identifier", Span::new(start, 5), FieldValue::Text("Adobe".into())));
        u16_field(b, seg, "version", ctx.bytes, start + 5);
        u16_field(b, seg, "flags0", ctx.bytes, start + 7);
        u16_field(b, seg, "flags1", ctx.bytes, start + 9);
        u8_field(b, seg, "color_transform", ctx.bytes, start + 11);
        return;
    }
    bytes_field(b, seg, "data", ctx.bytes, start, len);
}

/// DQT (J15): one or more quantization tables, 8/16-bit precision.
fn decorate_dqt(b: &mut TreeBuilder, ctx: &mut Ctx, issues: &mut Vec<Issue>, seg: NodeId, start: u64, len: u64) {
    let end = start + len;
    let mut p = start;
    while p < end {
        let Some(&pq_tq) = ctx.bytes.get(usize::try_from(p).unwrap_or(usize::MAX)) else { break };
        let pq = pq_tq >> 4;
        if pq > 1 {
            issues.push(err("jpeg.dqt", format!("DQT precision nibble {pq} invalid (0=8-bit, 1=16-bit)")).at_span(Span::new(p, 1)));
            break;
        }
        let vbytes: u64 = if pq == 0 { 64 } else { 128 };
        if p + 1 + vbytes > end {
            issues.push(err("jpeg.truncated", format!("DQT table needs {vbytes} value bytes, {} present", end - p - 1)).at_span(Span::new(p, end - p)));
            break;
        }
        let Some(table) = ctx.add(b, issues, seg, NodeKind::Structure, "quant_table", Span::new(p, 1 + vbytes), NodeFlags::default()) else { break };
        add_bits(b, table, "precision", p, pq_tq, 4, 4);
        add_bits(b, table, "table_id", p, pq_tq, 0, 4);
        // Per-value nodes (budget-gated like gif palette entries).
        if ctx.nodes.saturating_add(64) > ctx.limits.max_nodes {
            issues.push(warn("jpeg.dqt_nodes", "64 quant values exceed the node budget; table bytes preserved, value interpretation skipped").at_span(Span::new(p, 1 + vbytes)));
        } else {
            for i in 0..64u64 {
                let at = p + 1 + i * (vbytes / 64);
                let w = vbytes / 64;
                let Some(vn) = ctx.add(b, issues, table, NodeKind::Structure, "value", Span::new(at, w), NodeFlags::default()) else { break };
                if w == 1 {
                    u8_field(b, vn, "v", ctx.bytes, at);
                } else {
                    u16_field(b, vn, "v", ctx.bytes, at);
                }
            }
        }
        p += 1 + vbytes;
    }
}

/// DHT (J16): one or more Huffman tables (class/id, 16 counts, symbols).
fn decorate_dht(b: &mut TreeBuilder, ctx: &mut Ctx, issues: &mut Vec<Issue>, seg: NodeId, start: u64, len: u64) {
    let end = start + len;
    let mut p = start;
    while p < end {
        let Some(&tc_th) = ctx.bytes.get(usize::try_from(p).unwrap_or(usize::MAX)) else { break };
        let tc = tc_th >> 4;
        if tc > 1 {
            issues.push(err("jpeg.dht", format!("DHT class nibble {tc} invalid (0=DC, 1=AC)")).at_span(Span::new(p, 1)));
            break;
        }
        if p + 17 > end {
            issues.push(err("jpeg.truncated", "DHT table needs 1 + 16 count bytes").at_span(Span::new(p, end - p)));
            break;
        }
        let counts: Vec<u8> = (0..16u64)
            .filter_map(|i| ctx.bytes.get(usize::try_from(p + 1 + i).unwrap_or(usize::MAX)).copied())
            .collect();
        let sum: u64 = counts.iter().map(|&c| u64::from(c)).sum();
        let mut flags = NodeFlags::default();
        if sum > 256 {
            issues.push(err("jpeg.dht", format!("DHT symbol count {sum} exceeds 256")).at_span(Span::new(p, 17)));
            flags.malformed = true;
        }
        let avail = end - p - 17;
        let take = sum.min(avail);
        if take < sum {
            issues.push(err("jpeg.truncated", format!("DHT declares {sum} symbols, {avail} present")).at_span(Span::new(p, end - p)));
            flags.malformed = true;
        }
        let Some(table) = ctx.add(b, issues, seg, NodeKind::Structure, "huff_table", Span::new(p, 17 + take), flags) else { break };
        add_bits(b, table, "table_class", p, tc_th, 4, 4);
        add_bits(b, table, "table_id", p, tc_th, 0, 4);
        if let Some(lengths) = ctx.add(b, issues, table, NodeKind::Structure, "lengths", Span::new(p + 1, 16), NodeFlags::default()) {
            for (i, &c) in counts.iter().enumerate() {
                let _ = b.add_field(lengths, Field::new(format!("l{i}"), Span::new(p + 1 + i as u64, 1), FieldValue::U8(c)).with_endian(Endian::Big));
            }
        }
        if take > 0 {
            if let Some(syms) = ctx.add(b, issues, table, NodeKind::Payload, "symbols", Span::new(p + 17, take), NodeFlags::default()) {
                bytes_field(b, syms, "data", ctx.bytes, p + 17, take);
            }
        }
        p += 17 + take;
        if take < sum {
            break;
        }
    }
}

/// DAC (J22): arithmetic conditioning tables.
fn decorate_dac(b: &mut TreeBuilder, ctx: &mut Ctx, issues: &mut Vec<Issue>, seg: NodeId, start: u64, len: u64) {
    let end = start + len;
    let mut p = start;
    while p + 2 <= end {
        let Some(&tc_ta) = ctx.bytes.get(usize::try_from(p).unwrap_or(usize::MAX)) else { break };
        let Some(table) = ctx.add(b, issues, seg, NodeKind::Structure, "arith_table", Span::new(p, 2), NodeFlags::default()) else { break };
        add_bits(b, table, "table_class", p, tc_ta, 4, 4);
        add_bits(b, table, "table_id", p, tc_ta, 0, 4);
        u8_field(b, table, "conditioning", ctx.bytes, p + 1);
        p += 2;
    }
    if p < end {
        issues.push(err("jpeg.truncated", "DAC table needs 2 bytes per entry").at_span(Span::new(p, end - p)));
    }
}

/// SOFn / DHP (J18–J21): precision, geometry, component descriptors.
fn decorate_sof(b: &mut TreeBuilder, ctx: &mut Ctx, issues: &mut Vec<Issue>, seg: NodeId, start: u64, len: u64) {
    if len < 6 {
        issues.push(err("jpeg.truncated", format!("SOF header needs 6 payload bytes, segment has {len}")).at_span(Span::new(start, len)));
        return;
    }
    u8_field(b, seg, "precision", ctx.bytes, start);
    u16_field(b, seg, "height", ctx.bytes, start + 1);
    u16_field(b, seg, "width", ctx.bytes, start + 3);
    u8_field(b, seg, "component_count", ctx.bytes, start + 5);
    let count = u64::from(ctx.bytes.get(usize::try_from(start + 5).unwrap_or(usize::MAX)).copied().unwrap_or(0));
    let expected = 6 + 3 * count;
    if len != expected {
        issues.push(err("jpeg.sof", format!("SOF component count {count} implies {expected} payload bytes, segment has {len}")).at_span(Span::new(start, len)));
    }
    let height = u16_be(ctx.bytes, start + 1).unwrap_or(0);
    let width = u16_be(ctx.bytes, start + 3).unwrap_or(0);
    if height == 0 {
        issues.push(warn("jpeg.sof", "zero height; a DNL segment may define the line count later").at_span(Span::new(start + 1, 2)));
    }
    if width == 0 {
        issues.push(warn("jpeg.sof", "zero width in frame header").at_span(Span::new(start + 3, 2)));
    }
    let avail = (len - 6) / 3;
    for i in 0..count.min(avail) {
        let at = start + 6 + i * 3;
        let Some(comp) = ctx.add(b, issues, seg, NodeKind::Structure, "component", Span::new(at, 3), NodeFlags::default()) else { break };
        u8_field(b, comp, "component_id", ctx.bytes, at);
        let sampling = ctx.bytes.get(usize::try_from(at + 1).unwrap_or(usize::MAX)).copied().unwrap_or(0);
        add_bits(b, comp, "h_sampling", at + 1, sampling, 4, 4);
        add_bits(b, comp, "v_sampling", at + 1, sampling, 0, 4);
        if sampling == 0 {
            issues.push(warn("jpeg.sof", format!("component {i} has zero sampling factors")).at_span(Span::new(at + 1, 1)));
        }
        u8_field(b, comp, "quant_table", ctx.bytes, at + 2);
    }
}

/// SOS (J24/J25): selectors, spectral selection, successive approximation.
fn decorate_sos(b: &mut TreeBuilder, ctx: &mut Ctx, issues: &mut Vec<Issue>, seg: NodeId, start: u64, len: u64) {
    if len < 1 {
        issues.push(err("jpeg.truncated", "SOS needs a component count byte").at_span(Span::new(start, len)));
        return;
    }
    u8_field(b, seg, "component_count", ctx.bytes, start);
    let count = u64::from(ctx.bytes.get(usize::try_from(start).unwrap_or(usize::MAX)).copied().unwrap_or(0));
    let expected = 1 + 2 * count + 3;
    if len != expected {
        issues.push(err("jpeg.sos", format!("SOS component count {count} implies {expected} payload bytes, segment has {len}")).at_span(Span::new(start, len)));
    }
    let avail = len.saturating_sub(4) / 2;
    for i in 0..count.min(avail) {
        let at = start + 1 + i * 2;
        let Some(comp) = ctx.add(b, issues, seg, NodeKind::Structure, "component", Span::new(at, 2), NodeFlags::default()) else { break };
        u8_field(b, comp, "component_selector", ctx.bytes, at);
        let tables = ctx.bytes.get(usize::try_from(at + 1).unwrap_or(usize::MAX)).copied().unwrap_or(0);
        add_bits(b, comp, "dc_table", at + 1, tables, 4, 4);
        add_bits(b, comp, "ac_table", at + 1, tables, 0, 4);
    }
    let tail = start + 1 + 2 * count;
    if tail + 3 <= start + len {
        u8_field(b, seg, "ss", ctx.bytes, tail);
        u8_field(b, seg, "se", ctx.bytes, tail + 1);
        let a = ctx.bytes.get(usize::try_from(tail + 2).unwrap_or(usize::MAX)).copied().unwrap_or(0);
        add_bits(b, seg, "ah", tail + 2, a, 4, 4);
        add_bits(b, seg, "al", tail + 2, a, 0, 4);
    }
}

/// Scan extent: from `start` to the next non-RST marker (or EOF). Returns
/// the end offset, RSTn positions, and whether the scan ran off the file.
/// FF00 is a stuffed data byte; FF FF is fill; both stay inside the scan.
fn scan_extent(bytes: &[u8], start: u64, file_len: u64) -> (u64, Vec<u64>, bool) {
    let mut at = start;
    let mut rsts = Vec::new();
    loop {
        let i = usize::try_from(at).unwrap_or(usize::MAX);
        let Some(&b) = bytes.get(i) else { return (file_len, rsts, true) };
        if b != 0xFF {
            at += 1;
            continue;
        }
        let Some(&next) = bytes.get(i + 1) else { return (file_len, rsts, true) };
        match next {
            0x00 => at += 2,
            0xFF => at += 1,
            0xD0..=0xD7 => {
                rsts.push(at);
                at += 2;
            }
            _ => return (at, rsts, false),
        }
    }
}

/// Total JPEG parse. See module docs for the preservation contract.
pub fn parse_jpeg(bytes: &[u8], limits: &Limits) -> ParseOutcome {
    let file_len = bytes.len() as u64;
    let mut issues: Vec<Issue> = Vec::new();

    if let Err(e) = limits.check_file(file_len) {
        issues.push(e.into());
        return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues);
    }
    if file_len < 2 || bytes.get(0..2) != Some(&[0xFF, 0xD8][..]) {
        issues.push(err("jpeg.signature", "missing SOI marker (FFD8); file preserved verbatim").at_span(Span::new(0, file_len.min(2))));
        return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues);
    }
    let mut b = match TreeBuilder::new("jpeg", Span::new(0, file_len)) {
        Ok(b) => b,
        Err(e) => {
            issues.push(err("jpeg.tree", e.to_string()));
            return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues);
        }
    };
    let root = b.root_id();
    let mut ctx = Ctx { bytes, nodes: 1, limits };
    let Some(_soi) = ctx.add(&mut b, &mut issues, root, NodeKind::Structure, "soi", Span::new(0, 2), NodeFlags::default()) else {
        return bail_verbatim(b, root, 0, file_len, issues);
    };

    let mut cursor = 2u64;
    loop {
        if cursor >= file_len {
            issues.push(warn("jpeg.truncated", "file ended without an EOI marker").at_span(Span::new(file_len, 0)));
            break;
        }
        let i = usize::try_from(cursor).unwrap_or(usize::MAX);
        if bytes.get(i) != Some(&0xFF) {
            issues.push(warn("jpeg.desync", format!("expected a marker (0xFF) at {cursor}); remaining bytes preserved verbatim")).at_span(Span::new(cursor, file_len - cursor)));
            return bail_verbatim(b, root, cursor, file_len, issues);
        }
        // Consume fill bytes (legal FF padding before a marker).
        let mut at = cursor;
        while bytes.get(usize::try_from(at).unwrap_or(usize::MAX)) == Some(&0xFF) {
            at += 1;
        }
        if at >= file_len {
            issues.push(err("jpeg.truncated", "marker fill bytes run off the file").at_span(Span::new(cursor, file_len - cursor)));
            return bail_verbatim(b, root, cursor, file_len, issues);
        }
        let marker = bytes[usize::try_from(at).unwrap_or(usize::MAX)];

        // --- Standalone markers ---
        match marker {
            0xD9 => {
                let _ = ctx.add(&mut b, &mut issues, root, NodeKind::Structure, "eoi", Span::new(cursor, at + 1 - cursor), NodeFlags::default());
                let after = at + 1;
                if after < file_len {
                    issues.push(info("jpeg.trailing", format!("{} trailing byte(s) after EOI preserved verbatim", file_len - after)).at_span(Span::new(after, file_len - after)));
                    let _ = b.add_node(root, NodeKind::Opaque, "trailing", Span::new(after, file_len - after), NodeFlags { unknown: true, ..NodeFlags::default() });
                }
                break;
            }
            0xD8 => {
                issues.push(warn("jpeg.multi_image", "nested SOI; multi-image parsing is deferred, marker preserved").at_span(Span::new(cursor, at + 1 - cursor)));
                let _ = ctx.add(&mut b, &mut issues, root, NodeKind::Structure, "soi", Span::new(cursor, at + 1 - cursor), NodeFlags::default());
                cursor = at + 1;
                continue;
            }
            0x01 | 0xD0..=0xD7 => {
                let label = if marker == 0x01 { "tem" } else { "restart_marker" };
                issues.push(warn("jpeg.marker", format!("standalone marker FF{marker:02X} outside entropy-coded data")).at_span(Span::new(cursor, at + 1 - cursor)));
                let _ = ctx.add(&mut b, &mut issues, root, NodeKind::Structure, label, Span::new(cursor, at + 1 - cursor), NodeFlags::default());
                cursor = at + 1;
                continue;
            }
            0x00 => {
                issues.push(err("jpeg.marker", "FF00 outside entropy-coded data (stuffing is only legal inside a scan)").at_span(Span::new(cursor, 2)));
                return bail_verbatim(b, root, cursor, file_len, issues);
            }
            _ => {}
        }

        // --- Length-prefixed segments ---
        if at + 3 > file_len {
            issues.push(err("jpeg.truncated", format!("marker FF{marker:02X} has no complete length field")).at_span(Span::new(cursor, file_len - cursor)));
            let _ = b.add_node(root, NodeKind::Malformed, "unknown", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
            break;
        }
        let len = u64::from(u16_be(bytes, at + 1).unwrap_or(0));
        if len < 2 {
            issues.push(err("jpeg.length", format!("segment length {len} < 2 (the length field counts itself)")).at_span(Span::new(at + 1, 2)));
            let _ = b.add_node(root, NodeKind::Malformed, "unknown", Span::new(cursor, at + 3 - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
            return bail_verbatim(b, root, at + 3, file_len, issues);
        }
        let seg_end = at + 1 + len;
        let label = segment_label(marker);
        let known = label.is_some();
        let label = label.unwrap_or("unknown_marker");
        if seg_end > file_len {
            issues.push(err("jpeg.truncated", format!("segment FF{marker:02X} declares {len} bytes, only {} present", file_len - at - 1)).at_span(Span::new(cursor, file_len - cursor)));
            let _ = b.add_node(root, NodeKind::Malformed, label, Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, unknown: !known, ..NodeFlags::default() });
            break;
        }
        let flags = NodeFlags { unknown: !known, ..NodeFlags::default() };
        let kind = if known { NodeKind::Structure } else { NodeKind::Opaque };
        let Some(seg) = ctx.add(&mut b, &mut issues, root, kind, label, Span::new(cursor, seg_end - cursor), flags) else {
            return bail_verbatim(b, root, cursor, file_len, issues);
        };
        if !known {
            issues.push(info("jpeg.unknown_marker", format!("unknown marker FF{marker:02X} preserved verbatim ({len}-byte segment assumed)")).at_span(Span::new(cursor, seg_end - cursor)));
        }
        u8_field(&mut b, seg, "marker", bytes, at);
        let _ = b.add_field(seg, Field::new("length", Span::new(at + 1, 2), FieldValue::U16(len as u16)).with_endian(Endian::Big));
        let payload_start = at + 3;
        let payload_len = len - 2;
        match marker {
            0xE0 => decorate_app0(&mut b, &mut ctx, &mut issues, seg, payload_start, payload_len),
            0xE1..=0xEF => decorate_app(&mut b, &mut ctx, &mut issues, seg, marker, payload_start, payload_len),
            0xFE => bytes_field(&mut b, seg, "data", bytes, payload_start, payload_len),
            0xDB => decorate_dqt(&mut b, &mut ctx, &mut issues, seg, payload_start, payload_len),
            0xC4 => decorate_dht(&mut b, &mut ctx, &mut issues, seg, payload_start, payload_len),
            0xCC => decorate_dac(&mut b, &mut ctx, &mut issues, seg, payload_start, payload_len),
            0xDD => {
                if payload_len == 2 {
                    u16_field(&mut b, seg, "restart_interval", bytes, payload_start);
                } else {
                    issues.push(err("jpeg.length", format!("DRI payload must be 2 bytes, has {payload_len}")).at_span(Span::new(payload_start, payload_len)));
                }
            }
            0xDC => {
                if payload_len == 2 {
                    u16_field(&mut b, seg, "number_of_lines", bytes, payload_start);
                } else {
                    issues.push(err("jpeg.length", format!("DNL payload must be 2 bytes, has {payload_len}")).at_span(Span::new(payload_start, payload_len)));
                }
            }
            0xDF => {
                if payload_len == 1 {
                    let v = bytes[usize::try_from(payload_start).unwrap_or(usize::MAX)];
                    add_bits(&mut b, seg, "horizontal_expand", payload_start, v, 4, 4);
                    add_bits(&mut b, seg, "vertical_expand", payload_start, v, 0, 4);
                } else {
                    issues.push(err("jpeg.length", format!("EXP payload must be 1 byte, has {payload_len}")).at_span(Span::new(payload_start, payload_len)));
                }
            }
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xDE => {
                decorate_sof(&mut b, &mut ctx, &mut issues, seg, payload_start, payload_len);
            }
            0xDA => {
                decorate_sos(&mut b, &mut ctx, &mut issues, seg, payload_start, payload_len);
                // Entropy-coded scan until the next non-RST marker (J26–J28).
                let (scan_end, rsts, truncated) = scan_extent(bytes, seg_end, file_len);
                if truncated {
                    issues.push(warn("jpeg.truncated", "entropy-coded scan runs off the file; payload preserved").at_span(Span::new(seg_end, scan_end - seg_end)));
                }
                if scan_end > seg_end {
                    let Some(scan) = ctx.add(&mut b, &mut issues, root, NodeKind::Container, "entropy_coded_data", Span::new(seg_end, scan_end - seg_end), NodeFlags::default()) else {
                        return bail_verbatim(b, root, seg_end, file_len, issues);
                    };
                    let mut data_start = seg_end;
                    for &r in &rsts {
                        if r > data_start {
                            if let Some(d) = ctx.add(&mut b, &mut issues, scan, NodeKind::Payload, "scan_data", Span::new(data_start, r - data_start), NodeFlags::default()) {
                                let _ = d; // span-only: raw access via materialize (no byte duplication)
                            }
                        }
                        if let Some(rm) = ctx.add(&mut b, &mut issues, scan, NodeKind::Structure, "restart_marker", Span::new(r, 2), NodeFlags::default()) {
                            u8_field(&mut b, rm, "marker", bytes, r + 1);
                        }
                        data_start = r + 2;
                    }
                    if scan_end > data_start {
                        let _ = ctx.add(&mut b, &mut issues, scan, NodeKind::Payload, "scan_data", Span::new(data_start, scan_end - data_start), NodeFlags::default());
                    }
                }
                cursor = scan_end;
                continue;
            }
            _ => bytes_field(&mut b, seg, "data", bytes, payload_start, payload_len),
        }
        cursor = seg_end;
    }
    finish(b, issues)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg::fixture::*;
    use rasterweave_core::adapter::AdapterRegistry;
    use rasterweave_core::ops::Editor;
    use rasterweave_core::tree::PathTarget;
    use std::sync::Arc;

    fn parse(bytes: &[u8]) -> ParseOutcome {
        parse_jpeg(bytes, &Limits::default())
    }

    fn field<'a>(out: &'a ParseOutcome, path: &str) -> &'a FieldValue {
        let Some(PathTarget::Field(nid, fi)) = out.tree.resolve_path(path) else {
            panic!("path {path} did not resolve to a field");
        };
        &out.tree.node(nid).unwrap().fields[fi].value
    }

    fn codes(out: &ParseOutcome) -> Vec<String> {
        out.issues.iter().map(|i| i.code.clone()).collect()
    }

    fn has_error(out: &ParseOutcome) -> bool {
        out.issues.iter().any(|i| i.severity == Severity::Error)
    }

    /// Lossless round-trip + integrity + full byte coverage by root children.
    fn roundtrip(bytes: &[u8]) -> ParseOutcome {
        let out = parse(bytes);
        out.tree.check_integrity().unwrap();
        let ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree.clone());
        assert_eq!(ed.materialize().unwrap(), bytes, "round-trip changed bytes");
        let tree = ed.tree().unwrap();
        let root = tree.root();
        let mut at = 0u64;
        for &c in &tree.node(root).unwrap().children {
            let n = tree.node(c).unwrap();
            assert_eq!(n.span.start, at, "coverage gap/overlap at {at}");
            at += n.span.len;
        }
        assert_eq!(at, bytes.len() as u64, "root children must cover the file");
        out
    }

    fn all_fixtures() -> Vec<Vec<u8>> {
        vec![
            jpeg_baseline(), jpeg_progressive(), jpeg_metadata(), jpeg_unknown_marker(),
            jpeg_trailing(), jpeg_no_eoi(), jpeg_restart_dnl(), jpeg_hierarchical(),
            jfxx_app0(),
        ]
    }

    #[test]
    fn roundtrip_all_fixtures() {
        for bytes in all_fixtures() {
            roundtrip(&bytes);
        }
    }

    #[test]
    fn every_truncation_preserves_bytes() {
        for full in [jpeg_baseline(), jpeg_metadata(), jpeg_progressive()] {
            for cut in 0..full.len() {
                let out = parse(&full[..cut]);
                out.tree.check_integrity().unwrap();
                let ed = Editor::new(Arc::from(full[..cut].to_vec())).with_tree(out.tree.clone());
                assert_eq!(ed.materialize().unwrap(), &full[..cut], "cut {cut}");
            }
        }
    }

    #[test]
    fn garbage_never_panics() {
        let mut seed = 0x1234u64;
        let mut lcg = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as u8
        };
        for _ in 0..80 {
            let n = (lcg() as usize) % 128;
            let mut bytes = vec![0xFF, 0xD8];
            for _ in 0..n {
                bytes.push(lcg());
            }
            let out = parse(&bytes);
            let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree);
            assert_eq!(ed.materialize().unwrap(), bytes);
        }
    }

    #[test]
    fn jfif_and_sof_fields() {
        let out = roundtrip(&jpeg_baseline());
        assert!(!has_error(&out), "{:?}", out.issues);
        assert_eq!(field(&out, "jpeg/app0/identifier"), &FieldValue::Text("JFIF".into()));
        assert_eq!(field(&out, "jpeg/app0/version_major"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/app0/version_minor"), &FieldValue::U8(2));
        assert_eq!(field(&out, "jpeg/app0/units"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/app0/x_density"), &FieldValue::U16(96));
        assert_eq!(field(&out, "jpeg/app0/y_density"), &FieldValue::U16(96));
        assert_eq!(field(&out, "jpeg/sof0/precision"), &FieldValue::U8(8));
        assert_eq!(field(&out, "jpeg/sof0/height"), &FieldValue::U16(8));
        assert_eq!(field(&out, "jpeg/sof0/width"), &FieldValue::U16(8));
        assert_eq!(field(&out, "jpeg/sof0/component_count"), &FieldValue::U8(3));
        assert_eq!(field(&out, "jpeg/sof0/component[0]/component_id"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/sof0/component[0]/h_sampling"), &FieldValue::Bits { raw: 2, width: 4 });
        assert_eq!(field(&out, "jpeg/sof0/component[0]/v_sampling"), &FieldValue::Bits { raw: 2, width: 4 });
        assert_eq!(field(&out, "jpeg/sof0/component[1]/quant_table"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/sof0/marker"), &FieldValue::U8(0xC0));
        assert_eq!(field(&out, "jpeg/sof0/length"), &FieldValue::U16(17));
    }

    #[test]
    fn dqt_dht_fields() {
        let out = roundtrip(&jpeg_baseline());
        assert_eq!(field(&out, "jpeg/dqt/quant_table/table_id"), &FieldValue::Bits { raw: 0, width: 4 });
        assert_eq!(field(&out, "jpeg/dqt/quant_table/precision"), &FieldValue::Bits { raw: 0, width: 4 });
        assert_eq!(field(&out, "jpeg/dqt/quant_table/value[0]/v"), &FieldValue::U8(16));
        assert_eq!(field(&out, "jpeg/dqt/quant_table/value[63]/v"), &FieldValue::U8(16));
        assert_eq!(field(&out, "jpeg/dht[0]/huff_table/table_class"), &FieldValue::Bits { raw: 0, width: 4 });
        assert_eq!(field(&out, "jpeg/dht[0]/huff_table/lengths/l1"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/dht[0]/huff_table/symbols/data"), &FieldValue::Bytes(vec![0]));
        assert_eq!(field(&out, "jpeg/dht[1]/huff_table/table_class"), &FieldValue::Bits { raw: 1, width: 4 });
        // 16-bit DQT values.
        let mut p = vec![0x10u8]; // pq=1, id=0
        for i in 0..64u16 {
            p.extend_from_slice(&(i * 3).to_be_bytes());
        }
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&segment(0xDB, &p));
        bytes.extend_from_slice(&[0xFF, 0xD9]);
        let out = roundtrip(&bytes);
        assert_eq!(field(&out, "jpeg/dqt/quant_table/value[5]/v"), &FieldValue::U16(15));
    }

    #[test]
    fn sos_and_scan_spans() {
        let out = roundtrip(&jpeg_baseline());
        assert_eq!(field(&out, "jpeg/sos/component_count"), &FieldValue::U8(3));
        assert_eq!(field(&out, "jpeg/sos/component[0]/component_selector"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/sos/ss"), &FieldValue::U8(0));
        assert_eq!(field(&out, "jpeg/sos/se"), &FieldValue::U8(63));
        // Scan: one entropy_coded_data container with scan_data / restart children.
        let Some(PathTarget::Node(scan)) = out.tree.resolve_path("jpeg/entropy_coded_data") else {
            panic!("scan node missing");
        };
        let kids = &out.tree.node(scan).unwrap().children;
        let labels: Vec<&str> = kids.iter().map(|&c| out.tree.node(c).unwrap().label.as_str()).collect();
        assert_eq!(labels, vec!["scan_data", "restart_marker", "scan_data"]);
        // scan_bytes() = 12 FF00 34 | FFD0 | 56 FF00 78
        let bytes = jpeg_baseline();
        let scan_node = out.tree.node(scan).unwrap();
        let start = usize::try_from(scan_node.span.start).unwrap();
        let end = usize::try_from(scan_node.span.checked_end().unwrap()).unwrap();
        assert_eq!(&bytes[start..end], &scan_bytes());
        assert_eq!(field(&out, "jpeg/entropy_coded_data/restart_marker/marker"), &FieldValue::U8(0xD0));
    }

    #[test]
    fn progressive_two_scans() {
        let out = roundtrip(&jpeg_progressive());
        assert!(!has_error(&out), "{:?}", out.issues);
        assert!(out.tree.resolve_path("jpeg/sof2").is_some());
        assert!(out.tree.resolve_path("jpeg/sos[1]").is_some());
        assert!(out.tree.resolve_path("jpeg/entropy_coded_data[1]").is_some());
        assert_eq!(field(&out, "jpeg/sos[0]/se"), &FieldValue::U8(0));
        assert_eq!(field(&out, "jpeg/sos[1]/ss"), &FieldValue::U8(1));
        // RST1 inside the second scan.
        assert_eq!(field(&out, "jpeg/entropy_coded_data[1]/restart_marker/marker"), &FieldValue::U8(0xD1));
    }

    #[test]
    fn metadata_identification() {
        let out = roundtrip(&jpeg_metadata());
        assert!(!has_error(&out), "{:?}", out.issues);
        assert!(out.tree.resolve_path("jpeg/app1/exif").is_some());
        assert_eq!(field(&out, "jpeg/app2[0]/chunk_number"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/app2[0]/chunk_count"), &FieldValue::U8(2));
        assert_eq!(field(&out, "jpeg/app2[1]/chunk_number"), &FieldValue::U8(2));
        assert!(out.tree.resolve_path("jpeg/app2[0]/icc_profile").is_some());
        assert_eq!(field(&out, "jpeg/app14/color_transform"), &FieldValue::U8(1));
        assert_eq!(field(&out, "jpeg/app14/version"), &FieldValue::U16(101));
        assert!(out.tree.resolve_path("jpeg/app13/photoshop").is_some());
        assert_eq!(field(&out, "jpeg/com/data"), &FieldValue::Bytes(b"hello".to_vec()));
    }

    #[test]
    fn jfxx_extension() {
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&jfxx_app0());
        bytes.extend_from_slice(&[0xFF, 0xD9]);
        let out = roundtrip(&bytes);
        assert_eq!(field(&out, "jpeg/app0/identifier"), &FieldValue::Text("JFXX".into()));
        assert_eq!(field(&out, "jpeg/app0/extension_code"), &FieldValue::U8(0x10));
        assert!(out.tree.resolve_path("jpeg/app0/thumbnail").is_some());
    }

    #[test]
    fn unknown_marker_verbatim() {
        let out = roundtrip(&jpeg_unknown_marker());
        let Some(PathTarget::Node(nid)) = out.tree.resolve_path("jpeg/unknown_marker") else {
            panic!("unknown marker node missing");
        };
        assert!(out.tree.node(nid).unwrap().flags.unknown);
        assert!(codes(&out).contains(&"jpeg.unknown_marker".to_string()));
        assert_eq!(field(&out, "jpeg/unknown_marker/data"), &FieldValue::Bytes(vec![1, 2, 3]));
    }

    #[test]
    fn trailing_and_no_eoi() {
        let out = roundtrip(&jpeg_trailing());
        let Some(PathTarget::Node(nid)) = out.tree.resolve_path("jpeg/trailing") else {
            panic!("trailing node missing");
        };
        assert_eq!(out.tree.node(nid).unwrap().span.len, 4);
        assert!(codes(&out).contains(&"jpeg.trailing".to_string()));
        let out = roundtrip(&jpeg_no_eoi());
        assert!(codes(&out).contains(&"jpeg.truncated".to_string()));
        assert!(out.tree.resolve_path("jpeg/eoi").is_none());
    }

    #[test]
    fn malformed_segments_preserve_bytes() {
        // Length < 2.
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x01, 0xAA, 0xFF, 0xD9];
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"jpeg.length".to_string()));
        // Truncated segment (declares more than present).
        bytes = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00, 0x01, 0x02];
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"jpeg.truncated".to_string()));
        // SOF component count disagrees with length.
        let mut sof = sof0(8, 8);
        sof[9] = 4; // count byte (payload offset 5 + 4-byte segment header FF C0 len_hi len_lo)
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&sof);
        bytes.extend_from_slice(&[0xFF, 0xD9]);
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"jpeg.sof".to_string()));
        // DHT symbol count > 256.
        let counts = [20u8; 16]; // sum 320
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&dht(0, 0, &counts, &[0; 320]));
        bytes.extend_from_slice(&[0xFF, 0xD9]);
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"jpeg.dht".to_string()));
    }

    #[test]
    fn restart_dnl_dac_dhp_exp() {
        let out = roundtrip(&jpeg_restart_dnl());
        assert_eq!(field(&out, "jpeg/dri/restart_interval"), &FieldValue::U16(4));
        assert_eq!(field(&out, "jpeg/dnl/number_of_lines"), &FieldValue::U16(64));
        let out = roundtrip(&jpeg_hierarchical());
        assert!(out.tree.resolve_path("jpeg/dhp").is_some());
        assert_eq!(field(&out, "jpeg/dhp/precision"), &FieldValue::U8(8));
        assert_eq!(field(&out, "jpeg/exp/horizontal_expand"), &FieldValue::Bits { raw: 1, width: 4 });
        assert_eq!(field(&out, "jpeg/exp/vertical_expand"), &FieldValue::Bits { raw: 1, width: 4 });
        assert_eq!(field(&out, "jpeg/dac/arith_table/conditioning"), &FieldValue::U8(1));
    }

    #[test]
    fn fill_bytes_and_nested_soi() {
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&[0xFF, 0xFF, 0xFF]); // fill before COM
        bytes.extend_from_slice(&com(b"hi"));
        bytes.extend_from_slice(&[0xFF, 0xD8]); // nested SOI
        bytes.extend_from_slice(&[0xFF, 0xD9]);
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"jpeg.multi_image".to_string()));
        assert_eq!(field(&out, "jpeg/com/data"), &FieldValue::Bytes(b"hi".to_vec()));
    }

    #[test]
    fn limits_preserve_bytes() {
        let bytes = jpeg_baseline();
        let limits = Limits { max_nodes: 8, ..Limits::default() };
        let out = parse_jpeg(&bytes, &limits);
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree);
        assert_eq!(ed.materialize().unwrap(), bytes);
        let limits = Limits { max_file: 4, ..Limits::default() };
        let out = parse_jpeg(&bytes, &limits);
        let ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree);
        assert_eq!(ed.materialize().unwrap(), bytes);
    }

    #[test]
    fn sniff_and_registry() {
        let a = JpegAdapter;
        assert_eq!(a.sniff(&[0xFF, 0xD8, 0xFF, 0xE0]).confidence, Confidence::Certain);
        assert_eq!(a.sniff(&[0xFF, 0xD8]).confidence, Confidence::Probable);
        assert_eq!(a.sniff(b"GIF89a").confidence, Confidence::None);
        let mut r = AdapterRegistry::new();
        r.register(Box::new(JpegAdapter)).unwrap();
        let d = r.detect(&jpeg_baseline());
        assert_eq!(d.chosen.as_deref(), Some("jpeg@1"));
    }
}
