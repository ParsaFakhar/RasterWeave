//! PNG adapter (F014–F023; W3C PNG Third Edition incl. APNG/HDR chunks;
//! inventory `INVENTORY/png.md`).
//!
//! - `parse` (F014): total lossless chunk walk — signature, chunk
//!   length/type/data/CRC spans, ordering issues, unknown/private chunks
//!   verbatim, IEND + trailing data, truncated chunks as malformed nodes.
//! - `fields` (F015): critical chunk field schemas; `ancillary` (F017):
//!   ancillary chunk schemas; `chunks` (F015/F016): chunk operations with
//!   ordering validation + CRC/length policy engine on export.
//! - `zlib`/`idat` (F018): zlib header + deflate block inspection, IDAT
//!   stream concat/split/merge, Adler-32 field + policy.
//! - `decode` (F019): tolerant inflate, scanline reconstruction (filters
//!   0–4, Adam7), RGBA8 preview. Pixel editing F020, APNG F022.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod ancillary;
pub mod chunks;
pub mod decode;
pub mod fields;
pub mod idat;
pub mod parse;
pub mod zlib;

#[cfg(test)]
mod fixture;

pub use parse::PngAdapter;
