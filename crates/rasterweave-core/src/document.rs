//! Piece-table document model (F002; TASK 3.3/3.12; ARCHITECTURE §3; D002, S30).
//!
//! The original bytes are immutable (`Arc<[u8]>`); every edit appends to an
//! append-only add buffer and rewrites the piece table, which is a derived
//! materialization plan over `Original` and `Add` sources. The original is
//! never mutated, so "restore original" is always possible and original-byte
//! coordinates remain meaningful for span trees and offset mapping.
//!
//! All model offsets/lengths are `u64`; conversion to `usize` happens only at
//! buffer access via `usize::try_from` (WASM is 32-bit). Every arithmetic step
//! on lengths/offsets is checked; overflow is an error value, never a clamp.
//!
//! Invariants maintained by every operation:
//! - pieces are never zero-length;
//! - `sum(piece.len) == len` (checked on construction of every edit);
//! - every piece lies inside its source buffer;
//! - the add buffer is only ever appended to, never truncated or rewritten.

use std::sync::Arc;

/// Errors produced by the document engine. All are values, never panics.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DocError {
    /// A single offset is past the end of the document.
    #[error("offset {offset} out of bounds (document length {len})")]
    OffsetOutOfBounds { offset: u64, len: u64 },
    /// A range is not fully contained in the document.
    #[error("range {start}..{end} out of bounds (document length {len})")]
    RangeOutOfBounds { start: u64, end: u64, len: u64 },
    /// Range start is greater than range end.
    #[error("inverted range {start}..{end}")]
    InvertedRange { start: u64, end: u64 },
    /// Checked arithmetic overflowed; reported, never clamped (TASK 3.12).
    #[error("arithmetic overflow while computing {what}")]
    Overflow { what: &'static str },
    /// A model `u64` offset does not fit this platform's `usize`.
    #[error("value {value} does not fit the platform address space")]
    AddressTooLarge { value: u64 },
    /// A reservation for an output/add buffer failed (allocation cap defence).
    #[error("allocation of {requested} bytes failed")]
    AllocationFailed { requested: u64 },
    /// A piece referenced bytes outside its source buffer (internal invariant
    /// violation; surfaced as an error instead of a panic).
    #[error("piece {start}..{end} outside source buffer of length {source_len}")]
    PieceOutOfRange { start: u64, end: u64, source_len: u64 },
}

/// Which buffer a piece reads from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceSource {
    /// The immutable original file bytes.
    Original,
    /// The append-only buffer of inserted/replacement bytes.
    Add,
}

/// One run of bytes in the materialization plan. `start`/`len` address the
/// source buffer named by `source`, not current-document coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub source: PieceSource,
    pub start: u64,
    pub len: u64,
}

/// A mutable byte document backed by an immutable original and a piece table.
///
/// This is the raw engine (TASK 3.3 Engine 1): it knows nothing about image
/// formats and never requires a parse or decode. The edit log (F005) will
/// drive these primitives; the piece table itself stays a derived view.
#[derive(Debug, Clone)]
pub struct Document {
    original: Arc<[u8]>,
    add: Vec<u8>,
    pieces: Vec<Piece>,
    len: u64,
}

impl Document {
    /// Wrap original bytes; the document starts unmodified.
    pub fn new(original: Arc<[u8]>) -> Self {
        // usize -> u64 is lossless on all supported targets (32/64-bit).
        let len = original.len() as u64;
        let pieces = if len == 0 {
            Vec::new()
        } else {
            vec![Piece { source: PieceSource::Original, start: 0, len }]
        };
        Self { original, add: Vec::new(), pieces, len }
    }

