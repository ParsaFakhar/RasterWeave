//! JPEG entropy-coded scan data access (F033; inventory J26–J28/J31; ITU-T
//! T.81 B.1.1.2/B.2, S08).
//!
//! Scan payloads stay **span-only** in the structure tree (`scan_data`
//! children carry no `Bytes` field — a scan can be megabytes), so every
//! operation here materializes the owning `entropy_coded_data` range on
//! demand and re-parses after a byte edit (D015), exactly like
//! `gif::decode::{read_lzw_stream,replace_lzw_stream}`.
//!
//! Layers:
//! 1. [`inspect_scan`] — total, linear classification of arbitrary bytes into
//!    `Data`/`Stuffed`/`Fill`/`Restart` items, the destuffed logical byte
//!    sequence, and the scan terminator (the first unstuffed `FFxx` that is
//!    neither fill nor a restart marker, or a dangling final `FF`).
//! 2. [`scan_refs`]/[`scan_overview`] — multi-scan mapping: root
//!    `entropy_coded_data` children in document order, each with its owning
//!    `sos` path, logical length, restart count and the DRI in force.
//! 3. Raw access — [`read_scan_raw`], [`replace_scan_raw`],
//!    [`truncate_scan`], [`extend_scan`]. `Preserve` mode validates the
//!    *resulting* scan bytes (non-empty, every `FF` followed by `00`/`FF`/
//!    `D0..=D7`, no dangling `FF`); `Structural`/`Raw` accept anything
//!    (controlled inconsistency, D021).
//! 4. Logical access — [`read_scan_data`], [`replace_scan_data`],
//!    [`set_scan_bits`]: the logical stream collapses `FF00` to one `FF` and
//!    drops fill/restart bytes. Replacement re-stuffs every `0xFF` and keeps
//!    the scan's existing restart markers at their logical positions; a
//!    marker that no longer fits is an error, never a silent drop.
//! 5. Restart manipulation — [`insert_restart`], [`delete_restart`],
//!    [`renumber_restarts`] add/remove/renumber `FFDn` pairs at logical data
//!    boundaries, never inside an `FF00` pair. DRI consistency is *reported*
//!    ([`scan_overview`] carries the interval and a marker-sequence check),
//!    never enforced: the expected marker count depends on MCU geometry that
//!    a scan span does not carry.

use rasterweave_core::ops::{Editor, MutationError, MutationOp, OpOutcome};
use rasterweave_core::tree::{FieldValue, Span, StructureTree};
use rasterweave_core::validation::ValidityMode;

use crate::jpeg::edit::resync_tree;

/// Errors from scan access. All are values; a failed op changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScanError {
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error("no structure tree is loaded; scan access needs a parse")]
    NoTree,
    #[error("scan index {index} out of range ({scans} entropy-coded scan(s))")]
    IndexOutOfRange { index: usize, scans: usize },
    #[error("unsupported scan edit: {0}")]
    Unsupported(String),
    #[error("scan bytes are not well formed: {0}")]
    NotWellFormed(String),
    #[error("scan data ({len} logical byte(s)) is shorter than restart marker #{ordinal} at logical offset {offset}")]
    RestartBeyondData { ordinal: usize, offset: u64, len: u64 },
    #[error("logical offset {offset} is out of range for {len} logical scan byte(s)")]
    OffsetOutOfRange { offset: u64, len: u64 },
    #[error("restart markers must be 0xD0..=0xD7, got 0x{value:02X}")]
    BadRestartMarker { value: u8 },
    #[error("restart marker #{ordinal} out of range ({markers} marker(s))")]
    RestartIndexOutOfRange { ordinal: usize, markers: usize },
}

// ---------------------------------------------------------------------------
// Stuffing-aware layout
// ---------------------------------------------------------------------------

/// What one physical run of scan bytes is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanItemKind {
    /// Plain entropy bytes (none of them `0xFF`).
    Data,
    /// An `FF00` stuffing pair: two physical bytes standing for one logical `0xFF`.
    Stuffed,
    /// A fill `FF` (T.81 B.1.1.2): dropped, produces no logical byte.
    Fill,
    /// An `FFD0`–`FFD7` restart marker: dropped from the logical data.
    Restart,
}

/// One classified run, with offsets relative to the inspected slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanItem {
    pub kind: ScanItemKind,
    pub start: u64,
    pub len: u64,
    /// Index of the first logical byte this item produces (`None`: produces none).
    pub logical_start: Option<u64>,
}

/// Total classification of a byte slice as entropy-coded scan data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanLayout {
    pub items: Vec<ScanItem>,
    /// Destuffed logical data (`FF00` -> `FF`; fill and restart bytes dropped).
    pub data: Vec<u8>,
    /// Restart marker bytes (`0xD0..=0xD7`) in order.
    pub restarts: Vec<u8>,
    /// Relative offset where the scan ends: the first unstuffed `FFxx` that is
    /// not fill or a restart marker, or a dangling final `FF`. `None` when the
    /// whole slice is well-formed scan data.
    pub terminator: Option<u64>,
}

impl ScanLayout {
    pub fn logical_len(&self) -> u64 {
        self.data.len() as u64
    }

    pub fn restart_count(&self) -> usize {
        self.restarts.len()
    }

    /// Physical span of the logical byte at `offset` (1 byte for `Data`,
    /// the whole 2-byte `FF00` pair for `Stuffed`), relative to the slice.
    pub fn physical_byte(&self, offset: u64) -> Option<Span> {
        for item in &self.items {
            let Some(logical_start) = item.logical_start else { continue };
            let produces = match item.kind {
                ScanItemKind::Data => item.len,
                ScanItemKind::Stuffed => 1,
                ScanItemKind::Fill | ScanItemKind::Restart => 0,
            };
            if offset >= logical_start && offset < logical_start + produces {
                return match item.kind {
                    ScanItemKind::Data => Some(Span::new(item.start + (offset - logical_start), 1)),
                    _ => Some(Span::new(item.start, item.len)),
                };
            }
        }
        None
    }

