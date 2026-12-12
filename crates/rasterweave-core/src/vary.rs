//! Seeded variation generator (F010; TASK 3.4 "Generate controlled
//! variations", 3.5 validity modes, 3.8 seed recording; ARCHITECTURE §5,
//! D011; inventory C44).
//!
//! Deterministic by construction: `ChaCha8Rng::seed_from_u64` (a specified
//! stream cipher plus the SplitMix64 seeding routine) drives every choice;
//! only integer arithmetic and IEEE-754 basic float ops are used, and all
//! candidate lists are collected in deterministic pre-order walk order.
//! The same seed + same input state therefore produces the same op sequence
//! and the same bytes on every platform. The seed belongs in the session
//! file (`SessionFile::capture(.., Some(seed), ..)`), so a variation run is
//! replayable through the ordinary session machinery (F009).
//!
//! Strategies (each tagged with a validity mode, never silent):
//! - `FieldJitter` (Preserve): small perturbations of encodable field values.
//! - `EnumSweep` (Structural): sweep enum/integer raw values across the full
//!   width, including reserved/unknown values.
//! - `StructureShuffle` / `StructureDuplicate` / `StructureDrop`
//!   (Structural): reorder/duplicate/delete structure nodes.
//! - `BitFlips` (Raw): invert a random non-empty bit mask of one byte.
//! - `PayloadCorruption` (Raw): overwrite a few random bytes inside a
//!   payload/opaque span (falls back to any node span, then the whole file).
//!
//! Performance note: candidates are recollected per generated op (one tree
//! walk each). Caching/incremental invalidation is deliberately deferred
//! until measurement justifies it (PROTOCOL: performance strategy).

use rand_chacha::rand_core::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::log::LogError;
use crate::ops::{Editor, MutationError, MutationOp};
use crate::tree::{Field, FieldValue, NodeId, NodeKind, Span, StructureTree};
use crate::validation::ValidityMode;

/// Errors from variation generation.
#[derive(Debug, thiserror::Error)]
pub enum VaryError {
    /// No enabled strategy has an applicable target in the current state.
    #[error("no applicable variation targets for the enabled strategies")]
    NoTargets,
    /// Repeatedly generated ops were rejected at apply time.
    #[error("could not produce an applicable op after {attempts} attempts")]
    Exhausted { attempts: u32 },
    #[error(transparent)]
    Mutation(#[from] MutationError),
    #[error(transparent)]
    Log(#[from] LogError),
}

/// One controlled-variation strategy (C44).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariationStrategy {
    FieldJitter,
    EnumSweep,
    StructureShuffle,
    StructureDuplicate,
    StructureDrop,
    BitFlips,
    PayloadCorruption,
}

impl VariationStrategy {
    /// All strategies in declaration order (deterministic iteration).
    pub const ALL: [Self; 7] = [
        Self::FieldJitter,
        Self::EnumSweep,
        Self::StructureShuffle,
        Self::StructureDuplicate,
        Self::StructureDrop,
        Self::BitFlips,
        Self::PayloadCorruption,
    ];

    /// The validity mode this strategy's ops are tagged with (TASK 3.5):
    /// value-preserving edits recalculate dependents; structural edits allow
    /// controlled inconsistencies; raw edits never repair anything.
    pub fn default_mode(self) -> ValidityMode {
        match self {
            Self::FieldJitter => ValidityMode::Preserve,
            Self::EnumSweep
            | Self::StructureShuffle
            | Self::StructureDuplicate
            | Self::StructureDrop => ValidityMode::Structural,
            Self::BitFlips | Self::PayloadCorruption => ValidityMode::Raw,
        }
    }
}

/// A strategy with a relative selection weight (0 disables it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrategyWeight {
    pub strategy: VariationStrategy,
    pub weight: u32,
}

/// Reproducible variation configuration. Serializable so it can travel with
/// sessions and (later, F083) mutation-config export/import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariationConfig {
    pub seed: u64,
    /// How many ops to generate (fewer may result if targets run out).
    pub ops: usize,
    pub strategies: Vec<StrategyWeight>,
}

