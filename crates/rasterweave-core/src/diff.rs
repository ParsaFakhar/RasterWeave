//! Byte and structure diff (F007; TASK 3.3/3.7; ARCHITECTURE §3; inventory
//! C46/C47).
//!
//! Byte diff is piece-anchored: Original pieces align original↔current runs,
//! add-buffer runs and original gaps become candidate hunks, then common
//! prefixes/suffixes are trimmed so byte-identical replacements produce no
//! diff. Regions carry both coordinate spans, the exact before/after bytes,
//! and a little leading hex context for display. `diff_bytes` is a coarse
//! prefix/suffix comparison for arbitrary byte pairs (session compare).
//!
//! Structure diff compares two trees by stable path: added/removed nodes and
//! fields, changed field values, moved nodes (span shifts), and kind/flag
//! changes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::document::{DocError, Document, Piece, PieceSource};
use crate::tree::{FieldValue, NodeFlags, NodeKind, Span, StructureTree};

/// How a region differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffKind {
    Changed,
    Inserted,
    Deleted,
}

/// One differing byte region with dual coordinates and display context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffRegion {
    pub kind: DiffKind,
    /// Affected range in original coordinates (empty for pure inserts).
    pub original: Span,
    /// Affected range in current coordinates (empty for pure deletes).
    pub current: Span,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    /// Up to 8 current bytes preceding the region (hex display context).
    pub context: Vec<u8>,
}

/// The full byte-level difference.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteDiff {
    pub regions: Vec<DiffRegion>,
}

impl ByteDiff {
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    pub fn count(&self, kind: DiffKind) -> usize {
        self.regions.iter().filter(|r| r.kind == kind).count()
    }
}

const CONTEXT: u64 = 8;

fn slice(bytes: &[u8], start: u64, end: u64) -> Result<Vec<u8>, DocError> {
    let s = usize::try_from(start).map_err(|_| DocError::AddressTooLarge { value: start })?;
    let e = usize::try_from(end).map_err(|_| DocError::AddressTooLarge { value: end })?;
    Ok(bytes.get(s..e).ok_or(DocError::RangeOutOfBounds { start, end, len: bytes.len() as u64 })?.to_vec())
}

fn context_before(current: &[u8], at: u64) -> Vec<u8> {
    let start = at.saturating_sub(CONTEXT); // display-only clamp (allowed, 3.12)
    slice(current, start, at).unwrap_or_default()
}

/// Diff a document against its immutable original using the piece plan.
pub fn document_diff(doc: &Document) -> Result<ByteDiff, DocError> {
    let current = doc.materialize()?;
    diff_with_plan(doc.original(), &current, doc.pieces())
}