    /// Physical position of the logical boundary `offset` (0..=`logical_len`),
    /// i.e. the position after logical byte `offset - 1`. Restart markers can
    /// be inserted here without ever landing inside an `FF00` pair.
    pub fn insert_position(&self, offset: u64) -> Option<u64> {
        if offset > self.logical_len() {
            return None;
        }
        if offset == 0 {
            return Some(
                self.items
                    .iter()
                    .find(|i| i.logical_start.is_some())
                    .map(|i| i.start)
                    .unwrap_or(0),
            );
        }
        for item in &self.items {
            let Some(logical_start) = item.logical_start else { continue };
            let produces = match item.kind {
                ScanItemKind::Data => item.len,
                ScanItemKind::Stuffed => 1,
                ScanItemKind::Fill | ScanItemKind::Restart => 0,
            };
            if offset > logical_start && offset <= logical_start + produces {
                return Some(match item.kind {
                    ScanItemKind::Data => item.start + (offset - logical_start),
                    _ => item.start + item.len,
                });
            }
        }
        None
    }
}

fn push_data(layout: &mut ScanLayout, bytes: &[u8], start: u64) {
    if bytes.is_empty() {
        return;
    }
    let logical_start = layout.data.len() as u64;
    layout.data.extend_from_slice(bytes);
    layout.items.push(ScanItem {
        kind: ScanItemKind::Data,
        start,
        len: bytes.len() as u64,
        logical_start: Some(logical_start),
    });
}

/// Merge adjacent single-byte fill items into runs (the walk emits one item
/// per skipped `FF`, mirroring `parse::scan_extent`'s `at += 1`).
fn merge_fills(items: &mut Vec<ScanItem>) {
    let mut out: Vec<ScanItem> = Vec::with_capacity(items.len());
    for item in items.drain(..) {
        if item.kind == ScanItemKind::Fill {
            if let Some(last) = out.last_mut() {
                if last.kind == ScanItemKind::Fill && last.start + last.len == item.start {
                    last.len += item.len;
                    continue;
                }
            }
        }
        out.push(item);
    }
    *items = out;
}

/// Classify arbitrary bytes as scan data. Total: never panics, never indexes
/// out of bounds, and stops at the first terminator instead of guessing.
pub fn inspect_scan(bytes: &[u8]) -> ScanLayout {
    let mut layout = ScanLayout::default();
    let mut at = 0usize;
    let mut run = 0usize;
    let mut terminated = false;
    while at < bytes.len() {
        if bytes[at] != 0xFF {
            at += 1;
            continue;
        }
        if at > run {
            push_data(&mut layout, &bytes[run..at], run as u64);
        }
        let Some(&next) = bytes.get(at + 1) else {
            // Dangling final FF: not a legal stuffing pair or marker.
            layout.terminator = Some(at as u64);
            terminated = true;
            break;
        };
        match next {
            0x00 => {
                let logical_start = layout.data.len() as u64;
                layout.data.push(0xFF);
                layout.items.push(ScanItem {
                    kind: ScanItemKind::Stuffed,
                    start: at as u64,
                    len: 2,
                    logical_start: Some(logical_start),
                });
                at += 2;
            }
            0xFF => {
                layout.items.push(ScanItem {
                    kind: ScanItemKind::Fill,
                    start: at as u64,
                    len: 1,
                    logical_start: None,
                });
                at += 1;
            }
            0xD0..=0xD7 => {
                layout.restarts.push(next);
                layout.items.push(ScanItem {
                    kind: ScanItemKind::Restart,
                    start: at as u64,
                    len: 2,
                    logical_start: None,
                });
                at += 2;
            }
            _ => {
                layout.terminator = Some(at as u64);
                terminated = true;
                break;
            }
        }
        run = at;
    }
    if !terminated && run < bytes.len() {
        push_data(&mut layout, &bytes[run..], run as u64);
    }
    merge_fills(&mut layout.items);
    layout
}

// ---------------------------------------------------------------------------
// Scan lookup (multi-scan mapping)
// ---------------------------------------------------------------------------

/// One entropy-coded scan and its owning SOS, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRef {
    /// Zero-based position among the root `entropy_coded_data` children.
    pub index: usize,
    /// Stable path of the owning SOS (`None` when a scan is orphaned by a
    /// Structural-mode SOS deletion).
    pub sos: Option<String>,
    pub sos_span: Option<Span>,
    /// Span of the `entropy_coded_data` container (current coordinates).
    pub span: Span,
}

/// Per-scan summary used by the CLI/UI (counts, DRI, marker sequence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanOverview {
    pub index: usize,
    pub sos: Option<String>,
    pub span: Span,
    pub physical_len: u64,
    pub logical_len: u64,
    pub restarts: usize,
    /// Restart interval from the most recent DRI segment before this scan.
    pub restart_interval: Option<u16>,
    /// `true` when the markers run `D0, D1, …, D7, D0, …` from the first one.
    pub sequence_ok: bool,
}

fn root_children(tree: &StructureTree) -> Vec<rasterweave_core::tree::NodeId> {
    tree.node(tree.root()).map(|r| r.children.clone()).unwrap_or_default()
}

fn read_span(editor: &Editor, span: Span) -> Result<Vec<u8>, ScanError> {
    let end = span.checked_end().ok_or(MutationError::Overflow { what: "scan span end" })?;
    Ok(editor.read_range(span.start, end)?)
}