    /// Convenience constructor from an owned byte vector.
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        Self::new(Arc::from(bytes))
    }

    /// The immutable original bytes.
    pub fn original(&self) -> &[u8] {
        &self.original
    }

    /// Shared handle to the original buffer (cheap clone for sessions/trees).
    pub fn original_arc(&self) -> Arc<[u8]> {
        Arc::clone(&self.original)
    }

    /// Length of the original file.
    pub fn original_len(&self) -> u64 {
        self.original.len() as u64
    }

    /// Current (modified) length.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether the current document is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The current materialization plan, in current-document order.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Whether any edit changed the piece plan. Byte-identical replacements
    /// still count as modified (the plan changed); content comparison is the
    /// diff engine's job (F007).
    pub fn is_modified(&self) -> bool {
        if self.len != self.original_len() {
            return true;
        }
        let pristine = match self.pieces.as_slice() {
            [] => self.original_len() == 0,
            [p] => p.source == PieceSource::Original && p.start == 0 && p.len == self.len,
            _ => false,
        };
        !pristine
    }

    /// Reset the piece plan to the untouched original. The add buffer is kept
    /// (append-only invariant); its bytes simply become unreferenced.
    pub fn restore_original(&mut self) {
        self.len = self.original_len();
        self.pieces.clear();
        if self.len != 0 {
            self.pieces.push(Piece { source: PieceSource::Original, start: 0, len: self.len });
        }
    }

    fn source_bytes(&self, source: PieceSource) -> &[u8] {
        match source {
            PieceSource::Original => &self.original,
            PieceSource::Add => &self.add,
        }
    }

    fn piece_slice(&self, piece: &Piece) -> Result<&[u8], DocError> {
        let end = piece.start.checked_add(piece.len).ok_or(DocError::Overflow { what: "piece end" })?;
        let buf = self.source_bytes(piece.source);
        let start = usize::try_from(piece.start).map_err(|_| DocError::AddressTooLarge { value: piece.start })?;
        let end = usize::try_from(end).map_err(|_| DocError::AddressTooLarge { value: end })?;
        buf.get(start..end).ok_or(DocError::PieceOutOfRange {
            start: piece.start,
            end: piece.len,
            source_len: buf.len() as u64,
        })
    }

    /// Materialize the current document bytes (export path; O(output)).
    pub fn materialize(&self) -> Result<Vec<u8>, DocError> {
        let cap = usize::try_from(self.len).map_err(|_| DocError::AddressTooLarge { value: self.len })?;
        let mut out = Vec::new();
        out.try_reserve_exact(cap).map_err(|_| DocError::AllocationFailed { requested: self.len })?;
        for piece in &self.pieces {
            out.extend_from_slice(self.piece_slice(piece)?);
        }
        Ok(out)
    }

    /// Read a current-coordinate range without materializing everything
    /// (hex view, extraction, before-value capture for the edit log).
    pub fn read_range(&self, start: u64, end: u64) -> Result<Vec<u8>, DocError> {
        self.validate_range(start, end)?;
        let want = end - start; // validated: start <= end <= len
        let cap = usize::try_from(want).map_err(|_| DocError::AddressTooLarge { value: want })?;
        let mut out = Vec::new();
        out.try_reserve_exact(cap).map_err(|_| DocError::AllocationFailed { requested: want })?;
        let mut cur = 0u64;
        for piece in &self.pieces {
            let piece_end = cur.checked_add(piece.len).ok_or(DocError::Overflow { what: "piece cursor" })?;
            // Intersection of [cur, piece_end) with [start, end).
            let lo = start.max(cur);
            let hi = end.min(piece_end);
            if lo < hi {
                let off = lo - cur; // lo >= cur
                let s = piece.start.checked_add(off).ok_or(DocError::Overflow { what: "read offset" })?;
                let e = s.checked_add(hi - lo).ok_or(DocError::Overflow { what: "read end" })?;
                let sub = Piece { source: piece.source, start: s, len: e - s };
                out.extend_from_slice(self.piece_slice(&sub)?);
            }
            cur = piece_end;
            if cur >= end {
                break;
            }
        }
        Ok(out)
    }

    /// Read one byte at a current-document offset.
    pub fn byte_at(&self, pos: u64) -> Result<u8, DocError> {
        let (idx, off) = self.locate(pos)?;
        let piece = self.pieces.get(idx).ok_or(DocError::OffsetOutOfBounds { offset: pos, len: self.len })?;
        let src = piece.start.checked_add(off).ok_or(DocError::Overflow { what: "byte offset" })?;
        let src = usize::try_from(src).map_err(|_| DocError::AddressTooLarge { value: src })?;
        self.source_bytes(piece.source)
            .get(src)
            .copied()
            .ok_or(DocError::PieceOutOfRange { start: piece.start, end: piece.len, source_len: self.source_bytes(piece.source).len() as u64 })
    }

    /// Insert bytes at a current-document offset (`at == len` appends).
    pub fn insert(&mut self, at: u64, bytes: &[u8]) -> Result<(), DocError> {
        self.replace(at, at, bytes)
    }

    /// Delete a current-document range.
    pub fn delete(&mut self, start: u64, end: u64) -> Result<(), DocError> {
        self.replace(start, end, &[])
    }

    /// Replace a current-document range with new bytes. This is the single
    /// primitive behind insert/delete/replace; piece math is done by splitting
    /// at the range boundaries and splicing the covered pieces.
    pub fn replace(&mut self, start: u64, end: u64, bytes: &[u8]) -> Result<(), DocError> {
        self.validate_range(start, end)?;
        if start == end && bytes.is_empty() {
            return Ok(());
        }
        let removed = end - start; // validated
        let added = bytes.len() as u64;
        let new_len = self
            .len
            .checked_sub(removed)
            .and_then(|v| v.checked_add(added))
            .ok_or(DocError::Overflow { what: "document length" })?;
        let add_start = self.add.len() as u64;
        let _new_add_len =
            add_start.checked_add(added).ok_or(DocError::Overflow { what: "add buffer length" })?;
        if !bytes.is_empty() {
            self.add.try_reserve(bytes.len()).map_err(|_| DocError::AllocationFailed { requested: added })?;
        }
        // Split so that [start, end) covers whole pieces. Split `start`
        // first: the later `end` split inserts at an index >= i, so i stays
        // valid, and pieces i..j then exactly cover [start, end).
        let i = self.split_at(start)?;
        let j = self.split_at(end)?;
        let replacement = if bytes.is_empty() {
            Vec::new()
        } else {
            vec![Piece { source: PieceSource::Add, start: add_start, len: added }]
        };
        drop(self.pieces.splice(i..j, replacement));
        self.add.extend_from_slice(bytes);
        self.len = new_len;
        Ok(())
    }

    fn validate_range(&self, start: u64, end: u64) -> Result<(), DocError> {
        if start > end {
            return Err(DocError::InvertedRange { start, end });
        }
        if end > self.len {
            return Err(DocError::RangeOutOfBounds { start, end, len: self.len });
        }
        Ok(())
    }

    /// Locate the piece containing current offset `pos`.
    /// Returns `(piece_index, offset_within_piece)`; `pos == len` returns the
    /// end sentinel `(pieces.len(), 0)`.
    fn locate(&self, pos: u64) -> Result<(usize, u64), DocError> {
        if pos > self.len {
            return Err(DocError::OffsetOutOfBounds { offset: pos, len: self.len });
        }
        let mut cur = 0u64;
        for (idx, piece) in self.pieces.iter().enumerate() {
            let piece_end = cur.checked_add(piece.len).ok_or(DocError::Overflow { what: "locate cursor" })?;
            if pos < piece_end {
                return Ok((idx, pos - cur));
            }
            cur = piece_end;
        }
        Ok((self.pieces.len(), 0))
    }

    /// Ensure a piece boundary exists at current offset `pos`; return the
    /// index of the piece that starts there (end sentinel when `pos == len`).
    fn split_at(&mut self, pos: u64) -> Result<usize, DocError> {
        let (idx, off) = self.locate(pos)?;
        if off == 0 {
            return Ok(idx);
        }
        let piece = self
            .pieces
            .get(idx)
            .copied()
            .ok_or(DocError::OffsetOutOfBounds { offset: pos, len: self.len })?;
        let second_start = piece.start.checked_add(off).ok_or(DocError::Overflow { what: "split start" })?;
        let second_len = piece.len.checked_sub(off).ok_or(DocError::Overflow { what: "split length" })?;
        let first = Piece { len: off, ..piece };
        let second = Piece { start: second_start, len: second_len, ..piece };
        let slot = self
            .pieces
            .get_mut(idx)
            .ok_or(DocError::OffsetOutOfBounds { offset: pos, len: self.len })?;
        *slot = first;
        let insert_at = idx.checked_add(1).ok_or(DocError::Overflow { what: "piece index" })?;
        self.pieces.insert(insert_at, second);
        Ok(insert_at)
    }

    /// Build the original↔current coordinate map from the piece plan (C17).
    pub fn offset_map(&self) -> Result<OffsetMap, DocError> {
        OffsetMap::build(self)
    }
}

