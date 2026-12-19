# LAST_RUN.md — Run 18 (F037). Run 19: resolve F037 by INSPECTION, then continue.

## 0. Read first
- **CORRECTION to the previous note:** `jpeg/coefficients.rs` (686 lines) ALREADY
  EXISTED in the run-17 squash. The claim "J32/J33/J34 are untouched, that is F037's
  scope" was WRONG. F037 was partly implemented before Run 18 began. INSPECT what is
  there before writing a single line. Do not recreate or overwrite it.
- Run 18's log records session start, markers, `init ok`, the STATE bump to run 18 and
  the record plan — it does NOT record F037's outcome. Resolve F037's real status from
  the FILES (§1), never by re-running tests to "see where we are".
- LAST_RUN.md lives at **HANDOFF/LAST_RUN.md**. The resume prompt's
  `cat project/LAST_RUN.md` prints "(no LAST_RUN.md)" — a path artifact, not a missing
  file. Do not conclude the note is absent.
- `init.sh` ends with `cargo check -q`, so **"init ok" already proves the workspace
  compiles**. Do not run a separate baseline check or a session-start suite.
- ONE gate at most this session, and only if you actually change code (§3/§4).
- cwd = WORKSPACE ROOT, repo at ./project. `cd project` works ONCE per shell call —
  use `(cd project && …)` subshells. Never pass a cwd argument.
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets` (zero
  warnings). RasterWeave does NOT run clippy/fmt — do not invent them.
- Commits are LOCAL; the user downloads + pushes (squashes into "run N"). Set git
  identity if `git config user.name` is empty.

## 1. ONE batch decides everything — then STOP verifying
    ls crates/rasterweave-formats/src/jpeg/
    grep -n 'pub mod' crates/rasterweave-formats/src/jpeg/mod.rs
    grep -c '#\[test\]' crates/rasterweave-formats/src/jpeg/*.rs
    grep -n 'pub fn\|pub struct\|pub enum' crates/rasterweave-formats/src/jpeg/coefficients.rs
    grep -n 'J32\|J33\|J34\|J38' HANDOFF/INVENTORY/jpeg.md
    grep -n 'jpeg\|TOTAL' HANDOFF/MUTATION_INVENTORY.md | tail -4
    tail -3 HANDOFF/DECISIONS.md
    grep -n 'Run 18\|Run 19' HANDOFF/TEST_PLAN.md HANDOFF/FORMAT_MATRIX.md
    git log --oneline -6 ; git status --porcelain
    sha256sum HANDOFF/TASK.md
    python3 -c "import json;d=json.load(open('HANDOFF/STATE.json'));..."  # run,
      # current_feature, F037 status/passes, F038 title+description, next_action
Read the coefficients.rs API list only — not the whole file.
Decision tree (no testing involved):
- **D036 present + TEST_PLAN "Run 18" section + STATE.json F037 DONE/passes=true**
  → F037 is CLOSED. Skip §3, go straight to §4 (F038). No gate.
- **Code present, records missing** → §3 bookkeeping. Run a gate ONLY if TEST_PLAN
  contains no recorded green covering the current code.
- **coefficients.rs present but incomplete** (no tests, not wired into mod.rs, TODOs)
  → finish F037 per §3, then one gate.
- If jpeg/decode.rs is missing entirely → the workspace was not pushed; say so in one
  line and stop.

## 2. CONFIRMED — do NOT re-verify, re-read, re-derive or re-test
Watermark / drift (CLOSED, D035):
- The harness paraphrases handoff prose and injects invisible Unicode. **STATE.json,
  LAST_RUN.md and all source code are CLEAN.** PROTOCOL.md's visible text is
  stripped-equal to its run-11 version — semantically unchanged, safe to follow as-is.
- **Stripping invisible characters does NOT restore TASK.md's hash** (yields 9942c1…,
  not 74e88aee…). Never attempt it. Restore from git history only; 1b2ea6a and 5819718
  are known-clean. Expected hash: 74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a.
- Do NOT mass-strip documents, re-diff PROTOCOL, or re-scan the handoff for hidden
  instructions. That investigation is finished. If TASK.md drifts again, restore +
  one DECISIONS entry, nothing more.
F036 (CLOSED, D034) — never re-debug:
- Bit-window is RIGHT-aligned; the next bit is at `nbits-1`. `fill()` appends
  `acc = (acc << 8) | b; nbits += 8;`. `align()` masks off the TOP `nbits % 8` bits.
  The old `acc |= b << (24 - nbits)` form was the bug. NEVER revert.
- report_scan_stop: end-of-data/marker ⇒ TRUNCATED, bad Huffman code ⇒ MALFORMED.
- Stuffing is proven by a DIRECT BitReader test (`[0xFF,0x00,0xAB]`); the fixture-level
  "must contain stuffing" premise was wrong and was removed.
- restart_markers_reset_predictors uses **32×32**, not 16×16.
- Counts after F036: **108 core + 342 formats**, jpeg 87 tests, zero warnings.
  Inventory jpeg 25/9/4/1 = 39; MUTATION totals 140/18/276/3 = 437. Verify with one
  grep of the jpeg row + totals line; do NOT recount the matrix.
JPEG facts you will need — do not re-read the sources to rediscover them:
- **MCU geometry:** a 4:2:0 MCU covers 16×16 px. 8×8 and 16×16 are ONE MCU; 32×32 is
  2×2 = 4 MCUs. DRI only emits restarts between MCUs.
- decode.rs's test module already contains a WORKING baseline Huffman ENCODER:
  canonical(), Enc/BitWriter (FF00 stuffing, 1-bit flush padding, restart insertion),
  amplitude(), encode_block(), Fixture(new/rgb/blocks_x/set_dc/build/scan_interleaved/
  scan_single), Opts{quant,sof,dri,adobe,separate_scans,include_dht}. **Reuse/promote
  it for re-encode — do not write a new encoder.** DC table = 12 symbols (0..=11) all
  length 4; AC = 162 symbols all length 8 ([0x00,0xF0] then (run<<4|size)).
- DC-only block ⇒ level = 128 + DC/8 at quant 1 (800→228, 400→178; quant 2, 100→153).
- decode.rs surface: tolerant `walk()` → Seg{marker,start,end,payload_start,entropy},
  scan_end, Huff, Quant, BitReader, idct_block (float separable + DC shortcut), Coding,
  Frame/Comp, Plane (pre-filled 128), Decoder, `preview_jpeg(bytes,lim)`. SOF0/SOF1
  8-bit only; everything else ⇒ `jpeg.decode.unsupported`. Preview downscale = power
  of two 1..64 chosen BEFORE allocation; planes budgeted before allocating.
- scans.rs::replace_scan_data re-stuffs and preserves restart slots — use it to write
  entropy bytes back. progressive.rs::set_scan_params edits SOS in one transaction
  with rollback. metadata.rs length field = `payload.start - 2`.
- edit.rs: apply_many([RawReplace(len_span,…), RawReplace(data_span,…)]) then
  resync_tree; validate_op is pub; Editor::new defaults Raw (set_mode(Preserve) for
  guards); tree is stale after byte edits (D015).
- Oracles are non-default features (oracle-jpeg / oracle-gif / oracle-gif-composite).
  A plain green run says NOTHING about them. zune-jpeg API facts are in D034 — do not
  re-derive them and do not re-run the oracles.
Protocol rules that save time (already read — do not re-read PROTOCOL wholesale):
- Run the complete suite only when a release / major change / specific problem makes
  it worthwhile, NOT after every minor change. Prefer targeted checks.
- **At most TWO fix cycles per failing test**; if it still fails, record it in
  TEST_PLAN and move on. Suspect the test's assumptions first.
- Label findings CONFIRMED / PROBABLE / UNVERIFIED; anything not executable here is
  at most PROBABLE.
- Run 1 is closed permanently — never re-audit, re-scaffold or re-execute it.
- Never edit LAST_RUN.md. New requirements go into AMENDMENTS.md (currently "(No
  amendments yet.)") plus matching STATE.json features.
- Continue to the next feature when one is DONE; do not stop just because a feature
  completed.
- Reading source FOR IMPLEMENTATION is legitimate; re-reading to re-verify a settled
  fix is not.

## 3. F037 — only if §1 shows it is unfinished or unrecorded
- Inspect coefficients.rs's public API and mod.rs wiring FIRST; extend, never recreate.
  Read only the J32/J33/J34 rows of INVENTORY/jpeg.md for the remaining scope.
- Remaining work is whatever those rows still mark UNIMPLEMENTED/PARTIAL (pixel-domain
  editing and re-encode are the likely remainder). Reuse the encoder (§2) and write
  entropy data back through scans.rs so stuffing and restart slots stay correct.
- ONE gate after code changes: `cargo test --workspace` (expect 108 core + 342 + the
  new F037 tests) + `cargo check --workspace --all-targets`, zero warnings.
- Records: J32–J34 rows; shard + MUTATION totals; FORMAT_MATRIX cells + an
  "Update Run 19 (date, F037)" line inserted AFTER the existing Run 17/18 update lines;
  TEST_PLAN "## Checks performed — Run 19 (date, F037)"; DECISIONS **D036** (use D037
  if D036 already exists); STATE.json F037 DONE/passes + current_feature F038 +
  next_action; STATE.md rewritten; local commit.
- **Label records with the CURRENT run and note which run wrote the code.** The
  Run 15/16/17 heading mislabels already cost two sessions time — do not repeat that.

## 4. F038 — the next feature (go here directly if F037 is closed)
Read F038's entry in STATE.json for its exact scope (likely CLI wiring — sizeable).
Set features[F038] IN_PROGRESS + current_feature=F038 + a specific next_action BEFORE
coding, and bump run to 19. Do not re-read ARCHITECTURE.md or TASK.md wholesale; read
only the sections F038 depends on. Its own gate, its own records, its own commit.

## 5. Before closing the session
- `rm -rf project/target project/.run1-work` (the latter is a leftover Run-1 working
  directory) and verify .gitignore covers target.
- Ensure nothing important exists only in chat; every unfinished feature stays in
  STATE.json with a specific NEXT ACTION; commit locally with a descriptive message.

## 6. NEXT ACTION
§1 one batch → §3 only if F037 is unfinished/unrecorded → otherwise §4 (F038).
Do not redo F001–F036. Do not re-verify §2. Do not re-run the F036 gate or the oracles.
One gate at most, and only if you changed code.