//! Resource limits and hostile-input guards (F012; TASK 3.12; ARCHITECTURE
//! §6; inventory C22/C25/C50).
//!
//! Defense in depth, in order:
//! 1. Primary: total parsers with checked arithmetic, `get(..)` access and
//!    these caps (adapters enforce per structure).
//! 2. Secondary backstop: [`catch_engine_panic`] / [`guarded_parse`] convert
//!    any escaped panic into an `Issue` — never a crash. The dev/release
//!    profiles keep unwinding (no `panic = "abort"` anywhere, D012).
//!
//! Caps are ceilings for hostile input, not targets: file 1 GiB, single
//! allocation 256 MiB, 2^20 nodes, depth 64, 4096 reference hops, 512 MiB
//! inflated output. Preview-only clamping lives in `preview` (F013).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::adapter::FormatAdapter;
use crate::tree::{NodeFlags, NodeKind, Span, StructureTree, TreeBuilder};
use crate::validation::{Issue, Severity};

/// Hard caps for parsing and decoding hostile input. Defaults follow
/// TASK 3.12 / ARCHITECTURE §6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Maximum accepted input file size (default 1 GiB).
    pub max_file: u64,
    /// Maximum single allocation (default 256 MiB).
    pub max_alloc: u64,
    /// Maximum structure-tree node count (default 2^20).
    pub max_nodes: u64,
    /// Maximum nesting depth (default 64).
    pub max_depth: u32,
    /// Maximum offset/reference hops followed in chains (default 4096).
    pub max_ref_hops: u64,
    /// Maximum total inflated output (default 512 MiB).
    pub max_inflate: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_file: 1 << 30,
            max_alloc: 256 << 20,
            max_nodes: 1 << 20,
            max_depth: 64,
            max_ref_hops: 4096,
            max_inflate: 512 << 20,
        }
    }
}

/// Guard violations, always explicit (never silent truncation).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LimitError {
    #[error("input size {len} exceeds file cap {max}")]
    FileTooLarge { len: u64, max: u64 },
    #[error("allocation of {requested} bytes exceeds cap {max}")]
    AllocationTooLarge { requested: u64, max: u64 },
    #[error("allocation of {requested} bytes failed")]
    AllocationFailed { requested: u64 },
    #[error("node count {count} exceeds cap {max}")]
    TooManyNodes { count: u64, max: u64 },
    #[error("nesting depth {depth} exceeds cap {max}")]
    DepthExceeded { depth: u32, max: u32 },
    #[error("reference chain exceeded {max} hops")]
    RefHopsExceeded { max: u64 },
    #[error("reference cycle detected at offset {at}")]
    CycleDetected { at: u64 },
    #[error("inflated output {total} exceeds cap {max}")]
    InflateTooLarge { total: u64, max: u64 },
    #[error("arithmetic overflow: {what}")]
    Overflow { what: &'static str },
    #[error("range {start}+{len} out of bounds for {file_len} bytes")]
    OutOfBounds { start: u64, len: u64, file_len: u64 },
    #[error("value {value} does not fit usize")]
    UsizeConversion { value: u64 },
}

impl From<LimitError> for Issue {
    fn from(e: LimitError) -> Self {
        Issue::new(Severity::Error, "limit.exceeded", e.to_string())
    }
}

/// `u64` model offset -> `usize` access index, checked (TASK 3.12).
pub fn to_usize(value: u64) -> Result<usize, LimitError> {
    usize::try_from(value).map_err(|_| LimitError::UsizeConversion { value })
}

/// Checked span end (`start + len`).
pub fn span_end(start: u64, len: u64) -> Result<u64, LimitError> {
    start.checked_add(len).ok_or(LimitError::Overflow { what: "span end" })
}

/// Checked in-file bounds: returns the end offset or `OutOfBounds`.
pub fn bounds(start: u64, len: u64, file_len: u64) -> Result<u64, LimitError> {
    let end = span_end(start, len)?;
    if end > file_len {
        return Err(LimitError::OutOfBounds { start, len, file_len });
    }
    Ok(end)
}

