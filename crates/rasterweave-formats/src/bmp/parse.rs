//! BMP total parser + adapter (F024; inventory B01–B19, B23–B26 basics;
//! TASK 3.12 lossless preservation; wingdi spec S22).
//!
//! Every byte ends up in exactly one verbatim span: file header, DIB
//! header (variant dispatched by size), BI_BITFIELDS mask block, palette,
//! header→pixel gaps, the pixel array, and post-bfSize trailing data.
//! Problems are issues, never panics, never dropped bytes; declared-vs-
//! actual disagreements (bfSize, bfOffBits, biSizeImage, palette counts)
//! are reported, never silently repaired. Field *editing* conveniences and
//! dependent-value recalc policies arrive with F025; decoding with F026.

use rasterweave_core::adapter::{AdapterId, Confidence, FormatAdapter, ParseOutcome, SerializeError, Sniff};
use rasterweave_core::document::Document;
use rasterweave_core::limits::Limits;
use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::preview::{PreviewLimits, PreviewOutcome};
use rasterweave_core::tree::{Endian, Field, FieldValue, NodeFlags, NodeId, NodeKind, Span, TreeBuilder};
use rasterweave_core::tree::PathTarget;
use rasterweave_core::validation::{Issue, Severity};

use crate::bmp::fields::{self, DibVariant};

/// The 2-byte BITMAPFILEHEADER signature.
pub const BM_SIGNATURE: [u8; 2] = *b"BM";

/// OS/2 bitmap-family signatures (BA array; IC/PT/CI/CP icon/pointer).
/// Recognized and walked best-effort; flagged `unknown` (B01).
const OS2_SIGNATURES: [&[u8; 2]; 5] = [b"BA", b"IC", b"PT", b"CI", b"CP"];

/// The BMP format adapter (`bmp@1`).
pub struct BmpAdapter;

impl FormatAdapter for BmpAdapter {
    fn id(&self) -> AdapterId {
        "bmp@1".into()
    }

    fn extensions(&self) -> &[&'static str] {
        &["bmp", "dib"]
    }

    fn sniff(&self, head: &[u8]) -> Sniff {
        if head.starts_with(&BM_SIGNATURE) {
            if let Some(size) = u32_le(head, 14) {
                if fields::dib_variant(size).is_some() {
                    return Sniff::new(Confidence::Certain, "BM signature + known DIB header size");
                }
            }
            return Sniff::new(Confidence::Probable, "BM signature");
        }
        if OS2_SIGNATURES.iter().any(|m| head.starts_with(m.as_slice())) {
            return Sniff::new(Confidence::Possible, "OS/2 bitmap family signature");
        }
        if head.len() >= 18 {
            if let Some(size) = u32_le(head, 0) {
                if fields::dib_variant(size).is_some() {
                    return Sniff::new(Confidence::Possible, "headerless DIB header size");
                }
            }
        }
        Sniff::none()
    }

    fn parse(&self, bytes: &[u8], limits: &Limits) -> ParseOutcome {
        parse_bmp(bytes, limits)
    }

    fn apply(&self, editor: &mut Editor, op: &MutationOp) -> Result<Option<OpOutcome>, MutationError> {
        // F025: ergonomic bfType edits — the field is raw bytes, but a text
        // value ("BA", "BM") is the natural way to name a 2-byte signature.
        if let MutationOp::SetField { target, value: FieldValue::Text(s) } = op {
            if target.ends_with("/bfType") {
                if s.len() != 2 || !s.is_ascii() {
                    return Err(MutationError::UnsupportedValue {
                        target: target.clone(),
                        what: "bfType must be exactly two ASCII bytes",
                    });
                }
                let span = editor.tree().and_then(|tree| match tree.resolve_path(target)? {
                    PathTarget::Field(nid, fi) => tree.node(nid)?.fields.get(fi).map(|f| f.span),
                    _ => None,
                });
                if let Some(span) = span {
                    return Ok(Some(editor.apply(&MutationOp::RawReplace { range: span, bytes: s.as_bytes().to_vec() })?));
                }
            }
        }
        // Every other op (including typed SetField on any DIB/palette field)
        // is handled by the generic engine; dependent values are export-time
        // policies (D021), never silently rewritten mid-session.
        Ok(None)
    }

    /// Export with requested dependent-value fixups (F025; B02/B04/B10).
    ///
    /// Policies: `bmp.bf_size`, `bmp.bf_off_bits`, `bmp.size_image`, each
    /// `Recalculate` / `Preserve` / `Explicit(v)` (mode defaults: Preserve
    /// mode recalculates, Structural/Raw preserve). Fixups touch only the
    /// materialized copy; the document and its history stay untouched.
    fn serialize(&self, editor: &Editor) -> Result<Vec<u8>, SerializeError> {
        let mut bytes = editor.materialize()?;
        let Some(tree) = editor.tree() else { return Ok(bytes) };
        super::policy::apply_policies(&mut bytes, tree, editor.policies())?;
        Ok(bytes)
    }

