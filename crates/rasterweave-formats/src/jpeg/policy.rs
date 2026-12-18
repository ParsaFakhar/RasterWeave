//! JPEG segment-length export policy (F032; inventory J05).
//!
//! One dependent class, [`SEGMENT_LENGTH`] (`jpeg.segment_length`), mirroring
//! the PNG/BMP engines: Preserve mode recalculates by default, Raw/Structural
//! preserve the stored values, Combined takes explicit per-class values.
//! Fixups are applied to a materialized *copy* at export time only — the
//! document, its history and its tree are never rewritten (D021). Nothing is
//! repaired silently: `Preserve` leaves even a wrong length untouched, and
//! `Explicit(v)` writes exactly `v` into every length-prefixed segment
//! (out-of-range values are a policy error).
//!
//! Recalculation source: the segment's actual current span — from the end of
//! the 2-byte length field to the segment end (fill FF bytes before the
//! marker are excluded automatically because the length field span starts
//! after the marker). Malformed/trailing nodes and standalone markers
//! (no length field) are skipped verbatim.

use rasterweave_core::adapter::SerializeError;
use rasterweave_core::tree::{Span, StructureTree};
use rasterweave_core::validation::{PolicySet, RecalcPolicy};

/// Dependent class: the u16 length field of every marker segment.
pub const SEGMENT_LENGTH: &str = "jpeg.segment_length";

/// Apply the JPEG segment-length policy to an exported byte buffer.
pub fn apply_policies(
    bytes: &mut [u8],
    tree: &StructureTree,
    policies: &PolicySet,
) -> Result<(), SerializeError> {
    let policy = policies.get(SEGMENT_LENGTH);
    if matches!(policy, RecalcPolicy::Preserve) {
        return Ok(());
    }
    let Some(root) = tree.node(tree.root()) else { return Ok(()) };
    for &cid in &root.children {
        let Some(n) = tree.node(cid) else { continue };
        if n.flags.malformed || n.flags.trailing || n.label == "trailing" {
            continue;
        }
        let Some(f) = n.fields.iter().find(|f| f.name == "length") else { continue };
        if f.span.len != 2 {
            continue;
        }
        let value = match policy {
            RecalcPolicy::Recalculate => {
                let end = n.span.checked_end().ok_or_else(|| SerializeError::Policy {
                    message: "segment span end overflows".into(),
                })?;
                end.checked_sub(f.span.start).ok_or_else(|| SerializeError::Policy {
                    message: format!("length field at {} lies beyond segment end {end}", f.span.start),
                })?
            }
            RecalcPolicy::Explicit(v) => v,
            RecalcPolicy::Preserve => continue,
        };
        write_u16_be(bytes, f.span, value, "segment length")?;
    }
    Ok(())
}

/// Write a big-endian u16 into `span`, rejecting values that do not fit.
fn write_u16_be(bytes: &mut [u8], span: Span, value: u64, what: &str) -> Result<(), SerializeError> {
    if span.len != 2 {
        return Err(SerializeError::Policy { message: format!("{what} field spans {} byte(s), expected 2", span.len) });
    }
    let v = u16::try_from(value)
        .map_err(|_| SerializeError::Policy { message: format!("explicit {what} value {value} does not fit in 2 bytes") })?;
    let start = usize::try_from(span.start)
        .map_err(|_| SerializeError::Policy { message: format!("{what} offset {} is out of range", span.start) })?;
    let dst = bytes
        .get_mut(start..start + 2)
        .ok_or_else(|| SerializeError::Policy { message: format!("{what} field at {} lies outside the exported bytes", span.start) })?;
    dst.copy_from_slice(&v.to_be_bytes());
    Ok(())
}