/// Map every scan in the document, in order.
pub fn scan_refs(editor: &Editor) -> Result<Vec<ScanRef>, ScanError> {
    let tree = editor.tree().ok_or(ScanError::NoTree)?;
    let mut out = Vec::new();
    let mut last_sos: Option<(String, Span)> = None;
    for id in root_children(tree) {
        let Some(node) = tree.node(id) else { continue };
        match node.label.as_str() {
            "sos" => last_sos = tree.node_path(id).map(|p| (p, node.span)),
            "entropy_coded_data" => out.push(ScanRef {
                index: out.len(),
                sos: last_sos.as_ref().map(|(p, _)| p.clone()),
                sos_span: last_sos.as_ref().map(|(_, s)| *s),
                span: node.span,
            }),
            _ => {}
        }
    }
    Ok(out)
}

/// One scan by index.
pub fn scan_ref(editor: &Editor, index: usize) -> Result<ScanRef, ScanError> {
    let refs = scan_refs(editor)?;
    refs.get(index).cloned().ok_or(ScanError::IndexOutOfRange { index, scans: refs.len() })
}

/// Every scan with its logical length, restart count and DRI in force.
pub fn scan_overview(editor: &Editor) -> Result<Vec<ScanOverview>, ScanError> {
    let tree = editor.tree().ok_or(ScanError::NoTree)?;
    let mut out = Vec::new();
    let mut last_sos: Option<String> = None;
    let mut dri: Option<u16> = None;
    for id in root_children(tree) {
        let Some(node) = tree.node(id) else { continue };
        match node.label.as_str() {
            "sos" => last_sos = tree.node_path(id),
            "dri" => {
                if let Some(field) = node.fields.iter().find(|f| f.name == "restart_interval") {
                    if let FieldValue::U16(v) = &field.value {
                        dri = Some(*v);
                    }
                }
            }
            "entropy_coded_data" => {
                let bytes = read_span(editor, node.span)?;
                let layout = inspect_scan(&bytes);
                let sequence_ok = layout
                    .restarts
                    .iter()
                    .enumerate()
                    .all(|(i, m)| *m == 0xD0 + (i as u8 % 8));
                out.push(ScanOverview {
                    index: out.len(),
                    sos: last_sos.clone(),
                    span: node.span,
                    physical_len: node.span.len,
                    logical_len: layout.logical_len(),
                    restarts: layout.restart_count(),
                    restart_interval: dri,
                    sequence_ok,
                });
            }
            _ => {}
        }
    }
    Ok(out)
}

/// A scan's physical bytes plus its stuffing-aware layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanView {
    pub scan: ScanRef,
    pub bytes: Vec<u8>,
    pub layout: ScanLayout,
}

/// Materialize one scan and classify it.
pub fn scan_view(editor: &Editor, index: usize) -> Result<ScanView, ScanError> {
    let scan = scan_ref(editor, index)?;
    let bytes = read_span(editor, scan.span)?;
    let layout = inspect_scan(&bytes);
    Ok(ScanView { scan, bytes, layout })
}

// ---------------------------------------------------------------------------
// Raw scan payload access
// ---------------------------------------------------------------------------

fn is_preserve(editor: &Editor) -> bool {
    editor.policies().mode == ValidityMode::Preserve
}

/// Check that `bytes` are well-formed entropy-coded scan data: non-empty, and
/// every `FF` is followed by `00` (stuffing), `FF` (fill), or `D0..=D7`
/// (restart); no dangling trailing `FF` and no marker that would end the scan.
pub fn validate_scan_bytes(bytes: &[u8]) -> Result<(), ScanError> {
    if bytes.is_empty() {
        return Err(ScanError::NotWellFormed(
            "empty scan data; a SOS needs at least one entropy-coded byte".into(),
        ));
    }
    let mut at = 0usize;
    while at < bytes.len() {
        if bytes[at] != 0xFF {
            at += 1;
            continue;
        }
        match bytes.get(at + 1) {
            None => {
                return Err(ScanError::NotWellFormed(format!(
                    "scan ends with a dangling 0xFF at offset {at}"
                )))
            }
            Some(0x00) => at += 2,
            Some(0xFF) => at += 1,
            Some(0xD0..=0xD7) => at += 2,
            Some(other) => {
                return Err(ScanError::NotWellFormed(format!(
                    "FF{other:02X} at offset {at} would terminate the scan"
                )))
            }
        }
    }
    Ok(())
}

/// The scan's physical bytes, exactly as stored (stuffing/fill/RST included).
pub fn read_scan_raw(editor: &Editor, index: usize) -> Result<Vec<u8>, ScanError> {
    Ok(scan_view(editor, index)?.bytes)
}

/// Replace a scan's physical bytes. `Preserve` mode rejects anything that is
/// not well-formed scan data; `Structural`/`Raw` keep the generic behavior
/// (controlled inconsistency, D021).
pub fn replace_scan_raw(editor: &mut Editor, index: usize, bytes: &[u8]) -> Result<OpOutcome, ScanError> {
    let scan = scan_ref(editor, index)?;
    if is_preserve(editor) {
        validate_scan_bytes(bytes)?;
    }
    let out = editor.apply(&MutationOp::RawReplace { range: scan.span, bytes: bytes.to_vec() })?;
    resync_tree(editor)?;
    Ok(out)
}

/// Shorten a scan to `new_len` physical bytes. The resulting prefix must be
/// well-formed in `Preserve` mode (truncating inside an `FF00` pair or right
/// after a `FF` is rejected — truncate at a byte boundary instead).
pub fn truncate_scan(editor: &mut Editor, index: usize, new_len: u64) -> Result<OpOutcome, ScanError> {
    let view = scan_view(editor, index)?;
    let cur = view.bytes.len() as u64;
    if new_len > cur {
        return Err(MutationError::InvalidLength {
            what: "scan truncate",
            requested: new_len,
            available: cur,
        }
        .into());
    }
    if is_preserve(editor) {
        let cut = usize::try_from(new_len).map_err(|_| MutationError::Overflow { what: "scan truncate" })?;
        validate_scan_bytes(&view.bytes[..cut])?;
    }
    let out = editor.apply(&MutationOp::Truncate { range: view.scan.span, new_len })?;
    resync_tree(editor)?;
    Ok(out)
}