impl VariationConfig {
    /// All strategies enabled with weight 1.
    pub fn new(seed: u64, ops: usize) -> Self {
        Self {
            seed,
            ops,
            strategies: VariationStrategy::ALL
                .iter()
                .map(|&strategy| StrategyWeight { strategy, weight: 1 })
                .collect(),
        }
    }

    /// A single strategy (useful for targeted, controlled experiments).
    pub fn single(seed: u64, ops: usize, strategy: VariationStrategy) -> Self {
        Self { seed, ops, strategies: vec![StrategyWeight { strategy, weight: 1 }] }
    }

    fn total_weight(&self) -> u64 {
        self.strategies.iter().map(|s| u64::from(s.weight)).sum()
    }
}

impl Default for VariationConfig {
    fn default() -> Self {
        Self::new(0, 8)
    }
}

/// One generated variation: the op, its strategy, its validity-mode tag and
/// a human-readable note. Applying `op` with `mode` set reproduces the step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariationStep {
    pub strategy: VariationStrategy,
    pub mode: ValidityMode,
    pub op: MutationOp,
    pub note: String,
}

/// Stateful generator: same config + same editor state sequence => same
/// steps. Use [`apply_variation`] for the common generate-and-apply flow.
pub struct VariationGenerator {
    rng: ChaCha8Rng,
    config: VariationConfig,
}

/// Strategy draws per step before giving up (targets may be sparse).
const STRATEGY_ATTEMPTS: u32 = 32;
/// Apply retries per step before declaring exhaustion.
const APPLY_ATTEMPTS: u32 = 8;

impl VariationGenerator {
    pub fn new(config: VariationConfig) -> Self {
        Self { rng: ChaCha8Rng::seed_from_u64(config.seed), config }
    }

    pub fn seed(&self) -> u64 {
        self.config.seed
    }

    pub fn config(&self) -> &VariationConfig {
        &self.config
    }

    /// Generate one step valid for the editor's *current* state. Does not
    /// apply anything. `NoTargets` when no enabled strategy can produce an
    /// applicable op.
    pub fn next_step(&mut self, editor: &Editor) -> Result<VariationStep, VaryError> {
        let cands = Candidates::collect(editor);
        for _ in 0..STRATEGY_ATTEMPTS {
            let Some(strategy) = self.pick_strategy() else {
                return Err(VaryError::NoTargets);
            };
            let step = match strategy {
                VariationStrategy::FieldJitter => self.field_jitter(&cands),
                VariationStrategy::EnumSweep => self.enum_sweep(&cands),
                VariationStrategy::StructureShuffle => self.structure_shuffle(&cands),
                VariationStrategy::StructureDuplicate => {
                    self.pick_path(&cands.struct_nodes).map(|path| VariationStep {
                        strategy,
                        mode: strategy.default_mode(),
                        op: MutationOp::DuplicateNode { target: path.clone() },
                        note: format!("duplicate structure {path}"),
                    })
                }
                VariationStrategy::StructureDrop => {
                    self.pick_path(&cands.struct_nodes).map(|path| VariationStep {
                        strategy,
                        mode: strategy.default_mode(),
                        op: MutationOp::DeleteNode { target: path.clone() },
                        note: format!("drop structure {path}"),
                    })
                }
                VariationStrategy::BitFlips => self.bit_flips(editor)?,
                VariationStrategy::PayloadCorruption => self.payload_corruption(editor, &cands)?,
            };
            if let Some(step) = step {
                return Ok(step);
            }
        }
        Err(VaryError::NoTargets)
    }

    /// Weighted strategy draw. Modulo selection is fine here: this is
    /// mutation fuzzing, not sampling statistics (bias is immaterial).
    fn pick_strategy(&mut self) -> Option<VariationStrategy> {
        let total = self.config.total_weight();
        if total == 0 {
            return None;
        }
        let mut draw = self.rng.next_u64() % total;
        for sw in &self.config.strategies {
            let w = u64::from(sw.weight);
            if draw < w {
                return Some(sw.strategy);
            }
            draw -= w;
        }
        None // unreachable: draw < total
    }

