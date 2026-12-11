//! RasterWeave core engine (skeleton — Run 1 architecture phase, no functionality yet).
//!
//! Planned modules (HANDOFF/ARCHITECTURE.md §3–§7, features F002–F013):
//! - `document`: immutable original buffer + append-only add buffer + piece table (F002)
//! - `tree`: span tree, nodes, fields, source spans, offset mapping (F003)
//! - `validation`: issues, reports, validity modes, recalc policies (F004)
//! - `log`: edit log, transactions, undo/redo (F005)
//! - `ops`: mutation operation API (F006)
//! - `diff`: byte and structure diff (F007)
//! - `session`: schema v1, save/load (F008), replay/compare (F009)
//! - `vary`: seeded variation generator, ChaCha8 (F010)
//! - `adapter`: FormatAdapter trait + parse outcome contract (F011)
//! - `limits`: resource caps, checked-arithmetic helpers, catch_unwind boundary (F012)
//! - `preview`: best-effort preview contract + limits (F013)
//!
//! Invariants (TASK 3.12): lossless preservation, checked arithmetic, no input-derived
//! panics, u64 model offsets with `usize::try_from` at access.

#![forbid(unsafe_code)]