/// Piece-anchored diff. `current` must be the materialization of `pieces`
/// over `original` plus the add bytes the plan references.
pub fn diff_with_plan(original: &[u8], current: &[u8], pieces: &[Piece]) -> Result<ByteDiff, DocError> {
    let mut out = ByteDiff::default();
    let orig_len = original.len() as u64;
    let mut orig_cursor = 0u64; // end of the last Original run consumed
    let mut cur = 0u64;
    // Pending add-buffer hunk: current [cur_start, cur_end), original gap
    // [gap_start, gap_end) closed when the next Original piece arrives.
    let mut pending: Option<(u64, u64)> = None;

    let close_hunk = |out: &mut ByteDiff, cs: u64, ce: u64, gs: u64, ge: u64| -> Result<(), DocError> {
        let ge = ge.max(gs);
        let before = slice(original, gs, ge)?;
        let after = slice(current, cs, ce)?;
        let (p, s) = common_prefix_suffix(&before, &after);
        let bs = gs.checked_add(p).ok_or(DocError::Overflow { what: "diff span" })?;
        let be = ge.checked_sub(s).ok_or(DocError::Overflow { what: "diff span" })?;
        let cs2 = cs.checked_add(p).ok_or(DocError::Overflow { what: "diff span" })?;
        let ce2 = ce.checked_sub(s).ok_or(DocError::Overflow { what: "diff span" })?;
        let b = slice(original, bs, be)?;
        let a = slice(current, cs2, ce2)?;
        if b.is_empty() && a.is_empty() {
            return Ok(()); // byte-identical replacement
        }
        let kind = if b.is_empty() {
            DiffKind::Inserted
        } else if a.is_empty() {
            DiffKind::Deleted
        } else {
            DiffKind::Changed
        };
        out.regions.push(DiffRegion {
            kind,
            original: Span::new(bs, be - bs),
            current: Span::new(cs2, ce2 - cs2),
            before: b,
            after: a,
            context: context_before(current, cs2),
        });
        Ok(())
    };

    for piece in pieces {
        let piece_cur_end = cur.checked_add(piece.len).ok_or(DocError::Overflow { what: "diff cursor" })?;
        match piece.source {
            PieceSource::Original => {
                if let Some((cs, gs)) = pending.take() {
                    close_hunk(&mut out, cs, cur, gs, piece.start)?;
                    // The hunk consumed the original gap up to this piece.
                    orig_cursor = orig_cursor.max(piece.start);
                }
                if piece.start > orig_cursor {
                    // Original gap with no add bytes: pure deletion.
                    let before = slice(original, orig_cursor, piece.start)?;
                    out.regions.push(DiffRegion {
                        kind: DiffKind::Deleted,
                        original: Span::new(orig_cursor, piece.start - orig_cursor),
                        current: Span::new(cur, 0),
                        before,
                        after: Vec::new(),
                        context: context_before(current, cur),
                    });
                }
                let end = piece.start.checked_add(piece.len).ok_or(DocError::Overflow { what: "diff piece end" })?;
                orig_cursor = orig_cursor.max(end);
            }
            PieceSource::Add => {
                if pending.is_none() {
                    pending = Some((cur, orig_cursor));
                }
            }
        }
        cur = piece_cur_end;
    }
    if let Some((cs, gs)) = pending.take() {
        close_hunk(&mut out, cs, cur, gs, orig_len)?;
    } else if orig_cursor < orig_len {
        let before = slice(original, orig_cursor, orig_len)?;
        out.regions.push(DiffRegion {
            kind: DiffKind::Deleted,
            original: Span::new(orig_cursor, orig_len - orig_cursor),
            current: Span::new(cur, 0),
            before,
            after: Vec::new(),
            context: context_before(current, cur),
        });
    }
    Ok(out)
}

/// Coarse content diff for arbitrary byte pairs (no piece plan): one trimmed
/// middle region. Fine-grained multi-region diff needs the plan.
pub fn diff_bytes(original: &[u8], current: &[u8]) -> ByteDiff {
    let (p, s) = common_prefix_suffix(original, current);
    let ol = original.len() as u64;
    let cl = current.len() as u64;
    let bs = p;
    let be = ol - s;
    let cs = p;
    let ce = cl - s;
    // p/s derive from in-memory slice lengths, so they fit usize by construction.
    let b = original.get(p as usize..(ol - s) as usize).map(|x| x.to_vec()).unwrap_or_default();
    let a = current.get(p as usize..(cl - s) as usize).map(|x| x.to_vec()).unwrap_or_default();
    if b.is_empty() && a.is_empty() {
        return ByteDiff::default();
    }
    let kind = if b.is_empty() {
        DiffKind::Inserted
    } else if a.is_empty() {
        DiffKind::Deleted
    } else {
        DiffKind::Changed
    };
    ByteDiff {
        regions: vec![DiffRegion {
            kind,
            original: Span::new(bs, be - bs),
            current: Span::new(cs, ce - cs),
            before: b,
            after: a,
            context: context_before(current, cs),
        }],
    }
}

/// Lengths of the common prefix and common suffix (non-overlapping).
fn common_prefix_suffix(a: &[u8], b: &[u8]) -> (u64, u64) {
    let min = a.len().min(b.len());
    let mut p = 0usize;
    while p < min && a.get(p) == b.get(p) && a.get(p).is_some() {
        p += 1;
    }
    let mut s = 0usize;
    while s < min - p
        && a.get(a.len() - 1 - s).is_some()
        && a.get(a.len() - 1 - s) == b.get(b.len() - 1 - s)
    {
        s += 1;
    }
    (p as u64, s as u64)
}

/// A field whose interpreted value changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    pub path: String,
    pub before: FieldValue,
    pub after: FieldValue,
}

/// A node whose span moved (current coordinates).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeMove {
    pub path: String,
    pub before: Span,
    pub after: Span,
}

/// A node whose kind or preservation flags changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeChange {
    pub path: String,
    pub before_kind: NodeKind,
    pub after_kind: NodeKind,
    pub before_flags: NodeFlags,
    pub after_flags: NodeFlags,
}

/// Structure-level difference between two trees, keyed by stable paths.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StructureDiff {
    pub added_nodes: Vec<String>,
    pub removed_nodes: Vec<String>,
    pub added_fields: Vec<String>,
    pub removed_fields: Vec<String>,
    pub changed_fields: Vec<FieldChange>,
    pub moved_nodes: Vec<NodeMove>,
    pub changed_nodes: Vec<NodeChange>,
}