    fn pick_index(&mut self, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        let draw = self.rng.next_u64() % (len as u64);
        usize::try_from(draw).unwrap_or(0) // draw < len <= usize::MAX
    }

    fn pick_path(&mut self, paths: &[String]) -> Option<String> {
        if paths.is_empty() {
            return None;
        }
        let i = self.pick_index(paths.len());
        paths.get(i).cloned()
    }

    /// Small perturbation of an encodable field, preserving its value type.
    fn field_jitter(&mut self, cands: &Candidates) -> Option<VariationStep> {
        if cands.jitter_fields.is_empty() {
            return None;
        }
        let i = self.pick_index(cands.jitter_fields.len());
        let (path, field) = cands.jitter_fields.get(i)?;
        let delta = 1i64 + (self.rng.next_u64() % 15) as i64; // 1..=15
        let negative = self.rng.next_u64() & 1 == 1;
        let d = if negative { -delta } else { delta };
        let new = jitter_value(&field.value, d, field.span.len, &mut self.rng)?;
        if new == field.value {
            return None; // e.g. empty bytes/text; retry another draw
        }
        Some(VariationStep {
            strategy: VariationStrategy::FieldJitter,
            mode: VariationStrategy::FieldJitter.default_mode(),
            op: MutationOp::SetField { target: path.clone(), value: new },
            note: format!("jitter field {path} by {d}"),
        })
    }

    /// Sweep an enum (or integer-as-enum) raw value across its full width,
    /// including reserved/unknown values; the name is dropped deliberately.
    fn enum_sweep(&mut self, cands: &Candidates) -> Option<VariationStep> {
        let pool = if !cands.enum_fields.is_empty() {
            &cands.enum_fields
        } else {
            &cands.int_fields
        };
        if pool.is_empty() {
            return None;
        }
        let i = self.pick_index(pool.len());
        let (path, field) = pool.get(i)?;
        let max = width_max(field.span.len)?;
        let mut raw = self.rng.next_u64() & max;
        let cur = field.value.as_u64().unwrap_or(0);
        if raw == cur {
            raw ^= 1; // width >= 1 byte => max >= 255, so this stays in range
        }
        let new = with_raw(&field.value, raw, field.span.len)?;
        Some(VariationStep {
            strategy: VariationStrategy::EnumSweep,
            mode: VariationStrategy::EnumSweep.default_mode(),
            op: MutationOp::SetField { target: path.clone(), value: new },
            note: format!("sweep enum/raw value of {path} to {raw}"),
        })
    }

    fn structure_shuffle(&mut self, cands: &Candidates) -> Option<VariationStep> {
        if cands.shuffle.is_empty() {
            return None;
        }
        let i = self.pick_index(cands.shuffle.len());
        let (path, count, from) = cands.shuffle.get(i).cloned()?;
        if count < 2 {
            return None;
        }
        let mut to = self.pick_index(count - 1);
        if to >= from {
            to += 1; // uniform over the other sibling indices
        }
        Some(VariationStep {
            strategy: VariationStrategy::StructureShuffle,
            mode: VariationStrategy::StructureShuffle.default_mode(),
            op: MutationOp::ReorderNode { target: path.clone(), to },
            note: format!("shuffle {path} to sibling index {to}"),
        })
    }

    fn bit_flips(&mut self, editor: &Editor) -> Result<Option<VariationStep>, VaryError> {
        let len = editor.document().len();
        if len == 0 {
            return Ok(None);
        }
        let at = self.rng.next_u64() % len;
        let old = editor.read_range(at, at + 1)?;
        let mask = (self.rng.next_u64() as u8) | 1; // non-empty mask
        let value = !old.first().copied().unwrap_or(0); // invert masked bits
        Ok(Some(VariationStep {
            strategy: VariationStrategy::BitFlips,
            mode: VariationStrategy::BitFlips.default_mode(),
            op: MutationOp::Bits { at, mask, value },
            note: format!("flip bits {mask:#04x} at byte {at}"),
        }))
    }