impl Limits {
    pub fn check_file(&self, len: u64) -> Result<(), LimitError> {
        if len > self.max_file {
            return Err(LimitError::FileTooLarge { len, max: self.max_file });
        }
        Ok(())
    }

    pub fn check_alloc(&self, bytes: u64) -> Result<(), LimitError> {
        if bytes > self.max_alloc {
            return Err(LimitError::AllocationTooLarge { requested: bytes, max: self.max_alloc });
        }
        Ok(())
    }

    /// Reserve a byte buffer under the allocation cap, without initializing
    /// or over-allocating: `try_reserve_exact` so hostile lengths fail fast.
    pub fn byte_vec(&self, cap: u64) -> Result<Vec<u8>, LimitError> {
        self.check_alloc(cap)?;
        let n = to_usize(cap)?;
        let mut v = Vec::new();
        v.try_reserve_exact(n).map_err(|_| LimitError::AllocationFailed { requested: cap })?;
        Ok(v)
    }

    pub fn check_nodes(&self, count: u64) -> Result<(), LimitError> {
        if count > self.max_nodes {
            return Err(LimitError::TooManyNodes { count, max: self.max_nodes });
        }
        Ok(())
    }

    pub fn check_depth(&self, depth: u32) -> Result<(), LimitError> {
        if depth > self.max_depth {
            return Err(LimitError::DepthExceeded { depth, max: self.max_depth });
        }
        Ok(())
    }

    pub fn check_inflate(&self, total: u64) -> Result<(), LimitError> {
        if total > self.max_inflate {
            return Err(LimitError::InflateTooLarge { total, max: self.max_inflate });
        }
        Ok(())
    }
}

/// Reference-chain guard: hop cap + cycle detection for offset chains
/// (TIFF IFD chains, ISO box references, JPEG segment links…). One guard per
/// chain; `visit` each offset before following it.
#[derive(Debug, Clone)]
pub struct RefChain {
    visited: BTreeSet<u64>,
    hops: u64,
    max_hops: u64,
}

impl RefChain {
    pub fn new(limits: &Limits) -> Self {
        Self { visited: BTreeSet::new(), hops: 0, max_hops: limits.max_ref_hops }
    }

    /// Record a hop to `offset`; errors on cycles or hop-cap exhaustion.
    pub fn visit(&mut self, offset: u64) -> Result<(), LimitError> {
        if self.hops >= self.max_hops {
            return Err(LimitError::RefHopsExceeded { max: self.max_hops });
        }
        if !self.visited.insert(offset) {
            return Err(LimitError::CycleDetected { at: offset });
        }
        self.hops += 1;
        Ok(())
    }

    pub fn hops(&self) -> u64 {
        self.hops
    }
}

/// Secondary backstop: run an engine/adapter closure, converting any escaped
/// panic into an `Issue`. Primary defense remains total parsers; this never
/// replaces input validation. Unwinding must stay enabled (no panic=abort).
pub fn catch_engine_panic<T>(context: &str, f: impl FnOnce() -> T) -> Result<T, Issue> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => Ok(value),
        Err(payload) => {
            let msg = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic payload".to_string());
            Err(Issue::new(Severity::Error, "engine.panic", format!("{context}: {msg}")))
        }
    }
}

/// Minimal verbatim fallback tree: root + one malformed node covering the
/// whole input. Used when an adapter panics or the file cap is exceeded —
/// bytes stay fully accessible to the raw engine.
fn fallback_tree(len: u64) -> StructureTree {
    // Constant labels: construction cannot fail on input (labels are valid,
    // depth 1, two nodes). The expects below are not input-derived.
    let mut b = TreeBuilder::new("file", Span::new(0, len)).expect("constant valid root label");
    let root = b.root_id();
    let flags = NodeFlags { malformed: true, ..NodeFlags::default() };
    let _ = b.add_node(root, NodeKind::Malformed, "raw", Span::new(0, len), flags).expect("constant valid node");
    b.build().expect("two-node tree integrity")
}

