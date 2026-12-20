# ARCHITECTURE — RasterWeave implementation blueprint

Run 1 (2026-12-11). Source-backed design for implementation sessions.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Decisions link to DECISIONS.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃md (Dxxx), evidence to SOURCES.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪md (Sxx). Update only on material design change;︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ never erase decision history.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪

## 1. Repository assessment and constraints

- SOURCE: none — repository was empty;︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ no legacy code,‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ no migration needed (D001). Everything is greenfield Rust.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪
- Sandbox: headless Linux; no GUI runtime (UI is at most PROBABLE here);︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ cold builds are slow;​​​​​​​​​​​​​​​​​​ Rust/curl absent at session start (init.﻿sh installs them);︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ network to crates.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿io/rustup confirmed working in Run 1.︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆
- Hard invariants from TASK.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬md 3.⁭12 (D012): lossless parse/serialize round-trip, original bytes preserved,︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ forbid(unsafe_code), checked arithmetic, allocation/recursion caps, lenient-decoding separation, seeded reproducibility (ChaCha8), generated fixtures only.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄

## 2. System overview

```
rasterweave-cli ─┐
                 ├─► rasterweave-formats ─► rasterweave-core
rasterweave-ui ──┘        (adapters)            (engine)
```

- **rasterweave-core**: `Document` (original bytes + edit log + piece table),⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ `StructureTree`/`Span`/`FieldValue`,⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ mutation ops, validation, diff, session save/replay/compare, seeded variation, limits, preview contract. No format knowledge.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌
- **rasterweave-formats**: one module per format (`png`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `jpeg`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `gif`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `bmp`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `tiff`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `exif`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `webp`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `ico`,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `isobmff` (heif/avif), `jxl`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `jp2`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `jbig2`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `tga`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `pnm`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `qoi`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `hdr`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `psd`,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ `dds`),‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ each with `parse.rs` (lossless structural parse),︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ `fields.rs` (field schema + edit/serialize), `decode.rs` (tolerant decoder and/or oracle bridge).︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ Shared metadata engines: `exif` (TIFF-IFD based, reused by JPEG/TIFF/WebP/PNG/HEIF), `icc`,‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ `xmp`,‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ `iptc`.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪
- **rasterweave-cli**: clap 4 subcommands exposing every engine capability;‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ primary headless verification surface (D006).
- **rasterweave-ui**: egui/eframe 0.38 (D005), same core APIs;‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ out of `default-members`;⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ WASM-compatible.

Public boundary rules: formats depends on core;‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ cli/ui depend on both;⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ core never depends on formats (adapter registry lives in formats;⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ core defines the trait).⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ Oracle decoder crates are optional cargo features per adapter (D003/D009).

## 3. Core data model (ownership, spans, edits)

```rust
pub struct Document {
    original: Arc<[u8]>,          // immutable, never mutated (3.12)
    add: Vec<u8>,                 // append-only insert buffer
    log: EditLog,                 // authoritative ordered MutationOps (D002)
    cursor: usize,                // undo/redo position in log
    pieces: Vec<Piece>,           // derived view; rebuilt from log prefix
    tree: Option<StructureTree>,  // parsed view of CURRENT bytes (adapter-owned)
    format: AdapterId,
}
pub struct Piece { source: PieceSource /*Original|Add*/, start: u64, len: u64 }
pub struct Span { pub start: u64, pub len: u64 }   // original-byte coordinates
pub struct Node {
    pub id: NodeId, pub kind: NodeKind, pub label: String,
    pub span: Span,                    // source span in ORIGINAL bytes (3.12)
    pub children: Vec<NodeId>,
    pub fields: Vec<Field>,
    pub flags: NodeFlags,              // unknown | malformed | trailing | reserved…
}
pub struct Field { pub name: String, pub ty: FieldTy, pub span: Span, pub value: FieldValue }
pub enum FieldValue { U8(u8), U16(u16), U32(u32), U64(u64), I64(i64), F32(f32), F64(f64),
                      Bytes(Vec<u8>), Text(String), Enum { raw: u64, name: Option<String> },
                      Bits { raw: u64, width: u8 }, Array(Vec<FieldValue>) }
```

