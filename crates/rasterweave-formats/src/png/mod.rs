//! PNG adapter (F014–F023; W3C PNG Third Edition incl. APNG/HDR chunks;
//! inventory `INVENTORY/png.md`).
//!
//! - `parse` (F014): total lossless chunk walk — signature, chunk
//!   length/type/data/CRC spans, ordering issues, unknown/private chunks
//!   verbatim, IEND + trailing data, truncated chunks as malformed nodes.
//! - `fields` (F015–F017, later): critical/ancillary chunk field schemas and
//!   chunk operations with CRC/length policy engine (F016).
//! - `decode` (F018–F022, later): IDAT/zlib access, tolerant inflate,
//!   scanline reconstruction, pixel/palette editing, APNG structures.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod parse;

#[cfg(test)]
mod fixture;

pub use parse::PngAdapter;