    fn preview(&self, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome {
        match doc.materialize() {
            Ok(bytes) => super::decode::preview_bmp(&bytes, lim),
            Err(e) => PreviewOutcome::failed(vec![Issue::new(Severity::Error, "bmp.preview", e.to_string())]),
        }
    }
}

fn u16_le(bytes: &[u8], at: u64) -> Option<u16> {
    let i = usize::try_from(at).ok()?;
    let b = bytes.get(i..i + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_le(bytes: &[u8], at: u64) -> Option<u32> {
    let i = usize::try_from(at).ok()?;
    let b = bytes.get(i..i + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Declared-vs-actual audit inputs for the uncompressed pixel array.
struct PixelAudit {
    width: u32,
    height: u32,
    bitcount: u16,
    sizeimage: u32,
}

/// Total BMP parse. See module docs for the preservation contract.
pub fn parse_bmp(bytes: &[u8], limits: &Limits) -> ParseOutcome {
    let file_len = bytes.len() as u64;
    let mut issues: Vec<Issue> = Vec::new();

    if let Err(e) = limits.check_file(file_len) {
        issues.push(e.into());
        return ParseOutcome::new(
            verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }),
            issues,
        );
    }
    let mut b = match TreeBuilder::new("bmp", Span::new(0, file_len)) {
        Ok(b) => b,
        Err(e) => {
            issues.push(Issue::new(Severity::Error, "bmp.tree", e.to_string()));
            return ParseOutcome::new(verbatim_tree(file_len, NodeKind::Malformed, "raw", NodeFlags { malformed: true, ..NodeFlags::default() }), issues);
        }
    };
    let root = b.root_id();
    let mut nodes: u64 = 1;

    // --- Signature / file header (B01–B04) ---
    if file_len < 2 {
        if file_len > 0 {
            let _ = b.add_node(root, NodeKind::Malformed, "signature", Span::new(0, file_len), NodeFlags { malformed: true, ..NodeFlags::default() });
        }
        issues.push(Issue::new(Severity::Error, "bmp.signature", "file shorter than the 2-byte BM signature").at_span(Span::new(0, file_len)));
        return finish(b, issues);
    }
    let magic = [bytes[0], bytes[1]];
    let is_bm = magic == BM_SIGNATURE;
    let is_os2 = OS2_SIGNATURES.iter().any(|m| **m == magic);

    let dib_at: u64;
    let mut bf_size: Option<u32> = None;
    let mut bf_off: Option<u32> = None;
    if is_bm || is_os2 {
        if file_len < 14 {
            let _ = b.add_node(root, NodeKind::Malformed, "file_header", Span::new(0, file_len), NodeFlags { malformed: true, ..NodeFlags::default() });
            issues.push(Issue::new(Severity::Error, "bmp.truncated", format!("file header truncated: {file_len} of 14 bytes")).at_span(Span::new(0, file_len)));
            return finish(b, issues);
        }
        let flags = NodeFlags { unknown: is_os2, ..NodeFlags::default() };
        let Some(fh) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Structure, "file_header", Span::new(0, 14), flags) else {
            return bail_verbatim(b, root, 0, file_len, issues);
        };
        let _ = b.add_field(fh, Field::new("bfType", Span::new(0, 2), FieldValue::Bytes(magic.to_vec())));
        let _ = b.add_field(fh, Field::new("bfSize", Span::new(2, 4), FieldValue::U32(u32_le(bytes, 2).unwrap_or(0))).with_endian(Endian::Little));
        let _ = b.add_field(fh, Field::new("bfReserved1", Span::new(6, 2), FieldValue::U16(u16_le(bytes, 6).unwrap_or(0))).with_endian(Endian::Little));
        let _ = b.add_field(fh, Field::new("bfReserved2", Span::new(8, 2), FieldValue::U16(u16_le(bytes, 8).unwrap_or(0))).with_endian(Endian::Little));
        let _ = b.add_field(fh, Field::new("bfOffBits", Span::new(10, 4), FieldValue::U32(u32_le(bytes, 10).unwrap_or(0))).with_endian(Endian::Little));
        bf_size = u32_le(bytes, 2);
        bf_off = u32_le(bytes, 10);
        if is_os2 {
            issues.push(Issue::new(Severity::Info, "bmp.os2_signature", format!("OS/2 family signature {:?}; best-effort DIB walk", String::from_utf8_lossy(&magic))).at_target("bmp/file_header"));
        }
        dib_at = 14;
    } else if file_len >= 4 && fields::dib_variant(u32_le(bytes, 0).unwrap_or(0)).is_some() {
        // Headerless DIB (.dib): no BITMAPFILEHEADER, pixels follow palette.
        issues.push(Issue::new(Severity::Info, "bmp.headerless", "no BITMAPFILEHEADER; headerless DIB walked from offset 0").at_span(Span::new(0, 4)));
        dib_at = 0;
    } else {
        let _ = b.add_node(root, NodeKind::Malformed, "signature", Span::new(0, 2), NodeFlags { malformed: true, ..NodeFlags::default() });
        issues.push(Issue::new(Severity::Error, "bmp.signature", "BM signature mismatch; remainder preserved verbatim").at_span(Span::new(0, 2)));
        if file_len > 2 {
            let _ = b.add_node(root, NodeKind::Opaque, "unknown", Span::new(2, file_len - 2), NodeFlags { unknown: true, ..NodeFlags::default() });
        }
        return finish(b, issues);
    }

    // --- DIB header (B05–B14) ---
    let remaining = file_len - dib_at;
    if remaining < 4 {
        if remaining > 0 {
            let _ = b.add_node(root, NodeKind::Malformed, "dib_header", Span::new(dib_at, remaining), NodeFlags { malformed: true, ..NodeFlags::default() });
        }
        issues.push(Issue::new(Severity::Error, "bmp.truncated", format!("{remaining} byte(s) at {dib_at} cannot hold a DIB size dword")).at_span(Span::new(dib_at, remaining)));
        return finish(b, issues);
    }
    let size = u32_le(bytes, dib_at).unwrap_or(0);
    if size < 4 {
        let _ = b.add_node(root, NodeKind::Malformed, "dib_header", Span::new(dib_at, remaining), NodeFlags { malformed: true, ..NodeFlags::default() });
        issues.push(Issue::new(Severity::Error, "bmp.dib_size", format!("DIB header size {size} is smaller than its own size field")).at_span(Span::new(dib_at, 4)));
        return finish(b, issues);
    }
    if u64::from(size) > remaining {
        let _ = b.add_node(root, NodeKind::Malformed, "dib_header", Span::new(dib_at, remaining), NodeFlags { malformed: true, ..NodeFlags::default() });
        issues.push(Issue::new(Severity::Error, "bmp.truncated", format!("DIB header declares {size} bytes but only {remaining} present; kept verbatim")).at_span(Span::new(dib_at, remaining)));
        return finish(b, issues);
    }

    let mut cursor = dib_at + u64::from(size);
    let mut compression = 0u32;
    let mut clrused = 0u32;
    let mut audit: Option<PixelAudit> = None;

    match fields::dib_variant(size) {
        Some(variant) => {
            let Some(dib) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Structure, variant.label(), Span::new(dib_at, u64::from(size)), NodeFlags::default()) else {
                return bail_verbatim(b, root, dib_at, file_len, issues);
            };
            let path = format!("bmp/{}", variant.label());
            fields::decorate_dib(&mut b, dib, variant, bytes, dib_at, &path, &mut issues);

            let (width, height): (i32, i32) = match variant {
                DibVariant::Core => (i32::from(u16_le(bytes, dib_at + 4).unwrap_or(0)), i32::from(u16_le(bytes, dib_at + 6).unwrap_or(0))),
                _ => (u32_le(bytes, dib_at + 4).unwrap_or(0) as i32, u32_le(bytes, dib_at + 8).unwrap_or(0) as i32),
            };
            let bitcount = match variant {
                DibVariant::Core => u16_le(bytes, dib_at + 10).unwrap_or(0),
                DibVariant::Os22xShort => u16_le(bytes, dib_at + 14).unwrap_or(0),
                _ => {
                    compression = u32_le(bytes, dib_at + 16).unwrap_or(0);
                    clrused = u32_le(bytes, dib_at + 32).unwrap_or(0);
                    let sizeimage = u32_le(bytes, dib_at + 20).unwrap_or(0);
                    if width > 0 && height != 0 && matches!(compression, 0 | 3 | 6) {
                        audit = Some(PixelAudit { width: width.unsigned_abs(), height: height.unsigned_abs(), bitcount: u16_le(bytes, dib_at + 14).unwrap_or(0), sizeimage });
                    }
                    u16_le(bytes, dib_at + 14).unwrap_or(0)
                }
            };
            if matches!(variant, DibVariant::Core | DibVariant::Os22xShort) && width > 0 && height != 0 {
                audit = Some(PixelAudit { width: width.unsigned_abs(), height: height.unsigned_abs(), bitcount, sizeimage: 0 });
            }

            // BI_BITFIELDS mask block follows the 40-byte INFO header
            // (12 bytes RGB; 16 for the rare BI_ALPHABITFIELDS). V2+ carry
            // masks inside the header instead.
            if variant == DibVariant::Info && matches!(compression, 3 | 6) {
                let mlen: u64 = if compression == 6 { 16 } else { 12 };
                if file_len - cursor < mlen {
                    if file_len > cursor {
                        let _ = b.add_node(root, NodeKind::Malformed, "masks", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    }
                    issues.push(Issue::new(Severity::Error, "bmp.truncated", format!("bitfields mask block truncated at {cursor}")).at_span(Span::new(cursor, file_len - cursor)));
                    return finish(b, issues);
                }
                let Some(m) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Structure, "masks", Span::new(cursor, mlen), NodeFlags::default()) else {
                    return bail_verbatim(b, root, cursor, file_len, issues);
                };
                let names = ["red_mask", "green_mask", "blue_mask", "alpha_mask"];
                let count = if compression == 6 { 4 } else { 3 };
                for (k, name) in names.iter().enumerate().take(count) {
                    let off = cursor + k as u64 * 4;
                    if let Some(v) = u32_le(bytes, off) {
                        let _ = b.add_field(m, Field::new(*name, Span::new(off, 4), FieldValue::U32(v)).with_endian(Endian::Little));
                    }
                }
                cursor += mlen;
            }

            // --- Palette (B12/B15): RGBQUAD, or RGBTRIPLE for CORE ---
            if matches!(bitcount, 1 | 4 | 8) {
                let default_entries = 1u64 << bitcount;
                let entries = if clrused > 0 { u64::from(clrused) } else { default_entries };
                if clrused > 0 && u64::from(clrused) > default_entries {
                    issues.push(Issue::new(Severity::Warning, "bmp.clrused", format!("clrused {clrused} exceeds 2^bitcount ({default_entries})")).at_target(path.clone()));
                }
                let entry_size = variant.entry_size();
                let Some(pal_bytes) = entries.checked_mul(entry_size) else {
                    if file_len > cursor {
                        let _ = b.add_node(root, NodeKind::Malformed, "palette", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    }
                    issues.push(Issue::new(Severity::Error, "bmp.palette_size", "palette byte count overflows").at_span(Span::new(cursor, file_len - cursor)));
                    return finish(b, issues);
                };
                if pal_bytes > file_len - cursor {
                    if file_len > cursor {
                        let _ = b.add_node(root, NodeKind::Malformed, "palette", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    }
                    issues.push(Issue::new(Severity::Error, "bmp.palette_truncated", format!("palette declares {entries} entries ({pal_bytes} bytes) but only {} present; kept verbatim", file_len - cursor)).at_span(Span::new(cursor, file_len - cursor)));
                    return finish(b, issues);
                }
                if let Err(e) = limits.check_alloc(pal_bytes) {
                    issues.push(e.into());
                    if file_len > cursor {
                        let _ = b.add_node(root, NodeKind::Malformed, "palette", Span::new(cursor, file_len - cursor), NodeFlags { malformed: true, ..NodeFlags::default() });
                    }
                    return finish(b, issues);
                }
                let Some(pal) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Container, "palette", Span::new(cursor, pal_bytes), NodeFlags::default()) else {
                    return bail_verbatim(b, root, cursor, file_len, issues);
                };
                if nodes.saturating_add(entries) <= limits.max_nodes {
                    for i in 0..entries {
                        let at = cursor + i * entry_size;
                        let Some(entry) = add_node(&mut b, &mut nodes, limits, &mut issues, pal, NodeKind::Structure, "entry", Span::new(at, entry_size), NodeFlags::default()) else {
                            break; // container span already covers every byte
                        };
                        fields::decorate_palette_entry(&mut b, entry, bytes, at, entry_size);
                    }
                } else {
                    issues.push(Issue::new(Severity::Warning, "bmp.palette_nodes", format!("{entries} palette entries exceed the node budget; palette bytes preserved, entry interpretation skipped")).at_target("bmp/palette"));
                }
                cursor += pal_bytes;
            }
        }
        None => {
            // Unrecognized DIB size: header verbatim, remainder located
            // best-effort via bfOffBits (no palette interpretation).
            let Some(_dib) = add_node(&mut b, &mut nodes, limits, &mut issues, root, NodeKind::Opaque, "dib_header", Span::new(dib_at, u64::from(size)), NodeFlags { unknown: true, ..NodeFlags::default() }) else {
                return bail_verbatim(b, root, dib_at, file_len, issues);
            };
            issues.push(Issue::new(Severity::Warning, "bmp.dib_unknown", format!("unrecognized DIB header size {size}; preserved verbatim")).at_span(Span::new(dib_at, u64::from(size))));
        }
    }

    tail_regions(b, root, &mut nodes, limits, issues, cursor, bf_off, bf_size, file_len, compression, audit)
}

/// Gap + pixel array + trailing split, shared by the known and unknown
/// DIB paths. All disagreements are issues; bytes are never moved.
#[allow(clippy::too_many_arguments)]
fn tail_regions(
    mut b: TreeBuilder,
    root: NodeId,
    nodes: &mut u64,
    limits: &Limits,
    mut issues: Vec<Issue>,
    start: u64,
    bf_off: Option<u32>,
    bf_size: Option<u32>,
    file_len: u64,
    compression: u32,
    audit: Option<PixelAudit>,
) -> ParseOutcome {
    let mut pixel_start = bf_off.map(u64::from).unwrap_or(start);
    if let Some(off) = bf_off {
        let off = u64::from(off);
        if off < start {
            issues.push(Issue::new(Severity::Error, "bmp.offbits_overlap", format!("bfOffBits {off} points inside header/palette (which end at {start}); pixel array clamped to {start}, bytes preserved")).at_span(Span::new(10, 4)));
            pixel_start = start;
        } else if off > file_len {
            issues.push(Issue::new(Severity::Error, "bmp.offbits_beyond", format!("bfOffBits {off} is beyond the {file_len}-byte file")).at_span(Span::new(10, 4)));
            if start < file_len {
                let _ = b.add_node(root, NodeKind::Opaque, "gap", Span::new(start, file_len - start), NodeFlags { reserved: true, ..NodeFlags::default() });
            }
            return finish(b, issues);
        }
    }
    if pixel_start > start {
        let Some(_gap) = add_node(&mut b, nodes, limits, &mut issues, root, NodeKind::Opaque, "gap", Span::new(start, pixel_start - start), NodeFlags { reserved: true, ..NodeFlags::default() }) else {
            return bail_verbatim(b, root, start, file_len, issues);
        };
    }

    let mut pixels_end = file_len;
    if let Some(bs) = bf_size {
        let bs = u64::from(bs);
        if bs == 0 {
            issues.push(Issue::new(Severity::Warning, "bmp.bfsize", "bfSize is 0; actual file length used for the pixel array").at_span(Span::new(2, 4)));
        } else if bs > file_len {
            issues.push(Issue::new(Severity::Error, "bmp.bfsize", format!("declared bfSize {bs} exceeds the actual {file_len}-byte file")).at_span(Span::new(2, 4)));
        } else if bs != file_len {
            issues.push(Issue::new(Severity::Warning, "bmp.bfsize", format!("declared bfSize {bs} differs from actual file length {file_len}")).at_span(Span::new(2, 4)));
            if bs >= pixel_start {
                pixels_end = bs;
            } else {
                issues.push(Issue::new(Severity::Error, "bmp.bfsize", format!("bfSize {bs} is smaller than the pixel-array offset {pixel_start}")).at_span(Span::new(2, 4)));
            }
        }
    }

    if pixel_start < pixels_end {
        let label = match compression {
            1 | 2 => "rle_data",
            4 | 5 => "embedded",
            _ => "pixels",
        };
        let Some(_px) = add_node(&mut b, nodes, limits, &mut issues, root, NodeKind::Payload, label, Span::new(pixel_start, pixels_end - pixel_start), NodeFlags::default()) else {
            return bail_verbatim(b, root, pixel_start, file_len, issues);
        };
        if matches!(compression, 4 | 5) {
            issues.push(Issue::new(Severity::Info, "bmp.embedded", "embedded JPEG/PNG payload preserved verbatim (B23); decoded by the inner format, not this adapter").at_span(Span::new(pixel_start, pixels_end - pixel_start)));
        }
        if let Some(a) = audit {
            if let Some(expected) = fields::row_stride(a.width, a.bitcount).and_then(|s| s.checked_mul(u64::from(a.height))) {
                if a.sizeimage != 0 && u64::from(a.sizeimage) != expected {
                    issues.push(Issue::new(Severity::Warning, "bmp.sizeimage", format!("biSizeImage {} differs from stride×|height| = {expected}", a.sizeimage)).at_span(Span::new(0, 0)));
                }
                if pixels_end - pixel_start < expected {
                    issues.push(Issue::new(Severity::Warning, "bmp.pixels_short", format!("pixel array holds {} byte(s), expected {expected} for {}×{} at {}bpp", pixels_end - pixel_start, a.width, a.height, a.bitcount)).at_span(Span::new(pixel_start, pixels_end - pixel_start)));
                }
            }
        }
    }
    if pixels_end < file_len {
        let Some(_tr) = add_node(&mut b, nodes, limits, &mut issues, root, NodeKind::Trailing, "trailing", Span::new(pixels_end, file_len - pixels_end), NodeFlags { trailing: true, ..NodeFlags::default() }) else {
            return bail_verbatim(b, root, pixels_end, file_len, issues);
        };
        issues.push(Issue::new(Severity::Info, "bmp.trailing", format!("{} byte(s) after declared bfSize preserved verbatim", file_len - pixels_end)).at_span(Span::new(pixels_end, file_len - pixels_end)));
    }
    finish(b, issues)
}

/// Node-budgeted add. `None` means the caller must cover the remaining
/// bytes verbatim and finish (the budget issue is already recorded).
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
            issues.push(Issue::new(Severity::Error, "bmp.tree", e.to_string()));
            None
        }
    }
}

