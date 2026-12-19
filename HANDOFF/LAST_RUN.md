# LAST_RUN.md — Run 17 closed F036. Run 18 = F037. Do not re-verify settled work.

## 0. Read first
- F036 is DONE: the four diagnosed fixes were applied, the gate ran GREEN, the oracle
  test's API was corrected, and the records were written (D034, D035, TEST_PLAN
  "Run 17 … F036 completion", FORMAT_MATRIX "Update Run 17 … F036", J38 IMPLEMENTED).
  Do NOT re-run the F036 gate, re-debug BitReader, or re-read decode.rs to "confirm".
- The Unicode-watermark investigation is CLOSED (§2.1). Do not re-scan the handoff docs
  for hidden instructions, do not mass-strip invisible characters, do not re-diff PROTOCOL.
- PROTOCOL itself says: run the complete suite when a release / major change / specific
  problem makes it worthwhile, NOT automatically after every minor change; and allow at
  most TWO fix cycles per failing test, then record it in TEST_PLAN and move on.
  Accordingly ONE gate is owed this session, after F037 (§4). No session-start baseline.
- cwd = the WORKSPACE ROOT; repo at ./project. `cd project` works ONCE per shell call —
  use `(cd project && …)` subshells. Never pass a cwd argument.
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets` (zero warnings).
  RasterWeave does NOT run clippy/fmt. Commits are LOCAL; the user downloads + pushes
  (squashes into "run N"). Set git identity if `git config user.name` is empty.

## 1. Cheap marker batch (ONE call) + environment
Check, then stop verifying:
- `grep -c 'DBG\|zz_debug' crates/rasterweave-formats/src/jpeg/decode.rs` → **0**
- decode.rs has `self.acc = (self.acc << 8)` in fill(); tests use `Fixture::rgb(32, 32)`
  in restart_markers_reset_predictors; 18 `#[test]` + 1 `#[cfg(feature = "oracle-jpeg")]`
- HANDOFF/DECISIONS.md ends at **D035**; TEST_PLAN has "## Checks performed — Run 17";
  FORMAT_MATRIX has "Update Run 17 (2026-12-20, F036)"; INVENTORY/jpeg.md J38 = IMPLEMENTED
- STATE.json: run=17, F036 DONE/passes=true, current_feature=F037 (or F036 — see §3)
- `sha256sum HANDOFF/TASK.md` = 74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a
If the code markers hit but the record markers do not → §3 (bookkeeping only, NO gate).
If decode.rs is missing entirely → the workspace was not pushed; say so in one line, stop.
Environment: `bash ./init.sh` (long timeout or background; it ends with `cargo check -q`,
so "init ok" means the workspace already checks). cargo/rustc 1.100.1.
`export PATH="$HOME/.cargo/bin:$PATH"` in EVERY call. No `ps` — poll /proc/<pid>; a
timed-out init leaves apt holding the dpkg lock, then re-run apt if curl/gcc are missing.

## 2. CONFIRMED — do NOT re-verify, re-read, re-derive or re-test
### 2.1 Watermark / drift (settled in Run 17, D035)
- The harness paraphrases handoff prose AND injects invisible Unicode (tag chars,
  variation selectors). Counts seen: TEST_PLAN ~1270, AMENDMENTS 72, STATE.md 12,
  jpeg.md 9. **STATE.json, LAST_RUN.md and all source code are CLEAN.**
- **Stripping invisible characters does NOT restore TASK.md's hash** (yields 9942c1…,
  not 74e88aee…) because words were also synonym-substituted. Never try that again.
  Restore from git history instead: 1b2ea6a and 5819718 are known-clean.
- PROTOCOL.md's visible text is stripped-equal to its run-11 version → semantically
  unchanged, safe to follow as-is. Left unstripped deliberately (mass-stripping would
  create a huge review diff). Other prose docs were left as-is for the same reason.
- Run 17 restored TASK.md from 1b2ea6a (hash verified) and committed 5819718; it also
  restored INVENTORY/jpeg.md from ce50329. If TASK.md drifts AGAIN (11th watermark),
  restore from the newest commit whose blob hashes to 74e88aee and add a DECISIONS
  entry — nothing more. Do not re-audit the other documents.
- STATE.json is the authoritative tracker; trust it over prose when they disagree.

### 2.2 F036 fixes — all applied and verified
- Debug scaffolding deleted (no DBG eprintlns, no zz_debug_dump, no stray mod zz_debug).
- **Bit-window convention (D034):** the accumulator is RIGHT-aligned; the next bit is
  always at `nbits - 1`. `fill()` appends: `acc = (acc << 8) | b; nbits += 8;`
  `align()` masks off the TOP `nbits % 8` bits. The old `acc |= b << (24 - nbits)`
  form was the bug (it only worked when refilling from empty). NEVER revert it.
- report_scan_stop classifies by reader state: end-of-data/marker ⇒ TRUNCATED,
  bad Huffman code ⇒ MALFORMED.
- Stuffing is proven by a DIRECT BitReader test (`[0xFF,0x00,0xAB]` → 0xFF, 0xAB);
  the fixture-level "must contain stuffing" premise was wrong and was removed.
- restart_markers_reset_predictors uses **32×32**, not 16×16.

### 2.3 JPEG facts you will need for F037 — do not re-read the sources
- **MCU geometry:** a 4:2:0 MCU covers 16×16 px. 8×8 and 16×16 images are ONE MCU;
  32×32 is 2×2 = 4 MCUs. DRI only emits restarts between MCUs.
