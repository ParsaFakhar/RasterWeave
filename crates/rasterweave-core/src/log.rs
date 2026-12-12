//! Edit log, transactions, undo/redo (F005; TASK 3.4/3.8; ARCHITECTURE §5;
//! inventory C35/C36; D002).
//!
//! The ordered [`RecordedOp`] log is authoritative: every op stores its
//! target, the affected current-coordinate range, and the exact before/after
//! bytes. Undo/redo moves a cursor and applies LIFO inversions to the
//! document; replaying the log prefix from the original rebuilds the same
//! bytes (checked by tests and used by session replay, F009). Transactions
//! group ops atomically: begin/commit/rollback, and undo/redo steps over a
//! whole committed transaction.
//!
//! Unlimited ops per session (TASK 3.4); sequence numbers are monotonic for
//! the lifetime of the log even across redo-branch truncation and rollback.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::document::{DocError, Document};
use crate::tree::Span;
use crate::validation::{DepClass, RecalcPolicy, ValidityMode};

/// What the user did (metadata; byte inversion is uniform across kinds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpKind {
    Replace,
    Insert,
    Delete,
    Bits,
    SetField,
    InsertNode,
    DeleteNode,
    DuplicateNode,
    ReorderNode,
    Truncate,
    Extend,
    /// Read-only extraction: recorded for session intent, never changes bytes.
    Extract,
    Relocate,
    Restore,
}

/// One authoritative logged mutation with everything needed to invert,
/// replay, and serialize it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedOp {
    /// Monotonic sequence number (assigned by the log).
    pub seq: u64,
    pub kind: OpKind,
    /// Stable tree path of the structural target, when applicable.
    pub target: Option<String>,
    /// Current-coordinate range *after* application: `start` = edit start,
    /// `len` = length of `after` (for `Restore`: the original length).
    pub range: Span,
    /// Exact bytes that were there before (empty for pure inserts).
    pub before: Vec<u8>,
    /// Exact bytes written (empty for deletes; unused for `Restore`).
    pub after: Vec<u8>,
    /// Transaction id when recorded inside a transaction.
    pub tx: Option<u64>,
    pub mode: ValidityMode,
    /// Per-op recalc overrides applied at commit time (dependent class → policy).
    pub recalc: BTreeMap<DepClass, RecalcPolicy>,
    /// Seed when this op was produced by a seeded variation (F010).
    pub seed: Option<u64>,
}

