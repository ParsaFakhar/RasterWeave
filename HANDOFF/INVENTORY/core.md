# INVENTORY — core (format-independent)

Planned code: `crates/rasterweave-core/src/{document,tree,validation,log,ops,diff,session,vary,adapter,limits,preview}.rs` (F002–F013).
Spec refs: TASK.md 3.2–3.5, 3.8, 3.12; ARCHITECTURE.md §3–§7; S30 (piece table).
Ops legend: I=inspect R=read bytes S=set/replace N=insert D=delete U=duplicate O=reorder L=length/size B=bits T=truncate/extend V=seeded variations X=restore/compare. All ops flow through the core op-log (F006).
Status at Run 1: everything UNIMPLEMENTED (architecture phase; no product code exists).

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| C01 | A | Sniffing/magic registry | ordered sniffers, confidence, conflict report (multiple interpretations) | I | UNIMPLEMENTED |
| C02 | A | Forced adapter override | extension never authoritative | S | UNIMPLEMENTED |
| C03 | T | Byte replacement | arbitrary range, original preserved | I R S X | UNIMPLEMENTED |
| C04 | T | Bit modification | mask/value read-modify-write, before/after logged | I R B S X | UNIMPLEMENTED |
| C05 | T | Byte insertion | piece-table add buffer | N | UNIMPLEMENTED |
| C06 | T | Byte deletion | range delete | D | UNIMPLEMENTED |
| C07 | T | Byte duplication | range dup | U | UNIMPLEMENTED |
| C08 | T | Byte relocation | extract+move | I R O | UNIMPLEMENTED |
| C09 | T | Range replacement | hex/file input | S | UNIMPLEMENTED |
| C10 | T | Payload insertion/removal | structure-targeted via adapters | N D | UNIMPLEMENTED |
| C11 | T | File truncation/extension | pattern fill on extend | T | UNIMPLEMENTED |
| C12 | T | Range extraction | to file/stdout | R | UNIMPLEMENTED |
| C13 | T | No-decode editing | raw engine independent of parser | all | UNIMPLEMENTED |
| C14 | T | Hex/offset display | CLI hex + UI HexView | I | UNIMPLEMENTED |
| C15 | B | Unknown/trailing preservation | opaque nodes, verbatim spans | I R | UNIMPLEMENTED |
| C16 | C | Declared-vs-actual length audit | generic audit helper | I | UNIMPLEMENTED |
| C17 | D | Original<->current offset map | piece-boundary mapping both ways | I | UNIMPLEMENTED |
| C18 | E | Count consistency audit | generic declared-vs-actual | I | UNIMPLEMENTED |
| C19 | R | SHA-256 file identity | original+modified hashes in sessions | I | UNIMPLEMENTED |
| C20 | R | CRC32/Adler-32 helpers | shared by PNG/GIF-adjacent formats | I S | UNIMPLEMENTED |
| C21 | S | Dependency visibility | node relationships exposed in tree/diff | I | UNIMPLEMENTED |
| C22 | S | Cycle/chain caps | visited-set, hop limits | I | UNIMPLEMENTED |
| C23 | U | Malformed representation catalog | issues for all U items per format | I | UNIMPLEMENTED |
| C24 | V | Decoder dispatch contract | adapter preview + oracle selection | I | UNIMPLEMENTED |
| C25 | V | Allocation caps/layout | Limits struct, try_from guards | I | UNIMPLEMENTED |
| C26 | V | Streaming/incremental parse | F085 | I | UNIMPLEMENTED |
| C27 | V | Color-management hooks | ICC engine integration points | I | UNIMPLEMENTED |
| C28 | V | Thumbnail-generation boundary | explicit, never implicit | I | UNIMPLEMENTED |
| C29 | V | Frame-compositing contract | GIF/APNG/WebP/HEIF previews | I | UNIMPLEMENTED |
| C30 | V | Metadata-extraction contract | shared engines | I | UNIMPLEMENTED |
| C31 | V | Output serialization contract | materialize + policy fixups | I | UNIMPLEMENTED |
| C32 | V | Conversion/re-encode boundary | F084 explicit lossy warnings | I | UNIMPLEMENTED |
| C33 | V | SIMD/hwaccel notes | oracles use SIMD internally; own paths scalar-first | I | UNIMPLEMENTED |
| C34 | V | Error recovery/fallback | partial parse/preview + issues | I | UNIMPLEMENTED |
| C35 | 3.4 | Op-log + transactions | unlimited ops, atomic groups | all | UNIMPLEMENTED |
| C36 | 3.4 | Undo/redo/restore | log cursor + Restore op | X | UNIMPLEMENTED |
| C37 | 3.5 | Validity modes 1–4 | Preserve/Structural/Raw/Combined | S | UNIMPLEMENTED |
| C38 | 3.5 | Recalc policies | Recalculate/Preserve/Explicit per dependent class | S | UNIMPLEMENTED |
| C39 | 3.5 | Validation status display | always after parse/edit/export | I | UNIMPLEMENTED |
| C40 | 3.8 | Session schema v1 | JSON, schema_version, hashes, seed | I R S | UNIMPLEMENTED |
| C41 | 3.8 | Session save/load | serde round-trip | all | UNIMPLEMENTED |
| C42 | 3.8 | Replay + hash verification | force requires explicit warning | all | UNIMPLEMENTED |
| C43 | 3.8 | Session compare | op diff + byte diff | X | UNIMPLEMENTED |
| C44 | 3.8 | Seeded variations | ChaCha8, strategies, mode-tagged | V | UNIMPLEMENTED |
| C45 | 3.8 | Config export/import | parameterized templates (F083) | I S | UNIMPLEMENTED |
| C46 | 3.7 | Byte diff engine | regions + hex context | X | UNIMPLEMENTED |
| C47 | 3.7 | Structure diff engine | added/removed/changed nodes | X | UNIMPLEMENTED |
| C48 | 3.7 | Search/filter | bytes, hex patterns, field predicates (F082) | I | UNIMPLEMENTED |
| C49 | 3.12 | Preview contract + limits | RGBA8, caps, partial renders | I | UNIMPLEMENTED |
| C50 | 3.12 | catch_unwind boundary | secondary backstop only | I | UNIMPLEMENTED |
| C51 | 3.3 | Field<->bytes switching | structural and raw views of same target | I | UNIMPLEMENTED |
| C52 | 3.8 | Never overwrite input | explicit --in-place only | S | UNIMPLEMENTED |