/// Engine boundary for adapter parses: file-cap pre-check, then the adapter
/// call inside [`catch_engine_panic`]. Total for any input: worst case is a
/// verbatim malformed tree plus issues, never a crash, never dropped bytes.
pub fn guarded_parse(adapter: &dyn FormatAdapter, bytes: &[u8], limits: &Limits) -> ParseOutcomeGuarded {
    let len = bytes.len() as u64;
    if let Err(e) = limits.check_file(len) {
        return ParseOutcomeGuarded {
            outcome: crate::adapter::ParseOutcome::new(fallback_tree(len), vec![e.into()]),
            panicked: false,
        };
    }
    match catch_engine_panic(&format!("adapter {} parse", adapter.id()), || adapter.parse(bytes, limits)) {
        Ok(outcome) => ParseOutcomeGuarded { outcome, panicked: false },
        Err(issue) => ParseOutcomeGuarded {
            outcome: crate::adapter::ParseOutcome::new(fallback_tree(len), vec![issue]),
            panicked: true,
        },
    }
}

/// Result of [`guarded_parse`]: the (always present) parse outcome plus
/// whether the backstop had to catch a panic.
#[derive(Debug, Clone)]
pub struct ParseOutcomeGuarded {
    pub outcome: crate::adapter::ParseOutcome,
    pub panicked: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{AdapterId, Confidence, Sniff};
    use crate::tree::NodeKind;

    #[test]
    fn defaults_match_spec() {
        let l = Limits::default();
        assert_eq!(l.max_file, 1_073_741_824);
        assert_eq!(l.max_alloc, 268_435_456);
        assert_eq!(l.max_nodes, 1_048_576);
        assert_eq!(l.max_depth, 64);
        assert_eq!(l.max_ref_hops, 4096);
        assert_eq!(l.max_inflate, 536_870_912);
    }

    #[test]
    fn cap_checks_are_inclusive_bounds() {
        let l = Limits { max_file: 10, max_alloc: 8, max_nodes: 2, max_depth: 3, max_ref_hops: 2, max_inflate: 16 };
        assert!(l.check_file(10).is_ok());
        assert!(matches!(l.check_file(11), Err(LimitError::FileTooLarge { .. })));
        assert!(l.check_alloc(8).is_ok());
        assert!(matches!(l.check_alloc(9), Err(LimitError::AllocationTooLarge { .. })));
        assert!(l.check_nodes(2).is_ok());
        assert!(matches!(l.check_nodes(3), Err(LimitError::TooManyNodes { .. })));
        assert!(l.check_depth(3).is_ok());
        assert!(matches!(l.check_depth(4), Err(LimitError::DepthExceeded { .. })));
        assert!(l.check_inflate(16).is_ok());
        assert!(matches!(l.check_inflate(17), Err(LimitError::InflateTooLarge { .. })));
    }

    #[test]
    fn byte_vec_respects_cap_without_allocating() {
        let l = Limits { max_alloc: 16, ..Limits::default() };
        assert!(l.byte_vec(16).is_ok());
        assert_eq!(l.byte_vec(16).unwrap().capacity(), 16);
        assert!(matches!(l.byte_vec(17), Err(LimitError::AllocationTooLarge { .. })));
        // Absurd request fails on the cap check, not on OOM.
        assert!(matches!(l.byte_vec(u64::MAX), Err(LimitError::AllocationTooLarge { .. })));
    }

    #[test]
    fn checked_helpers() {
        assert_eq!(to_usize(5).unwrap(), 5);
        assert_eq!(span_end(3, 4).unwrap(), 7);
        assert!(matches!(span_end(u64::MAX, 1), Err(LimitError::Overflow { .. })));
        assert_eq!(bounds(2, 3, 5).unwrap(), 5);
        assert!(matches!(bounds(2, 4, 5), Err(LimitError::OutOfBounds { .. })));
        assert!(matches!(bounds(u64::MAX, 2, 10), Err(LimitError::Overflow { .. })));
    }