/// Grow a scan to `new_len` physical bytes by repeating `pattern` at its end.
/// The resulting bytes must be well-formed in `Preserve` mode (a `0xFF`
/// pattern byte needs its stuffed `00`, so prefer [`extend_scan_data`]).
pub fn extend_scan(
    editor: &mut Editor,
    index: usize,
    new_len: u64,
    pattern: &[u8],
) -> Result<OpOutcome, ScanError> {
    if pattern.is_empty() {
        return Err(MutationError::EmptyBytes { what: "scan extend pattern" }.into());
    }
    let view = scan_view(editor, index)?;
    let cur = view.bytes.len() as u64;
    if new_len < cur {
        return Err(MutationError::InvalidLength {
            what: "scan extend",
            requested: new_len,
            available: cur,
        }
        .into());
    }
    if is_preserve(editor) {
        let need = usize::try_from(new_len - cur)
            .map_err(|_| MutationError::Overflow { what: "scan extend size" })?;
        let mut grown = Vec::new();
        grown
            .try_reserve(need.saturating_add(1))
            .map_err(|_| MutationError::Overflow { what: "scan extend allocation" })?;
        grown.extend_from_slice(&view.bytes);
        grown.extend(pattern.iter().copied().cycle().take(need));
        validate_scan_bytes(&grown)?;
    }
    let out = editor.apply(&MutationOp::Extend {
        range: view.scan.span,
        new_len,
        pattern: pattern.to_vec(),
    })?;
    resync_tree(editor)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// Logical (destuffed) scan data
// ---------------------------------------------------------------------------

fn stuff_into(out: &mut Vec<u8>, bytes: &[u8]) {
    out.reserve(bytes.len() + bytes.iter().filter(|&&b| b == 0xFF).count());
    for &b in bytes {
        out.push(b);
        if b == 0xFF {
            out.push(0x00);
        }
    }
}

/// Stuff a logical byte sequence: every `0xFF` gains its `00` escape.
pub fn stuff_scan_data(logical: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    stuff_into(&mut out, logical);
    out
}

/// The scan's logical (destuffed) entropy bytes.
pub fn read_scan_data(editor: &Editor, index: usize) -> Result<Vec<u8>, ScanError> {
    Ok(scan_view(editor, index)?.layout.data)
}

/// Split points for rebuilding a scan around its existing restart markers.
fn restart_slots(layout: &ScanLayout) -> Result<Vec<(u64, u8)>, ScanError> {
    let mut slots = Vec::new();
    let mut produced: u64 = 0;
    let mut ordinal = 0usize;
    for item in &layout.items {
        match item.kind {
            ScanItemKind::Data => produced += item.len,
            ScanItemKind::Stuffed => produced += 1,
            ScanItemKind::Restart => {
                let value = layout.restarts.get(ordinal).copied().unwrap_or(0xD0);
                slots.push((produced, value));
                ordinal += 1;
            }
            ScanItemKind::Fill => {}
        }
    }
    Ok(slots)
}

fn build_scan_bytes(layout: &ScanLayout, logical: &[u8]) -> Result<Vec<u8>, ScanError> {
    let len = logical.len() as u64;
    let mut out = Vec::new();
    let mut cursor = 0u64;
    for (ordinal, (at, marker)) in restart_slots(layout)?.into_iter().enumerate() {
        if at > len {
            return Err(ScanError::RestartBeyondData { ordinal, offset: at, len });
        }
        let a = at as usize;
        let c = cursor as usize;
        stuff_into(&mut out, &logical[c..a]);
        out.push(0xFF);
        out.push(marker);
        cursor = at;
    }
    stuff_into(&mut out, &logical[cursor as usize..]);
    Ok(out)
}

/// Replace a scan's logical data, re-stuffing every `FF` and keeping the
/// scan's restart markers at their logical positions. In `Preserve` mode the
/// data must be non-empty (an empty scan breaks SOS/scan adjacency) and every
/// existing marker must still fall inside the new data.
pub fn replace_scan_data(
    editor: &mut Editor,
    index: usize,
    logical: &[u8],
) -> Result<OpOutcome, ScanError> {
    let view = scan_view(editor, index)?;
    if is_preserve(editor) && logical.is_empty() {
        return Err(ScanError::NotWellFormed(
            "empty scan data would break SOS/scan adjacency".into(),
        ));
    }
    let physical = build_scan_bytes(&view.layout, logical)?;
    let out = editor.apply(&MutationOp::RawReplace { range: view.scan.span, bytes: physical })?;
    resync_tree(editor)?;
    Ok(out)
}

/// Read-modify-write `mask`/`value` bits of the logical scan byte at `offset`.
/// Stuffing transitions are handled in the same operation: a logical byte that
/// becomes `0xFF` gains its `00` escape, one that stops being `0xFF` loses it.
pub fn set_scan_bits(
    editor: &mut Editor,
    index: usize,
    offset: u64,
    mask: u8,
    value: u8,
) -> Result<OpOutcome, ScanError> {
    let view = scan_view(editor, index)?;
    let len = view.layout.logical_len();
    if offset >= len {
        return Err(ScanError::OffsetOutOfRange { offset, len });
    }
    let old = view.layout.data[offset as usize];
    let new = (old & !mask) | (value & mask);
    let rel = view.layout.physical_byte(offset).ok_or(ScanError::OffsetOutOfRange { offset, len })?;
    let base = view.scan.span.start;
    let start = base
        .checked_add(rel.start)
        .ok_or(MutationError::Overflow { what: "scan byte offset" })?;
    let op = if rel.len == 2 {
        if new == 0xFF {
            // Same value: the generic Bits op reports the no-op (seq 0).
            MutationOp::Bits { at: start, mask, value }
        } else {
            // The escape is no longer needed: drop it in the same write.
            MutationOp::RawReplace { range: Span::new(start, 2), bytes: vec![new] }
        }
    } else if new == 0xFF {
        // A logical 0xFF needs its stuffed 00 in the same operation.
        MutationOp::RawReplace { range: Span::new(start, 1), bytes: vec![0xFF, 0x00] }
    } else {
        MutationOp::Bits { at: start, mask, value }
    };
    let out = editor.apply(&op)?;
    resync_tree(editor)?;
    Ok(out)
}

/// Extend a scan with logical data: appended bytes are stuffed automatically.
/// Equivalent to [`replace_scan_data`] with the old data plus `logical`.
pub fn extend_scan_data(
    editor: &mut Editor,
    index: usize,
    logical: &[u8],
) -> Result<OpOutcome, ScanError> {
    let mut data = read_scan_data(editor, index)?;
    data.extend_from_slice(logical);
    replace_scan_data(editor, index, &data)
}

// ---------------------------------------------------------------------------
// Restart markers
// ---------------------------------------------------------------------------

fn nth_restart_span(layout: &ScanLayout, ordinal: usize) -> Option<Span> {
    layout
        .items
        .iter()
        .filter(|i| i.kind == ScanItemKind::Restart)
        .nth(ordinal)
        .map(|i| Span::new(i.start, i.len))
}

fn check_marker(marker: u8) -> Result<(), ScanError> {
    if (0xD0..=0xD7).contains(&marker) {
        Ok(())
    } else {
        Err(ScanError::BadRestartMarker { value: marker })
    }
}

/// Insert a restart marker at logical data boundary `at_logical`. The pair is
/// always placed between bytes, never inside an existing `FF00` pair.
pub fn insert_restart(
    editor: &mut Editor,
    index: usize,
    at_logical: u64,
    marker: u8,
) -> Result<OpOutcome, ScanError> {
    check_marker(marker)?;
    let view = scan_view(editor, index)?;
    let len = view.layout.logical_len();
    let rel = view
        .layout
        .insert_position(at_logical)
        .ok_or(ScanError::OffsetOutOfRange { offset: at_logical, len })?;
    let at = view
        .scan
        .span
        .start
        .checked_add(rel)
        .ok_or(MutationError::Overflow { what: "restart insert offset" })?;
    let out = editor.apply(&MutationOp::RawInsert { at, bytes: vec![0xFF, marker] })?;
    resync_tree(editor)?;
    Ok(out)
}

/// Delete one restart marker by ordinal among the scan's markers.
pub fn delete_restart(
    editor: &mut Editor,
    index: usize,
    ordinal: usize,
) -> Result<OpOutcome, ScanError> {
    let view = scan_view(editor, index)?;
    let markers = view.layout.restart_count();
    if ordinal >= markers {
        return Err(ScanError::RestartIndexOutOfRange { ordinal, markers });
    }
    let rel = nth_restart_span(&view.layout, ordinal)
        .ok_or(ScanError::RestartIndexOutOfRange { ordinal, markers })?;
    let start = view
        .scan
        .span
        .start
        .checked_add(rel.start)
        .ok_or(MutationError::Overflow { what: "restart delete offset" })?;
    let out = editor.apply(&MutationOp::RawDelete { range: Span::new(start, rel.len) })?;
    resync_tree(editor)?;
    Ok(out)
}

/// Renumber the scan's restart markers to run cyclically from `first`
/// (`0xD0..=0xD7`). Returns how many markers were rewritten.
pub fn renumber_restarts(
    editor: &mut Editor,
    index: usize,
    first: u8,
) -> Result<usize, ScanError> {
    check_marker(first)?;
    let view = scan_view(editor, index)?;
    let base = view.scan.span.start;
    let mut ops = Vec::new();
    for (i, item) in view
        .layout
        .items
        .iter()
        .filter(|i| i.kind == ScanItemKind::Restart)
        .enumerate()
    {
        let want = 0xD0 + ((first - 0xD0 + i as u8) % 8);
        if view.layout.restarts.get(i) != Some(&want) {
            let start = base
                .checked_add(item.start)
                .ok_or(MutationError::Overflow { what: "restart renumber offset" })?;
            ops.push(MutationOp::RawReplace {
                range: Span::new(start, 2),
                bytes: vec![0xFF, want],
            });
        }
    }
    if ops.is_empty() {
        return Ok(0);
    }
    let changed = ops.len();
    editor.apply_many(&ops)?;
    resync_tree(editor)?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jpeg::fixture::*;
    use crate::jpeg::parse::parse_jpeg;
    use rasterweave_core::adapter::ParseOutcome;
    use rasterweave_core::limits::Limits;
    use rasterweave_core::validation::Severity;
    use std::sync::Arc;

    fn editor_for(bytes: &[u8]) -> Editor {
        let parsed = parse_jpeg(bytes, &Limits::default());
        Editor::new(Arc::from(bytes.to_vec())).with_tree(parsed.tree)
    }

    fn editor_for_preserve(bytes: &[u8]) -> Editor {
        let mut ed = editor_for(bytes);
        ed.set_mode(ValidityMode::Preserve);
        ed
    }

    fn reparse(ed: &mut Editor) -> ParseOutcome {
        let bytes = ed.materialize().unwrap();
        let out = parse_jpeg(&bytes, &Limits::default());
        ed.set_tree(out.tree.clone());
        out
    }

    fn no_errors(out: &ParseOutcome) {
        assert!(
            !out.issues.iter().any(|i| i.severity == Severity::Error),
            "unexpected errors: {:?}",
            out.issues.iter().filter(|i| i.severity == Severity::Error).collect::<Vec<_>>()
        );
    }

    fn kinds(layout: &ScanLayout) -> Vec<ScanItemKind> {
        layout.items.iter().map(|i| i.kind).collect()
    }

    #[test]
    fn layout_classifies_stuffing_restarts_and_runs() {
        let layout = inspect_scan(&scan_bytes());
        assert_eq!(
            kinds(&layout),
            vec![
                ScanItemKind::Data,
                ScanItemKind::Stuffed,
                ScanItemKind::Data,
                ScanItemKind::Restart,
                ScanItemKind::Data,
                ScanItemKind::Stuffed,
                ScanItemKind::Data
            ]
        );
        let starts: Vec<Option<u64>> = layout.items.iter().map(|i| i.logical_start).collect();
        assert_eq!(starts, vec![Some(0), Some(1), Some(2), None, Some(3), Some(4), Some(5)]);
        assert_eq!(layout.data, vec![0x12, 0xFF, 0x34, 0x56, 0xFF, 0x78]);
        assert_eq!(layout.restarts, vec![0xD0]);
        assert_eq!(layout.terminator, None);
        assert_eq!(layout.logical_len(), 6);
        // Logical -> physical mapping.
        assert_eq!(layout.physical_byte(0), Some(Span::new(0, 1)));
        assert_eq!(layout.physical_byte(1), Some(Span::new(1, 2)));
        assert_eq!(layout.physical_byte(3), Some(Span::new(6, 1)));
        assert_eq!(layout.physical_byte(6), None);
        // Logical boundary -> physical insertion point (never inside FF00).
        assert_eq!(layout.insert_position(0), Some(0));
        assert_eq!(layout.insert_position(1), Some(1));
        assert_eq!(layout.insert_position(2), Some(3));
        assert_eq!(layout.insert_position(4), Some(7));
        assert_eq!(layout.insert_position(6), Some(10));
        assert_eq!(layout.insert_position(7), None);
    }

    #[test]
    fn layout_merges_fill_and_stops_at_terminator() {
        let bytes = [0x01, 0xFF, 0xFF, 0xFF, 0x00, 0x02, 0xFF, 0xD9, 0xEE];
        let layout = inspect_scan(&bytes);
        assert_eq!(layout.terminator, Some(6));
        assert_eq!(layout.data, vec![0x01, 0xFF, 0x02]);
        assert_eq!(
            kinds(&layout),
            vec![
                ScanItemKind::Data,
                ScanItemKind::Fill,
                ScanItemKind::Stuffed,
                ScanItemKind::Data
            ]
        );
        assert_eq!(layout.items[1], ScanItem { kind: ScanItemKind::Fill, start: 1, len: 2, logical_start: None });
        // A dangling final FF also terminates the scan.
        let dangling = inspect_scan(&[0x11, 0xFF]);
        assert_eq!(dangling.terminator, Some(1));
        assert_eq!(dangling.data, vec![0x11]);
        // An empty slice has nothing to classify.
        let empty = inspect_scan(&[]);
        assert_eq!(empty, ScanLayout::default());
    }

    #[test]
    fn multi_scan_mapping_and_overview() {
        let ed = editor_for(&jpeg_progressive());
        let refs = scan_refs(&ed).unwrap();
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[0].sos.as_deref(), Some("jpeg/sos[0]"));
        assert_eq!(refs[1].sos.as_deref(), Some("jpeg/sos[1]"));
        assert_eq!(refs[0].span.len, 5);
        assert_eq!(refs[1].span.len, 4);
        let overview = scan_overview(&ed).unwrap();
        assert_eq!(overview.len(), 2);
        assert_eq!(overview[0].physical_len, 5);
        assert_eq!(overview[0].logical_len, 4);
        assert_eq!(overview[1].physical_len, 4);
        assert_eq!(overview[1].logical_len, 2);
        assert_eq!(overview[0].restarts, 0);
        assert_eq!(overview[1].restarts, 1);
        // T.81 B.2.1: a scan's markers start at RST0. The synthetic progressive
        // fixture uses RST1, so the cycle is reported as wrong (not enforced).
        assert!(!overview[1].sequence_ok);
        assert_eq!(overview[0].restart_interval, None);
        // DRI is reported for the scans it precedes.
        let dri = scan_overview(&editor_for(&jpeg_restart_dnl())).unwrap();
        assert_eq!(dri.len(), 1);
        assert_eq!(dri[0].restart_interval, Some(4));
        assert_eq!(dri[0].restarts, 1);
        assert!(dri[0].sequence_ok);
    }

    #[test]
    fn raw_read_replace_and_preserve_validation() {
        let mut ed = editor_for_preserve(&jpeg_baseline());
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), scan_bytes());
        assert_eq!(read_scan_data(&ed, 0).unwrap(), vec![0x12, 0xFF, 0x34, 0x56, 0xFF, 0x78]);
        let view = scan_view(&ed, 0).unwrap();
        assert_eq!(view.bytes.len() as u64, view.scan.span.len);
        // Cut stuffing, dangling FF, marker terminator, empty: all rejected.
        for bad in [
            &[0x12, 0xFF][..],
            &[0x12, 0xFF, 0x00, 0xFF][..],
            &[0x12, 0xFF, 0xD9][..],
            &[][..],
        ] {
            let err = replace_scan_raw(&mut ed, 0, bad).unwrap_err();
            assert!(matches!(err, ScanError::NotWellFormed(_)), "{err:?}");
        }
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), scan_bytes());
        // Fill bytes are legal padding inside a scan.
        replace_scan_raw(&mut ed, 0, &[0xAA, 0xFF, 0xFF, 0x00]).unwrap();
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), vec![0xAA, 0xFF, 0xFF, 0x00]);
        assert_eq!(read_scan_data(&ed, 0).unwrap(), vec![0xAA, 0xFF]);
        no_errors(&reparse(&mut ed));
        // Raw mode accepts a marker terminator: controlled desync (D021).
        let mut raw = editor_for(&jpeg_baseline());
        replace_scan_raw(&mut raw, 0, &[0xFF, 0x12]).unwrap();
        let out = reparse(&mut raw);
        assert!(out.issues.iter().any(|i| i.severity == Severity::Error));
        assert!(scan_refs(&raw).unwrap().is_empty());
    }

    #[test]
    fn truncate_and_extend_validated() {
        let mut ed = editor_for_preserve(&jpeg_baseline());
        truncate_scan(&mut ed, 0, 3).unwrap();
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), vec![0x12, 0xFF, 0x00]);
        assert_eq!(read_scan_data(&ed, 0).unwrap(), vec![0x12, 0xFF]);
        no_errors(&reparse(&mut ed));
        extend_scan(&mut ed, 0, 6, &[0x99]).unwrap();
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), vec![0x12, 0xFF, 0x00, 0x99, 0x99, 0x99]);
        no_errors(&reparse(&mut ed));
        // A pattern ending in a dangling FF is refused in Preserve mode.
        let err = extend_scan(&mut ed, 0, 8, &[0xFF]).unwrap_err();
        assert!(matches!(err, ScanError::NotWellFormed(_)), "{err:?}");
        // Truncating inside the FF00 pair is refused too.
        let mut ed2 = editor_for_preserve(&jpeg_baseline());
        let err = truncate_scan(&mut ed2, 0, 2).unwrap_err();
        assert!(matches!(err, ScanError::NotWellFormed(_)), "{err:?}");
        // Raw mode accepts the same cut; the leftover FF reads as fill.
        let mut raw = editor_for(&jpeg_baseline());
        truncate_scan(&mut raw, 0, 2).unwrap();
        assert_eq!(read_scan_raw(&raw, 0).unwrap(), vec![0x12, 0xFF]);
        no_errors(&reparse(&mut raw));
        assert!(truncate_scan(&mut raw, 0, 99).is_err());
        let err = extend_scan(&mut raw, 0, 3, &[]).unwrap_err();
        assert!(matches!(err, ScanError::Mutation(MutationError::EmptyBytes { .. })), "{err:?}");
    }

    #[test]
    fn logical_replace_restuffs_and_keeps_restart_slots() {
        let mut ed = editor_for_preserve(&jpeg_baseline());
        // The marker sits at logical offset 3; 2 data bytes leave it outside.
        let err = replace_scan_data(&mut ed, 0, &[0xAA, 0xBB]).unwrap_err();
        assert_eq!(err, ScanError::RestartBeyondData { ordinal: 0, offset: 3, len: 2 });
        // A marker exactly at the new data end is legal (trailing restart).
        replace_scan_data(&mut ed, 0, &[0xAA, 0xFF, 0xBB]).unwrap();
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), vec![0xAA, 0xFF, 0x00, 0xBB, 0xFF, 0xD0]);
        no_errors(&reparse(&mut ed));
        replace_scan_data(&mut ed, 0, &[0xAA, 0xFF, 0xBB, 0xCC]).unwrap();
        assert_eq!(
            read_scan_raw(&ed, 0).unwrap(),
            vec![0xAA, 0xFF, 0x00, 0xBB, 0xFF, 0xD0, 0xCC]
        );
        assert_eq!(read_scan_data(&ed, 0).unwrap(), vec![0xAA, 0xFF, 0xBB, 0xCC]);
        no_errors(&reparse(&mut ed));
        // Growing keeps the marker at its logical position.
        replace_scan_data(&mut ed, 0, &[0xAA, 0xFF, 0xBB, 0xCC, 0xDD]).unwrap();
        assert_eq!(read_scan_data(&ed, 0).unwrap(), vec![0xAA, 0xFF, 0xBB, 0xCC, 0xDD]);
        assert_eq!(scan_view(&ed, 0).unwrap().layout.restarts, vec![0xD0]);
        no_errors(&reparse(&mut ed));
        // Preserve mode refuses empty data.
        let err = replace_scan_data(&mut ed, 0, &[]).unwrap_err();
        assert!(matches!(err, ScanError::NotWellFormed(_)), "{err:?}");
        // Raw mode lets a marker-free scan collapse away entirely.
        let mut raw = editor_for(&jpeg_progressive());
        replace_scan_data(&mut raw, 0, &[]).unwrap();
        assert_eq!(scan_refs(&raw).unwrap().len(), 1);
        assert_eq!(read_scan_data(&raw, 0).unwrap(), vec![0x44, 0x55]);
    }

    #[test]
    fn bit_edits_follow_stuffing_transitions() {
        let mut ed = editor_for_preserve(&jpeg_baseline());
        // 0x12 -> 0xFF must gain its 00 escape in the same write.
        set_scan_bits(&mut ed, 0, 0, 0xFF, 0xFF).unwrap();
        assert_eq!(&read_scan_raw(&ed, 0).unwrap()[..2], &[0xFF, 0x00]);
        assert_eq!(read_scan_data(&ed, 0).unwrap(), vec![0xFF, 0xFF, 0x34, 0x56, 0xFF, 0x78]);
        no_errors(&reparse(&mut ed));
        // A stuffed 0xFF that becomes 0xF5 loses the escape in the same write.
        set_scan_bits(&mut ed, 0, 1, 0x0F, 0x05).unwrap();
        let raw = read_scan_raw(&ed, 0).unwrap();
        assert_eq!(&raw[..4], &[0xFF, 0x00, 0xF5, 0x34]);
        assert_eq!(read_scan_data(&ed, 0).unwrap(), vec![0xFF, 0xF5, 0x34, 0x56, 0xFF, 0x78]);
        no_errors(&reparse(&mut ed));
        // Re-applying the same bits is a logged no-op.
        let log_len = ed.log().len();
        let before = ed.materialize().unwrap();
        let out = set_scan_bits(&mut ed, 0, 1, 0x0F, 0x05).unwrap();
        assert_eq!(out.seq, 0);
        assert_eq!(ed.log().len(), log_len);
        assert_eq!(ed.materialize().unwrap(), before);
        // Bounds are checked against the logical length.
        let err = set_scan_bits(&mut ed, 0, 6, 0xFF, 0x00).unwrap_err();
        assert_eq!(err, ScanError::OffsetOutOfRange { offset: 6, len: 6 });
    }

    #[test]
    fn restart_insert_delete_renumber() {
        let mut ed = editor_for_preserve(&jpeg_progressive());
        assert_eq!(scan_view(&ed, 1).unwrap().layout.restarts, vec![0xD1]);
        delete_restart(&mut ed, 1, 0).unwrap();
        assert_eq!(read_scan_raw(&ed, 1).unwrap(), vec![0x44, 0x55]);
        assert_eq!(scan_view(&ed, 1).unwrap().layout.restart_count(), 0);
        no_errors(&reparse(&mut ed));
        // Insert at a logical boundary, never inside an FF00 pair.
        insert_restart(&mut ed, 1, 1, 0xD7).unwrap();
        assert_eq!(read_scan_raw(&ed, 1).unwrap(), vec![0x44, 0xFF, 0xD7, 0x55]);
        no_errors(&reparse(&mut ed));
        assert_eq!(renumber_restarts(&mut ed, 1, 0xD5).unwrap(), 1);
        assert_eq!(read_scan_raw(&ed, 1).unwrap(), vec![0x44, 0xFF, 0xD5, 0x55]);
        // Boundary 2 on the baseline scan lands between the FF00 pair and 0x34.
        let mut ed2 = editor_for_preserve(&jpeg_baseline());
        insert_restart(&mut ed2, 0, 2, 0xD0).unwrap();
        assert_eq!(
            read_scan_raw(&ed2, 0).unwrap(),
            vec![0x12, 0xFF, 0x00, 0xFF, 0xD0, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0x00, 0x78]
        );
        no_errors(&reparse(&mut ed2));
        // Validation.
        let err = insert_restart(&mut ed2, 0, 0, 0x12).unwrap_err();
        assert_eq!(err, ScanError::BadRestartMarker { value: 0x12 });
        let err = insert_restart(&mut ed2, 0, 99, 0xD0).unwrap_err();
        assert_eq!(err, ScanError::OffsetOutOfRange { offset: 99, len: 6 });
        let err = delete_restart(&mut ed2, 0, 9).unwrap_err();
        assert_eq!(err, ScanError::RestartIndexOutOfRange { ordinal: 9, markers: 2 });
        let err = renumber_restarts(&mut ed2, 0, 0xDA).unwrap_err();
        assert_eq!(err, ScanError::BadRestartMarker { value: 0xDA });
    }

    #[test]
    fn restart_sequence_reported_not_enforced() {
        let mut ed = editor_for_preserve(&jpeg_baseline());
        // Two markers, both D0: well-formed bytes, wrong cycle -> reported.
        replace_scan_raw(&mut ed, 0, &[0x11, 0xFF, 0xD0, 0x22, 0xFF, 0xD0, 0x33]).unwrap();
        let overview = scan_overview(&ed).unwrap();
        assert_eq!(overview[0].restarts, 2);
        assert!(!overview[0].sequence_ok);
        // Renumbering to start at D0 fixes the cycle.
        assert_eq!(renumber_restarts(&mut ed, 0, 0xD0).unwrap(), 1);
        assert!(scan_overview(&ed).unwrap()[0].sequence_ok);
        no_errors(&reparse(&mut ed));
    }

    #[test]
    fn stuff_and_extend_data() {
        assert_eq!(stuff_scan_data(&[0x01, 0xFF, 0x02]), vec![0x01, 0xFF, 0x00, 0x02]);
        let mut ed = editor_for_preserve(&jpeg_baseline());
        extend_scan_data(&mut ed, 0, &[0xFF, 0x7F]).unwrap();
        assert_eq!(
            read_scan_data(&ed, 0).unwrap(),
            vec![0x12, 0xFF, 0x34, 0x56, 0xFF, 0x78, 0xFF, 0x7F]
        );
        // Appended 0xFF gains its escape; the restart kept its logical slot.
        assert_eq!(
            read_scan_raw(&ed, 0).unwrap(),
            vec![0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0x00, 0x78, 0xFF, 0x00, 0x7F]
        );
        no_errors(&reparse(&mut ed));
    }

    #[test]
    fn indexing_errors_and_undo() {
        let original = jpeg_baseline();
        let mut ed = editor_for_preserve(&original);
        let bare = Editor::new(Arc::<[u8]>::from(original.clone()));
        assert!(matches!(scan_refs(&bare), Err(ScanError::NoTree)));
        assert_eq!(scan_ref(&ed, 3).unwrap_err(), ScanError::IndexOutOfRange { index: 3, scans: 1 });
        replace_scan_raw(&mut ed, 0, &[0x01, 0x02]).unwrap();
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), vec![0x01, 0x02]);
        ed.undo().unwrap();
        assert_eq!(ed.materialize().unwrap(), original);
        no_errors(&reparse(&mut ed));
        assert_eq!(read_scan_raw(&ed, 0).unwrap(), scan_bytes());
        assert!(scan_view(&ed, 0).unwrap().layout.terminator.is_none());
    }
}