impl StructureDiff {
    pub fn is_empty(&self) -> bool {
        self.added_nodes.is_empty()
            && self.removed_nodes.is_empty()
            && self.added_fields.is_empty()
            && self.removed_fields.is_empty()
            && self.changed_fields.is_empty()
            && self.moved_nodes.is_empty()
            && self.changed_nodes.is_empty()
    }
}

struct NodeInfo {
    span: Span,
    kind: NodeKind,
    flags: NodeFlags,
}

fn collect(tree: &StructureTree) -> (BTreeMap<String, NodeInfo>, BTreeMap<String, FieldValue>) {
    let mut nodes = BTreeMap::new();
    let mut fields = BTreeMap::new();
    for id in tree.walk() {
        let Some(node) = tree.node(id) else { continue };
        let Some(path) = tree.node_path(id) else { continue };
        for (fi, field) in node.fields.iter().enumerate() {
            if let Some(fp) = tree.field_path(id, fi) {
                fields.insert(fp, field.value.clone());
            }
        }
        nodes.insert(path, NodeInfo { span: node.span, kind: node.kind, flags: node.flags });
    }
    (nodes, fields)
}

/// Compare two trees by stable path (added/removed/changed/moved).
pub fn structure_diff(before: &StructureTree, after: &StructureTree) -> StructureDiff {
    let (bn, bf) = collect(before);
    let (an, af) = collect(after);
    let mut out = StructureDiff::default();
    for (path, info) in &bn {
        match an.get(path) {
            None => out.removed_nodes.push(path.clone()),
            Some(a) => {
                if info.span != a.span {
                    out.moved_nodes.push(NodeMove { path: path.clone(), before: info.span, after: a.span });
                }
                if info.kind != a.kind || info.flags != a.flags {
                    out.changed_nodes.push(NodeChange {
                        path: path.clone(),
                        before_kind: info.kind,
                        after_kind: a.kind,
                        before_flags: info.flags,
                        after_flags: a.flags,
                    });
                }
            }
        }
    }
    for path in an.keys() {
        if !bn.contains_key(path) {
            out.added_nodes.push(path.clone());
        }
    }
    for (path, value) in &bf {
        match af.get(path) {
            None => out.removed_fields.push(path.clone()),
            Some(a) if a != value => {
                out.changed_fields.push(FieldChange { path: path.clone(), before: value.clone(), after: a.clone() });
            }
            Some(_) => {}
        }
    }
    for path in af.keys() {
        if !bf.contains_key(path) {
            out.added_fields.push(path.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Field, NodeFlags, NodeKind, TreeBuilder, TreeError};

    fn doc(bytes: &[u8]) -> Document {
        Document::from_vec(bytes.to_vec())
    }

    #[test]
    fn unmodified_is_empty() -> Result<(), DocError> {
        let d = doc(b"hello world");
        assert!(document_diff(&d)?.is_empty());
        assert!(diff_bytes(b"abc", b"abc").is_empty());
        Ok(())
    }

    #[test]
    fn middle_replacement() -> Result<(), DocError> {
        let mut d = doc(b"hello world");
        d.replace(6, 11, b"there")?;
        let diff = document_diff(&d)?;
        assert_eq!(diff.regions.len(), 1);
        let r = diff.regions.first().ok_or(DocError::OffsetOutOfBounds { offset: 0, len: 0 })?;
        assert_eq!(r.kind, DiffKind::Changed);
        assert_eq!(r.before, b"world");
        assert_eq!(r.after, b"there");
        assert_eq!(r.original, Span::new(6, 5));
        assert_eq!(r.current, Span::new(6, 5));
        assert_eq!(r.context, b"hello ");
        Ok(())
    }

    #[test]
    fn identical_replacement_trims_away() -> Result<(), DocError> {
        let mut d = doc(b"hello world");
        d.replace(6, 11, b"world")?;
        assert!(document_diff(&d)?.is_empty());
        assert!(d.is_modified()); // plan changed, content did not
        Ok(())
    }

    #[test]
    fn insert_and_delete_regions() -> Result<(), DocError> {
        let mut d = doc(b"abcdef");
        d.insert(3, b"XYZ")?;
        let diff = document_diff(&d)?;
        assert_eq!(diff.count(DiffKind::Inserted), 1);
        let r = diff.regions.first().ok_or(DocError::OffsetOutOfBounds { offset: 0, len: 0 })?;
        assert_eq!(r.original.len, 0);
        assert_eq!(r.after, b"XYZ");
        assert_eq!(r.current, Span::new(3, 3));

        let mut d2 = doc(b"abcdef");
        d2.delete(2, 4)?;
        let diff2 = document_diff(&d2)?;
        assert_eq!(diff2.count(DiffKind::Deleted), 1);
        let r2 = diff2.regions.first().ok_or(DocError::OffsetOutOfBounds { offset: 0, len: 0 })?;
        assert_eq!(r2.before, b"cd");
        assert_eq!(r2.current.len, 0);
        assert_eq!(r2.original, Span::new(2, 2));
        Ok(())
    }

    #[test]
    fn multiple_edits_multiple_regions() -> Result<(), DocError> {
        let mut d = doc(b"0123456789");
        d.replace(1, 2, b"X")?;
        d.replace(7, 8, b"Y")?;
        let diff = document_diff(&d)?;
        assert_eq!(diff.regions.len(), 2);
        assert_eq!(diff.regions.first().map(|r| r.before.clone()), Some(b"1".to_vec()));
        assert_eq!(diff.regions.get(1).map(|r| r.before.clone()), Some(b"7".to_vec()));
        Ok(())
    }

    #[test]
    fn whole_file_insert_and_delete() -> Result<(), DocError> {
        let mut d = doc(b"");
        d.insert(0, b"new")?;
        let diff = document_diff(&d)?;
        assert_eq!(diff.count(DiffKind::Inserted), 1);
        let mut d2 = doc(b"gone");
        d2.delete(0, 4)?;
        let diff2 = document_diff(&d2)?;
        assert_eq!(diff2.count(DiffKind::Deleted), 1);
        assert_eq!(diff2.regions.first().map(|r| r.before.clone()), Some(b"gone".to_vec()));
        Ok(())
    }

    #[test]
    fn coarse_diff_bytes() {
        let d = diff_bytes(b"hello world", b"hello there");
        assert_eq!(d.regions.len(), 1);
        let r = d.regions.first().expect("region");
        assert_eq!(r.before, b"world");
        assert_eq!(r.after, b"there");
        let ins = diff_bytes(b"ab", b"aXb");
        assert_eq!(ins.count(DiffKind::Inserted), 1);
        let del = diff_bytes(b"aXb", b"ab");
        assert_eq!(del.count(DiffKind::Deleted), 1);
    }

    fn tree_a() -> Result<StructureTree, TreeError> {
        let mut b = TreeBuilder::new("file", Span::new(0, 24))?;
        let root = b.root_id();
        let h = b.add_node(root, NodeKind::Structure, "hdr", Span::new(0, 8), NodeFlags::default())?;
        b.add_field(h, Field::new("width", Span::new(0, 4), FieldValue::U32(32)))?;
        let _a = b.add_node(root, NodeKind::Structure, "chunkA", Span::new(8, 8), NodeFlags::default())?;
        let _t = b.add_node(root, NodeKind::Opaque, "tail", Span::new(16, 8), NodeFlags::default())?;
        b.build()
    }

    #[test]
    fn structure_diff_paths() -> Result<(), TreeError> {
        let before = tree_a()?;
        let mut b = TreeBuilder::new("file", Span::new(0, 28))?;
        let root = b.root_id();
        let h = b.add_node(root, NodeKind::Structure, "hdr", Span::new(0, 8), NodeFlags::default())?;
        b.add_field(h, Field::new("width", Span::new(0, 4), FieldValue::U32(64)))?;
        let _n = b.add_node(root, NodeKind::Structure, "new", Span::new(8, 4), NodeFlags::default())?;
        let _a = b.add_node(root, NodeKind::Structure, "chunkA", Span::new(12, 8), NodeFlags::default())?;
        // tail removed
        let after = b.build()?;
        let d = structure_diff(&before, &after);
        assert_eq!(d.added_nodes, vec!["file/new[0]".to_string()]);
        assert_eq!(d.removed_nodes, vec!["file/tail[0]".to_string()]);
        assert_eq!(d.changed_fields.len(), 1);
        assert_eq!(d.changed_fields.first().map(|c| c.path.clone()), Some("file/hdr[0]/width".to_string()));
        // Root span grew with the file; chunkA shifted past the inserted node.
        assert_eq!(
            d.moved_nodes.iter().map(|m| m.path.clone()).collect::<Vec<_>>(),
            vec!["file".to_string(), "file/chunkA[0]".to_string()]
        );
        assert!(structure_diff(&before, &before).is_empty());
        Ok(())
    }
}
