//! Dependent-value recalculation for BMP exports (F025; inventory B02/B04/B10).
//!
//! Three dependent classes, mirroring the PNG CRC/length engine (F016):
//! [`BF_SIZE`] (`bmp.bf_size`), [`BF_OFF_BITS`] (`bmp.bf_off_bits`) and
//! [`SIZE_IMAGE`] (`bmp.size_image`). Policies come from the editor's
//! `PolicySet`: Preserve mode recalculates by default, Raw/Structural
//! preserve the stored values, Combined takes explicit per-class values.
//!
//! Fixups are applied to a materialized *copy* at export time only — the
//! document, its history and its tree are never rewritten (D021). Nothing is
//! repaired silently: `Preserve` leaves even a wrong value untouched, and
//! `Explicit(v)` writes exactly `v` (out-of-range values are a policy error).
//!
//! Recalculation sources:
//! - `bfSize` → actual exported length (trailing bytes included: the file
//!   really is that long).
//! - `bfOffBits` → start of the pixel-array node the parse located, so gaps
//!   and palettes stay exactly where they are.
//! - `biSizeImage` → byte length of that same pixel array. For well-formed
//!   uncompressed images this equals `stride × |height|`; for RLE and
//!   embedded payloads it is the stream length.

use rasterweave_core::adapter::SerializeError;
use rasterweave_core::tree::{NodeKind, PathTarget, Span, StructureTree};
use rasterweave_core::validation::{PolicySet, RecalcPolicy};

/// Dependent class: `bfSize` (BITMAPFILEHEADER).
pub const BF_SIZE: &str = "bmp.bf_size";
/// Dependent class: `bfOffBits` (BITMAPFILEHEADER).
pub const BF_OFF_BITS: &str = "bmp.bf_off_bits";
/// Dependent class: `biSizeImage` (DIB header, INFO and later variants).
pub const SIZE_IMAGE: &str = "bmp.size_image";

const PATH_BF_SIZE: &str = "bmp/file_header/bfSize";
const PATH_BF_OFF_BITS: &str = "bmp/file_header/bfOffBits";
const PATH_SIZE_IMAGE: &str = "sizeimage";

/// Apply the three BMP dependent-value policies to an exported byte buffer.
///
/// `bytes` is the materialized document in current coordinates; `tree` is the
/// editor's tree for the same document. Fields that do not exist (CORE and
/// OS22X-short headers have no `biSizeImage`, headerless DIBs have no file
/// header) are skipped — there is nothing to recalculate.
pub fn apply_policies(
    bytes: &mut [u8],
    tree: &StructureTree,
    policies: &PolicySet,
) -> Result<(), SerializeError> {
    let payload = payload_span(tree);
    let bf_size_span = field_span(tree, PATH_BF_SIZE);
    let off_span = field_span(tree, PATH_BF_OFF_BITS);
    let image_span = field_span_by_name(tree, PATH_SIZE_IMAGE);

    match policies.get(BF_SIZE) {
        RecalcPolicy::Recalculate => {
            if let Some(span) = bf_size_span {
                write_u32_le(bytes, span, bytes.len() as u64, "bfSize")?;
            }
        }
        RecalcPolicy::Explicit(v) => {
            if let Some(span) = bf_size_span {
                write_u32_le(bytes, span, v, "bfSize")?;
            }
        }
        RecalcPolicy::Preserve => {}
    }

    match policies.get(BF_OFF_BITS) {
        RecalcPolicy::Recalculate => {
            if let (Some(span), Some(payload)) = (off_span, payload) {
                write_u32_le(bytes, span, payload.start, "bfOffBits")?;
            }
        }
        RecalcPolicy::Explicit(v) => {
            if let Some(span) = off_span {
                write_u32_le(bytes, span, v, "bfOffBits")?;
            }
        }
        RecalcPolicy::Preserve => {}
    }

    match policies.get(SIZE_IMAGE) {
        RecalcPolicy::Recalculate => {
            if let (Some(span), Some(payload)) = (image_span, payload) {
                write_u32_le(bytes, span, payload.len, "biSizeImage")?;
            }
        }
        RecalcPolicy::Explicit(v) => {
            if let Some(span) = image_span {
                write_u32_le(bytes, span, v, "biSizeImage")?;
            }
        }
        RecalcPolicy::Preserve => {}
    }
    Ok(())
}

/// Span of the pixel-array node (`pixels`, `rle_data` or `embedded`).
fn payload_span(tree: &StructureTree) -> Option<Span> {
    let root = tree.node(tree.root())?;
    root.children
        .iter()
        .filter_map(|&c| tree.node(c))
        .find(|n| n.kind == NodeKind::Payload)
        .map(|n| n.span)
}

/// Resolve a stable field path to its current-coordinate span.
pub(crate) fn field_span(tree: &StructureTree, path: &str) -> Option<Span> {
    match tree.resolve_path(path)? {
        PathTarget::Field(nid, fi) => tree.node(nid)?.fields.get(fi).map(|f| f.span),
        PathTarget::Node(_) => None,
    }
}

/// Find the first field with this name anywhere in the tree (the DIB variant
/// label is not fixed, so `biSizeImage` is located by name).
pub(crate) fn field_span_by_name(tree: &StructureTree, name: &str) -> Option<Span> {
    fn walk(tree: &StructureTree, id: rasterweave_core::tree::NodeId, name: &str) -> Option<Span> {
        let node = tree.node(id)?;
        if let Some(f) = node.fields.iter().find(|f| f.name == name) {
            return Some(f.span);
        }
        node.children.iter().find_map(|&c| walk(tree, c, name))
    }
    walk(tree, tree.root(), name)
}

/// Write a little-endian u32 into `span`, rejecting values that do not fit.
fn write_u32_le(bytes: &mut [u8], span: Span, value: u64, what: &str) -> Result<(), SerializeError> {
    if span.len != 4 {
        return Err(SerializeError::Policy { message: format!("{what} field spans {} byte(s), expected 4", span.len) });
    }
    let v = u32::try_from(value)
        .map_err(|_| SerializeError::Policy { message: format!("explicit {what} value {value} does not fit in 4 bytes") })?;
    let start = usize::try_from(span.start)
        .map_err(|_| SerializeError::Policy { message: format!("{what} offset {} is out of range", span.start) })?;
    let dst = bytes
        .get_mut(start..start + 4)
        .ok_or_else(|| SerializeError::Policy { message: format!("{what} field at {} lies outside the exported bytes", span.start) })?;
    dst.copy_from_slice(&v.to_le_bytes());
    Ok(())
}