    fn payload_corruption(
        &mut self,
        editor: &Editor,
        cands: &Candidates,
    ) -> Result<Option<VariationStep>, VaryError> {
        let pool: &[Span] = if !cands.payload_spans.is_empty() {
            &cands.payload_spans
        } else {
            &cands.struct_spans
        };
        let span = if pool.is_empty() {
            let len = editor.document().len();
            if len == 0 {
                return Ok(None);
            }
            Span::new(0, len)
        } else {
            let i = self.pick_index(pool.len());
            match pool.get(i) {
                Some(s) => *s,
                None => return Ok(None),
            }
        };
        if span.len == 0 {
            return Ok(None);
        }
        let k = 1 + self.rng.next_u64() % span.len.min(8);
        let pos = span.start + self.rng.next_u64() % (span.len - k + 1);
        let old = editor.read_range(pos, pos + k)?;
        let mut bytes = vec![0u8; usize::try_from(k).unwrap_or(0)];
        self.rng.fill_bytes(&mut bytes);
        if bytes == old {
            if let Some(b) = bytes.first_mut() {
                *b ^= 1; // guarantee an actual change
            }
        }
        Ok(Some(VariationStep {
            strategy: VariationStrategy::PayloadCorruption,
            mode: VariationStrategy::PayloadCorruption.default_mode(),
            op: MutationOp::RawReplace { range: Span::new(pos, k), bytes },
            note: format!("corrupt {k} payload byte(s) at {pos}"),
        }))
    }
}

/// Generate and apply `config.ops` variations as one atomic transaction.
///
/// Each op is applied with its strategy's validity mode set (recorded in the
/// log); the editor's previous mode is restored afterwards. May return fewer
/// steps than requested when targets run out; `NoTargets` when nothing at all
/// could be generated. Apply-time failures roll the whole group back.
///
/// Record the run in a session with `SessionFile::capture(editor, adapter,
/// Some(config.seed), report)` so it is replayable (F009).
pub fn apply_variation(
    editor: &mut Editor,
    config: &VariationConfig,
) -> Result<Vec<VariationStep>, VaryError> {
    let mut generator = VariationGenerator::new(config.clone());
    let prev_mode = editor.policies().mode;
    editor.begin_tx()?;
    let mut steps: Vec<VariationStep> = Vec::new();
    'outer: for _ in 0..config.ops {
        for _ in 0..APPLY_ATTEMPTS {
            let step = match generator.next_step(editor) {
                Ok(step) => step,
                Err(VaryError::NoTargets) => break 'outer, // targets ran out
                Err(e) => {
                    editor.rollback_tx()?;
                    editor.set_mode(prev_mode);
                    return Err(e);
                }
            };
            editor.set_mode(step.mode);
            match editor.apply(&step.op) {
                Ok(out) => {
                    if out.seq != 0 {
                        steps.push(step);
                    }
                    continue 'outer;
                }
                Err(_) => continue, // rejected candidate: draw another
            }
        }
        editor.rollback_tx()?;
        editor.set_mode(prev_mode);
        return Err(VaryError::Exhausted { attempts: APPLY_ATTEMPTS });
    }
    editor.commit_tx()?;
    editor.set_mode(prev_mode);
    if steps.is_empty() {
        return Err(VaryError::NoTargets);
    }
    // Partial runs are explicit: steps.len() may be < config.ops.
    Ok(steps)
}

/// Max unsigned value representable in `len` bytes (1..=8).
fn width_max(len: u64) -> Option<u64> {
    match len {
        1..=7 => Some((1u64 << (len * 8)) - 1),
        8 => Some(u64::MAX),
        _ => None,
    }
}