fn finish(b: TreeBuilder, issues: Vec<Issue>) -> ParseOutcome {
    match b.build() {
        Ok(tree) => ParseOutcome::new(tree, issues),
        Err(e) => {
            let mut issues = issues;
            issues.push(Issue::new(Severity::Error, "bmp.tree", e.to_string()));
            ParseOutcome::new(verbatim_tree(0, NodeKind::Malformed, "raw", NodeFlags::default()), issues)
        }
    }
}

fn bail_verbatim(mut b: TreeBuilder, root: NodeId, from: u64, file_len: u64, issues: Vec<Issue>) -> ParseOutcome {
    if from < file_len {
        // One final coverage node beyond the budget: totality wins; the
        // budget issue is already recorded.
        let _ = b.add_node(root, NodeKind::Opaque, "unknown", Span::new(from, file_len - from), NodeFlags { unknown: true, ..NodeFlags::default() });
    }
    finish(b, issues)
}

fn verbatim_tree(len: u64, kind: NodeKind, label: &str, flags: NodeFlags) -> rasterweave_core::tree::StructureTree {
    let mut b = TreeBuilder::new("bmp", Span::new(0, len)).expect("constant valid root label");
    let root = b.root_id();
    let _ = b.add_node(root, kind, label, Span::new(0, len), flags);
    b.build().expect("two-node tree integrity")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bmp::fixture::*;
    use rasterweave_core::adapter::AdapterRegistry;
    use rasterweave_core::ops::{Editor, MutationOp};
    use rasterweave_core::tree::PathTarget;
    use rasterweave_core::validation::{RecalcPolicy, ValidityMode};
    use std::sync::Arc;

    fn parse(bytes: &[u8]) -> ParseOutcome {
        parse_bmp(bytes, &Limits::default())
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
        assert_eq!(BmpAdapter.serialize(&ed).unwrap(), bytes, "round-trip changed bytes");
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

    #[test]
    fn roundtrip_all_fixtures() {
        for bytes in [
            bmp_24bpp(), bmp_8bpp(), bmp_1bpp(), bmp_topdown(), bmp_rle8(),
            bmp_bitfields16(), bmp_v5(), bmp_core(), bmp_os22x(), bmp_with_gap(),
            bmp_with_trailing(), bmp_unknown_dib(), bmp_headerless(), bmp_embedded_png(),
        ] {
            roundtrip(&bytes);
        }
    }

    #[test]
    fn file_header_fields() {
        let out = roundtrip(&bmp_24bpp());
        assert_eq!(field(&out, "bmp/file_header/bfType"), &FieldValue::Bytes(b"BM".to_vec()));
        assert_eq!(field(&out, "bmp/file_header/bfSize"), &FieldValue::U32(70));
        assert_eq!(field(&out, "bmp/file_header/bfReserved1"), &FieldValue::U16(0));
        assert_eq!(field(&out, "bmp/file_header/bfReserved2"), &FieldValue::U16(0));
        assert_eq!(field(&out, "bmp/file_header/bfOffBits"), &FieldValue::U32(54));
        assert!(!has_error(&out), "{:?}", out.issues);
    }

    #[test]
    fn info_fields_24bpp() {
        let out = roundtrip(&bmp_24bpp());
        assert_eq!(field(&out, "bmp/info_header/size"), &FieldValue::U32(40));
        assert_eq!(field(&out, "bmp/info_header/width"), &FieldValue::I64(2));
        assert_eq!(field(&out, "bmp/info_header/height"), &FieldValue::I64(2));
        assert_eq!(field(&out, "bmp/info_header/planes"), &FieldValue::U16(1));
        assert_eq!(field(&out, "bmp/info_header/bitcount"), &FieldValue::U16(24));
        assert_eq!(field(&out, "bmp/info_header/compression"), &FieldValue::Enum { raw: 0, name: Some("rgb".into()) });
        assert_eq!(field(&out, "bmp/info_header/sizeimage"), &FieldValue::U32(16));
        assert_eq!(field(&out, "bmp/info_header/xpels_per_meter"), &FieldValue::I64(2835));
        assert_eq!(field(&out, "bmp/info_header/clrused"), &FieldValue::U32(0));
        // pixels node covers the array.
        let Some(PathTarget::Node(px)) = out.tree.resolve_path("bmp/pixels") else { panic!("no pixels node") };
        assert_eq!(out.tree.node(px).unwrap().span, Span::new(54, 16));
    }

    #[test]
    fn palette_8bpp_entries() {
        let out = roundtrip(&bmp_8bpp());
        let Some(PathTarget::Node(pal)) = out.tree.resolve_path("bmp/palette") else { panic!("no palette") };
        let pal_node = out.tree.node(pal).unwrap();
        assert_eq!(pal_node.span, Span::new(54, 16));
        assert_eq!(pal_node.children.len(), 4);
        assert_eq!(field(&out, "bmp/palette/entry[1]/b"), &FieldValue::U8(40));
        assert_eq!(field(&out, "bmp/palette/entry[1]/g"), &FieldValue::U8(50));
        assert_eq!(field(&out, "bmp/palette/entry[1]/r"), &FieldValue::U8(60));
        assert_eq!(field(&out, "bmp/palette/entry[1]/reserved"), &FieldValue::U8(0));
        assert_eq!(field(&out, "bmp/info_header/clrused"), &FieldValue::U32(4));
    }

    #[test]
    fn palette_default_count_1bpp() {
        let out = roundtrip(&bmp_1bpp());
        let Some(PathTarget::Node(pal)) = out.tree.resolve_path("bmp/palette") else { panic!("no palette") };
        assert_eq!(out.tree.node(pal).unwrap().children.len(), 2);
        assert_eq!(field(&out, "bmp/palette/entry[1]/r"), &FieldValue::U8(255));
    }

    #[test]
    fn core_variant_rgbtriple() {
        let out = roundtrip(&bmp_core());
        assert_eq!(field(&out, "bmp/core_header/size"), &FieldValue::U32(12));
        assert_eq!(field(&out, "bmp/core_header/width"), &FieldValue::U16(2));
        assert_eq!(field(&out, "bmp/core_header/height"), &FieldValue::U16(2));
        assert_eq!(field(&out, "bmp/core_header/bitcount"), &FieldValue::U16(1));
        assert_eq!(field(&out, "bmp/palette/entry[1]/r"), &FieldValue::U8(255));
        // RGBTRIPLE has no reserved byte.
        assert!(out.tree.resolve_path("bmp/palette/entry[0]/reserved").is_none());
        let Some(PathTarget::Node(pal)) = out.tree.resolve_path("bmp/palette") else { panic!() };
        assert_eq!(out.tree.node(pal).unwrap().span, Span::new(26, 6));
    }

    #[test]
    fn os22x_short_variant() {
        let out = roundtrip(&bmp_os22x());
        assert_eq!(field(&out, "bmp/os22x_header/size"), &FieldValue::U32(16));
        assert_eq!(field(&out, "bmp/os22x_header/width"), &FieldValue::I64(2));
        assert_eq!(field(&out, "bmp/os22x_header/bitcount"), &FieldValue::U16(24));
        assert!(!has_error(&out));
    }

    #[test]
    fn v5_color_fields() {
        let out = roundtrip(&bmp_v5());
        assert_eq!(field(&out, "bmp/v5_header/size"), &FieldValue::U32(124));
        assert_eq!(field(&out, "bmp/v5_header/red_mask"), &FieldValue::U32(0x00FF_0000));
        assert_eq!(field(&out, "bmp/v5_header/alpha_mask"), &FieldValue::U32(0xFF00_0000));
        assert_eq!(field(&out, "bmp/v5_header/cstypes"), &FieldValue::Enum { raw: 0x7352_4742, name: Some("srgb".into()) });
        assert_eq!(field(&out, "bmp/v5_header/intent"), &FieldValue::Enum { raw: 2, name: Some("graphics".into()) });
        assert_eq!(field(&out, "bmp/v5_header/gamma_red"), &FieldValue::U32(0));
        assert_eq!(field(&out, "bmp/v5_header/red_x"), &FieldValue::U32(0));
        assert_eq!(field(&out, "bmp/v5_header/profile_size"), &FieldValue::U32(0));
        assert!(!has_error(&out));
    }

    #[test]
    fn bitfields_mask_block() {
        let out = roundtrip(&bmp_bitfields16());
        let Some(PathTarget::Node(m)) = out.tree.resolve_path("bmp/masks") else { panic!("no masks node") };
        assert_eq!(out.tree.node(m).unwrap().span, Span::new(54, 12));
        assert_eq!(field(&out, "bmp/masks/red_mask"), &FieldValue::U32(0xF800));
        assert_eq!(field(&out, "bmp/masks/green_mask"), &FieldValue::U32(0x07E0));
        assert_eq!(field(&out, "bmp/masks/blue_mask"), &FieldValue::U32(0x001F));
        let Some(PathTarget::Node(px)) = out.tree.resolve_path("bmp/pixels") else { panic!() };
        assert_eq!(out.tree.node(px).unwrap().span, Span::new(66, 8));
        assert!(!has_error(&out));
    }

    #[test]
    fn topdown_negative_height() {
        let out = roundtrip(&bmp_topdown());
        assert_eq!(field(&out, "bmp/info_header/height"), &FieldValue::I64(-2));
        assert!(!has_error(&out), "{:?}", out.issues);
    }

    #[test]
    fn gap_preserved_verbatim() {
        let bytes = bmp_with_gap();
        let out = roundtrip(&bytes);
        let Some(PathTarget::Node(g)) = out.tree.resolve_path("bmp/gap") else { panic!("no gap node") };
        let n = out.tree.node(g).unwrap();
        assert_eq!(n.span, Span::new(54, 6));
        assert!(n.flags.reserved);
        assert_eq!(&bytes[54..60], b"GAPGAP");
        assert!(!has_error(&out));
    }

    #[test]
    fn trailing_preserved_verbatim() {
        let bytes = bmp_with_trailing();
        let out = roundtrip(&bytes);
        let Some(PathTarget::Node(t)) = out.tree.resolve_path("bmp/trailing") else { panic!("no trailing node") };
        let n = out.tree.node(t).unwrap();
        assert_eq!(n.span, Span::new(70, 4));
        assert!(n.flags.trailing);
        assert!(codes(&out).contains(&"bmp.trailing".to_string()));
        assert!(codes(&out).contains(&"bmp.bfsize".to_string()));
        assert!(!has_error(&out));
    }

    #[test]
    fn headerless_dib() {
        let out = roundtrip(&bmp_headerless());
        assert!(codes(&out).contains(&"bmp.headerless".to_string()));
        assert!(out.tree.resolve_path("bmp/file_header").is_none());
        let Some(PathTarget::Node(px)) = out.tree.resolve_path("bmp/pixels") else { panic!() };
        assert_eq!(out.tree.node(px).unwrap().span, Span::new(40, 16));
        assert!(!has_error(&out));
    }

    #[test]
    fn bad_magic_keeps_remainder_verbatim() {
        let mut bytes = bmp_24bpp();
        bytes[0] = b'X';
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.signature".to_string()));
        let Some(PathTarget::Node(u)) = out.tree.resolve_path("bmp/unknown") else { panic!("no verbatim remainder") };
        assert_eq!(out.tree.node(u).unwrap().span, Span::new(2, bytes.len() as u64 - 2));
    }

    #[test]
    fn os2_ba_signature_best_effort() {
        let mut bytes = bmp_24bpp();
        bytes[0..2].copy_from_slice(b"BA");
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.os2_signature".to_string()));
        let Some(PathTarget::Node(fh)) = out.tree.resolve_path("bmp/file_header") else { panic!() };
        assert!(out.tree.node(fh).unwrap().flags.unknown);
        assert!(out.tree.resolve_path("bmp/info_header").is_some());
    }

    #[test]
    fn truncated_inputs_stay_total() {
        let full = bmp_8bpp();
        for cut in [0usize, 1, 5, 10, 13, 14, 17, 30, 53, 54, 60, 69, 77] {
            let bytes = &full[..cut];
            let out = roundtrip(bytes);
            if cut < 78 {
                assert!(!out.issues.is_empty(), "cut {cut} should report something");
            }
        }
        // Specific truncation classes.
        let out = parse(&full[..10]);
        assert!(codes(&out).contains(&"bmp.truncated".to_string()));
        let out = parse(&full[..30]);
        assert!(codes(&out).contains(&"bmp.truncated".to_string()));
        let out = parse(&full[..60]); // palette declared 16, only 6 present
        assert!(codes(&out).contains(&"bmp.palette_truncated".to_string()));
    }

    #[test]
    fn offbits_overlap_is_reported_and_clamped() {
        let mut bytes = bmp_24bpp();
        bytes[10..14].copy_from_slice(&20u32.to_le_bytes());
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.offbits_overlap".to_string()));
        let Some(PathTarget::Node(px)) = out.tree.resolve_path("bmp/pixels") else { panic!() };
        assert_eq!(out.tree.node(px).unwrap().span.start, 54);
    }

    #[test]
    fn offbits_beyond_file() {
        let mut bytes = bmp_24bpp();
        bytes[10..14].copy_from_slice(&200u32.to_le_bytes());
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.offbits_beyond".to_string()));
        assert!(out.tree.resolve_path("bmp/pixels").is_none());
        let Some(PathTarget::Node(g)) = out.tree.resolve_path("bmp/gap") else { panic!() };
        assert_eq!(out.tree.node(g).unwrap().span, Span::new(54, 16));
    }

    #[test]
    fn bfsize_disagreements_reported() {
        let mut bytes = bmp_24bpp();
        bytes[2..6].copy_from_slice(&200u32.to_le_bytes());
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.bfsize".to_string()));
        assert!(has_error(&out));
        let mut bytes = bmp_24bpp();
        bytes[2..6].copy_from_slice(&0u32.to_le_bytes());
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.bfsize".to_string()));
        assert!(!has_error(&out));
    }

    #[test]
    fn sizeimage_and_short_pixels_audits() {
        let mut bytes = bmp_24bpp();
        // biSizeImage at 14+20 = 34.
        bytes[34..38].copy_from_slice(&99u32.to_le_bytes());
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.sizeimage".to_string()));
        // Cut the pixel array in half: pixels_short (+ bfSize disagreement).
        let short = &bmp_24bpp()[..62];
        let out = roundtrip(short);
        assert!(codes(&out).contains(&"bmp.pixels_short".to_string()));
    }

    #[test]
    fn invalid_field_values_flagged_not_repaired() {
        let mut bytes = bmp_24bpp();
        bytes[26..28].copy_from_slice(&3u16.to_le_bytes()); // planes
        bytes[28..30].copy_from_slice(&7u16.to_le_bytes()); // bitcount
        bytes[30..34].copy_from_slice(&9u32.to_le_bytes()); // compression
        let out = roundtrip(&bytes);
        let c = codes(&out);
        assert!(c.contains(&"bmp.planes".to_string()), "{c:?}");
        assert!(c.contains(&"bmp.bitcount".to_string()), "{c:?}");
        assert!(c.contains(&"bmp.compression".to_string()), "{c:?}");
        // RLE8 with 24bpp.
        let mut bytes = bmp_24bpp();
        bytes[30..34].copy_from_slice(&1u32.to_le_bytes());
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.rle_bitcount".to_string()));
        // Zero height.
        let mut bytes = bmp_24bpp();
        bytes[22..26].copy_from_slice(&0i32.to_le_bytes());
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.height".to_string()));
    }

    #[test]
    fn unknown_dib_size_verbatim() {
        let out = roundtrip(&bmp_unknown_dib());
        assert!(codes(&out).contains(&"bmp.dib_unknown".to_string()));
        let Some(PathTarget::Node(d)) = out.tree.resolve_path("bmp/dib_header") else { panic!() };
        let n = out.tree.node(d).unwrap();
        assert_eq!(n.span, Span::new(14, 200));
        assert!(n.flags.unknown);
        let Some(PathTarget::Node(px)) = out.tree.resolve_path("bmp/pixels") else { panic!() };
        assert_eq!(out.tree.node(px).unwrap().span, Span::new(214, 16));
    }

    #[test]
    fn embedded_png_payload_opaque() {
        let bytes = bmp_embedded_png();
        let out = roundtrip(&bytes);
        assert!(codes(&out).contains(&"bmp.embedded".to_string()));
        let Some(PathTarget::Node(e)) = out.tree.resolve_path("bmp/embedded") else { panic!("no embedded node") };
        assert_eq!(out.tree.node(e).unwrap().span, Span::new(54, bytes.len() as u64 - 54));
        assert!(!has_error(&out));
    }

    #[test]
    fn rle_data_node_label() {
        let out = roundtrip(&bmp_rle8());
        assert!(out.tree.resolve_path("bmp/rle_data").is_some());
        assert_eq!(field(&out, "bmp/info_header/compression"), &FieldValue::Enum { raw: 1, name: Some("rle8".into()) });
    }

    #[test]
    fn setfield_width_smoke_no_silent_repair() {
        let bytes = bmp_24bpp();
        let out = parse(&bytes);
        let mut ed = Editor::new(Arc::from(bytes.clone())).with_tree(out.tree);
        ed.apply(&MutationOp::SetField { target: "bmp/info_header/width".into(), value: FieldValue::I64(5) }).unwrap();
        let modified = ed.materialize().unwrap();
        assert_eq!(&modified[18..22], &5i32.to_le_bytes());
        // bfSize/sizeimage untouched: recalc policies are F025, never silent.
        assert_eq!(&modified[2..6], &70u32.to_le_bytes());
        assert_eq!(&modified[34..38], &16u32.to_le_bytes());
        let out2 = parse(&modified);
        assert_eq!(field(&out2, "bmp/info_header/width"), &FieldValue::I64(5));
        // Signed range check: i32 overflow refused.
        assert!(ed.apply(&MutationOp::SetField { target: "bmp/info_header/width".into(), value: FieldValue::I64(i64::from(i32::MAX) + 1) }).is_err());
    }

    #[test]
    fn sniff_ladder_and_registry() {
        let a = BmpAdapter;
        assert_eq!(a.sniff(&bmp_24bpp()).confidence, Confidence::Certain);
        let mut unknown = bmp_24bpp();
        unknown[14..18].copy_from_slice(&200u32.to_le_bytes());
        assert_eq!(a.sniff(&unknown).confidence, Confidence::Probable);
        let mut ba = bmp_24bpp();
        ba[0..2].copy_from_slice(b"BA");
        assert_eq!(a.sniff(&ba).confidence, Confidence::Possible);
        assert_eq!(a.sniff(&bmp_headerless()).confidence, Confidence::Possible);
        assert_eq!(a.sniff(b"GIF89a....").confidence, Confidence::None);
        let mut r = AdapterRegistry::new();
        r.register(Box::new(BmpAdapter)).unwrap();
        let d = r.detect(&bmp_24bpp());
        assert_eq!(d.chosen.as_deref(), Some("bmp@1"));
    }

    #[test]
    fn limits_and_garbage_never_panic() {
        let bytes = bmp_24bpp();
        let small = Limits { max_file: 10, ..Limits::default() };
        let out = parse_bmp(&bytes, &small);
        assert!(!out.issues.is_empty());
        out.tree.check_integrity().unwrap();
        let tiny = Limits { max_nodes: 3, ..Limits::default() };
        let out = parse_bmp(&bytes, &tiny);
        assert!(out.issues.iter().any(|i| i.code == "limit.exceeded"));
        out.tree.check_integrity().unwrap();
        // LCG garbage + single-byte mutations of a valid fixture.
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        for _ in 0..256 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let len = ((seed >> 40) % 96) as usize;
            let garbage: Vec<u8> = (0..len).map(|i| ((seed >> ((i % 8) * 8)) & 0xFF) as u8).collect();
            let out = parse_bmp(&garbage, &Limits::default());
            out.tree.check_integrity().unwrap();
        }
        for i in 0..bytes.len() {
            let mut mutated = bytes.clone();
            mutated[i] ^= 0xFF;
            let out = parse_bmp(&mutated, &Limits::default());
            out.tree.check_integrity().unwrap();
            let ed = Editor::new(Arc::from(mutated.clone())).with_tree(out.tree);
            assert_eq!(BmpAdapter.serialize(&ed).unwrap(), mutated);
        }
    }
    // --- F025: field editing + dependent recalc ---------------------------

    fn editor_of(bytes: &[u8], mode: ValidityMode) -> Editor {
        let out = parse(bytes);
        let mut ed = Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree);
        ed.set_mode(mode);
        ed
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    #[test]
    fn typed_field_edits_every_variant() {
        // INFO header: width/height/planes/bitcount/compression/pels/clrused.
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        for (path, value) in [
            ("bmp/info_header/width", FieldValue::I64(7)),
            ("bmp/info_header/height", FieldValue::I64(-7)),
            ("bmp/info_header/planes", FieldValue::U16(2)),
            ("bmp/info_header/bitcount", FieldValue::U16(32)),
            ("bmp/info_header/compression", FieldValue::Enum { raw: 3, name: Some("bitfields".into()) }),
            ("bmp/info_header/xpels_per_meter", FieldValue::I64(2835)),
            ("bmp/info_header/clrused", FieldValue::U32(3)),
            ("bmp/info_header/clrimportant", FieldValue::U32(1)),
            ("bmp/file_header/bfReserved1", FieldValue::U16(0xBEEF)),
        ] {
            ed.apply(&MutationOp::SetField { target: path.into(), value }).unwrap();
        }
        let out = ed.tree().unwrap();
        let read = |path: &str| match out.resolve_path(path) {
            Some(PathTarget::Field(nid, fi)) => out.node(nid).unwrap().fields[fi].value.clone(),
            _ => panic!("unresolved {path}"),
        };
        assert_eq!(read("bmp/info_header/width"), FieldValue::I64(7));
        assert_eq!(read("bmp/info_header/height"), FieldValue::I64(-7));
        assert_eq!(read("bmp/info_header/compression"), FieldValue::Enum { raw: 3, name: Some("bitfields".into()) });
        let bytes2 = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(&bytes2[18..22], &7i32.to_le_bytes());
        assert_eq!(&bytes2[22..26], &(-7i32).to_le_bytes());
        assert_eq!(&bytes2[30..34], &3u32.to_le_bytes());
        // Re-parse sees the edited values and flags the now-invalid geometry
        // (32bpp array still holds 16 bytes) instead of repairing it.
        let out2 = parse(&bytes2);
        assert_eq!(field(&out2, "bmp/info_header/height"), &FieldValue::I64(-7));
        assert!(out2.issues.iter().any(|i| i.code == "bmp.pixels_short"));
    }

    #[test]
    fn core_and_os22x_field_edits() {
        // CORE header uses u16 dims; OS22X short uses i32 dims at 4/8.
        let bytes = bmp_core();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        ed.apply(&MutationOp::SetField { target: "bmp/core_header/width".into(), value: FieldValue::U16(9) }).unwrap();
        ed.apply(&MutationOp::SetField { target: "bmp/core_header/height".into(), value: FieldValue::U16(3) }).unwrap();
        let out = parse(&BmpAdapter.serialize(&ed).unwrap());
        assert_eq!(field(&out, "bmp/core_header/width"), &FieldValue::U16(9));

        let bytes = bmp_os22x();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        ed.apply(&MutationOp::SetField { target: "bmp/os22x_header/height".into(), value: FieldValue::I64(-4) }).unwrap();
        let out = parse(&BmpAdapter.serialize(&ed).unwrap());
        assert_eq!(field(&out, "bmp/os22x_header/height"), &FieldValue::I64(-4));
        // V5 color-space and mask fields are editable too.
        let bytes = bmp_v5();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        ed.apply(&MutationOp::SetField { target: "bmp/v5_header/red_mask".into(), value: FieldValue::U32(0x00FF_0000) }).unwrap();
        ed.apply(&MutationOp::SetField { target: "bmp/v5_header/cstypes".into(), value: FieldValue::Enum { raw: 0x5769_6E20, name: Some("windows".into()) } }).unwrap();
        ed.apply(&MutationOp::SetField { target: "bmp/v5_header/intent".into(), value: FieldValue::Enum { raw: 1, name: Some("business".into()) } }).unwrap();
        let out = parse(&BmpAdapter.serialize(&ed).unwrap());
        assert_eq!(field(&out, "bmp/v5_header/cstypes"), &FieldValue::Enum { raw: 0x5769_6E20, name: Some("windows".into()) });
        assert_eq!(field(&out, "bmp/v5_header/intent"), &FieldValue::Enum { raw: 1, name: Some("business".into()) });
    }

    #[test]
    fn palette_entry_editing() {
        // RGBQUAD entry: B,G,R,reserved are 1-byte fields.
        let bytes = bmp_8bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        ed.apply(&MutationOp::SetField { target: "bmp/palette/entry[2]/b".into(), value: FieldValue::U8(0xAB) }).unwrap();
        ed.apply(&MutationOp::SetField { target: "bmp/palette/entry[2]/g".into(), value: FieldValue::U8(0xCD) }).unwrap();
        ed.apply(&MutationOp::SetField { target: "bmp/palette/entry[2]/reserved".into(), value: FieldValue::U8(0xFF) }).unwrap();
        let bytes2 = BmpAdapter.serialize(&ed).unwrap();
        // Palette starts at 54; entry 2 occupies 62..66.
        assert_eq!(&bytes2[62..66], &[0xAB, 0xCD, 90, 0xFF]);
        let out = parse(&bytes2);
        assert_eq!(field(&out, "bmp/palette/entry[2]/b"), &FieldValue::U8(0xAB));
        assert_eq!(field(&out, "bmp/palette/entry[2]/reserved"), &FieldValue::U8(0xFF));

        // RGBTRIPLE (CORE) entries have no `reserved` field.
        let bytes = bmp_core();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        ed.apply(&MutationOp::SetField { target: "bmp/palette/entry[1]/r".into(), value: FieldValue::U8(0x11) }).unwrap();
        let out = parse(&BmpAdapter.serialize(&ed).unwrap());
        assert_eq!(field(&out, "bmp/palette/entry[1]/r"), &FieldValue::U8(0x11));
        assert!(out.tree.resolve_path("bmp/palette/entry[1]/reserved").is_none());
    }

    #[test]
    fn preserve_export_recalculates_dependent_values() {
        // Insert a 4-byte gap before the pixel array: the array moves, so
        // bfSize, bfOffBits and biSizeImage must follow at export.
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Preserve);
        ed.apply(&MutationOp::RawInsert { at: 54, bytes: vec![0xEE; 4] }).unwrap();
        let out = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(out.len(), 74);
        assert_eq!(u32_at(&out, 2), 74, "bfSize must follow the exported length");
        assert_eq!(u32_at(&out, 10), 58, "bfOffBits must follow the moved pixel array");
        assert_eq!(u32_at(&out, 34), 16, "biSizeImage stays the pixel-array length");
        // Re-open: the exported file is internally consistent.
        let re = parse(&out);
        assert!(!has_error(&re), "unexpected errors: {:?}", codes(&re));
        assert!(re.issues.iter().all(|i| i.code != "bmp.bfsize" && i.code != "bmp.offbits_overlap" && i.code != "bmp.sizeimage"));
    }

    #[test]
    fn structural_export_preserves_stale_dependent_values() {
        // Same edit under Structural: nothing is recalculated, and reopening
        // reports the stale offset instead of silently repairing it.
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Structural);
        ed.apply(&MutationOp::RawInsert { at: 54, bytes: vec![0xEE; 4] }).unwrap();
        let out = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(u32_at(&out, 2), 70);
        assert_eq!(u32_at(&out, 10), 54);
        assert_eq!(u32_at(&out, 34), 16);
        // Nothing was repaired: bfSize still declares 70 bytes, so the four
        // inserted bytes re-open as trailing data and the disagreement is
        // reported instead of silently fixed.
        let re = parse(&out);
        assert!(re.issues.iter().any(|i| i.code == "bmp.bfsize"));
        assert!(re.issues.iter().any(|i| i.code == "bmp.trailing"));
        let payload = re.tree.node(re.tree.root()).unwrap().children.iter().find_map(|&c| {
            let n = re.tree.node(c)?;
            (n.kind == NodeKind::Payload).then_some(n.span)
        });
        assert_eq!(payload, Some(Span::new(54, 16)));

        // A width edit is detectable, though: 6x2 at 24bpp needs 40 bytes but
        // only 16 exist, so reopening reports the short pixel array.
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Structural);
        ed.apply(&MutationOp::SetField { target: "bmp/info_header/width".into(), value: FieldValue::I64(6) }).unwrap();
        let re = parse(&BmpAdapter.serialize(&ed).unwrap());
        assert!(re.issues.iter().any(|i| i.code == "bmp.pixels_short"));
    }

    #[test]
    fn explicit_policies_write_controlled_values() {
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        ed.policies_mut().set("bmp.bf_size", RecalcPolicy::Explicit(1234));
        ed.policies_mut().set("bmp.bf_off_bits", RecalcPolicy::Explicit(4321));
        ed.policies_mut().set("bmp.size_image", RecalcPolicy::Explicit(99));
        let out = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(u32_at(&out, 2), 1234);
        assert_eq!(u32_at(&out, 10), 4321);
        assert_eq!(u32_at(&out, 34), 99);
        // Out-of-range explicit value is a policy error, never a truncation.
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        ed.policies_mut().set("bmp.bf_size", RecalcPolicy::Explicit(u64::MAX));
        assert!(matches!(BmpAdapter.serialize(&ed), Err(SerializeError::Policy { .. })));
    }

    #[test]
    fn per_class_policy_override_and_headerless_skip() {
        // Preserve mode with bfSize pinned: only the pinned class is stale.
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Preserve);
        ed.policies_mut().set("bmp.bf_size", RecalcPolicy::Preserve);
        ed.apply(&MutationOp::RawInsert { at: 54, bytes: vec![0xEE; 4] }).unwrap();
        let out = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(u32_at(&out, 2), 70);
        assert_eq!(u32_at(&out, 10), 58);

        // Headerless DIB: no file header, so bfSize/bfOffBits have nothing to
        // write; sizeimage still recalculates and nothing panics.
        let bytes = bmp_headerless();
        let mut ed = editor_of(&bytes, ValidityMode::Preserve);
        ed.apply(&MutationOp::RawInsert { at: 40, bytes: vec![0xEE; 4] }).unwrap();
        let out = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(u32_at(&out, 20), 16, "sizeimage follows the moved pixel array");
        assert!(parse(&out).tree.check_integrity().is_ok());
    }

    #[test]
    fn bftype_text_edit_is_validated() {
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Raw);
        // The adapter hook accepts a text signature; the generic engine alone
        // would reject Text for a Bytes field (type mismatch, by design).
        let op = MutationOp::SetField { target: "bmp/file_header/bfType".into(), value: FieldValue::Text("BA".into()) };
        assert!(BmpAdapter.apply(&mut ed, &op).unwrap().is_some());
        let out = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(&out[0..2], b"BA");
        let bad = MutationOp::SetField { target: "bmp/file_header/bfType".into(), value: FieldValue::Text("ABC".into()) };
        assert!(matches!(BmpAdapter.apply(&mut ed, &bad), Err(MutationError::UnsupportedValue { .. })));
    }

    #[test]
    fn width_edit_dependent_recalc_is_export_only() {
        // The document keeps the stale header until export (D021); a Preserve
        // export then rewrites bfSize/sizeimage from the actual array.
        let bytes = bmp_24bpp();
        let mut ed = editor_of(&bytes, ValidityMode::Preserve);
        ed.apply(&MutationOp::SetField { target: "bmp/info_header/width".into(), value: FieldValue::I64(6) }).unwrap();
        let logical = ed.materialize().unwrap();
        assert_eq!(u32_at(&logical, 2), 70, "no in-session rewrite");
        let out = BmpAdapter.serialize(&ed).unwrap();
        assert_eq!(u32_at(&out, 2), 70);
        assert_eq!(u32_at(&out, 34), 16);
        // 6x2 at 24bpp needs 40 bytes but only 16 exist: flagged, not fixed.
        let re = parse(&out);
        assert!(re.issues.iter().any(|i| i.code == "bmp.pixels_short"));
    }
}