/// One mapped run: `len` bytes at current offset `cur` come from `source`
/// starting at `start` (original coordinates for `Original` pieces).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MapSegment {
    cur: u64,
    source: PieceSource,
    start: u64,
    len: u64,
}

/// Bidirectional original↔current offset mapping derived from piece
/// boundaries (TASK 3.3 engine interop; inventory C17).
///
/// - Current bytes that came from the add buffer have no original coordinate.
/// - Original bytes that were deleted have no current coordinate.
/// - Mapping is origin-based, not content-based: a duplicated copy inserted
///   through the add buffer maps to `None` (it is not the original byte).
/// - If the same Original span is referenced by several pieces, the *first*
///   occurrence in current order is reported.
#[derive(Debug, Clone)]
pub struct OffsetMap {
    segments: Vec<MapSegment>,
    current_len: u64,
    original_len: u64,
}

impl OffsetMap {
    fn build(doc: &Document) -> Result<Self, DocError> {
        let mut segments = Vec::new();
        segments.try_reserve(doc.pieces().len()).map_err(|_| DocError::AllocationFailed {
            requested: doc.pieces().len() as u64,
        })?;
        let mut cur = 0u64;
        for piece in doc.pieces() {
            segments.push(MapSegment { cur, source: piece.source, start: piece.start, len: piece.len });
            cur = cur.checked_add(piece.len).ok_or(DocError::Overflow { what: "offset map cursor" })?;
        }
        Ok(Self { segments, current_len: cur, original_len: doc.original_len() })
    }