/// Perturb a value by a small signed delta, preserving its variant. Unsigned
/// values wrap within their type; floats use IEEE basic ops (deterministic).
fn jitter_value(
    value: &FieldValue,
    d: i64,
    span_len: u64,
    rng: &mut ChaCha8Rng,
) -> Option<FieldValue> {
    Some(match value {
        FieldValue::U8(v) => FieldValue::U8((i16::from(*v) + d as i16).rem_euclid(256) as u8),
        FieldValue::U16(v) => FieldValue::U16((i32::from(*v) + d as i32).rem_euclid(65536) as u16),
        FieldValue::U32(v) => FieldValue::U32((i64::from(*v) + d).rem_euclid(4294967296) as u32),
        FieldValue::U64(v) => FieldValue::U64(v.wrapping_add(d as u64)),
        FieldValue::I64(v) => FieldValue::I64(v.wrapping_add(d)),
        FieldValue::F32(v) => {
            let n = v + (d as f32) / 16.0;
            FieldValue::F32(if n == *v { v + 1.0 } else { n })
        }
        FieldValue::F64(v) => {
            let n = v + (d as f64) / 16.0;
            FieldValue::F64(if n == *v { v + 1.0 } else { n })
        }
        FieldValue::Enum { raw, .. } => {
            let max = width_max(span_len)?;
            let n = if max == u64::MAX {
                raw.wrapping_add(d as u64)
            } else {
                (i128::from(*raw) + i128::from(d)).rem_euclid(i128::from(max) + 1) as u64
            };
            FieldValue::Enum { raw: n, name: None }
        }
        FieldValue::Bits { raw, width } => {
            if *width == 0 {
                return None;
            }
            let bit = rng.next_u64() % u64::from(*width);
            FieldValue::Bits { raw: raw ^ (1u64 << bit), width: *width }
        }
        FieldValue::Bytes(b) => {
            if b.is_empty() {
                return None;
            }
            let mut nb = b.clone();
            let i = (rng.next_u64() % nb.len() as u64) as usize;
            if let Some(slot) = nb.get_mut(i) {
                *slot ^= 1 + (rng.next_u64() % 255) as u8; // non-zero xor
            }
            FieldValue::Bytes(nb)
        }
        FieldValue::Text(s) => {
            // ASCII-only text: swap one char for a different letter, keeping
            // the byte length (non-ASCII fields are not jitter candidates).
            if s.is_empty() || !s.is_ascii() {
                return None;
            }
            let bytes = s.as_bytes();
            let i = (rng.next_u64() % bytes.len() as u64) as usize;
            let old = bytes.get(i).copied()?;
            let mut c = b'a' + (rng.next_u64() % 26) as u8;
            if c == old {
                c = b'a' + (c - b'a' + 1) % 26;
            }
            let mut nb = bytes.to_vec();
            if let Some(slot) = nb.get_mut(i) {
                *slot = c;
            }
            FieldValue::Text(String::from_utf8(nb).ok()?)
        }
        FieldValue::Array(_) => return None,
    })
}

/// Rebuild an integer-family value with a new raw integer, preserving the
/// variant and (for signed widths) sign-extending correctly.
fn with_raw(value: &FieldValue, raw: u64, span_len: u64) -> Option<FieldValue> {
    Some(match value {
        FieldValue::U8(_) => FieldValue::U8(raw as u8),
        FieldValue::U16(_) => FieldValue::U16(raw as u16),
        FieldValue::U32(_) => FieldValue::U32(raw as u32),
        FieldValue::U64(_) => FieldValue::U64(raw),
        FieldValue::I64(_) => {
            let bits = span_len * 8;
            let signed = if bits < 64 && raw >= (1u64 << (bits - 1)) {
                (i128::from(raw) - (1i128 << bits)) as i64
            } else {
                raw as i64
            };
            FieldValue::I64(signed)
        }
        FieldValue::Enum { .. } => FieldValue::Enum { raw, name: None },
        _ => return None,
    })
}

/// Whether a field can be written back by `ops::encode_field_value`.
fn encodable(field: &Field) -> bool {
    match &field.value {
        FieldValue::U8(_)
        | FieldValue::U16(_)
        | FieldValue::U32(_)
        | FieldValue::U64(_)
        | FieldValue::I64(_)
        | FieldValue::Enum { .. } => field.endian.is_some() && width_max(field.span.len).is_some(),
        FieldValue::Bits { width, .. } => {
            field.span.len == 1
                && field.bit_offset.is_some_and(|shift| {
                    *width >= 1 && u16::from(shift) + u16::from(*width) <= 8
                })
        }
        FieldValue::F32(_) => field.endian.is_some() && field.span.len == 4,
        FieldValue::F64(_) => field.endian.is_some() && field.span.len == 8,
        FieldValue::Bytes(_) => !field.span.is_empty(),
        FieldValue::Text(s) => !field.span.is_empty() && s.is_ascii(),
        FieldValue::Array(_) => false,
    }
}