    #[test]
    fn ref_chain_cycles_and_hops() {
        let l = Limits { max_ref_hops: 3, ..Limits::default() };
        let mut c = RefChain::new(&l);
        assert!(c.visit(10).is_ok());
        assert!(c.visit(20).is_ok());
        assert!(matches!(c.visit(10), Err(LimitError::CycleDetected { at: 10 })));
        assert!(c.visit(30).is_ok());
        assert!(matches!(c.visit(40), Err(LimitError::RefHopsExceeded { max: 3 })));
        assert_eq!(c.hops(), 3);
        // Long non-cyclic chain within the default cap.
        let mut big = RefChain::new(&Limits::default());
        for i in 0..4096u64 {
            assert!(big.visit(i).is_ok());
        }
        assert!(matches!(big.visit(4096), Err(LimitError::RefHopsExceeded { .. })));
    }

    #[test]
    fn catch_engine_panic_converts_to_issue() {
        let ok = catch_engine_panic("ctx", || 42).unwrap();
        assert_eq!(ok, 42);
        let e = catch_engine_panic("ctx", || panic!("boom &str")).unwrap_err();
        assert_eq!(e.code, "engine.panic");
        assert!(e.message.contains("boom &str"));
        let e2 = catch_engine_panic("ctx", || panic!("boom {}", "String")).unwrap_err();
        assert!(e2.message.contains("boom String"));
    }

    /// Adapter whose parse always panics — the backstop must contain it.
    struct Panicky;
    impl FormatAdapter for Panicky {
        fn id(&self) -> AdapterId { "panicky@1".into() }
        fn sniff(&self, _: &[u8]) -> Sniff { Sniff::new(Confidence::Certain, "test") }
        fn parse(&self, _: &[u8], _: &Limits) -> crate::adapter::ParseOutcome {
            panic!("input-derived panic simulation");
        }
    }

    #[test]
    fn guarded_parse_contains_panics_and_keeps_bytes() {
        let a = Panicky;
        let bytes = b"hello hostile world";
        let g = guarded_parse(&a, bytes, &Limits::default());
        assert!(g.panicked);
        assert_eq!(g.outcome.tree.node_count(), 2);
        let root = g.outcome.tree.root();
        let raw = g.outcome.tree.node(g.outcome.tree.node(root).unwrap().children[0]).unwrap();
        assert_eq!(raw.kind, NodeKind::Malformed);
        assert_eq!(raw.span.len, bytes.len() as u64); // verbatim, nothing dropped
        assert!(g.outcome.issues.iter().any(|i| i.code == "engine.panic"));
        assert_eq!(g.outcome.status(), crate::validation::ValidationStatus::Errors);
    }

    #[test]
    fn guarded_parse_enforces_file_cap() {
        let a = Panicky; // would panic if called — cap must short-circuit
        let l = Limits { max_file: 4, ..Limits::default() };
        let g = guarded_parse(&a, b"12345", &l);
        assert!(!g.panicked);
        assert!(g.outcome.issues.iter().any(|i| i.code == "limit.exceeded"));
        assert_eq!(g.outcome.tree.node_count(), 2);
    }

    #[test]
    fn guarded_parse_passes_through_normal_parse() {
        struct Fine;
        impl FormatAdapter for Fine {
            fn id(&self) -> AdapterId { "fine@1".into() }
            fn sniff(&self, _: &[u8]) -> Sniff { Sniff::none() }
            fn parse(&self, bytes: &[u8], _: &Limits) -> crate::adapter::ParseOutcome {
                let b = TreeBuilder::new("file", Span::new(0, bytes.len() as u64)).unwrap();
                crate::adapter::ParseOutcome::new(b.build().unwrap(), Vec::new())
            }
        }
        let g = guarded_parse(&Fine, b"abc", &Limits::default());
        assert!(!g.panicked);
        assert!(g.outcome.issues.is_empty());
        assert_eq!(g.outcome.tree.node_count(), 1);
    }

    #[test]
    fn no_panic_abort_in_profiles() {
        // D012: unwinding must stay enabled for the backstop to work.
        let manifest = include_str!("../../../Cargo.toml");
        assert!(!manifest.contains("panic = \"abort\""));
        assert!(!manifest.contains("panic=\"abort\""));
    }
}