- All offsets/lengths are `u64` in the model;︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ convert with `usize::try_from` at buffer access (WASM 32-bit, D012). Every arithmetic on parsed/written values is `checked_*`;​​​​​​​​​​​​​​​​​​ overflow is a validation error,⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ never clamped.
- **Edit representation (D002, S30):** ops are authoritative;︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ the piece table is a derived materialization plan.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ Undo/redo moves `cursor` and rebuilds pieces (cheap: O(pieces)). Export walks pieces → `Vec<u8>`.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ Original is never touched;‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ "restore original value" is an op referencing the original span.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊
- **Offset mapping:** `OffsetMap` (piece boundaries) maps original↔current coordinates both ways,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ so a field selected structurally can be shown in the hex view of either representation (3.​3 engine interop).︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌
- **Bit edits:** modeled as read-modify-write byte ops with before/after recorded; bit-level UI maps to these.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌
- **Reparse/resync:** after structural edits the adapter re-parses current bytes into a fresh tree;‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ node ids are stable paths (e.g. `png/chunk[3]/IHDR.width`) so history and sessions survive reparse.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ Unknown/unparsed regions become `Opaque` nodes with verbatim spans — never dropped.

## 4. Format adapter interface

```rust
pub trait FormatAdapter {
    fn id(&self) -> AdapterId;                       // "png@1"
    fn sniff(&self, head: &[u8]) -> Sniff;           // confidence + notes
    fn parse(&self, bytes: &[u8], limits: &Limits) -> ParseOutcome; // total: tree + issues
    fn serialize(&self, doc: &Document) -> Result<Vec<u8>, SerializeError>; // = materialize + fixups per policy
    fn apply(&self, doc: &mut Document, op: &MutationOp, policy: &RecalcPolicy)
        -> Result<OpOutcome, MutationError>;
    fn preview(&self, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome; // best-effort
}
pub struct ParseOutcome { pub tree: StructureTree, pub issues: Vec<Issue> } // never panics on input
```

- `parse` is **total**: malformed regions become `Opaque`/`Malformed` nodes plus `Issue`s; parsing never requires a successful decode (3.12).
- Round-trip invariant per adapter: `serialize(parse(bytes)) == bytes` for unmodified input,⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ checked on a generated fixture (one smoke check each).⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪
- Registry: ordered sniffers; conflicting matches are reported (category S "multiple interpretations"), user can force an adapter.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ Sniffing uses magic + structural plausibility,‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ never file extension alone.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍
- Serialization strategy: materialize pieces; then apply *policy-driven* fixups only (CRC/length/offset recalc when requested).⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ Default policy for raw mode: touch nothing. Never silently normalize (3.5).

**Implementation note (run 3, F011, D016):** the shipped trait takes `&Editor`/`&mut Editor` for `serialize`/`apply` (log stays authoritative;⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ `apply` returns `Option<OpOutcome>`,⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ `None` = generic-engine fallback). The generic registry mechanism is `core::adapter::AdapterRegistry`;‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ the populated registry is `formats::registry::default_registry()`.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ `Limits`/`PreviewLimits` types exist with spec defaults;︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ enforcement (F012) and dispatch/clamping (F013) complete them. The sketch above is retained as decision history.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌

## 5. Mutation model, transactions, sessions

- `MutationOp` variants: `SetField{target, value}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `RawReplace{range, bytes}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `RawInsert{at, bytes}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `RawDelete{range}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `Bits{range, mask, value}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `InsertNode{parent, index, template}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `DeleteNode`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `DuplicateNode`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `ReorderNode{from,to}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `Truncate{range,new_len}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `Extend{range,pattern}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `Extract{range}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `Relocate{range,to}`,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ `Restore{target}`.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ Each records before/after bytes/values, order, and optional seed.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ Unlimited ops per session (3.4).
- Transactions: group ops atomically (`begin/commit/rollback` = log segment); undo/redo is cursor movement;︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ validation runs after each commit.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉
- Validity modes (3.5): `Preserve` (format-correct; dependent values recalculated),︇ `Structural` (keep structure, allow controlled inconsistencies),⁢ `Raw` (arbitrary bytes), `Combined`.︃ `RecalcPolicy` per dependent class: `Recalculate | Preserve | Explicit(value)` — e.⁫g.⁮ PNG CRC,⁠ chunk lengths, RIFF size, TIFF strip offsets,⁮ ICO entry offsets.​
- Session file (D007), JSON, `schema_version: 1`:

