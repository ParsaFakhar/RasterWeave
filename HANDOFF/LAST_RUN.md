# LAST_RUN.md — Run 16 cut off by usage limit. Run 17 = finish F036 (4 known fixes).

## 0. Read first
- F035 bookkeeping is DONE and committed (87c56f5). F036's decoder + 18 tests are
  WRITTEN and compile; **14 pass / 4 fail**, all four causes diagnosed (§3). No F036
  records, no STATE update for F036, nothing of F036 committed.
- **decode.rs contains DEBUG SCAFFOLDING that must be deleted first (§3.0).** A
  `zz_debug_dump` test that ends in `panic!("debug")` and six `#[cfg(test)] eprintln!("DBG …")`
  blocks inside `decode_block`. Do not ship them.
- cwd = the WORKSPACE ROOT; the repo is at ./project. `cd project` works ONCE per shell
  call — a second `cd project` in the same call fails (cost Run 16 six calls). Use
  `(cd project && …)` subshells. Never pass a cwd argument.
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets` (zero warnings).
  RasterWeave does NOT run clippy/fmt — do not invent them. ONE gate is owed (§4).
- Commits are LOCAL; the user downloads + pushes (squashes into "run N"). Set git identity
  each clone. TASK.md sha256 must be 74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a
  (clean in runs 14/15/16). If drifted, restore from the newest clean commit in THIS clone.

## 1. Markers (one batch) + environment
- jpeg/decode.rs exists (~1929 lines, 19 `#[test]` incl. the debug one + 1 `#[cfg(feature="oracle-jpeg")]`);
  jpeg/mod.rs has `pub mod decode;`; jpeg/parse.rs has `fn preview(` + imports
  `document::Document` and `preview::{PreviewLimits, PreviewOutcome}`;
  formats/Cargo.toml has `zune-jpeg = { workspace = true, optional = true }` and
  `oracle-jpeg = ["dep:zune-jpeg"]`.
- STATE.json run=16, current_feature=F036, **features[F036].status is still TODO** — set
  IN_PROGRESS on resume (protocol requires it). DECISIONS ends at D033 (D034 is owed).
- TEST_PLAN headings are now "…Run 15 (2026-12-20, F034)" and "…(2026-12-20, F035)" —
  the Run-16 mislabel is already fixed; do not rename again.
- `bash ./init.sh` (long timeout or background; it ends with `cargo check -q`, so "init ok"
  means the workspace checks). cargo/rustc 1.100.1. `export PATH="$HOME/.cargo/bin:$PATH"`
  in EVERY call. No `ps`; a timed-out init leaves apt holding the dpkg lock — poll
  /proc/<pid> then re-run apt if curl/gcc are missing.

## 2. CONFIRMED in Run 16 — do NOT re-verify / re-read / re-derive
F035 (closed): scan-script model, T.81 G.1 audits, DQT/DHT/DAC dependency checks, DHP/EXP
pairing, guarded set_scan_params. 11 tests, 69 jpeg, 108 core + 324 formats. D033.
J21/J22 stay PARTIAL (expansion-factor geometry; DAC whole-table insert/delete).

F036 design — DECIDED, do not redesign (these go into D034):
- decode.rs is a SELF-CONTAINED tolerant marker walk, not tree-driven, so damaged files
  still render. Consistency with the structural parser is PROVEN by
  `walk_spans_match_the_structural_scan_map` (passes).
- Float separable 8×8 IDCT with a DC shortcut (`coef[0]/8`); integer/AAN deferred until
  measurement justifies it (ARCHITECTURE §15). Nearest/box upsampling; fancy deferred.
- Planes are pre-filled 128 (mid-gray) so undecoded regions render mid-gray; `partial` +
  an issue anchor mark where decoding stopped.
- Preview downscale is a power of two (1..64) chosen BEFORE allocation; plane bytes are
  budget-checked against `Limits::default().max_alloc` BEFORE allocating.
