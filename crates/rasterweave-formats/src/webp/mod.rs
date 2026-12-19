//! WebP adapter (F042–F047; WebP RIFF container specification, inventory
//! `INVENTORY/webp.md`, spec S14).
//!
//! - `parse` (F042): total lossless RIFF container walk — RIFF header +
//!   declared size audit, WEBP form, chunk walk (FourCC + u32 LE size +
//!   odd-size pad byte), VP8X/ANIM/ANMF/ALPH header fields, ANMF frame-data
//!   sub-chunks, unknown chunks verbatim, trailing/truncated preservation,
//!   ordering audits as issues (never silent repair).
//! - Bitstream access (F044/F045), field-edit policies (F043), tolerant
//!   decode (F046) and metadata (F047) land in later features; until then
//!   VP8/VP8L/ICCP/EXIF/XMP payloads stay span-only and `preview` reports
//!   the default named-unavailable outcome.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod parse;

#[cfg(test)]
mod fixture;

pub use parse::WebpAdapter;
