# LAST_RUN.md — Run 20 closed F040 + F041. Run 21: resolve F041 records by inspection, then F042.

## 0. Read first
- F040 is DONE. Its code + 11 tests were written in Run 19 before cutoff; Run 20 verified
  them (ONE fix cycle) and recorded them. Do NOT re-run the F040 gate or re-debug Set/Struct.
- F041 is IMPLEMENTED and its gate ran GREEN: **108 core + 368 formats + 54 cli = 530**,
  zero warnings. Run 20 was moving into F041 records/cleanup when cut off. Resolve whether
  D042/STATE landed by INSPECTION (§1), never by re-running tests to "see where we are".
- `init.sh` ends with `cargo check -q`, so **"init ok" already proves the workspace compiles**.
  No session-start baseline, no exploratory suite run.
- ONE gate at most this session, and only if you actually change code (§3/§4).
- cwd = WORKSPACE ROOT, repo at ./project. **Never pass a cwd argument to the shell tool.**
  `cd project` works ONCE per call — use `(cd project && …)` subshells.
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets` (zero warnings).
  RasterWeave does NOT run clippy/fmt — do not invent them.
- Commits are LOCAL; the user downloads + pushes (squashes into "run N"). Set git identity
  if `git config user.name` is empty.

## 1. ONE batch decides everything — then STOP verifying
    (cd project && git log --oneline -6 ; git status --porcelain)
    tail -4 HANDOFF/DECISIONS.md                 # expect D040 drift, D041 F040, D042 F041?
    grep -n 'Run 20' HANDOFF/TEST_PLAN.md HANDOFF/FORMAT_MATRIX.md
    sha256sum HANDOFF/TASK.md
    grep -c '#\[test\]' crates/rasterweave-cli/src/tests.rs   # expect 54 if F041 code present
    python3 -c "import json;d=json.load(open('HANDOFF/STATE.json'));..."
      # run, current_feature, F040/F041/F042 status+passes, F042 description, next_action
Decision tree (no testing involved):
- **D042 present + TEST_PLAN Run-20 F041 section + STATE.json F041 DONE/passes=true**
  → F041 CLOSED. Go straight to §4 (F042). No gate, no bookkeeping.
- **54 cli tests present but F041 records missing** → §3 (bookkeeping only, NO gate).
- **F041 code incomplete** (tests < 54 or session/mutate/preview missing) → finish per
  STATE.json next_action, targeted cli tests, then ONE gate.
- If crates/rasterweave-cli has no commands at all → workspace not pushed; say so, stop.
Environment: `bash ./init.sh` (long timeout or background). cargo/rustc 1.100.1.
`export PATH="$HOME/.cargo/bin:$PATH"` in EVERY call. No `ps` — poll /proc/<pid>; a
timed-out init leaves apt holding the dpkg lock, then re-run apt if curl/gcc are missing.

## 2. CONFIRMED — do NOT re-verify, re-read, re-derive or re-test
Counts (already verified — do not recount):
- **108 core + 368 formats + 54 cli = 530 tests, zero warnings.**
- Gate history: F038 = 495 (cli 19); F039 = 506 (cli 30); F040 = 517 (cli 41);
  F041 = 530 (cli 54). All green on the recorded runs.
F040 — CLOSED (D041). Code written Run 19, verified Run 20. Settled fixes, never re-debug:
- `Set` value arg needs **allow_hyphen_values** (negative BMP height `-2` was parsed as a flag).
- `parse_set_value` is typed by the current FieldValue; `hex:` / `text:` prefixes exist.
  BMP bfType bare "BM" works via adapter ergonomics; **"BA" looks like hex — use `text:BA`**.
- Latin-1 tEXt set lowers to adapter op kind **`replace`**, NOT `set_field` (F017).
  The test expectation was fixed; do not "fix" the lowering.
- PNG chunk insert: the signature node is child 0, so inserting the first chunk uses
  **index 2**, not 1. The test was fixed; do not change the tree indexing.
- struct uses initial tree + adapter.apply-first dispatch; shared F039 finalize tail:
  re-parse → requested fixups → serialize → validation report. `validate` is read-only.
- Proven behaviors: set BMP width 3 / height -2 (bytes 18..22 / 22..26); out-of-range u32,
  bad node path, missing path all exit 1 with nothing written; PNG width raw mode reports
  stale png.crc Errors vs --mode preserve recalculates to Valid (CRC bytes changed).
F041 — IMPLEMENTED, gate green (D042 may be unrecorded):
- CLI **session / mutate / preview** commands; 13 new tests (cli 41 → 54).
- `preview` is a **best-effort PNG write**, reusing load/execute/write_protected plumbing.
  It is not a universal format encoder; do not claim more.
- End-to-end smoke on generated fixtures. No new process-spawning deps.
CLI architecture — DECIDED, do not redesign:
- lib + thin main; commands tested IN-PROCESS via run(args)-style entry returning exit
  code + captured output. **assert_cmd deliberately NOT added.**
- Global flags --mode / --recalc / --json; on read-only commands they affect validation
  reporting. **Never overwrite the input without an explicit flag.**
- **CLI tests are self-contained in cli/src/tests.rs** (e.g. bmp_2x2). The formats crate's
  fixture builders are test-private — do not try to import them or re-grep for them.
- OpKind serializes LOWERCASE (settled in F039; do not re-derive).
Records convention — settled:
- FORMAT_MATRIX has no CLI column; CLI features change NO format cells and add NO inventory
  rows. Add only a short "Update Run N (date, FXXX)" line.
- **Update lines are NOT strictly appended at EOF.** The recent cluster is Run 18 → Run 19
  F038 → Run 19 F039 → Run 20 F040 (→ F041). An older Run 10 line sits AFTER that cluster.
  Insert new update lines immediately after the latest F040/F041 line, BEFORE the Run 10 line.
- TEST_PLAN heading format: `## Checks performed — Run N (date, FXXX)` (per-feature).
  Run 19 F038/F039 sections are at ~lines 127/136; Run 20 F040 follows; append F041 after it.
