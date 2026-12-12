//! RasterWeave core engine.
//!
//! Modules (HANDOFF/ARCHITECTURE.md §3–§7, features F002–F013):
//! - `document`: immutable original buffer + append-only add buffer + piece table (F002)
//! - `tree`: span tree, nodes, fields, source spans, offset mapping (F003)
//! - `validation`: issues, reports, validity modes, recalc policies (F004)
//! - `log`: edit log, transactions, undo/redo (F005)
//! - `ops`: mutation operation API (F006)
//! - `diff`: byte and structure diff (F007)
//! - `session`: schema v1, save/load (F008), replay/compare (F009)
//! - `vary`: seeded variation generator, ChaCha8 (F010)
//! - `adapter`: FormatAdapter trait, sniffing registry, ParseOutcome (F011)
//! - `limits`: resource caps, checked helpers, RefChain, catch_unwind boundary (F012)
//! - `preview`: best-effort preview contract, caps, clamping, guarded dispatch (F013)
//!
//! Invariants (TASK 3.12): lossless preservation, checked arithmetic, no
//! input-derived panics, u64 model offsets with `usize::try_from` at access.

#![forbid(unsafe_code)]

pub mod adapter;
pub mod checksum;
pub mod diff;
pub mod document;
pub mod limits;
pub mod log;
pub mod ops;
pub mod preview;
pub mod session;
pub mod tree;
pub mod validation;
pub mod vary;

pub use adapter::{
    sniff_head, AdapterId, AdapterRegistry, Confidence, Detection, FormatAdapter, ParseOutcome,
    RegistryError, SerializeError, Sniff, SniffMatch, SNIFF_HEAD_LEN,
};
pub use checksum::{adler32, crc32, Crc32};
pub use diff::{
    diff_bytes, document_diff, structure_diff, ByteDiff, DiffKind, DiffRegion, FieldChange,
    NodeChange, NodeMove, StructureDiff,
};
pub use document::{DocError, Document, OffsetMap, Piece, PieceSource};
pub use limits::{
    bounds, catch_engine_panic, guarded_parse, span_end, to_usize, LimitError, Limits,
    ParseOutcomeGuarded, RefChain,
};
pub use preview::{
    clamp_dimensions, guarded_preview, PreviewError, PreviewImage, PreviewLimits, PreviewOutcome,
};
pub use log::{rebuild_from_log, EditLog, LogError, OpKind, RecordedOp};
pub use ops::{Editor, MutationError, MutationOp, OpOutcome};
pub use session::{
    compare_sessions, replay, sha256_hex, AppInfo, ContentId, ReplayOutcome, SessionCompare,
    SessionError, SessionFile, ValidationSummary, SESSION_SCHEMA_VERSION,
};
pub use tree::{
    Endian, Field, FieldTy, FieldValue, Node, NodeFlags, NodeId, NodeKind, PathTarget, Span,
    StructureTree, TreeBuilder, TreeError,
};
pub use validation::{
    audit_bounds, audit_u64, DepClass, Issue, PolicySet, RecalcPolicy, Severity, ValidationReport,
    ValidationStatus, ValidityMode,
};
pub use vary::{
    apply_variation, StrategyWeight, VariationConfig, VariationGenerator, VariationStep,
    VariationStrategy, VaryError,
};
