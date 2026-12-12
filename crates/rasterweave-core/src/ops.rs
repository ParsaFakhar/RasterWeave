//! Mutation operation API (F006; TASK 3.3/3.4; ARCHITECTURE §5; inventory
//! C04/C07/C08/C10/C11; D002/D014/D015).
//!
//! [`MutationOp`] is the user-facing operation vocabulary; [`Editor`] lowers
//! every op to checked byte edits on the piece-table [`Document`], records it
//! in the authoritative [`EditLog`] with exact before/after bytes, and keeps
//! the structure tree's spans addressable in current coordinates (interval
//! mapping, D015). Structural targets are stable tree paths; raw targets are
//! current-coordinate ranges. The two engines interoperate: raw edits shift
//! structural spans, structural edits are ordinary logged byte edits.
//!
//! Every op is atomic: validation happens before mutation, so a failed op
//! leaves the document untouched. `apply_many` wraps a combination in one
//! transaction with rollback on error.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::document::{DocError, Document};
use crate::log::{EditLog, LogError, OpKind, RecordedOp};
use crate::tree::{
    Endian, Field, FieldTy, FieldValue, NodeFlags, NodeId, NodeKind, PathTarget, Span,
    StructureTree, TreeError,
};
use crate::validation::{PolicySet, ValidityMode};

/// The mutation vocabulary (TASK 3.4). Serialized in session files (F008).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum MutationOp {
    /// Set an interpreted field value by stable path.
    SetField { target: String, value: FieldValue },
    /// Replace a current-coordinate byte range.
    RawReplace { range: Span, bytes: Vec<u8> },
    /// Insert bytes at a current-coordinate offset.
    RawInsert { at: u64, bytes: Vec<u8> },
    /// Delete a current-coordinate byte range.
    RawDelete { range: Span },
    /// Read-modify-write bits of one byte: `new = (old & !mask) | (value & mask)`.
    Bits { at: u64, mask: u8, value: u8 },
    /// Insert raw bytes as a new child structure at `index` under `parent`.
    InsertNode { parent: String, index: usize, label: String, bytes: Vec<u8> },
    /// Delete a structure's bytes (node kept, collapsed + flagged).
    DeleteNode { target: String },
    /// Duplicate a structure's bytes immediately after it.
    DuplicateNode { target: String },
    /// Move a structure to sibling index `to` (contiguous siblings only).
    ReorderNode { target: String, to: usize },
    /// Shorten a range to `new_len` bytes (delete the tail).
    Truncate { range: Span, new_len: u64 },
    /// Grow a range to `new_len` bytes by repeating `pattern` at its end.
    Extend { range: Span, new_len: u64, pattern: Vec<u8> },
    /// Read-only extraction; recorded for session intent, never changes bytes.
    Extract { range: Span },
    /// Move a byte range to offset `to` (outside the range).
    Relocate { range: Span, to: u64 },
    /// Restore the pristine original (invertible, logged).
    Restore,
}