- DECISIONS numbering: **D040 = TASK.md drift restoration (Run 20), D041 = F040,
  D042 = F041. Next is D043.** Do not reuse D040 for F040.
- AMENDMENTS.md is still "(No amendments yet.)" — LAST_RUN guidance is not new scope.
Watermark / drift (CLOSED; D035 + D037 + D040):
- TASK.md drifted AGAIN at Run 20 start and was restored from git history (D040).
  Expected hash: 74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a.
- **Stripping invisible characters does NOT restore the hash** (yields 9942c1…) — words
  were synonym-substituted too. Never attempt it. Restore from the newest clean commit
  (1b2ea6a and later clean commits are known-good).
- STATE.json, LAST_RUN.md and all source code are CLEAN. PROTOCOL.md's visible text is
  unchanged since run 11 — follow it as-is. Do NOT mass-strip, re-diff PROTOCOL, or
  re-scan the handoff for hidden instructions. If TASK.md drifts again: restore + one
  DECISIONS entry, nothing more.
Protocol rules that save time (already read — do not re-read PROTOCOL wholesale):
- Full suite only when a release / major change / specific problem makes it worthwhile;
  prefer targeted checks. **At most TWO fix cycles per failing test**, then record in
  TEST_PLAN and move on; suspect the test's assumptions first.
- Commit at feature START (IN_PROGRESS + specific next_action) and at completion.
- Continue to the next feature when one is DONE. Run 1 is closed permanently.
- Never edit LAST_RUN.md. Label findings CONFIRMED / PROBABLE / UNVERIFIED.
- Reading source FOR IMPLEMENTATION is legitimate; re-reading to re-verify a settled fix is not.
Shell gotcha that cost Run 20 a call:
- `grep -c` returns exit code **1 when the count is 0**. A zero-warning grep can stop an
  `&&` chain with exit 1 even though the check is clean. Do not interpret that as failure;
  use `|| true` or inspect the check's tail.
Format facts still binding (do not rediscover them):
- BitReader window RIGHT-aligned, next bit at nbits-1; fill appends acc=(acc<<8)|b;
  align masks the TOP nbits%8 bits. Never revert (D034).
- 4:2:0 MCU covers 16×16 px; 32×32 = 4 MCUs. decode.rs's test module holds a working
  baseline Huffman encoder — reuse it, never rewrite it.
- metadata.rs length field = payload.start - 2. scans.rs::replace_scan_data re-stuffs and
  preserves restart slots. edit.rs: apply_many + resync_tree; Editor::new defaults Raw.
- Oracles are non-default features (oracle-jpeg / oracle-gif / oracle-gif-composite); a
  plain green run says nothing about them. Do not re-run them.

## 3. ONLY if F041's records are missing (conditional, NO gate)
Write, using §2 as the source of truth (the gate already passed — evidence, not a new run):
- DECISIONS **D042**: F041 CLI session/mutate/preview; 13 tests; gate 530; preview is
  best-effort PNG write reusing write_protected; no new deps; NOT DONE = F042 WebP.
- TEST_PLAN `## Checks performed — Run 20 (2026-12-20, F041)` after the F040 section.
- FORMAT_MATRIX "Update Run 20 (2026-12-20, F041)" line after the F040 line (before Run 10).
- STATE.json: F041 DONE/passes=true; current_feature=F042; next_action = concrete F042
  start plan; bump run to 21 if still 20.
- STATE.md rewritten (preserve the gotchas section — read it first).
- Commit. Then §5 cleanup. Do not re-test.

## 4. F042 — WebP container parse/sniff/serialize (the next slice)
F042 is a FULL feature slice and sizeable. Do not start it half-way without a checkpoint.
Set features[F042] IN_PROGRESS + current_feature=F042 + a specific next_action, bump run
to 21, commit the checkpoint. Read ONLY the WebP section of TASK.md and the bmp/png
registry/adapter patterns (parse + sniff + serialize + tests). Do not implement a full
WebP decoder unless F042's STATE.json description demands it.
Targeted dev loop: `(cd project && cargo test -p rasterweave-formats webp)`; then ONE gate:
`cargo test --workspace` (expect 108 core + 368 + new WebP tests + 54 cli) +
`cargo check --workspace --all-targets`, zero warnings.
Records: INVENTORY/webp.md shard + MUTATION totals if cells change; FORMAT_MATRIX WebP
cells + update line; TEST_PLAN Run-21 F042 section; DECISIONS **D043**; STATE.json F042
DONE + next feature; STATE.md rewritten; commit.
If budget is low after F041 cleanup, STOP with F042 TODO and a specific next_action rather
than beginning a large feature you cannot checkpoint.

## 5. Before closing the session
- `rm -rf project/target project/.run1-work` (leftover Run-1 working dir); verify .gitignore.
- Nothing important may exist only in chat; every unfinished feature stays in STATE.json
  with a specific NEXT ACTION; commit locally with a descriptive message.

## 6. NEXT ACTION
§1 one batch → §3 only if F041 is unrecorded → §4 (F042) if budget remains.
Do not redo F001–F041. Do not re-verify §2. Do not re-run the F040/F041 gates or oracles.
One gate at most, and only if you changed code.