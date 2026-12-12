# STATE — RasterWeave

- **Run:** 2 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed; F001 DONE).
- **Current feature:** F003 (span tree) IN_PROGRESS. F002 DONE this run.
- **Completed this run:**
  - F002 core document model: `crates/rasterweave-core/src/document.rs` — immutable `Arc<[u8]>` original, append-only add buffer, Piece/PieceSource piece table, checked-u64 insert/delete/replace via boundary splitting + splice, materialize/read_range/byte_at with try_reserve, restore_original, OffsetMap (origin-based original<->current mapping). thiserror adopted (std feature).
  - Verification: `cargo check` clean; `cargo test -p rasterweave-core` 13/13 pass incl. 600-op randomized cross-check against a Vec<u8> reference model and piece-invariant assertions.
  - Bugs found+fixed during F002 tests: replace() split ordering (split start before end or j goes stale); is_modified() inverted match; duplication mapping is origin-based (Add copies have no original coordinate).
- **Inventory:** core C03/C05/C06/C09/C13/C17 IMPLEMENTED (engine), C12 PARTIAL (memory extraction; CLI later).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F003 — implement `tree.rs`: Span/StructureTree arena/Node/NodeKind/NodeFlags/Field/FieldTy/FieldValue, stable paths, resolve_path, node/field-at-offset lookup; tests; then F004 (validation), F005 (edit log), F006 (ops), F007 (diff) in dependency order.