```json
{ "schema_version": 1,
  "app": {"name":"rasterweave","version":"0.1.0"},
  "original": {"sha256":"…","len":1234,"adapter":"png@1"},
  "modified": {"sha256":"…","len":1240},
  "seed": 42,
  "ops": [{"seq":1,"kind":"set_field","target":"IHDR.width",
           "before":{"u32":32},"after":{"u32":64},
           "mode":"structural","recalc":{"chunk_crc":"recalculate"}}],
  "validation": {"status":"warnings","issues":[]} }
```

- Replay: verify original hash (or explicit `--force` with warning), re-apply ops in order,‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ compare resulting hash.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ Session compare = op-list diff + byte diff.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ Config export/import (F083) = parameterized op templates portable across files.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍
- Seeded variation (F010): `ChaCha8Rng::seed_from_u64` (D011); strategies: field jitter, enum sweep, chunk shuffle/dup/drop, bit flips, payload corruption — each tagged with validity mode so generated malformations are controlled and reproducible.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿

## 6. Validation, errors, resource limits

- `Issue { severity: Error|Warning|Info, code, node/span, message }`; `ValidationReport` always produced after parse/edit/export (3.5 "always display status"). Errors are values (`thiserror`), never panics (D012).
- `Limits` (hard ceilings, configurable downward): max file 1 GiB;⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ single allocation from declared size ≤ 256 MiB;︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ node count ≤ 1<<20;‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ recursion depth ≤ 64;︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ reference-chain hops ≤ 4096 (cycle detection via visited set);︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ inflate output ≤ 512 MiB.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ `PreviewLimits`: max side 8192,⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ max pixels 16.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫7M,︅ output ≤ 64 MiB — clamping allowed here only (3.12).
- Engine boundary wraps adapter calls in `catch_unwind` as a secondary backstop;⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ a caught panic becomes an `Issue`,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ never a crash;⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ dev profile keeps unwinding.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌

## 7. Decoding and preview strategy (D003, D010)

Inspection/structural parsing/raw editing/export NEVER depend on decode success.​​​​​​​​​​​​​​​​​​ Preview = best-effort tolerant decode → RGBA8 (or report failure with issues).⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ Pixel/sample editing requires decoded samples:

| format | tolerant decode path | oracle (valid files / differential) |
|---|---|---|
| BMP, ICO(BMP), TGA, PNM, QOI, HDR | own decoder (simple, F026/F056/F075–F078) | image crate (optional) |
| PNG | own tolerant inflate wrapper + scanline/Adam7 reconstruction (F019) | png 0.18 |
| GIF | own tolerant LZW (F029) | gif 0.14 / weezl |
| TIFF | own uncompressed/PackBits/LZW/Deflate paths (F051) | tiff 0.11 |
| JPEG | own tolerant baseline Huffman+IDCT (F036); coefficients editable (F037) | zune-jpeg 0.5 |
| WebP | own tolerant VP8L first; VP8 via oracle initially (F046) | image-webp 0.2 |
| AVIF/HEIC | strategy feature F066; evaluate rav1d (S31) build cost; oracle-only until then | rav1d candidate |
| JPEG XL | jxl-oxide oracle preview (F069); own structural parse independent | jxl-oxide 0.12 |
| JPEG 2000 | strategy feature F072; no pure-Rust decoder known — document | none yet |
| JBIG2 | strategy feature F074; MQ arithmetic decode feasibility | none yet |
| PSD/DDS | structural-first; composite/BCn decode best-effort (D013) | none |

Lenient decoders emit partial results + issues (e.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭g.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ truncated IDAT → render decoded rows,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ mark rest). Re-encoding after pixel edits is explicit and format-specific (PNG filters/zlib params, GIF LZW, JPEG quality/tables); never implicit (3.1: decode→re-encode is not preservation).⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭

## 8. CLI surface (F038–F041, F082)

`rasterweave <cmd>`: `info` (sniff/format), `tree` (structure dump, `--json`), `hex` (range dump), `get`/`set` (field by path), `raw replace|insert|delete|bits|extract|move|truncate|extend`, `struct insert|delete|dup|reorder`, `validate`, `diff` (byte+structure, original vs modified), `preview` (write PNG of best-effort decode), `mutate` (seeded variations), `session save|replay|compare|export|import`, `export` (write modified bytes; never overwrites input unless `--in-place` explicit). All commands accept `--mode` and `--recalc` policies; `--json` machine output for verification.

## 9. UI architecture (F057–F062)

