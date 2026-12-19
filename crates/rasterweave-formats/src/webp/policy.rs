//! WebP dependent-value export policies (F043; inventory W02/W05).
//!
//! Two dependent classes, mirroring the PNG/BMP/JPEG engines:
//! [`RIFF_SIZE`] (`webp.riff_size`) and [`CHUNK_SIZE`] (`webp.chunk_size`).
//! Preserve/Combined mode recalculates by default; Structural/Raw preserve
//! the stored values; Combined takes explicit per-class overrides. Fixups
//! are applied to a materialized *copy* at export time only — the document,
//! its history and its tree are never rewritten (D021). Nothing is repaired
//! silently: `Preserve` leaves even a wrong value untouched, and
//! `Explicit(v)` writes exactly `v` (out-of-range values are a policy error).
//!
//! Recalculation sources:
//! - `riff_size` → end of the last non-trailing root child minus 8 (the
//!   WEBP form + chunk body actually present). Trailing bytes stay OUTSIDE
//!   the declared body — recalculation never absorbs them. A header-only
//!   file recalculates to 4.
//! - `chunk_size` → the chunk node's current span minus the 8-byte header
//!   minus the pad byte when one is present. Malformed/truncated/trailing
//!   nodes are skipped verbatim. Nested ANMF frame chunks are covered too.

use rasterweave_core::adapter::SerializeError;
use rasterweave_core::tree::{Span, StructureTree};
use rasterweave_core::validation::{PolicySet, RecalcPolicy};

/// Dependent class: the declared RIFF body size (header bytes 4..8).
pub const RIFF_SIZE: &str = "webp.riff_size";
/// Dependent class: every chunk's u32 LE payload size.
pub const CHUNK_SIZE: &str = "webp.chunk_size";

/// Apply the WebP dependent-value policies to an exported byte buffer.
pub fn apply_policies(
    bytes: &mut [u8],
    tree: &StructureTree,
    policies: &PolicySet,
) -> Result<(), SerializeError> {
    let riff_policy = policies.get(RIFF_SIZE);
    if !matches!(riff_policy, RecalcPolicy::Preserve) {
        if let Some(span) = riff_size_span(tree) {
            let value = match riff_policy {
                RecalcPolicy::Recalculate => {
                    let root = tree.node(tree.root()).ok_or_else(|| SerializeError::Policy {
                        message: "webp tree has no root".into(),
                    })?;
                    let mut body_end = 12u64; // header only: form + no chunks
                    for &cid in &root.children {
                        let Some(n) = tree.node(cid) else { continue };
                        if n.flags.trailing || n.label == "trailing" {
                            continue;
                        }
                        let end = n.span.checked_end().ok_or_else(|| SerializeError::Policy {
                            message: "webp node span end overflows".into(),
                        })?;
                        body_end = body_end.max(end);
                    }
                    body_end - 8
                }
                RecalcPolicy::Explicit(v) => v,
                RecalcPolicy::Preserve => unreachable!(),
            };
            write_u32_le(bytes, span, value, "riff_size")?;
        }
    }

    let chunk_policy = policies.get(CHUNK_SIZE);
    if matches!(chunk_policy, RecalcPolicy::Preserve) {
        return Ok(());
    }
    for nid in tree.walk() {
        let Some(n) = tree.node(nid) else { continue };
        if n.flags.malformed || n.flags.trailing || n.label == "trailing" {
            continue;
        }
        let Some(f) = n.fields.iter().find(|f| f.name == "chunk_size") else { continue };
        if f.span.len != 4 {
            continue;
        }
        let value = match chunk_policy {
            RecalcPolicy::Recalculate => {
                let pad = u64::from(n.fields.iter().any(|f| f.name == "pad"));
                n.span.len.checked_sub(8 + pad).ok_or_else(|| SerializeError::Policy {
                    message: format!("chunk '{}' span {} shorter than its header", n.label, n.span.len),
                })?
            }
            RecalcPolicy::Explicit(v) => v,
            RecalcPolicy::Preserve => continue,
        };
        write_u32_le(bytes, f.span, value, "chunk_size")?;
    }
    Ok(())
}

/// The `riff_size` field span, if the header node carries one.
fn riff_size_span(tree: &StructureTree) -> Option<Span> {
    let root = tree.node(tree.root())?;
    for &cid in &root.children {
        let n = tree.node(cid)?;
        if n.label == "riff_header" {
            return n.fields.iter().find(|f| f.name == "riff_size" && f.span.len == 4).map(|f| f.span);
        }
    }
    None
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
