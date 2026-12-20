# INVENTORY — core (format-independent)

Planned code: `crates/rasterweave-core/src/{document,tree,validation,log,ops,diff,session,vary,adapter,limits,preview}.rs` (F002–F013).
Spec refs: TASK.md 3.2–3.5, 3.8, 3.12; ARCHITECTURE.md §3–§7; S30 (piece table).
Ops legend: I=inspect R=read bytes S=set/replace N=insert D=delete U=duplicate O=reorder L=length/size B=bits T=truncate/extend V=seeded variations X=restore/compare. All ops flow through the core op-log (F006).
Status legend: UNIMPLEMENTED / PARTIAL / IMPLEMENTED (engine-level; CLI/UI exposure tracked by F038+ features).︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| C01 | A | Sniffing/magic registry | AdapterRegistry: ordered sniffers, Confidence ladder, tie conflicts as issues (F011, 10 tests) | I | IMPLEMENTED |
| C02 | A | Forced adapter override | detect_forced: comply+warn; extension_hint display-only (F011) | S | IMPLEMENTED |
| C03 | T | Byte replacement | arbitrary range, original preserved | I R S X | IMPLEMENTED |
| C04 | T | Bit modification | mask/value read-modify-write, before/after logged | I R B S X | IMPLEMENTED |
| C05 | T | Byte insertion | piece-table add buffer | N | IMPLEMENTED |
| C06 | T | Byte deletion | range delete | D | IMPLEMENTED |
| C07 | T | Byte duplication | range dup | U | IMPLEMENTED |
| C08 | T | Byte relocation | extract+move | I R O | IMPLEMENTED |
| C09 | T | Range replacement | hex/file input | S | IMPLEMENTED |
| C10 | T | Payload insertion/removal | generic InsertNode/DeleteNode done (F006); format-aware targeting F014+ | N D | PARTIAL |
| C11 | T | File truncation/extension | pattern fill on extend | T | IMPLEMENTED |
| C12 | T | Range extraction | read_range to memory done (F002); file/stdout via CLI F038+ | R | PARTIAL |
| C13 | T | No-decode editing | raw engine independent of parser | all | IMPLEMENTED |
| C14 | T | Hex/offset display | CLI hex + UI HexView | I | UNIMPLEMENTED |
| C15 | B | Unknown/trailing preservation | opaque nodes, verbatim spans | I R || IMPLEMENTED |
| C16 | C | Declared-vs-actual length audit | audit_u64/audit_bounds (F004); per-format use in adapters | I | IMPLEMENTED |
| C17 | D | Original<->current offset map | OffsetMap both ways, origin-based; 13 tests pass (F002) | I | IMPLEMENTED |
| C18 | E | Count consistency audit | generic declared-vs-actual | I | IMPLEMENTED |
| C19 | R | SHA-256 file identity | sha256_hex (FIPS vector verified) + ContentId (F008) | I | IMPLEMENTED |
| C20 | R | CRC32/Adler-32 helpers | shared by PNG/GIF-adjacent formats | I S | UNIMPLEMENTED |
| C21 | S | Dependency visibility | node relationships exposed in tree/diff | I | UNIMPLEMENTED |
| C22 | S | Cycle/chain caps | RefChain: BTreeSet visited + hop cap, cycle/hop errors (F012) | I | IMPLEMENTED |
| C23 | U | Malformed representation catalog | issues for all U items per format | I | UNIMPLEMENTED |
| C24 | V | Decoder dispatch contract | adapter.preview single entry + guarded_preview backstop; oracle/tolerant selection documented (F013) | I | IMPLEMENTED |
| C25 | V | Allocation caps/layout | Limits defaults per spec; check_file/alloc/nodes/depth/inflate, byte_vec try_reserve_exact, to_usize/span_end/bounds (F012) | I | IMPLEMENTED |
| C26 | V | Streaming/incremental parse | F085 | I | UNIMPLEMENTED |
| C27 | V | Color-management hooks | ICC engine integration points | I | UNIMPLEMENTED |
| C28 | V | Thumbnail-generation boundary | explicit, never implicit | I | UNIMPLEMENTED |
| C29 | V | Frame-compositing contract | GIF/APNG/WebP/HEIF previews | I | UNIMPLEMENTED |
| C30 | V | Metadata-extraction contract | shared engines | I | UNIMPLEMENTED |
| C31 | V | Output serialization contract | materialize + policy fixups | I | UNIMPLEMENTED |
| C32 | V | Conversion/re-encode boundary | F084 explicit lossy warnings | I | UNIMPLEMENTED |
| C33 | V | SIMD/hwaccel notes | documented in preview.rs: oracles may SIMD (optional features); own paths scalar-first, native+WASM, no GPU (F013) | I | IMPLEMENTED |
| C34 | V | Error recovery/fallback | partial parse/preview + issues | I | UNIMPLEMENTED |
| C35 | 3.4 | Op-log + transactions | EditLog + begin/commit/rollback, group undo (F005) | all | IMPLEMENTED |
| C36 | 3.4 | Undo/redo/restore | cursor undo/redo + invertible Restore op (F005) | X | IMPLEMENTED |
| C37 | 3.5 | Validity modes 1–4 | Preserve/Structural/Raw/Combined | S | IMPLEMENTED |
| C38 | 3.5 | Recalc policies | Recalculate/Preserve/Explicit per dependent class | S | IMPLEMENTED |
| C39 | 3.5 | Validation status display | ValidationReport.status always available (F004); CLI/UI display F038+ | I | PARTIAL |
| C40 | 3.8 | Session schema v1 | JSON, schema_version, hashes, seed | I R S | IMPLEMENTED |
| C41 | 3.8 | Session save/load | serde round-trip | all | IMPLEMENTED |
| C42 | 3.8 | Replay + hash verification | replay() force+warning, rebuild_from_log, modified-hash compare (F009, 8 session tests) | all | IMPLEMENTED |
| C43 | 3.8 | Session compare | compare_sessions: op prefix divergence + byte diff (F009) | X | IMPLEMENTED |
| C44 | 3.8 | Seeded variations | ChaCha8 seed_from_u64; 7 strategies mode-tagged; atomic tx; seed in session; 9 tests (F010) | V | IMPLEMENTED |
| C45 | 3.8 | Config export/import | parameterized templates (F083) | I S | UNIMPLEMENTED |
| C46 | 3.7 | Byte diff engine | piece-anchored regions + context, identical-replace trimming (F007) | X | IMPLEMENTED |
| C47 | 3.7 | Structure diff engine | path-keyed node/field diff incl. moves (F007) | X | IMPLEMENTED |
| C48 | 3.7 | Search/filter | bytes, hex patterns, field predicates (F082) | I | UNIMPLEMENTED |
| C49 | 3.12 | Preview contract + limits | PreviewOutcome (success/partial/failed+issues), caps checked, clamp_dimensions/downscaled preview-only, 8 tests (F013) | I | IMPLEMENTED |
| C50 | 3.12 | catch_unwind boundary | catch_engine_panic + guarded_parse: panic→Issue, verbatim fallback tree, file-cap pre-check; no panic=abort (F012, 9 tests) | I | IMPLEMENTED |
| C51 | 3.3 | Field<->bytes switching | structural and raw views of same target | I || PARTIAL |
| C52 | 3.8 | Never overwrite input | explicit --in-place only | S | UNIMPLEMENTED |