impl RecordedOp {
    pub fn new(kind: OpKind, range: Span, before: Vec<u8>, after: Vec<u8>) -> Self {
        Self {
            seq: 0,
            kind,
            target: None,
            range,
            before,
            after,
            tx: None,
            mode: ValidityMode::Raw,
            recalc: BTreeMap::new(),
            seed: None,
        }
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    pub fn with_mode(mut self, mode: ValidityMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_recalc(mut self, class: impl Into<DepClass>, policy: RecalcPolicy) -> Self {
        self.recalc.insert(class.into(), policy);
        self
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }
}

/// Errors from log/transaction handling.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LogError {
    #[error("a transaction is already open")]
    TransactionAlreadyOpen,
    #[error("no transaction is open")]
    NoOpenTransaction,
    #[error("undo/redo is not allowed while a transaction is open")]
    TransactionOpen,
    #[error("arithmetic overflow while computing {what}")]
    Overflow { what: &'static str },
    #[error(transparent)]
    Doc(#[from] DocError),
}

#[derive(Debug, Clone)]
struct OpenTx {
    id: u64,
    start: usize,
}

/// The authoritative ordered op log with an undo/redo cursor.
#[derive(Debug, Clone, Default)]
pub struct EditLog {
    ops: Vec<RecordedOp>,
    cursor: usize,
    next_seq: u64,
    next_tx: u64,
    open_tx: Option<OpenTx>,
}

impl EditLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// All recorded ops (including undone ones beyond the cursor).
    pub fn ops(&self) -> &[RecordedOp] {
        &self.ops
    }

    /// The applied prefix — replaying exactly these ops reproduces the
    /// current document.
    pub fn applied(&self) -> &[RecordedOp] {
        match self.ops.get(..self.cursor) {
            Some(prefix) => prefix,
            None => &[],
        }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        self.open_tx.is_none() && self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.open_tx.is_none() && self.cursor < self.ops.len()
    }

    pub fn transaction_open(&self) -> bool {
        self.open_tx.is_some()
    }

    /// Append an op (assigning seq/tx). Truncates any redo branch, as a new
    /// edit invalidates the undone future.
    pub fn push(&mut self, mut op: RecordedOp) -> Result<u64, LogError> {
        self.ops.truncate(self.cursor);
        self.next_seq = self.next_seq.checked_add(1).ok_or(LogError::Overflow { what: "op sequence" })?;
        op.seq = self.next_seq;
        op.tx = self.open_tx.as_ref().map(|t| t.id);
        self.ops.push(op);
        self.cursor = self.ops.len();
        Ok(self.next_seq)
    }

    /// Begin an atomic transaction group. Nesting is rejected.
    pub fn begin(&mut self) -> Result<u64, LogError> {
        if self.open_tx.is_some() {
            return Err(LogError::TransactionAlreadyOpen);
        }
        self.next_tx = self.next_tx.checked_add(1).ok_or(LogError::Overflow { what: "transaction id" })?;
        let id = self.next_tx;
        self.open_tx = Some(OpenTx { id, start: self.cursor });
        Ok(id)
    }

    /// Commit the open transaction; its ops become one undo/redo step.
    pub fn commit(&mut self) -> Result<u64, LogError> {
        let tx = self.open_tx.take().ok_or(LogError::NoOpenTransaction)?;
        Ok(tx.id)
    }

    /// Roll back the open transaction: invert its ops on the document,
    /// remove them from the log, close the group.
    pub fn rollback(&mut self, doc: &mut Document) -> Result<usize, LogError> {
        let tx = self.open_tx.take().ok_or(LogError::NoOpenTransaction)?;
        let mut n = 0;
        while self.cursor > tx.start {
            let op = self.ops.get(self.cursor - 1).ok_or(LogError::Overflow { what: "rollback cursor" })?;
            apply_inverse(doc, op)?;
            self.cursor -= 1;
            n += 1;
        }
        self.ops.truncate(tx.start);
        Ok(n)
    }

    /// Undo one step: a single op, or a whole committed transaction.
    /// Returns the number of ops undone (0 when nothing to undo).
    pub fn undo(&mut self, doc: &mut Document) -> Result<usize, LogError> {
        if self.open_tx.is_some() {
            return Err(LogError::TransactionOpen);
        }
        if self.cursor == 0 {
            return Ok(0);
        }
        let group = self.group_start_back(self.cursor);
        let mut n = 0;
        while self.cursor > group {
            let op = self.ops.get(self.cursor - 1).ok_or(LogError::Overflow { what: "undo cursor" })?;
            apply_inverse(doc, op)?;
            self.cursor -= 1;
            n += 1;
        }
        if self.cursor == 0 && n > 0 {
            // Empty log prefix ⇒ the derived plan is the pristine original.
            // Content is already identical; this only canonicalizes pieces
            // (and origin mapping), never changes bytes.
            doc.restore_original();
        }
        Ok(n)
    }

    /// Redo one step (single op or whole transaction). Returns ops redone.
    pub fn redo(&mut self, doc: &mut Document) -> Result<usize, LogError> {
        if self.open_tx.is_some() {
            return Err(LogError::TransactionOpen);
        }
        if self.cursor >= self.ops.len() {
            return Ok(0);
        }
        let group_end = self.group_end_forward(self.cursor);
        let mut n = 0;
        while self.cursor < group_end {
            let op = self.ops.get(self.cursor).ok_or(LogError::Overflow { what: "redo cursor" })?;
            apply_forward(doc, op)?;
            self.cursor += 1;
            n += 1;
        }
        Ok(n)
    }

    /// The ops an undo would invert (empty while a transaction is open).
    pub fn undo_group(&self) -> &[RecordedOp] {
        if self.open_tx.is_some() || self.cursor == 0 {
            return &[];
        }
        let start = self.group_start_back(self.cursor);
        self.ops.get(start..self.cursor).unwrap_or(&[])
    }

    /// The ops a redo would re-apply (empty while a transaction is open).
    pub fn redo_group(&self) -> &[RecordedOp] {
        if self.open_tx.is_some() || self.cursor >= self.ops.len() {
            return &[];
        }
        let end = self.group_end_forward(self.cursor);
        self.ops.get(self.cursor..end).unwrap_or(&[])
    }

    /// Ops recorded inside the currently open transaction.
    pub fn pending_tx_ops(&self) -> &[RecordedOp] {
        match &self.open_tx {
            Some(tx) => self.ops.get(tx.start..self.cursor).unwrap_or(&[]),
            None => &[],
        }
    }

    /// Index where the transaction group ending at `end` starts.
    fn group_start_back(&self, end: usize) -> usize {
        let tx = match self.ops.get(end - 1).and_then(|op| op.tx) {
            Some(id) => id,
            None => return end - 1,
        };
        let mut start = end - 1;
        while start > 0 {
            match self.ops.get(start - 1).and_then(|op| op.tx) {
                Some(id) if id == tx => start -= 1,
                _ => break,
            }
        }
        start
    }

    /// Exclusive end of the transaction group starting at `start`.
    fn group_end_forward(&self, start: usize) -> usize {
        let tx = match self.ops.get(start).and_then(|op| op.tx) {
            Some(id) => id,
            None => return start + 1,
        };
        let mut end = start + 1;
        while end < self.ops.len() {
            match self.ops.get(end).and_then(|op| op.tx) {
                Some(id) if id == tx => end += 1,
                _ => break,
            }
        }
        end
    }

    /// Record a restore-to-original as a regular invertible op.
    pub fn restore_original(&mut self, doc: &mut Document) -> Result<u64, LogError> {
        let before = doc.materialize()?;
        doc.restore_original();
        let range = Span::new(0, doc.original_len());
        self.push(RecordedOp::new(OpKind::Restore, range, before, Vec::new()))
    }
}

/// Invert one recorded op on the document (LIFO order required).
fn apply_inverse(doc: &mut Document, op: &RecordedOp) -> Result<(), LogError> {
    match op.kind {
        OpKind::Extract => Ok(()),
        OpKind::Restore => {
            doc.replace(0, doc.len(), &op.before)?;
            Ok(())
        }
        _ => {
            let end = op
                .range
                .start
                .checked_add(op.range.len)
                .ok_or(LogError::Overflow { what: "inverse range end" })?;
            doc.replace(op.range.start, end, &op.before)?;
            Ok(())
        }
    }
}

/// Re-apply one recorded op (used by redo and full replay).
fn apply_forward(doc: &mut Document, op: &RecordedOp) -> Result<(), LogError> {
    match op.kind {
        OpKind::Extract => Ok(()),
        OpKind::Restore => {
            doc.restore_original();
            Ok(())
        }
        _ => {
            let before_len = op.before.len() as u64;
            let end = op
                .range
                .start
                .checked_add(before_len)
                .ok_or(LogError::Overflow { what: "forward range end" })?;
            doc.replace(op.range.start, end, &op.after)?;
            Ok(())
        }
    }
}

/// Rebuild a document by replaying a log prefix from the original bytes.
/// This is the session-replay path (F009) and the equivalence oracle for
/// incremental undo/redo.
pub fn rebuild_from_log(original: Arc<[u8]>, ops: &[RecordedOp]) -> Result<Document, LogError> {
    let mut doc = Document::new(original);
    for op in ops {
        apply_forward(&mut doc, op)?;
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply a byte replacement and record it (mini Editor; F006 generalizes).
    fn do_replace(
        doc: &mut Document,
        log: &mut EditLog,
        start: u64,
        end: u64,
        bytes: &[u8],
        kind: OpKind,
    ) -> Result<u64, LogError> {
        let before = doc.read_range(start, end)?;
        doc.replace(start, end, bytes)?;
        let range = Span::new(start, bytes.len() as u64);
        log.push(RecordedOp::new(kind, range, before, bytes.to_vec()))
    }

    #[test]
    fn replace_undo_redo() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"hello world".to_vec());
        let mut log = EditLog::new();
        do_replace(&mut doc, &mut log, 6, 11, b"there", OpKind::Replace)?;
        assert_eq!(doc.materialize()?, b"hello there".to_vec());
        assert_eq!(log.undo(&mut doc)?, 1);
        assert_eq!(doc.materialize()?, b"hello world".to_vec());
        assert!(!doc.is_modified());
        assert_eq!(log.redo(&mut doc)?, 1);
        assert_eq!(doc.materialize()?, b"hello there".to_vec());
        assert_eq!(log.undo(&mut doc)?, 1);
        assert_eq!(log.undo(&mut doc)?, 0); // nothing left
        Ok(())
    }

    #[test]
    fn insert_delete_undo_redo() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"abcdef".to_vec());
        let mut log = EditLog::new();
        do_replace(&mut doc, &mut log, 3, 3, b"XYZ", OpKind::Insert)?; // abcXYZdef
        do_replace(&mut doc, &mut log, 0, 2, b"", OpKind::Delete)?; // cXYZdef
        assert_eq!(doc.materialize()?, b"cXYZdef".to_vec());
        log.undo(&mut doc)?;
        assert_eq!(doc.materialize()?, b"abcXYZdef".to_vec());
        log.undo(&mut doc)?;
        assert_eq!(doc.materialize()?, b"abcdef".to_vec());
        log.redo(&mut doc)?;
        log.redo(&mut doc)?;
        assert_eq!(doc.materialize()?, b"cXYZdef".to_vec());
        assert_eq!(log.redo(&mut doc)?, 0);
        Ok(())
    }

    #[test]
    fn new_edit_truncates_redo_branch() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"abc".to_vec());
        let mut log = EditLog::new();
        let s1 = do_replace(&mut doc, &mut log, 0, 1, b"X", OpKind::Replace)?;
        let _s2 = do_replace(&mut doc, &mut log, 1, 2, b"Y", OpKind::Replace)?;
        log.undo(&mut doc)?; // undo Y
        let s3 = do_replace(&mut doc, &mut log, 2, 3, b"Z", OpKind::Replace)?;
        assert!(!log.can_redo());
        assert_eq!(log.len(), 2);
        assert!(s3 > s1); // seq monotonic despite truncation
        assert_eq!(doc.materialize()?, b"XbZ".to_vec());
        Ok(())
    }

    #[test]
    fn transaction_atomic_undo() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"0123456789".to_vec());
        let mut log = EditLog::new();
        let tx = log.begin()?;
        do_replace(&mut doc, &mut log, 0, 2, b"aa", OpKind::Replace)?;
        do_replace(&mut doc, &mut log, 5, 5, b"bb", OpKind::Insert)?;
        do_replace(&mut doc, &mut log, 9, 12, b"", OpKind::Delete)?;
        assert_eq!(log.commit()?, tx);
        let modified = doc.materialize()?;
        assert_eq!(log.undo(&mut doc)?, 3); // whole tx in one step
        assert_eq!(doc.materialize()?, b"0123456789".to_vec());
        assert_eq!(log.redo(&mut doc)?, 3);
        assert_eq!(doc.materialize()?, modified);
        Ok(())
    }

    #[test]
    fn transaction_rollback() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"abcdef".to_vec());
        let mut log = EditLog::new();
        do_replace(&mut doc, &mut log, 0, 1, b"X", OpKind::Replace)?;
        log.begin()?;
        do_replace(&mut doc, &mut log, 1, 2, b"Y", OpKind::Replace)?;
        do_replace(&mut doc, &mut log, 2, 3, b"Z", OpKind::Replace)?;
        assert_eq!(log.rollback(&mut doc)?, 2);
        assert_eq!(doc.materialize()?, b"Xbcdef".to_vec());
        assert_eq!(log.len(), 1);
        assert!(!log.transaction_open());
        // Log stays usable afterwards.
        do_replace(&mut doc, &mut log, 3, 4, b"W", OpKind::Replace)?;
        assert_eq!(doc.materialize()?, b"XbcWef".to_vec());
        Ok(())
    }

    #[test]
    fn transaction_errors() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"abc".to_vec());
        let mut log = EditLog::new();
        assert_eq!(log.commit(), Err(LogError::NoOpenTransaction));
        assert_eq!(log.rollback(&mut doc), Err(LogError::NoOpenTransaction));
        log.begin()?;
        assert_eq!(log.begin(), Err(LogError::TransactionAlreadyOpen));
        do_replace(&mut doc, &mut log, 0, 1, b"X", OpKind::Replace)?;
        assert_eq!(log.undo(&mut doc), Err(LogError::TransactionOpen));
        assert_eq!(log.redo(&mut doc), Err(LogError::TransactionOpen));
        log.commit()?;
        assert!(log.can_undo());
        Ok(())
    }

    #[test]
    fn restore_is_invertible_op() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"original".to_vec());
        let mut log = EditLog::new();
        do_replace(&mut doc, &mut log, 0, 8, b"mutated!", OpKind::Replace)?;
        log.restore_original(&mut doc)?;
        assert_eq!(doc.materialize()?, b"original".to_vec());
        log.undo(&mut doc)?;
        assert_eq!(doc.materialize()?, b"mutated!".to_vec());
        log.redo(&mut doc)?;
        assert_eq!(doc.materialize()?, b"original".to_vec());
        log.undo(&mut doc)?;
        log.undo(&mut doc)?;
        assert!(!doc.is_modified());
        Ok(())
    }

    #[test]
    fn extract_is_noop_but_cursor_moves() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"abc".to_vec());
        let mut log = EditLog::new();
        let extracted = doc.read_range(0, 2)?;
        log.push(RecordedOp::new(OpKind::Extract, Span::new(0, 0), Vec::new(), extracted))?;
        assert_eq!(doc.materialize()?, b"abc".to_vec());
        log.undo(&mut doc)?;
        assert_eq!(doc.materialize()?, b"abc".to_vec());
        log.redo(&mut doc)?;
        assert_eq!(doc.materialize()?, b"abc".to_vec());
        Ok(())
    }

    /// Deterministic LCG (test-only; product seeding uses ChaCha8, D011).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }
    }

    #[test]
    fn undo_redo_matches_prefix_rebuild() -> Result<(), LogError> {
        let original: Vec<u8> = (0..128u32).map(|i| (i % 251) as u8).collect();
        let mut doc = Document::from_vec(original.clone());
        let mut log = EditLog::new();
        let mut rng = Lcg(0x1234_5678_9abc);
        for step in 0..400u32 {
            let action = rng.next() % 5;
            match action {
                0 | 1 | 2 => {
                    let len = doc.len();
                    let a = if len == 0 { 0 } else { rng.next() % (len + 1) };
                    let b = if len == 0 { 0 } else { a + rng.next() % (len + 1 - a) };
                    let n = (rng.next() % 6) as usize;
                    let bytes: Vec<u8> = (0..n).map(|_| (rng.next() % 256) as u8).collect();
                    let kind = match action {
                        0 => OpKind::Insert,
                        1 => OpKind::Delete,
                        _ => OpKind::Replace,
                    };
                    let (a, b) = if kind == OpKind::Insert { (a, a) } else { (a, b) };
                    let bytes = if kind == OpKind::Delete { Vec::new() } else { bytes };
                    do_replace(&mut doc, &mut log, a, b, &bytes, kind)?;
                }
                3 => {
                    log.undo(&mut doc)?;
                }
                _ => {
                    log.redo(&mut doc)?;
                }
            }
            if step % 13 == 0 {
                let rebuilt = rebuild_from_log(doc.original_arc(), log.applied())?;
                assert_eq!(doc.materialize()?, rebuilt.materialize()?, "rebuild mismatch at step {step}");
                assert_eq!(doc.len(), rebuilt.len());
            }
        }
        let rebuilt = rebuild_from_log(doc.original_arc(), log.applied())?;
        assert_eq!(doc.materialize()?, rebuilt.materialize()?);
        Ok(())
    }

    #[test]
    fn mixed_tx_and_plain_groups() -> Result<(), LogError> {
        let mut doc = Document::from_vec(b"abcdef".to_vec());
        let mut log = EditLog::new();
        do_replace(&mut doc, &mut log, 0, 1, b"X", OpKind::Replace)?; // plain
        log.begin()?;
        do_replace(&mut doc, &mut log, 1, 2, b"Y", OpKind::Replace)?;
        do_replace(&mut doc, &mut log, 2, 3, b"Z", OpKind::Replace)?;
        log.commit()?;
        do_replace(&mut doc, &mut log, 5, 6, b"W", OpKind::Replace)?; // plain
        assert_eq!(doc.materialize()?, b"XYZdeW".to_vec());
        assert_eq!(log.undo(&mut doc)?, 1); // W
        assert_eq!(doc.materialize()?, b"XYZdef".to_vec());
        assert_eq!(log.undo(&mut doc)?, 2); // tx Y+Z
        assert_eq!(doc.materialize()?, b"Xbcdef".to_vec());
        assert_eq!(log.undo(&mut doc)?, 1); // X
        assert_eq!(doc.materialize()?, b"abcdef".to_vec());
        assert_eq!(log.redo(&mut doc)?, 1);
        assert_eq!(log.redo(&mut doc)?, 2);
        assert_eq!(log.redo(&mut doc)?, 1);
        assert_eq!(doc.materialize()?, b"XYZdeW".to_vec());
        Ok(())
    }
}
