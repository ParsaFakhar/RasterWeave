//! PNG adapter (F014–F023; W3C PNG Third Edition incl. APNG/HDR chunks;
//! inventory `INVENTORY/png.md`).
//!
//! - `parse` (F014): total lossless chunk walk — signature, chunk
//!   length/type/data/CRC spans, ordering issues, unknown/private chunks
//!   verbatim, IEND + trailing data, truncated chunks as malformed nodes.
//! - `fields` (F015): critical chunk field schemas; `ancillary` (F017):
//!   ancillary chunk schemas; `chunks` (F015/F016): chunk operations with
//!   ordering validation + CRC/length policy engine on export.
//! - `decode` (F018–F022, later): IDAT/zlib access, tolerant inflate,
//!   scanline reconstruction, pixel/palette editing, APNG structures.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod ancillary;
pub mod chunks;
pub mod fields;
pub mod parse;

#[cfg(test)]
mod fixture;

pub use parse::PngAdapter;