eframe app, docked panes: StructureTree (hierarchical, search/filter), FieldInspector (typed editor + raw bytes of field,︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ cross-highlight with hex),︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ HexView (offsets/hex/ASCII, selection, bit editor), Preview (best-effort decode, original vs modified side-by-side),⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ History (op list, undo/redo, session save/load), Validation (issues list), Diff. All panes call the same core `Document` API as the CLI — no logic in the UI layer.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ WASM: 32-bit usize guards already in core;⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ file load via dialog/bytes (no std fs),⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ no threads by default;‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ glow renderer for web compatibility.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ GUI runtime checks are user-local (TEST_PLAN).

## 10. Dependencies (versions verified 2026-12-11,⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ S04)

| crate | ver | role | why / alternative |
|---|---|---|---|
| thiserror | 2.0.21 | typed errors | vs anyhow (opaque) |
| serde + serde_json | 1.0.230 / 1.0.157 | sessions, JSON output | D007 |
| sha2 | 0.11.3 | content hashes | RustCrypto, maintained |
| rand_chacha | 0.10.0 | ChaCha8 seeds | D011 (spec) |
| flate2 (rust_backend) | 1.1.11 | zlib | miniz_oxide 0.9 safe Rust; D008 |
| weezl | 0.2.1 | LZW oracle | GIF/TIFF; own tolerant path still needed |
| clap | 4.6.10 | CLI | D006 |
| png / zune-jpeg / gif / tiff / image-webp | 0.18.1 / 0.5.15 / 0.14.2 / 0.11.3 / 0.2.5 | oracles, optional features | D003 |
| jxl-oxide | 0.12.6 | JXL oracle | pure Rust (S19/S32) |
| egui/eframe | 0.38.0 | UI (MSRV 1.95) | D005 |
| bytemuck | 1.25.2 | pixel buffer casts | safe, zero-cost |
| proptest | 1.12.0 | optional property tests | F088 |
| exr | 1.74.3 | optional OpenEXR | F080, D013 |
| image | 0.25.10 | optional differential only | F089 |

All with `default-features = false` + explicit features (D009). `qoi` crate rejected (unmaintained since 2022);︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ own QOI impl (F077). No rayon/async/unsafe without a measured need (§12).

## 11. Toolchain and platforms

- Edition 2024, resolver "3" (D004, S01–S03); stable toolchain via init.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋sh (channel 2026-11-27, S05; exact version in TEST_PLAN). Workspace `rust-version = "1.88"`;︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ ui crate `1.95`.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉
- `[profile.dev] debug = false`;︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ ui excluded from default-members (D009).
- Targets: native Linux (primary verification), macOS/Windows (supported by deps,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ unverified here), wasm32-unknown-unknown (UI; 32-bit usize is why all model offsets are u64 + try_from).

## 12. Performance and concurrency (deliberate deferrals)

- Single-threaded engine first;⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ parse is O(bytes) with lazy payload nodes (payload bytes referenced by span,‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ not copied).
- Piece table rebuild O(pieces); materialize O(output). Fine for image-sized files.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂
- Deferred until measurement justifies: rayon for preview/decode, SIMD (oracles already use it internally),︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ mmap for huge files (F085 streaming), async (no need identified).‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ Record any adoption in DECISIONS.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂

## 13. Roadmap and risks

Full ordered feature list lives in STATE.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈json (89 features; tiers per PROTOCOL).⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ Sequence: core (F002–F013) → PNG (F014–F023) → BMP (F024–F026) → GIF (F027–F030) → JPEG (F031–F037) → CLI (F038–F041) → Tier 2 (WebP/TIFF/EXIF/ICO/UI) → Tier 3 (ISOBMFF/JXL/JP2/JBIG2/extras/cross-cutting) → reconciliation + release (F086/F087).

Major risks: (1) tolerant inflate/LZW correctness on malformed streams — mitigate with oracle differential on valid fixtures + targeted malformed fixtures;⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ (2) JPEG entropy/IDCT implementation size — baseline-only first, progressive decode later,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ coefficients editable before full pixel path;‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ (3) ISOBMFF offset repair after edits (iloc extents, mdat) — policy-driven recalc, explicit validation; (4) egui MSRV 1.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎95 vs sandbox toolchain — init.︇sh installs current stable,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ verify at F057;⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ (5) WASM memory limits — preview caps already hard;︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ (6) jxl-oxide strictness on mutated files — structural parse independent (D010).
