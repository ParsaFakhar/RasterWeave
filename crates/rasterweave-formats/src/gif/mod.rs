//! GIF87a/89a adapter (F027–F030; inventory `INVENTORY/gif.md`, spec S10).
//!
//! - `parse` (F027): total lossless walk — header, logical screen descriptor
//!   (packed flags as bit fields), global/local color tables, image
//!   descriptors, LZW min-code-size + sub-block chains (payload opaque until
//!   F029), GCE/plain-text/comment/application extensions (NETSCAPE2.0 loop
//!   count), unknown extensions verbatim, trailer + trailing data, malformed
//!   regions as issues (never silent repair).
//! - Field editing (F028) uses the generic `SetField` op against these
//!   schemas; LZW decode/edit/re-encode arrives with F029, frame operations
//!   with F030.
//!
//! Contract: `serialize(parse(bytes)) == bytes` for unmodified input;
//! decoding never gates editing (TASK 3.12).

pub mod parse;

#[cfg(test)]
mod fixture;

pub use parse::GifAdapter;