- Supported: SOF0/SOF1, 8-bit only. Progressive/arithmetic/lossless/hierarchical/DHP →
  `jpeg.decode.unsupported` naming the process. Issue codes: UNSUPPORTED, TRUNCATED,
  MALFORMED, TABLES, FRAME, SCRIPT, LIMITS (all `jpeg.decode.*`).
- Zero quant values are treated as 1. Sampling validated 1..=4 and ≤10 blocks/MCU.
- Oracle is behind the optional `oracle-jpeg` feature (D003/D009 pattern); zune-jpeg
  0.5.15 was ALREADY a workspace dep — only the formats-crate entry + feature are new.

API facts (do not re-read core):
- `PreviewImage::new(w,h,rgba,lim)` enforces caps + buffer length; `downscaled(lim)`;
  `PreviewOutcome{image:Option<PreviewImage>,partial,issues}` + success/partial/failed.
- Adapter preview pattern: `doc.materialize()` → `decode::preview_jpeg(&bytes, lim)`.
  Tests build documents with `Document::from_vec`.
- `Issue::new(severity,code,msg).at_target(...)`/`.at_span(...)`; Severity in
  rasterweave_core::validation. Integration tests see only dev-deps + lib; unit tests
  inside modules can use anything the crate depends on.

Test-encoder facts (already written in decode.rs::tests — reuse, do not rebuild):
- DC table: 12 symbols (0..=11), all length 4 → codes 0..11.
- AC table: 162 symbols, all length 8 → codes 0..161; symbols = [0x00 EOB, 0xF0 ZRL]
  then (run<<4|size) for run 0..15, size 1..10.
- DC-only block ⇒ level = 128 + DC/8 (quant 1). DC 800→228, DC 400→178,
  DC 100 with quant 2→153. Cb DC 1016 ⇒ Cb 255; with Y/Cr 128 ⇒ RGB (128,84,255).
  Adobe transform 0 ⇒ direct RGB: DC 0/800/−800 ⇒ (128,228,28).
- **MCU geometry:** 4:2:0 MCU covers 16×16 px. An 8×8 OR 16×16 image is ONE MCU.
  A 32×32 image is 2×2 = 4 MCUs. This matters for §3.3.

## 3. THE FOUR FIXES — diagnosed, do not re-debug
### 3.0 Delete the debug scaffolding FIRST
In jpeg/decode.rs remove: the whole `zz_debug_dump` test, and every
`#[cfg(test)] eprintln!("DBG …")` (six sites: dc-decode failure match, ac-decode failure
match, run-overflow, amplitude-bits-missing, the per-block dc_t print, the per-AC print).
Restore the plain `?` forms where the matches were introduced. `grep -n 'DBG\|zz_debug'`
must return nothing afterwards. (A stray `mod zz_debug { … tests_probe … }` was appended
and then removed; confirm it is gone.)

### 3.1 ROOT CAUSE of the three "entropy-coded data stopped at MCU 0/1" failures
`BitReader::fill()` and `BitReader::bits()` use INCOMPATIBLE bit alignments.
- `bits(n)` reads `(acc >> (nbits - n)) & mask` and masks acc to the low `nbits-n` bits:
  the window is RIGHT-aligned, the next bit always sits at `nbits-1`. This is correct.
- `fill()` does `acc |= b << (24 - nbits)`. That is only correct when filling from EMPTY
  (nbits 0→8→16→24 gives offsets 24,16,8,0). Refilling a PARTIALLY consumed window
  (any nbits in 1..=24) ORs the new byte on top of bits that are already occupied →
  corrupts the stream. All-zero bitstreams hide it (why the flat/DC-only tests pass).
FIX: append instead of position-insert —
    `self.acc = (self.acc << 8) | u32::from(b); self.nbits += 8;`
(keep the `while self.nbits <= 24` loop). Verify: from empty, acc=b, nbits=8, next bit at
7 = the byte's MSB ✔.
`align()` has the same mismatch: `acc <<= drop` is wrong for a right-aligned window.
FIX: drop the TOP `drop = nbits % 8` bits —
    `self.acc &= (1u32 << (self.nbits - drop)) - 1; self.nbits -= drop;`
