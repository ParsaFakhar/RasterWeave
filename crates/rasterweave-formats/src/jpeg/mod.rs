//! JPEG/JFIF adapter (F031–F037; inventory `INVENTORY/jpeg.md`, specs S08/S09).
//!
//! - `parse` (F031): total lossless marker-segment walk — SOI..EOI, APPn
//!   (JFIF/JFXX/Exif/XMP/ICC/FPXR/Photoshop/Adobe identification), COM,
//!   DQT/DHT/DAC/DRI/DNL/SOF0–15/DHP/EXP/SOS, entropy-coded scan spans with
//!   FF00 byte-stuffing awareness and RSTn restart children, standalone
//!   markers, unknown markers verbatim, truncated/malformed segments as
//!   byte-preserving malformed nodes, EOI + trailing data preserved.
//! - `edit` (F032): typed field edits on every schema (big-endian, D026),
//!   length-consistent payload resizes in Preserve mode (D024/D026 analog),
//!   T.81 segment ordering, SOS+scan unit delete/duplicate/reorder.
//! - `policy` (F032): `jpeg.segment_length` export-time recalculation
//!   (Recalculate/Preserve/Explicit; fixups touch only the export copy, D021).
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12). Scan-data access arrives with
//! F033, metadata features F034/F052–F054, progressive structures F035,
//! tolerant decode F036, coefficient/pixel editing F037.

pub mod edit;
pub mod parse;
pub mod policy;

#[cfg(test)]
mod fixture;

pub use edit::{check_order, validate_op};
pub use parse::{parse_jpeg, JpegAdapter};
pub use policy::{apply_policies, SEGMENT_LENGTH};