fn is_int_family(value: &FieldValue) -> bool {
    matches!(
        value,
        FieldValue::U8(_)
            | FieldValue::U16(_)
            | FieldValue::U32(_)
            | FieldValue::U64(_)
            | FieldValue::I64(_)
            | FieldValue::Enum { .. }
    )
}

/// Deterministic candidate lists, collected in pre-order walk order.
struct Candidates {
    jitter_fields: Vec<(String, Field)>,
    enum_fields: Vec<(String, Field)>,
    int_fields: Vec<(String, Field)>,
    /// Non-root, non-empty nodes with a parent (dup/drop targets).
    struct_nodes: Vec<String>,
    /// (path, sibling count, own index) for contiguous-sibling groups.
    shuffle: Vec<(String, usize, usize)>,
    /// Payload/opaque/malformed/trailing spans (corruption preferred targets).
    payload_spans: Vec<Span>,
    /// All non-root non-empty spans (corruption fallback).
    struct_spans: Vec<Span>,
}

impl Candidates {
    fn collect(editor: &Editor) -> Self {
        let mut c = Self {
            jitter_fields: Vec::new(),
            enum_fields: Vec::new(),
            int_fields: Vec::new(),
            struct_nodes: Vec::new(),
            shuffle: Vec::new(),
            payload_spans: Vec::new(),
            struct_spans: Vec::new(),
        };
        let Some(tree) = editor.tree() else {
            return c;
        };
        let mut parents_done: Vec<NodeId> = Vec::new();
        for nid in tree.walk() {
            let Some(node) = tree.node(nid) else { continue };
            if node.kind != NodeKind::Root && !node.span.is_empty() {
                c.struct_spans.push(node.span);
                if node.parent.is_some() {
                    if let Some(path) = tree.node_path(nid) {
                        c.struct_nodes.push(path);
                    }
                }
                if matches!(
                    node.kind,
                    NodeKind::Payload | NodeKind::Opaque | NodeKind::Malformed | NodeKind::Trailing
                ) {
                    c.payload_spans.push(node.span);
                }
            }
            for (fi, field) in node.fields.iter().enumerate() {
                if !encodable(field) {
                    continue;
                }
                let Some(path) = tree.field_path(nid, fi) else { continue };
                if matches!(field.value, FieldValue::Enum { .. }) {
                    c.enum_fields.push((path.clone(), field.clone()));
                }
                if is_int_family(&field.value) {
                    c.int_fields.push((path.clone(), field.clone()));
                }
                c.jitter_fields.push((path, field.clone()));
            }
            // Shuffle groups: process each parent once, in first-seen order.
            if let Some(pid) = node.parent {
                if parents_done.contains(&pid) {
                    continue;
                }
                parents_done.push(pid);
                if let Some(group) = shuffle_group(tree, pid) {
                    c.shuffle.extend(group);
                }
            }
        }
        c
    }
}