    /// Current document length covered by this map.
    pub fn current_len(&self) -> u64 {
        self.current_len
    }

    /// Map a current offset to its original coordinate, or `None` when the
    /// byte was inserted (add-buffer origin). Errors when out of bounds.
    pub fn current_to_original(&self, cur: u64) -> Result<Option<u64>, DocError> {
        if cur >= self.current_len {
            return Err(DocError::OffsetOutOfBounds { offset: cur, len: self.current_len });
        }
        // Segments are sorted by `cur`; find the last segment with start <= cur.
        let idx = self.segments.partition_point(|s| s.cur <= cur);
        let seg = self
            .segments
            .get(idx.checked_sub(1).ok_or(DocError::Overflow { what: "map index" })?)
            .ok_or(DocError::OffsetOutOfBounds { offset: cur, len: self.current_len })?;
        match seg.source {
            PieceSource::Add => Ok(None),
            PieceSource::Original => {
                let off = cur - seg.cur; // seg.cur <= cur by partition_point
                seg.start.checked_add(off).map(Some).ok_or(DocError::Overflow { what: "original offset" })
            }
        }
    }

    /// Map an original offset to its first current occurrence, or `None` when
    /// the byte was deleted. Errors when out of bounds of the original.
    pub fn original_to_current(&self, orig: u64) -> Result<Option<u64>, DocError> {
        if orig >= self.original_len {
            return Err(DocError::OffsetOutOfBounds { offset: orig, len: self.original_len });
        }
        for seg in &self.segments {
            if seg.source != PieceSource::Original {
                continue;
            }
            let seg_end = seg.start.checked_add(seg.len).ok_or(DocError::Overflow { what: "map segment end" })?;
            if seg.start <= orig && orig < seg_end {
                let off = orig - seg.start;
                return seg.cur.checked_add(off).map(Some).ok_or(DocError::Overflow { what: "current offset" });
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Assert structural invariants of the piece plan.
    fn check_invariants(doc: &Document) -> Result<(), DocError> {
        let mut sum = 0u64;
        for p in doc.pieces() {
            assert!(p.len > 0, "zero-length piece");
            let end = p.start.checked_add(p.len).ok_or(DocError::Overflow { what: "test" })?;
            let src_len = match p.source {
                PieceSource::Original => doc.original_len(),
                PieceSource::Add => doc.add.len() as u64,
            };
            assert!(end <= src_len, "piece outside source");
            sum = sum.checked_add(p.len).ok_or(DocError::Overflow { what: "test" })?;
        }
        assert_eq!(sum, doc.len());
        Ok(())
    }

    #[test]
    fn unmodified_roundtrip() -> Result<(), DocError> {
        let bytes: Vec<u8> = (0..=255u8).collect();
        let doc = Document::from_vec(bytes.clone());
        assert_eq!(doc.materialize()?, bytes);
        assert!(!doc.is_modified());
        assert_eq!(doc.len(), 256);
        check_invariants(&doc)
    }

    #[test]
    fn insert_positions() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"abcdef".to_vec());
        doc.insert(0, b"XY")?; // XYabcdef
        doc.insert(4, b"123")?; // XYab123cdef
        doc.insert(doc.len(), b"!")?; // XYab123cdef!
        assert_eq!(doc.materialize()?, b"XYab123cdef!".to_vec());
        assert_eq!(doc.len(), 12);
        assert_eq!(doc.original(), b"abcdef");
        check_invariants(&doc)
    }

    #[test]
    fn delete_spanning_pieces() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"0123456789".to_vec());
        doc.insert(5, b"abc")?; // 01234abc56789
        doc.delete(3, 10)?; // 012789  (removes orig '34', add 'abc', orig '56')
        assert_eq!(doc.materialize()?, b"012789".to_vec());
        check_invariants(&doc)?;
        doc.delete(0, doc.len())?;
        assert!(doc.is_empty());
        assert_eq!(doc.materialize()?, Vec::<u8>::new());
        check_invariants(&doc)
    }

    #[test]
    fn replace_shorter_longer_equal() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"hello world".to_vec());
        doc.replace(6, 11, b"there")?; // hello there (longer)
        assert_eq!(doc.materialize()?, b"hello there".to_vec());
        doc.replace(0, 5, b"hi")?; // hi there (shorter)
        assert_eq!(doc.materialize()?, b"hi there".to_vec());
        doc.replace(3, 8, b"XXXXX")?; // hi XXXXX (equal)
        assert_eq!(doc.materialize()?, b"hi XXXXX".to_vec());
        assert_eq!(doc.original(), b"hello world");
        check_invariants(&doc)
    }

    #[test]
    fn read_range_across_pieces() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"0123456789".to_vec());
        doc.insert(5, b"abc")?; // 01234abc56789
        assert_eq!(doc.read_range(3, 10)?, b"34abc56".to_vec());
        assert_eq!(doc.read_range(0, doc.len())?, doc.materialize()?);
        assert_eq!(doc.read_range(7, 7)?, Vec::<u8>::new());
        assert_eq!(doc.byte_at(5)?, b'a');
        assert_eq!(doc.byte_at(8)?, b'5');
        check_invariants(&doc)
    }

    #[test]
    fn offset_map_identity() -> Result<(), DocError> {
        let doc = Document::from_vec(b"abcdef".to_vec());
        let map = doc.offset_map()?;
        for i in 0..6u64 {
            assert_eq!(map.current_to_original(i)?, Some(i));
            assert_eq!(map.original_to_current(i)?, Some(i));
        }
        Ok(())
    }

    #[test]
    fn offset_map_after_edits() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"0123456789".to_vec());
        doc.delete(2, 4)?; // 01456789  (orig 2,3 deleted)
        doc.insert(2, b"XY")?; // 01XY456789
        let map = doc.offset_map()?;
        // current: 0->0, 1->1, X/Y->None, 4(orig)->4...
        assert_eq!(map.current_to_original(0)?, Some(0));
        assert_eq!(map.current_to_original(1)?, Some(1));
        assert_eq!(map.current_to_original(2)?, None);
        assert_eq!(map.current_to_original(3)?, None);
        assert_eq!(map.current_to_original(4)?, Some(4));
        assert_eq!(map.current_to_original(9)?, Some(9));
        assert_eq!(map.original_to_current(0)?, Some(0));
        assert_eq!(map.original_to_current(2)?, None); // deleted
        assert_eq!(map.original_to_current(3)?, None); // deleted
        assert_eq!(map.original_to_current(4)?, Some(4));
        assert_eq!(map.original_to_current(9)?, Some(9));
        assert!(map.current_to_original(10).is_err());
        assert!(map.original_to_current(10).is_err());
        Ok(())
    }

    #[test]
    fn offset_map_duplication_is_origin_based() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"abc".to_vec());
        let dup = doc.read_range(0, 3)?;
        doc.insert(0, &dup)?; // abcabc: Add copy first, Original piece second
        let map = doc.offset_map()?;
        // The inserted copy has Add origin: no original coordinate.
        assert_eq!(map.current_to_original(0)?, None);
        assert_eq!(map.current_to_original(2)?, None);
        // The original bytes now live at current 3..6.
        assert_eq!(map.current_to_original(3)?, Some(0));
        assert_eq!(map.original_to_current(0)?, Some(3));
        assert_eq!(map.original_to_current(2)?, Some(5));
        Ok(())
    }

    #[test]
    fn restore_original_resets_plan() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"original".to_vec());
        doc.replace(0, 8, b"mutated!")?;
        doc.insert(4, b"###")?;
        assert!(doc.is_modified());
        doc.restore_original();
        assert!(!doc.is_modified());
        assert_eq!(doc.materialize()?, b"original".to_vec());
        check_invariants(&doc)
    }

    #[test]
    fn error_cases() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"abc".to_vec());
        assert_eq!(doc.replace(2, 1, b"x"), Err(DocError::InvertedRange { start: 2, end: 1 }));
        assert_eq!(doc.replace(0, 4, b"x"), Err(DocError::RangeOutOfBounds { start: 0, end: 4, len: 3 }));
        assert_eq!(doc.insert(4, b"x"), Err(DocError::RangeOutOfBounds { start: 4, end: 4, len: 3 }));
        assert_eq!(doc.delete(1, 9), Err(DocError::RangeOutOfBounds { start: 1, end: 9, len: 3 }));
        assert_eq!(doc.read_range(0, 4), Err(DocError::RangeOutOfBounds { start: 0, end: 4, len: 3 }));
        assert_eq!(doc.byte_at(3), Err(DocError::OffsetOutOfBounds { offset: 3, len: 3 }));
        // Failed ops must leave the document untouched.
        assert_eq!(doc.materialize()?, b"abc".to_vec());
        check_invariants(&doc)
    }

    #[test]
    fn empty_document() -> Result<(), DocError> {
        let mut doc = Document::from_vec(Vec::new());
        assert!(!doc.is_modified());
        assert_eq!(doc.materialize()?, Vec::<u8>::new());
        doc.insert(0, b"hi")?;
        assert_eq!(doc.materialize()?, b"hi".to_vec());
        doc.delete(0, 2)?;
        assert!(doc.is_empty());
        doc.restore_original();
        assert!(!doc.is_modified());
        check_invariants(&doc)
    }

    #[test]
    fn noop_edits() -> Result<(), DocError> {
        let mut doc = Document::from_vec(b"abc".to_vec());
        doc.insert(1, b"")?;
        doc.delete(1, 1)?;
        assert!(!doc.is_modified());
        assert_eq!(doc.pieces().len(), 1);
        Ok(())
    }

    /// Deterministic LCG (test-only; product seeding uses ChaCha8 per D011).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }
    }

    #[test]
    fn randomized_ops_match_reference() -> Result<(), DocError> {
        let original: Vec<u8> = (0..256u32).map(|i| (i % 251) as u8).collect();
        let mut doc = Document::from_vec(original.clone());
        let mut reference = original.clone();
        let mut rng = Lcg(0x5eed_2026_1212);
        for step in 0..600u32 {
            let len = reference.len() as u64;
            let op = rng.next() % 4;
            let a = if len == 0 { 0 } else { rng.next() % (len + 1) };
            let b = if len == 0 { 0 } else { a + rng.next() % (len + 1 - a) };
            match op {
                0 => {
                    // insert
                    let n = (rng.next() % 8) as usize;
                    let bytes: Vec<u8> = (0..n).map(|_| (rng.next() % 256) as u8).collect();
                    doc.insert(a, &bytes)?;
                    let at = usize::try_from(a).map_err(|_| DocError::AddressTooLarge { value: a })?;
                    reference.splice(at..at, bytes);
                }
                1 => {
                    doc.delete(a, b)?;
                    let (a, b) = (a as usize, b as usize);
                    reference.drain(a..b);
                }
                _ => {
                    let n = (rng.next() % 10) as usize;
                    let bytes: Vec<u8> = (0..n).map(|_| (rng.next() % 256) as u8).collect();
                    doc.replace(a, b, &bytes)?;
                    let (a, b) = (a as usize, b as usize);
                    reference.splice(a..b, bytes);
                }
            }
            assert_eq!(doc.len(), reference.len() as u64, "len mismatch at step {step}");
            check_invariants(&doc)?;
            if step % 37 == 0 {
                assert_eq!(doc.materialize()?, reference, "content mismatch at step {step}");
            }
        }
        assert_eq!(doc.materialize()?, reference);
        assert_eq!(doc.original(), original.as_slice());
        // Spot-check offset map consistency against the reference content.
        let map = doc.offset_map()?;
        for cur in 0..doc.len() {
            if let Some(orig) = map.current_to_original(cur)? {
                let o = usize::try_from(orig).map_err(|_| DocError::AddressTooLarge { value: orig })?;
                let c = usize::try_from(cur).map_err(|_| DocError::AddressTooLarge { value: cur })?;
                assert_eq!(original.get(o), reference.get(c));
            }
        }
        Ok(())
    }
}