(guard the shift; drop==0 ⇒ no-op). `take_restart()` zeroes acc/nbits, so it is fine.
This single fix should clear `restart_markers_reset_predictors`,
`non_interleaved_scans_decode_identically` and the decode part of
`truncated_scan_renders_partially`. Diagnose-by-reading, so CONFIRM with the existing
tests (cheap) rather than re-instrumenting.

### 3.2 Truncation is misclassified as MALFORMED
`report_scan_stop` picks TRUNCATED only when `data.is_empty()`. A cut tail is non-empty,
so it reports MALFORMED and `truncated_scan_renders_partially` fails its codes() assert.
FIX: classify by the READER state — pass `br.eof || br.marker.is_some()` (or a bool) into
report_scan_stop: end-of-data/marker ⇒ TRUNCATED, bad Huffman code ⇒ MALFORMED.

### 3.3 Two test premises are wrong (fix the tests, not the decoder)
- `stuffed_bytes_round_trip_through_the_bit_reader`: alternating 7/−5 coefficients do NOT
  produce an 0xFF byte, so `assert!(bytes.windows(2).any(|w| w==[0xFF,0x00]))` fails.
  Replace that assertion with a DIRECT reader test —
  `BitReader::new(&[0xFF,0x00,0xAB])`: bits(8)==Some(0xFF), bits(8)==Some(0xAB) —
  and keep the fixture decode assertion (succeeded && !partial).
- `restart_markers_reset_predictors`: it uses Fixture::rgb(16,16), which is ONE MCU, so
  DRI=1 never emits a restart marker and the `[0xFF,0xD0]` assertion cannot hold.
  Use **32×32** (4 MCUs) for both the plain and DRI builds; the DC ramp then spans the
  16 Y blocks. Comment "four MCUs of a 16×16 image" is wrong — 32×32 gives four.

## 4. Remaining F036 work — in order
1. §3.0 cleanup → §3.1 → §3.2 → §3.3. Dev loop:
   `(cd project && cargo test -p rasterweave-formats jpeg::decode)` — expect **18 green**.
2. ONE gate: `cargo test --workspace` (expect **108 core + 342 formats**) +
   `cargo check --workspace --all-targets`, zero warnings. No other full runs.
3. Oracle (optional but do it): `cargo test -p rasterweave-formats --features oracle-jpeg
   jpeg::decode`. The oracle test's zune-jpeg API calls (`.dimensions()`,
   `.output_colorspace().num_components()`) are UNVERIFIED — fix names from compiler
   errors or simplify to comparing RGB bytes within ±2. If it cannot be made to work
   quickly, keep it feature-gated and record it as unverified in TEST_PLAN.
4. Records: INVENTORY/jpeg.md **J38 → IMPLEMENTED** (lenient baseline decode + partial
   renders); J32/J33/J34 stay UNIMPLEMENTED (F037 coefficient/pixel/re-encode); J31 stays
   PARTIAL (arithmetic decode). Recount the shard (currently 24/9/5/1 = 39) and
   MUTATION_INVENTORY (currently 139/18/277/3 = 437). FORMAT_MATRIX JPEG decode cell +
   a "Update Run 16 (…, F036)" line. TEST_PLAN "## Checks performed — Run 16 (date)".
   DECISIONS **D034** (the design list in §2 + the fill/align bit-window convention).
   STATE.json: F036 DONE/passes, current_feature=F037, next_action. STATE.md rewritten.
5. Commit locally: "feat(jpeg): tolerant baseline Huffman decode, IDCT and preview (F036)".
6. Then F037 if budget remains — its own slice, its own gate.

## 5. NEXT ACTION
§3 fixes → §4 in order. Do not redo F001–F035. Do not re-verify §2. Do not re-instrument
decode_block — the bit-window bug is identified. One gate.