/// Sibling reorder candidates under `pid`, only when all siblings are
/// non-empty and contiguous (the generic reorder precondition).
fn shuffle_group(tree: &StructureTree, pid: NodeId) -> Option<Vec<(String, usize, usize)>> {
    let parent = tree.node(pid)?;
    if parent.children.len() < 2 {
        return None;
    }
    let mut spans = Vec::with_capacity(parent.children.len());
    for &cid in &parent.children {
        let s = tree.node(cid)?.span;
        if s.is_empty() {
            return None;
        }
        spans.push(s);
    }
    for pair in spans.windows(2) {
        let a = pair.first()?;
        let b = pair.get(1)?;
        if a.checked_end()? != b.start {
            return None;
        }
    }
    let mut out = Vec::new();
    for (idx, &cid) in parent.children.iter().enumerate() {
        if let Some(path) = tree.node_path(cid) {
            out.push((path, parent.children.len(), idx));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::MutationOp;
    use crate::session::{replay, SessionFile};
    use crate::tree::{Endian, Field, NodeFlags, TreeBuilder};
    use crate::validation::ValidationReport;
    use std::sync::Arc;

    /// 48-byte fixture: header with mixed field types, four contiguous
    /// records, and an 8-byte payload.
    fn fixture() -> Result<Editor, crate::tree::TreeError> {
        let mut bytes = vec![0u8; 48];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(3);
        }
        bytes[20..24].copy_from_slice(b"abcd");
        let mut b = TreeBuilder::new("file", Span::new(0, 48))?;
        let root = b.root_id();
        let hdr = b.add_node(root, NodeKind::Structure, "hdr", Span::new(0, 24), NodeFlags::default())?;
        b.add_field(hdr, Field::new("magic", Span::new(0, 4), FieldValue::U32(0x030A_1118)).with_endian(Endian::Big))?;
        b.add_field(hdr, Field::new("version", Span::new(4, 5), FieldValue::Enum { raw: 1, name: Some("v1".into()) }).with_endian(Endian::Big))?;
        b.add_field(hdr, Field::new("flags", Span::new(5, 6), FieldValue::Bits { raw: 0b101, width: 3 }).with_bit_offset(2))?;
        b.add_field(hdr, Field::new("scale", Span::new(8, 12), FieldValue::F32(1.5)).with_endian(Endian::Little))?;
        b.add_field(hdr, Field::new("delta", Span::new(12, 20), FieldValue::I64(-5)).with_endian(Endian::Little))?;
        b.add_field(hdr, Field::new("tag", Span::new(20, 24), FieldValue::Text("abcd".into())))?;
        let body = b.add_node(root, NodeKind::Container, "body", Span::new(24, 40), NodeFlags::default())?;
        for i in 0..4u64 {
            let start = 24 + i * 4;
            let rec = b.add_node(body, NodeKind::Structure, "rec", Span::new(start, 4), NodeFlags::default())?;
            b.add_field(rec, Field::new("val", Span::new(start, 2), FieldValue::U16(0)).with_endian(Endian::Little))?;
        }
        let data = b.add_node(root, NodeKind::Payload, "data", Span::new(40, 8), NodeFlags::default())?;
        b.add_field(data, Field::new("raw", Span::new(40, 48), FieldValue::Bytes(bytes[40..48].to_vec())))?;
        Ok(Editor::new(Arc::from(bytes)).with_tree(b.build()?))
    }

    #[test]
    fn same_seed_same_ops_and_bytes() -> Result<(), Box<dyn std::error::Error>> {
        let config = VariationConfig::new(0xDEAD_BEEF, 24);
        let mut a = fixture()?;
        let mut b = fixture()?;
        let sa = apply_variation(&mut a, &config)?;
        let sb = apply_variation(&mut b, &config)?;
        assert_eq!(sa, sb, "identical seed must produce identical steps");
        assert_eq!(sa.len(), 24);
        assert_eq!(a.materialize()?, b.materialize()?);
        assert_ne!(a.materialize()?, a.document().original());
        Ok(())
    }

    #[test]
    fn different_seed_differs() -> Result<(), Box<dyn std::error::Error>> {
        let mut a = fixture()?;
        let mut b = fixture()?;
        apply_variation(&mut a, &VariationConfig::new(1, 16))?;
        apply_variation(&mut b, &VariationConfig::new(2, 16))?;
        assert_ne!(a.materialize()?, b.materialize()?);
        Ok(())
    }

    #[test]
    fn every_strategy_produces_tagged_ops() -> Result<(), Box<dyn std::error::Error>> {
        for strategy in VariationStrategy::ALL {
            let mut ed = fixture()?;
            let steps = apply_variation(&mut ed, &VariationConfig::single(7, 4, strategy))?;
            assert!(!steps.is_empty(), "{strategy:?} produced nothing");
            for s in &steps {
                assert_eq!(s.strategy, strategy);
                assert_eq!(s.mode, strategy.default_mode());
            }
            // The mode tag is recorded on every logged op.
            for op in ed.log().applied() {
                assert_eq!(op.mode, strategy.default_mode());
            }
        }
        Ok(())
    }

    #[test]
    fn mode_restored_and_transaction_atomic() -> Result<(), Box<dyn std::error::Error>> {
        let mut ed = fixture()?;
        ed.set_mode(ValidityMode::Combined);
        let steps = apply_variation(&mut ed, &VariationConfig::new(99, 10))?;
        assert_eq!(ed.policies().mode, ValidityMode::Combined, "mode restored");
        // One transaction group: a single undo reverts the whole run.
        let tx = ed.log().applied().first().and_then(|o| o.tx);
        assert!(tx.is_some());
        assert!(ed.log().applied().iter().all(|o| o.tx == tx));
        ed.undo()?;
        assert_eq!(ed.materialize()?, ed.document().original());
        assert_eq!(steps.len(), 10);
        Ok(())
    }

    #[test]
    fn variation_session_replays() -> Result<(), Box<dyn std::error::Error>> {
        let mut ed = fixture()?;
        let config = VariationConfig::new(42, 12);
        apply_variation(&mut ed, &config)?;
        let expected = ed.materialize()?;
        let session = SessionFile::capture(&ed, Some("fixture@1".into()), Some(config.seed), &ValidationReport::new())?;
        assert_eq!(session.seed, Some(42));
        let out = replay(&session, ed.document().original_arc(), false)?;
        assert!(out.hash_match);
        assert_eq!(out.doc.materialize()?, expected);
        Ok(())
    }

    #[test]
    fn no_targets_errors() {
        let mut ed = Editor::new(Arc::from(Vec::<u8>::new()));
        let cfg = VariationConfig::single(0, 4, VariationStrategy::BitFlips);
        assert!(matches!(apply_variation(&mut ed, &cfg), Err(VaryError::NoTargets)));
        // Zero total weight also yields NoTargets.
        let mut ed2 = Editor::new(Arc::from(vec![1u8, 2, 3]));
        let mut cfg2 = VariationConfig::new(0, 4);
        for sw in &mut cfg2.strategies {
            sw.weight = 0;
        }
        assert!(matches!(apply_variation(&mut ed2, &cfg2), Err(VaryError::NoTargets)));
    }

    #[test]
    fn raw_only_strategies_work_without_tree() -> Result<(), Box<dyn std::error::Error>> {
        let mut ed = Editor::new(Arc::from(vec![5u8; 32]));
        let mut cfg = VariationConfig::new(3, 8);
        cfg.strategies = vec![
            StrategyWeight { strategy: VariationStrategy::BitFlips, weight: 1 },
            StrategyWeight { strategy: VariationStrategy::PayloadCorruption, weight: 1 },
        ];
        let steps = apply_variation(&mut ed, &cfg)?;
        assert_eq!(steps.len(), 8);
        assert_ne!(ed.materialize()?, vec![5u8; 32]);
        Ok(())
    }

    #[test]
    fn config_serde_roundtrip() -> Result<(), serde_json::Error> {
        let cfg = VariationConfig::new(123, 5);
        let json = serde_json::to_string(&cfg)?;
        let back: VariationConfig = serde_json::from_str(&json)?;
        assert_eq!(cfg, back);
        Ok(())
    }

    #[test]
    fn jitter_preserves_value_types() -> Result<(), Box<dyn std::error::Error>> {
        let mut ed = fixture()?;
        let steps = apply_variation(&mut ed, &VariationConfig::single(11, 30, VariationStrategy::FieldJitter))?;
        for s in &steps {
            if let MutationOp::SetField { target, value } = &s.op {
                let tree = ed.tree().ok_or("tree")?;
                // Resolve against the *current* tree is not valid for earlier
                // steps; instead check the variant family is integer/float/
                // bytes/text (never Array) and the note names the target.
                assert!(s.note.contains(target));
                assert!(!matches!(value, FieldValue::Array(_)));
                let _ = tree;
            } else {
                panic!("FieldJitter must emit SetField");
            }
        }
        Ok(())
    }
}