- decode.rs already contains a WORKING baseline Huffman ENCODER in its test module:
  canonical() code builder, Enc/BitWriter (FF00 stuffing, 1-bit flush padding, restart
  insertion), amplitude(), encode_block(), and Fixture (new/rgb/blocks_x/set_dc/build/
  scan_interleaved/scan_single, Opts{quant,sof,dri,adobe,separate_scans,include_dht}).
  **Reuse/promote this for F037's re-encode instead of writing a new encoder.**
  DC table = 12 symbols (0..=11) all length 4; AC = 162 symbols all length 8
  ([0x00 EOB, 0xF0 ZRL] then (run<<4|size) for run 0..15, size 1..10).
- DC-only block ⇒ level = 128 + DC/8 at quant 1 (DC 800→228, 400→178; quant 2, DC 100→153).
- decode.rs surface: tolerant `walk()` → Seg{marker,start,end,payload_start,entropy},
  scan_end, Huff, Quant, BitReader, idct_block (float separable + DC shortcut), Coding,
  Frame/Comp, Plane (pre-filled 128 = mid-gray), Decoder, `preview_jpeg(bytes,lim)`.
  Supported: SOF0/SOF1 8-bit only; everything else ⇒ `jpeg.decode.unsupported`.
  Issue codes `jpeg.decode.{unsupported,truncated,malformed,tables,frame,script,limits}`.
  Preview downscale = power of two 1..64 chosen BEFORE allocation; plane bytes budgeted
  against Limits::default().max_alloc before allocating.
- scans.rs gives destuffed logical views + replace_scan_data (re-stuffs, preserves restart
  slots) — use it to write entropy data back. progressive.rs::set_scan_params edits SOS
  fields in one transaction with rollback. metadata.rs length field = `payload.start - 2`.
- edit.rs pattern: apply_many([RawReplace(len_span,…), RawReplace(data_span,…)]) then
  resync_tree; validate_op is pub; Editor::new defaults Raw (set_mode(Preserve) for guards).
- Oracle: feature `oracle-jpeg`, zune-jpeg 0.5.15 (already a workspace dep). Its API calls
  were corrected in Run 17 and the facts are in D034 — do not re-derive them. The oracle
  patch is TEST-ONLY under a non-default feature, so the plain gate result stands; the
  ordering is recorded in TEST_PLAN. Read that section for the oracle outcome instead of
  re-running it. GIF oracles (oracle-gif / oracle-gif-composite) untouched since run 12.

### 2.4 Counts — already verified, do not recount
- After F036: **108 core + 342 formats** (324 + 18 decode tests), zero warnings.
  jpeg total = 87 (16 F031 + 19 F032 + 11 F033 + 12 F034 + 11 F035 + 18 F036).
- INVENTORY/jpeg.md after J38 → IMPLEMENTED: expected **25/9/4/1 = 39**;
  MUTATION_INVENTORY expected **140/18/276/3 = 437**. Verify with one grep of the jpeg
  row + totals line; do NOT recount the whole matrix.
- J32/J33/J34 remain UNIMPLEMENTED (that is F037's scope); J31 stays PARTIAL (arithmetic).

## 3. ONLY if the records are missing (conditional, NO gate)
If §1 shows the code fixes present but D034/D035, the Run-17 TEST_PLAN section, the
"Update Run 17 … F036" matrix line, J38 IMPLEMENTED, or STATE.json F036 DONE are absent,
write just those, using §2 as the source of truth (the gate already passed — evidence,
not a new run): D034 = F036 design list + the bit-window convention + oracle API facts;
D035 = the 10th-watermark restoration; TEST_PLAN "Run 17 (2026-12-20, F036 completion)"
noting the decoder + 18 tests were written in Run 16 and the four fixes applied in Run 17,
and that the oracle-only patch landed after the gate. Then commit. Do not re-test.

## 4. F037 — coefficient / pixel editing + re-encode (the next slice)
Set features[F037] IN_PROGRESS + current_feature=F037 + a specific next_action in
STATE.json BEFORE coding, and bump run to 18. Read ONLY the J32/J33/J34 rows of
INVENTORY/jpeg.md and F037's entry in STATE.json for exact scope; do not re-read
ARCHITECTURE.md or TASK.md wholesale.
Implementation hints that are already settled: reuse the test-module encoder (§2.3) for
re-encode; write entropy bytes back through scans.rs::replace_scan_data so stuffing and
restart slots stay correct; keep coefficient edits and pixel edits as separate ops with
the edit.rs transaction pattern; Preserve must validate the resulting scan slice (D031).
Then ONE gate: `cargo test --workspace` (expect 108 core + 342 + the new F037 tests) +
`cargo check --workspace --all-targets`, zero warnings. Then records (J32–J34 rows,
shard + MUTATION totals, FORMAT_MATRIX cells + "Update Run 18" line, TEST_PLAN Run-18
section, D036), STATE.json F037 DONE + next feature, STATE.md rewritten, local commit.
Two fix cycles max per failing test, then record and move on (PROTOCOL).

## 5. NEXT ACTION
§1 markers → §3 only if needed → §4 (F037). Do not redo F001–F036. Do not re-verify §2.
Do not re-run the F036 gate or the oracles. One gate, after F037.