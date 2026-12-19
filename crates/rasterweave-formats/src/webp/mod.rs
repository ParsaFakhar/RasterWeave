//! WebP adapter (F042–F047; WebP RIFF container specification, inventory
//! `INVENTORY/webp.md`, spec S14).
//!
//! - `parse` (F042): total lossless RIFF container walk — RIFF header +
//!   declared size audit, WEBP form, chunk walk (FourCC + u32 LE size +
//!   odd-size pad byte), VP8X/ANIM/ANMF/ALPH header fields, ANMF frame-data
//!   sub-chunks, unknown chunks verbatim, trailing/truncated preservation,
//!   ordering audits as issues (never silent repair).
//! - `fields` (F043): Preserve-mode ordering gates + chunk insert/delete/
//!   dup/reorder helpers + payload-resize lowering (chunk_size rebuild +
//!   parity pad in one transaction). Typed SetField on every container
//!   field (incl. uint24 minus-one and bit fields) uses the generic engine.
//! - `policy` (F043): `webp.riff_size` / `webp.chunk_size` export-time
//!   recalculation (Preserve recalculates, Structural/Raw preserve,
//!   Explicit writes a controlled inconsistency; D021).
//! - `vp8l` (F044): LSB-first structural walk of complete VP8L payloads —
//!   header fields, transform list, color cache, meta entropy image,
//!   Huffman prefix-code groups; the top-level LZ77 stream stays opaque.
//!   Safe field edits: dims (adapter lowering), alpha/version (generic).
//! - VP8 bitstream access (F045), tolerant decode (F046) and metadata
//!   (F047) land in later features; until then VP8/ICCP/EXIF/XMP payloads
//!   stay span-only and `preview` reports the default named unavailable
//!   outcome.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod fields;
pub mod parse;
pub mod policy;
mod vp8l;

#[cfg(test)]
mod fixture;

pub use fields::{delete_chunk, duplicate_chunk, insert_chunk, reorder_chunk};
pub use parse::WebpAdapter;