/// Errors from mutation lowering. All are values; a failed op changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MutationError {
    #[error(transparent)]
    Doc(#[from] DocError),
    #[error(transparent)]
    Log(#[from] LogError),
    #[error(transparent)]
    Tree(#[from] TreeError),
    #[error("no structure tree is loaded; structural ops need a parse")]
    NoTree,
    #[error("target path {target:?} not found")]
    TargetNotFound { target: String },
    #[error("target {target:?} has an empty span (deleted or collapsed)")]
    EmptyTarget { target: String },
    #[error("value type {got:?} does not fit field {target:?} of type {expected:?}")]
    ValueTypeMismatch { target: String, expected: FieldTy, got: FieldTy },
    #[error("value for {target:?} needs {expected} bytes, field span has {got}")]
    WidthMismatch { target: String, expected: u64, got: u64 },
    #[error("value {value} out of range for {target:?} (max {max})")]
    ValueOutOfRange { target: String, value: u64, max: u64 },
    #[error("field {target:?} lacks encoding metadata (endianness/bit offset)")]
    NoEncoding { target: String },
    #[error("unsupported value for {target:?}: {what}")]
    UnsupportedValue { target: String, what: &'static str },
    #[error("index {index} out of range (len {len})")]
    InvalidIndex { index: usize, len: usize },
    #[error("{what} requires non-empty bytes")]
    EmptyBytes { what: &'static str },
    #[error("invalid length for {what}: requested {requested}, available {available}")]
    InvalidLength { what: &'static str, requested: u64, available: u64 },
    #[error("siblings of {target:?} are not contiguous; format-aware reorder needed")]
    NonContiguousSiblings { target: String },
    #[error("{target:?}: operation would violate format ordering rules ({rule})")]
    OrderingViolation { target: String, rule: String },
    #[error("bit run out of byte range: shift {shift}, width {width}")]
    BitsOutOfRange { shift: u8, width: u8 },
    #[error("arithmetic overflow while computing {what}")]
    Overflow { what: &'static str },
}

/// Result of one applied op.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpOutcome {
    /// Log sequence number (0 for no-ops, which are not recorded).
    pub seq: u64,
    pub kind: OpKind,
    /// Affected current-coordinate range after application.
    pub range: Span,
    /// Extracted bytes for `Extract` ops.
    pub extracted: Option<Vec<u8>>,
}

/// The mutation engine: document + log + tree + policies.
pub struct Editor {
    doc: Document,
    log: EditLog,
    tree: Option<StructureTree>,
    policies: PolicySet,
    tree_stale: bool,
}

impl Editor {
    pub fn new(original: Arc<[u8]>) -> Self {
        Self::from_document(Document::new(original))
    }

    pub fn from_document(doc: Document) -> Self {
        Self {
            doc,
            log: EditLog::new(),
            tree: None,
            policies: PolicySet::for_mode(ValidityMode::Raw),
            tree_stale: false,
        }
    }

    /// Attach a freshly parsed tree (spans in current coordinates; for the
    /// initial parse these equal original coordinates). Clears staleness.
    pub fn set_tree(&mut self, tree: StructureTree) {
        self.tree = Some(tree);
        self.tree_stale = false;
    }

    pub fn with_tree(mut self, tree: StructureTree) -> Self {
        self.set_tree(tree);
        self
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn log(&self) -> &EditLog {
        &self.log
    }

    pub fn tree(&self) -> Option<&StructureTree> {
        self.tree.as_ref()
    }

    /// Mutable tree access for adapters registering field schemas.
    pub fn tree_mut(&mut self) -> Option<&mut StructureTree> {
        self.tree.as_mut()
    }

    /// Whether bytes changed since the tree was parsed/refreshed; adapters
    /// should reparse to re-interpret values (spans stay tracked meanwhile).
    pub fn tree_stale(&self) -> bool {
        self.tree_stale
    }

    pub fn policies(&self) -> &PolicySet {
        &self.policies
    }

    pub fn policies_mut(&mut self) -> &mut PolicySet {
        &mut self.policies
    }

    pub fn set_mode(&mut self, mode: ValidityMode) {
        self.policies = PolicySet::for_mode(mode);
    }

    pub fn materialize(&self) -> Result<Vec<u8>, MutationError> {
        Ok(self.doc.materialize()?)
    }

    pub fn read_range(&self, start: u64, end: u64) -> Result<Vec<u8>, MutationError> {
        Ok(self.doc.read_range(start, end)?)
    }

    // ---- transactions / undo / redo -------------------------------------

    pub fn begin_tx(&mut self) -> Result<u64, MutationError> {
        Ok(self.log.begin()?)
    }

    pub fn commit_tx(&mut self) -> Result<u64, MutationError> {
        Ok(self.log.commit()?)
    }

    pub fn rollback_tx(&mut self) -> Result<usize, MutationError> {
        let group: Vec<RecordedOp> = self.log.pending_tx_ops().to_vec();
        self.mirror_inverse(&group);
        let n = self.log.rollback(&mut self.doc)?;
        if n > 0 {
            self.tree_stale = true;
        }
        Ok(n)
    }

    pub fn undo(&mut self) -> Result<usize, MutationError> {
        if self.log.transaction_open() {
            return Err(LogError::TransactionOpen.into());
        }
        let group: Vec<RecordedOp> = self.log.undo_group().to_vec();
        if group.is_empty() {
            return Ok(0);
        }
        self.mirror_inverse(&group);
        let n = self.log.undo(&mut self.doc)?;
        if n > 0 {
            self.tree_stale = true;
        }
        Ok(n)
    }

    pub fn redo(&mut self) -> Result<usize, MutationError> {
        if self.log.transaction_open() {
            return Err(LogError::TransactionOpen.into());
        }
        let group: Vec<RecordedOp> = self.log.redo_group().to_vec();
        if group.is_empty() {
            return Ok(0);
        }
        for op in &group {
            if let Some(tree) = &mut self.tree {
                match op.kind {
                    OpKind::Extract => {}
                    OpKind::Restore => {
                        tree.apply_region_edit(0, self.doc.len(), self.doc.original_len());
                    }
                    _ => {
                        tree.apply_region_edit(op.range.start, op.before.len() as u64, op.after.len() as u64);
                    }
                }
            }
        }
        let n = self.log.redo(&mut self.doc)?;
        if n > 0 {
            self.tree_stale = true;
        }
        Ok(n)
    }

    /// Mirror inverse edits onto tree spans (reverse order), matching the
    /// byte inversions the log is about to apply.
    fn mirror_inverse(&mut self, group: &[RecordedOp]) {
        for op in group.iter().rev() {
            if let Some(tree) = &mut self.tree {
                match op.kind {
                    OpKind::Extract => {}
                    OpKind::Restore => {
                        tree.apply_region_edit(0, self.doc.original_len(), op.before.len() as u64);
                    }
                    _ => {
                        tree.apply_region_edit(op.range.start, op.range.len, op.before.len() as u64);
                    }
                }
            }
        }
    }

    // ---- op application --------------------------------------------------

    /// Apply one op atomically. No-ops (empty inserts/deletes, unchanged
    /// bits, self-relocation, equal lengths) succeed without recording.
    pub fn apply(&mut self, op: &MutationOp) -> Result<OpOutcome, MutationError> {
        match op {
            MutationOp::SetField { target, value } => self.set_field(target, value),
            MutationOp::RawReplace { range, bytes } => {
                if range.len == 0 && bytes.is_empty() {
                    return Ok(noop(OpKind::Replace, range.start));
                }
                let end = range.checked_end().ok_or(MutationError::Overflow { what: "range end" })?;
                self.apply_bytes(OpKind::Replace, None, range.start, end, bytes, true)
            }
            MutationOp::RawInsert { at, bytes } => {
                if bytes.is_empty() {
                    return Ok(noop(OpKind::Insert, *at));
                }
                self.apply_bytes(OpKind::Insert, None, *at, *at, bytes, true)
            }
            MutationOp::RawDelete { range } => {
                if range.len == 0 {
                    return Ok(noop(OpKind::Delete, range.start));
                }
                let end = range.checked_end().ok_or(MutationError::Overflow { what: "range end" })?;
                self.apply_bytes(OpKind::Delete, None, range.start, end, &[], true)
            }
            MutationOp::Bits { at, mask, value } => {
                let cur = self.doc.byte_at(*at)?;
                let new = (cur & !mask) | (value & mask);
                if new == cur {
                    return Ok(noop(OpKind::Bits, *at));
                }
                let end = at.checked_add(1).ok_or(MutationError::Overflow { what: "bits end" })?;
                self.apply_bytes(OpKind::Bits, None, *at, end, &[new], true)
            }
            MutationOp::InsertNode { parent, index, label, bytes } => {
                self.insert_node(parent, *index, label, bytes)
            }
            MutationOp::DeleteNode { target } => {
                let (nid, span) = self.resolve_node(target)?;
                let _ = nid;
                let end = span.checked_end().ok_or(MutationError::Overflow { what: "node end" })?;
                self.apply_bytes(OpKind::DeleteNode, Some(target.clone()), span.start, end, &[], true)
            }
            MutationOp::DuplicateNode { target } => self.duplicate_node(target),
            MutationOp::ReorderNode { target, to } => self.reorder_node(target, *to),
            MutationOp::Truncate { range, new_len } => {
                if *new_len > range.len {
                    return Err(MutationError::InvalidLength {
                        what: "truncate",
                        requested: *new_len,
                        available: range.len,
                    });
                }
                if *new_len == range.len {
                    return Ok(noop(OpKind::Truncate, range.start));
                }
                let cut = range.start.checked_add(*new_len).ok_or(MutationError::Overflow { what: "truncate cut" })?;
                let end = range.checked_end().ok_or(MutationError::Overflow { what: "range end" })?;
                self.apply_bytes(OpKind::Truncate, None, cut, end, &[], true)
            }
            MutationOp::Extend { range, new_len, pattern } => {
                if pattern.is_empty() {
                    return Err(MutationError::EmptyBytes { what: "extend pattern" });
                }
                if *new_len < range.len {
                    return Err(MutationError::InvalidLength {
                        what: "extend",
                        requested: *new_len,
                        available: range.len,
                    });
                }
                if *new_len == range.len {
                    return Ok(noop(OpKind::Extend, range.start));
                }
                let need = new_len - range.len;
                let need_usize = usize::try_from(need).map_err(|_| MutationError::Overflow { what: "extend size" })?;
                let mut fill = Vec::new();
                fill.try_reserve(need_usize).map_err(|_| DocError::AllocationFailed { requested: need })?;
                fill.extend(pattern.iter().copied().cycle().take(need_usize));
                let end = range.checked_end().ok_or(MutationError::Overflow { what: "range end" })?;
                self.apply_bytes(OpKind::Extend, None, end, end, &fill, true)
            }
            MutationOp::Extract { range } => {
                let end = range.checked_end().ok_or(MutationError::Overflow { what: "range end" })?;
                let bytes = self.doc.read_range(range.start, end)?;
                let mut rec = RecordedOp::new(OpKind::Extract, Span::new(range.start, 0), Vec::new(), bytes.clone());
                rec.mode = self.policies.mode;
                let seq = self.log.push(rec)?;
                Ok(OpOutcome { seq, kind: OpKind::Extract, range: Span::new(range.start, 0), extracted: Some(bytes) })
            }
            MutationOp::Relocate { range, to } => self.relocate(range, *to),
            MutationOp::Restore => {
                let old_len = self.doc.len();
                let seq = self.log.restore_original(&mut self.doc)?;
                if let Some(tree) = &mut self.tree {
                    tree.apply_region_edit(0, old_len, self.doc.original_len());
                }
                self.tree_stale = true;
                Ok(OpOutcome {
                    seq,
                    kind: OpKind::Restore,
                    range: Span::new(0, self.doc.original_len()),
                    extracted: None,
                })
            }
        }
    }

    /// Apply a combination of ops as one atomic transaction (TASK 3.4).
    pub fn apply_many(&mut self, ops: &[MutationOp]) -> Result<Vec<OpOutcome>, MutationError> {
        self.begin_tx()?;
        let mut out = Vec::new();
        for op in ops {
            match self.apply(op) {
                Ok(o) => out.push(o),
                Err(e) => {
                    self.rollback_tx()?;
                    return Err(e);
                }
            }
        }
        self.commit_tx()?;
        Ok(out)
    }

    /// The single byte-edit primitive: capture before, mutate, maintain tree
    /// spans, record with after. Validation precedes mutation.
    fn apply_bytes(
        &mut self,
        kind: OpKind,
        target: Option<String>,
        start: u64,
        end: u64,
        bytes: &[u8],
        adjust_tree: bool,
    ) -> Result<OpOutcome, MutationError> {
        let before = self.doc.read_range(start, end)?;
        self.doc.replace(start, end, bytes)?;
        let removed = end - start; // validated by read_range
        let added = bytes.len() as u64;
        if adjust_tree {
            if let Some(tree) = &mut self.tree {
                tree.apply_region_edit(start, removed, added);
            }
        }
        let mut rec = RecordedOp::new(kind, Span::new(start, added), before, bytes.to_vec());
        rec.target = target;
        rec.mode = self.policies.mode;
        for (class, policy) in &self.policies.overrides {
            rec.recalc.insert(class.clone(), *policy);
        }
        let seq = self.log.push(rec)?;
        self.tree_stale = true;
        Ok(OpOutcome { seq, kind, range: Span::new(start, added), extracted: None })
    }

    fn resolve_node(&self, target: &str) -> Result<(NodeId, Span), MutationError> {
        let tree = self.tree.as_ref().ok_or(MutationError::NoTree)?;
        let nid = match tree.resolve_path(target) {
            Some(PathTarget::Node(id)) => id,
            _ => return Err(MutationError::TargetNotFound { target: target.into() }),
        };
        let span = tree.node(nid).ok_or(MutationError::TargetNotFound { target: target.into() })?.span;
        if span.len == 0 {
            return Err(MutationError::EmptyTarget { target: target.into() });
        }
        Ok((nid, span))
    }

    fn set_field(&mut self, target: &str, value: &FieldValue) -> Result<OpOutcome, MutationError> {
        let (nid, fi, field) = {
            let tree = self.tree.as_ref().ok_or(MutationError::NoTree)?;
            let (nid, fi) = match tree.resolve_path(target) {
                Some(PathTarget::Field(n, f)) => (n, f),
                _ => return Err(MutationError::TargetNotFound { target: target.into() }),
            };
            let field = tree
                .node(nid)
                .and_then(|n| n.fields.get(fi))
                .ok_or(MutationError::TargetNotFound { target: target.into() })?
                .clone();
            (nid, fi, field)
        };
        if field.span.len == 0 {
            return Err(MutationError::EmptyTarget { target: target.into() });
        }
        let bytes = encode_field_value(&field, value, &self.doc, target)?;
        let end = field.span.checked_end().ok_or(MutationError::Overflow { what: "field end" })?;
        let out = self.apply_bytes(OpKind::SetField, Some(target.into()), field.span.start, end, &bytes, true)?;
        if let Some(tree) = &mut self.tree {
            if let Some(node) = tree.node_mut(nid) {
                if let Some(f) = node.fields.get_mut(fi) {
                    // Keep the field's schema type: a signed (I64) field
                    // stays signed even when the caller supplied an unsigned
                    // value, otherwise later edits would lose the signed
                    // range check (BMP top-down heights, F025).
                    f.value = if matches!(f.value, FieldValue::I64(_)) {
                        match value {
                            FieldValue::I64(v) => FieldValue::I64(*v),
                            FieldValue::U8(v) => FieldValue::I64(i64::from(*v)),
                            FieldValue::U16(v) => FieldValue::I64(i64::from(*v)),
                            FieldValue::U32(v) => FieldValue::I64(i64::from(*v)),
                            FieldValue::U64(v) => FieldValue::I64(*v as i64),
                            FieldValue::Enum { raw, .. } => FieldValue::I64(*raw as i64),
                            other => other.clone(),
                        }
                    } else {
                        value.clone()
                    };
                }
            }
        }
        Ok(out)
    }

    fn insert_node(
        &mut self,
        parent: &str,
        index: usize,
        label: &str,
        bytes: &[u8],
    ) -> Result<OpOutcome, MutationError> {
        if bytes.is_empty() {
            return Err(MutationError::EmptyBytes { what: "insert_node" });
        }
        let (pid, parent_span, pos, target) = {
            let tree = self.tree.as_ref().ok_or(MutationError::NoTree)?;
            let pid = match tree.resolve_path(parent) {
                Some(PathTarget::Node(id)) => id,
                _ => return Err(MutationError::TargetNotFound { target: parent.into() }),
            };
            let pnode = tree.node(pid).ok_or(MutationError::TargetNotFound { target: parent.into() })?;
            if index > pnode.children.len() {
                return Err(MutationError::InvalidIndex { index, len: pnode.children.len() });
            }
            let pos = if index < pnode.children.len() {
                let child = pnode.children.get(index).copied().ok_or(MutationError::InvalidIndex { index, len: pnode.children.len() })?;
                let cspan = tree.node(child).ok_or(MutationError::TargetNotFound { target: parent.into() })?.span;
                if cspan.len == 0 {
                    return Err(MutationError::EmptyTarget { target: parent.into() });
                }
                cspan.start
            } else {
                if pnode.span.len == 0 {
                    return Err(MutationError::EmptyTarget { target: parent.into() });
                }
                pnode.span.checked_end().ok_or(MutationError::Overflow { what: "parent end" })?
            };
            // Predict the stable path the new node will get.
            let same_label_before = pnode
                .children
                .iter()
                .take(index)
                .filter(|&&c| tree.node(c).map(|n| n.label == label).unwrap_or(false))
                .count();
            let parent_path = tree.node_path(pid).ok_or(MutationError::TargetNotFound { target: parent.into() })?;
            let target = format!("{parent_path}/{label}[{same_label_before}]");
            (pid, pnode.span, pos, target)
        };
        let _ = parent_span;
        let out = self.apply_bytes(OpKind::InsertNode, Some(target), pos, pos, bytes, true)?;
        if let Some(tree) = &mut self.tree {
            let flags = NodeFlags { unknown: true, ..NodeFlags::default() };
            tree.insert_child(pid, index, NodeKind::Structure, label, Span::new(pos, bytes.len() as u64), flags)?;
        }
        Ok(out)
    }

    fn duplicate_node(&mut self, target: &str) -> Result<OpOutcome, MutationError> {
        let (nid, span) = self.resolve_node(target)?;
        let end = span.checked_end().ok_or(MutationError::Overflow { what: "node end" })?;
        let bytes = self.doc.read_range(span.start, end)?;
        let (parent, index, label) = {
            let tree = self.tree.as_ref().ok_or(MutationError::NoTree)?;
            let node = tree.node(nid).ok_or(MutationError::TargetNotFound { target: target.into() })?;
            match node.parent {
                Some(p) => {
                    let pnode = tree.node(p).ok_or(MutationError::TargetNotFound { target: target.into() })?;
                    let idx = pnode.children.iter().position(|&c| c == nid).ok_or(MutationError::TargetNotFound { target: target.into() })?;
                    (Some(p), idx + 1, node.label.clone())
                }
                None => (None, 0, node.label.clone()),
            }
        };
        let out = self.apply_bytes(OpKind::DuplicateNode, Some(target.into()), end, end, &bytes, true)?;
        if let (Some(tree), Some(p)) = (&mut self.tree, parent) {
            let flags = NodeFlags { unknown: true, ..NodeFlags::default() };
            tree.insert_child(p, index, NodeKind::Structure, label, Span::new(end, bytes.len() as u64), flags)?;
        }
        Ok(out)
    }

    fn reorder_node(&mut self, target: &str, to: usize) -> Result<OpOutcome, MutationError> {
        let (nid, _span) = self.resolve_node(target)?;
        let (pid, from, spans) = {
            let tree = self.tree.as_ref().ok_or(MutationError::NoTree)?;
            let node = tree.node(nid).ok_or(MutationError::TargetNotFound { target: target.into() })?;
            let pid = node.parent.ok_or(MutationError::TargetNotFound { target: target.into() })?;
            let pnode = tree.node(pid).ok_or(MutationError::TargetNotFound { target: target.into() })?;
            let from = pnode.children.iter().position(|&c| c == nid).ok_or(MutationError::TargetNotFound { target: target.into() })?;
            if to >= pnode.children.len() {
                return Err(MutationError::InvalidIndex { index: to, len: pnode.children.len() });
            }
            let mut spans = Vec::new();
            for &c in &pnode.children {
                let s = tree.node(c).ok_or(MutationError::TargetNotFound { target: target.into() })?.span;
                if s.len == 0 {
                    return Err(MutationError::EmptyTarget { target: target.into() });
                }
                spans.push(s);
            }
            (pid, from, spans)
        };
        if from == to {
            return Ok(noop(OpKind::ReorderNode, _span.start));
        }
        // Generic reorder requires contiguous siblings (chunk/box lists).
        for pair in spans.windows(2) {
            if let (Some(a), Some(b)) = (pair.first(), pair.get(1)) {
                let a_end = a.checked_end().ok_or(MutationError::Overflow { what: "sibling end" })?;
                if a_end != b.start {
                    return Err(MutationError::NonContiguousSiblings { target: target.into() });
                }
            }
        }
        let first = spans.first().ok_or(MutationError::TargetNotFound { target: target.into() })?;
        let last = spans.last().ok_or(MutationError::TargetNotFound { target: target.into() })?;
        let region_start = first.start;
        let region_end = last.checked_end().ok_or(MutationError::Overflow { what: "region end" })?;
        let mut blocks = Vec::new();
        for s in &spans {
            let e = s.checked_end().ok_or(MutationError::Overflow { what: "block end" })?;
            blocks.push(self.doc.read_range(s.start, e)?);
        }
        let mut order: Vec<usize> = (0..blocks.len()).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let mut after = Vec::new();
        for &i in &order {
            if let Some(b) = blocks.get(i) {
                after.extend_from_slice(b);
            }
        }
        let out = self.apply_bytes(OpKind::ReorderNode, Some(target.into()), region_start, region_end, &after, false)?;
        if let Some(tree) = &mut self.tree {
            tree.move_child(pid, from, to)?;
            let children = tree.node(pid).ok_or(MutationError::TargetNotFound { target: target.into() })?.children.clone();
            let mut cur = region_start;
            for &cid in children.iter() {
                let old_span = {
                    let node = tree.node(cid).ok_or(MutationError::TargetNotFound { target: target.into() })?;
                    node.span
                };
                let delta = i128::from(cur) - i128::from(old_span.start);
                let delta = i64::try_from(delta).map_err(|_| MutationError::Overflow { what: "reorder delta" })?;
                tree.shift_subtree(cid, delta)?;
                cur = cur.checked_add(old_span.len).ok_or(MutationError::Overflow { what: "reorder cursor" })?;
            }
        }
        Ok(out)
    }

    fn relocate(&mut self, range: &Span, to: u64) -> Result<OpOutcome, MutationError> {
        if range.len == 0 {
            return Ok(noop(OpKind::Relocate, range.start));
        }
        let end = range.checked_end().ok_or(MutationError::Overflow { what: "range end" })?;
        if to >= range.start && to <= end {
            return Ok(noop(OpKind::Relocate, range.start)); // moving into itself
        }
        let moving = self.doc.read_range(range.start, end)?;
        let (region_start, region_end, after) = if to < range.start {
            let gap = self.doc.read_range(to, range.start)?;
            let mut after = moving;
            after.extend_from_slice(&gap);
            (to, end, after)
        } else {
            let gap = self.doc.read_range(end, to)?;
            let mut after = gap;
            after.extend_from_slice(&moving);
            (range.start, to, after)
        };
        self.apply_bytes(OpKind::Relocate, None, region_start, region_end, &after, true)
    }
}

fn noop(kind: OpKind, at: u64) -> OpOutcome {
    OpOutcome { seq: 0, kind, range: Span::new(at, 0), extracted: None }
}

/// Encode a new field value to bytes using the field's span width, endianness
/// and bit offset. Integer values may cross types when they fit the width.
fn encode_field_value(
    field: &Field,
    value: &FieldValue,
    doc: &Document,
    target: &str,
) -> Result<Vec<u8>, MutationError> {
    let mismatch = |got: FieldTy| MutationError::ValueTypeMismatch {
        target: target.into(),
        expected: field.value.ty(),
        got,
    };
    match &field.value {
        FieldValue::Bits { width, .. } => {
            let width = *width;
            let shift = field.bit_offset.ok_or(MutationError::NoEncoding { target: target.into() })?;
            if field.span.len != 1 {
                return Err(MutationError::WidthMismatch { target: target.into(), expected: 1, got: field.span.len });
            }
            if width == 0 || u16::from(shift) + u16::from(width) > 8 {
                return Err(MutationError::BitsOutOfRange { shift, width });
            }
            let raw = match value {
                FieldValue::Bits { raw, width: w } if *w <= width => *raw,
                other => other.as_u64().ok_or_else(|| mismatch(other.ty()))?,
            };
            let max = (1u64 << width) - 1;
            if raw > max {
                return Err(MutationError::ValueOutOfRange { target: target.into(), value: raw, max });
            }
            let cur = doc.byte_at(field.span.start)?;
            let mask = (((1u16 << width) - 1) as u8) << shift;
            Ok(vec![(cur & !mask) | (((raw as u8) << shift) & mask)])
        }
        FieldValue::F32(_) => {
            let v = match value {
                FieldValue::F32(v) => *v,
                other => return Err(mismatch(other.ty())),
            };
            if field.span.len != 4 {
                return Err(MutationError::WidthMismatch { target: target.into(), expected: 4, got: field.span.len });
            }
            let endian = field.endian.ok_or(MutationError::NoEncoding { target: target.into() })?;
            Ok(match endian {
                Endian::Big => v.to_be_bytes().to_vec(),
                Endian::Little => v.to_le_bytes().to_vec(),
            })
        }
        FieldValue::F64(_) => {
            let v = match value {
                FieldValue::F64(v) => *v,
                other => return Err(mismatch(other.ty())),
            };
            if field.span.len != 8 {
                return Err(MutationError::WidthMismatch { target: target.into(), expected: 8, got: field.span.len });
            }
            let endian = field.endian.ok_or(MutationError::NoEncoding { target: target.into() })?;
            Ok(match endian {
                Endian::Big => v.to_be_bytes().to_vec(),
                Endian::Little => v.to_le_bytes().to_vec(),
            })
        }
        FieldValue::Bytes(_) => match value {
            FieldValue::Bytes(b) => Ok(b.clone()),
            other => Err(mismatch(other.ty())),
        },
        FieldValue::Text(_) => match value {
            FieldValue::Text(s) => Ok(s.as_bytes().to_vec()),
            other => Err(mismatch(other.ty())),
        },
        FieldValue::Array(_) => Err(MutationError::UnsupportedValue {
            target: target.into(),
            what: "array fields are edited element-wise by adapters",
        }),
        // Integer family: U8/U16/U32/U64/I64/Enum.
        _ => {
            let width = field.span.len;
            if width == 0 || width > 8 {
                return Err(MutationError::WidthMismatch { target: target.into(), expected: 8, got: width });
            }
            let endian = field.endian.ok_or(MutationError::NoEncoding { target: target.into() })?;
            let raw: u64 = if matches!(field.value, FieldValue::I64(_)) {
                // Signed field: validate in the field's signed range, then
                // store the two's-complement bit pattern. The unsigned
                // range check below must not reject negative values.
                let bits = width * 8;
                let min = -(1i128 << (bits - 1));
                let max = (1i128 << (bits - 1)) - 1;
                let v: i128 = if let FieldValue::I64(v) = value {
                    i128::from(*v)
                } else {
                    let raw = value.as_u64().ok_or_else(|| mismatch(value.ty()))?;
                    i128::try_from(raw).map_err(|_| MutationError::ValueOutOfRange {
                        target: target.into(),
                        value: raw,
                        max: max as u64,
                    })?
                };
                if v < min || v > max {
                    return Err(MutationError::ValueOutOfRange {
                        target: target.into(),
                        value: v as u64,
                        max: max as u64,
                    });
                }
                v as u64
            } else {
                let raw = value.as_u64().ok_or_else(|| mismatch(value.ty()))?;
                let max: u64 = if width == 8 { u64::MAX } else { (1u64 << (width * 8)) - 1 };
                if raw > max {
                    return Err(MutationError::ValueOutOfRange { target: target.into(), value: raw, max });
                }
                raw
            };
            let full = match endian {
                Endian::Big => raw.to_be_bytes(),
                Endian::Little => raw.to_le_bytes(),
            };
            let w = usize::try_from(width).map_err(|_| MutationError::Overflow { what: "field width" })?;
            let slice = match endian {
                Endian::Big => full.get(8 - w..),
                Endian::Little => full.get(..w),
            };
            Ok(slice.ok_or(MutationError::Overflow { what: "field encode" })?.to_vec())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::TreeBuilder;

    /// 32-byte fixture: hdr(0..8: magic u32 BE, width u32 BE),
    /// chunkA(8..16: val u8 at 8), chunkB(16..24), tail(24..32 opaque).
    fn fixture() -> Result<(Editor, NodeId, NodeId, NodeId), MutationError> {
        let mut bytes = vec![0u8; 32];
        bytes[0..4].copy_from_slice(&0x8950_4E47u32.to_be_bytes());
        bytes[4..8].copy_from_slice(&32u32.to_be_bytes());
        bytes[8] = 0xAA;
        bytes[16] = 0xBB;
        for (i, b) in bytes.iter_mut().enumerate().skip(24) {
            *b = i as u8;
        }
        let mut b = TreeBuilder::new("file", Span::new(0, 32))?;
        let root = b.root_id();
        let hdr = b.add_node(root, NodeKind::Structure, "hdr", Span::new(0, 8), NodeFlags::default())?;
        b.add_field(hdr, Field::new("magic", Span::new(0, 4), FieldValue::U32(0x8950_4E47)).with_endian(Endian::Big))?;
        b.add_field(hdr, Field::new("width", Span::new(4, 4), FieldValue::U32(32)).with_endian(Endian::Big))?;
        let a = b.add_node(root, NodeKind::Structure, "chunkA", Span::new(8, 8), NodeFlags::default())?;
        b.add_field(a, Field::new("val", Span::new(8, 1), FieldValue::U8(0xAA)))?;
        let bb = b.add_node(root, NodeKind::Structure, "chunkB", Span::new(16, 8), NodeFlags::default())?;
        let _tail = b.add_node(root, NodeKind::Opaque, "tail", Span::new(24, 8), NodeFlags { unknown: true, ..NodeFlags::default() })?;
        let tree = b.build()?;
        Ok((Editor::new(Arc::from(bytes)).with_tree(tree), hdr, a, bb))
    }

    fn span_of(ed: &Editor, path: &str) -> Result<Span, MutationError> {
        let tree = ed.tree().ok_or(MutationError::NoTree)?;
        match tree.resolve_path(path) {
            Some(PathTarget::Node(id)) => Ok(tree.node(id).ok_or(MutationError::NoTree)?.span),
            _ => Err(MutationError::TargetNotFound { target: path.into() }),
        }
    }

    #[test]
    fn set_field_be_and_repeat() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        ed.apply(&MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::U32(64) })?;
        let out = ed.materialize()?;
        assert_eq!(out.get(4..8), Some(&64u32.to_be_bytes()[..]));
        // Combination: set the same field again (span maintained).
        ed.apply(&MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::U64(128) })?;
        assert_eq!(ed.materialize()?.get(4..8), Some(&128u32.to_be_bytes()[..]));
        let tree = ed.tree().ok_or(MutationError::NoTree)?;
        if let Some(PathTarget::Field(n, f)) = tree.resolve_path("file/hdr/width") {
            assert_eq!(tree.node(n).and_then(|x| x.fields.get(f)).map(|x| x.value.clone()), Some(FieldValue::U64(128)));
        }
        assert_eq!(ed.log().len(), 2);
        Ok(())
    }

    #[test]
    fn set_field_signed_negative() -> Result<(), MutationError> {
        // Signed fields (I64 schema) must accept negative values and encode
        // the two's-complement pattern; the unsigned range check must not
        // reject them. Regression for BMP top-down heights (F025).
        let bytes = vec![0u8; 8];
        let mut b = TreeBuilder::new("file", Span::new(0, 8))?;
        let root = b.root_id();
        let hdr = b.add_node(root, NodeKind::Structure, "hdr", Span::new(0, 8), NodeFlags::default())?;
        b.add_field(hdr, Field::new("height", Span::new(0, 4), FieldValue::I64(0)).with_endian(Endian::Little))?;
        b.add_field(hdr, Field::new("count", Span::new(4, 4), FieldValue::U32(0)).with_endian(Endian::Little))?;
        let tree = b.build()?;
        let mut ed = Editor::new(Arc::from(bytes)).with_tree(tree);
        ed.apply(&MutationOp::SetField { target: "file/hdr/height".into(), value: FieldValue::I64(-2) })?;
        assert_eq!(&ed.materialize()?[0..4], &(-2i32).to_le_bytes());
        // Signed field fed an unsigned substitute: still range-checked.
        ed.apply(&MutationOp::SetField { target: "file/hdr/height".into(), value: FieldValue::U32(7) })?;
        assert_eq!(&ed.materialize()?[0..4], &7i32.to_le_bytes());
        // Out of the signed 32-bit range: rejected.
        assert!(matches!(
            ed.apply(&MutationOp::SetField { target: "file/hdr/height".into(), value: FieldValue::I64(i64::from(i32::MAX) + 1) }),
            Err(MutationError::ValueOutOfRange { .. })
        ));
        // Unsigned field still rejects negatives.
        assert!(ed.apply(&MutationOp::SetField { target: "file/hdr/count".into(), value: FieldValue::I64(-1) }).is_err());
        Ok(())
    }

    #[test]
    fn set_field_errors() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        let before = ed.materialize()?;
        assert!(matches!(
            ed.apply(&MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::Text("x".into()) }),
            Err(MutationError::ValueTypeMismatch { .. })
        ));
        assert!(matches!(
            ed.apply(&MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::U64(1 << 40) }),
            Err(MutationError::ValueOutOfRange { .. })
        ));
        assert!(matches!(
            ed.apply(&MutationOp::SetField { target: "file/nope".into(), value: FieldValue::U8(0) }),
            Err(MutationError::TargetNotFound { .. })
        ));
        assert_eq!(ed.materialize()?, before); // failed ops change nothing
        assert_eq!(ed.log().len(), 0);
        Ok(())
    }

    #[test]
    fn bits_field_edit() -> Result<(), MutationError> {
        let (mut ed, _, a, _) = fixture()?;
        // Add a packed-flags bit field to chunkA: bits 0..3 of byte 9.
        if let Some(tree) = ed.tree_mut() {
            tree.add_field_to(a, Field::new("flags", Span::new(9, 1), FieldValue::Bits { raw: 0, width: 3 }).with_bit_offset(0))?;
        }
        ed.apply(&MutationOp::RawReplace { range: Span::new(9, 1), bytes: vec![0b1111_0000] })?;
        ed.apply(&MutationOp::SetField { target: "file/chunkA/flags".into(), value: FieldValue::Bits { raw: 5, width: 3 } })?;
        assert_eq!(ed.materialize()?.get(9), Some(&0b1111_0101)); // high bits preserved
        Ok(())
    }

    #[test]
    fn raw_ops_shift_structural_spans() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        ed.apply(&MutationOp::RawInsert { at: 0, bytes: vec![1, 2, 3] })?;
        assert_eq!(span_of(&ed, "file/chunkB")?, Span::new(19, 8));
        // Structural edit still hits the right bytes after the raw shift.
        ed.apply(&MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::U32(7) })?;
        assert_eq!(ed.materialize()?.get(7..11), Some(&7u32.to_be_bytes()[..]));
        ed.undo()?; // undo SetField
        ed.undo()?; // undo insert
        assert_eq!(span_of(&ed, "file/chunkB")?, Span::new(16, 8));
        assert_eq!(ed.materialize()?.len(), 32);
        ed.redo()?;
        ed.redo()?;
        assert_eq!(span_of(&ed, "file/chunkB")?, Span::new(19, 8));
        Ok(())
    }

    #[test]
    fn bits_op() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        ed.apply(&MutationOp::Bits { at: 8, mask: 0x0F, value: 0x05 })?;
        assert_eq!(ed.materialize()?.get(8), Some(&0xA5));
        let n = ed.log().len();
        ed.apply(&MutationOp::Bits { at: 8, mask: 0x0F, value: 0x05 })?; // unchanged -> noop
        assert_eq!(ed.log().len(), n);
        Ok(())
    }

    #[test]
    fn insert_delete_duplicate_node() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        ed.apply(&MutationOp::InsertNode { parent: "file".into(), index: 1, label: "new".into(), bytes: vec![9, 9] })?;
        assert_eq!(span_of(&ed, "file/new[0]")?, Span::new(8, 2));
        assert_eq!(span_of(&ed, "file/chunkA")?, Span::new(10, 8));
        assert_eq!(ed.materialize()?.get(8..10), Some(&[9, 9][..]));
        ed.apply(&MutationOp::DuplicateNode { target: "file/chunkB".into() })?;
        // chunkB now at 18..26; copy at 26..34.
        assert_eq!(span_of(&ed, "file/chunkB[1]")?, Span::new(26, 8));
        let out = ed.materialize()?;
        assert_eq!(out.get(26..34), out.get(18..26)); // copy equals source
        ed.apply(&MutationOp::DeleteNode { target: "file/chunkA".into() })?;
        let tree = ed.tree().ok_or(MutationError::NoTree)?;
        if let Some(PathTarget::Node(id)) = tree.resolve_path("file/chunkA") {
            let n = tree.node(id).ok_or(MutationError::NoTree)?;
            assert_eq!(n.span.len, 0);
            assert!(n.flags.malformed);
        }
        Ok(())
    }

    #[test]
    fn reorder_node() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        let a_bytes = ed.read_range(8, 16)?;
        let b_bytes = ed.read_range(16, 24)?;
        // Move chunkA after chunkB: siblings hdr,chunkA,chunkB,tail -> hdr,chunkB,chunkA,tail.
        ed.apply(&MutationOp::ReorderNode { target: "file/chunkA".into(), to: 2 })?;
        let out = ed.materialize()?;
        assert_eq!(out.get(8..16), Some(&b_bytes[..]));
        assert_eq!(out.get(16..24), Some(&a_bytes[..]));
        assert_eq!(span_of(&ed, "file/chunkA")?, Span::new(16, 8));
        assert_eq!(span_of(&ed, "file/chunkB")?, Span::new(8, 8));
        assert_eq!(ed.log().len(), 1); // one region replace, one logged op
        Ok(())
    }

    #[test]
    fn truncate_extend() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        ed.apply(&MutationOp::Truncate { range: Span::new(24, 8), new_len: 3 })?;
        assert_eq!(ed.materialize()?.len(), 27);
        ed.apply(&MutationOp::Extend { range: Span::new(24, 3), new_len: 7, pattern: vec![0xAB, 0xCD] })?;
        let out = ed.materialize()?;
        assert_eq!(out.len(), 31);
        assert_eq!(out.get(27..31), Some(&[0xAB, 0xCD, 0xAB, 0xCD][..]));
        assert!(matches!(
            ed.apply(&MutationOp::Extend { range: Span::new(0, 1), new_len: 2, pattern: vec![] }),
            Err(MutationError::EmptyBytes { .. })
        ));
        assert!(matches!(
            ed.apply(&MutationOp::Truncate { range: Span::new(0, 4), new_len: 9 }),
            Err(MutationError::InvalidLength { .. })
        ));
        Ok(())
    }

    #[test]
    fn relocate_both_directions() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        let original = ed.materialize()?;
        // Move tail[24..28) to offset 0.
        ed.apply(&MutationOp::Relocate { range: Span::new(24, 4), to: 0 })?;
        let out = ed.materialize()?;
        assert_eq!(out.get(0..4), original.get(24..28));
        assert_eq!(out.get(4..28), original.get(0..24));
        assert_eq!(out.len(), 32);
        // Move it back.
        ed.apply(&MutationOp::Relocate { range: Span::new(0, 4), to: 28 })?;
        assert_eq!(ed.materialize()?, original);
        Ok(())
    }

    #[test]
    fn extract_and_restore() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        let out = ed.apply(&MutationOp::Extract { range: Span::new(0, 4) })?;
        assert_eq!(out.extracted.as_deref(), Some(&[0x89, 0x50, 0x4E, 0x47][..]));
        assert_eq!(ed.log().len(), 1);
        ed.apply(&MutationOp::RawReplace { range: Span::new(0, 4), bytes: vec![0, 0, 0, 0] })?;
        ed.apply(&MutationOp::Restore)?;
        assert!(!ed.document().is_modified());
        ed.undo()?; // undo restore
        assert_eq!(ed.materialize()?.get(0..4), Some(&[0, 0, 0, 0][..]));
        ed.redo()?;
        assert!(!ed.document().is_modified());
        Ok(())
    }

    #[test]
    fn apply_many_atomic() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        let before = ed.materialize()?;
        let ops = vec![
            MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::U32(1) },
            MutationOp::SetField { target: "file/missing".into(), value: FieldValue::U8(0) },
        ];
        assert!(ed.apply_many(&ops).is_err());
        assert_eq!(ed.materialize()?, before);
        assert_eq!(ed.log().len(), 0);
        let ok = vec![
            MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::U32(1) },
            MutationOp::RawInsert { at: 0, bytes: vec![0xFF] },
        ];
        let outcomes = ed.apply_many(&ok)?;
        assert_eq!(outcomes.len(), 2);
        assert_eq!(ed.log().len(), 2);
        assert_eq!(ed.undo()?, 2); // one tx step
        assert_eq!(ed.materialize()?, before);
        Ok(())
    }

    #[test]
    fn mode_and_recalc_recorded() -> Result<(), MutationError> {
        let (mut ed, _, _, _) = fixture()?;
        ed.set_mode(ValidityMode::Preserve);
        ed.policies_mut().set("png.chunk_crc", crate::validation::RecalcPolicy::Preserve);
        ed.apply(&MutationOp::SetField { target: "file/hdr/width".into(), value: FieldValue::U32(9) })?;
        let op = ed.log().ops().first().ok_or(MutationError::NoTree)?;
        assert_eq!(op.mode, ValidityMode::Preserve);
        assert_eq!(op.recalc.get("png.chunk_crc"), Some(&crate::validation::RecalcPolicy::Preserve));
        assert_eq!(op.target.as_deref(), Some("file/hdr/width"));
        assert!(ed.tree_stale());
        Ok(())
    }
}
