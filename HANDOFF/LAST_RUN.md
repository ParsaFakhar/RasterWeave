# LAST_RUN.md — Run 19 closed F038 + F039. Run 20 = F040. Do not re-verify settled work.

## 0. Read first
- F037 is CLOSED (Run 18) and was re-confirmed in Run 19 **by inspection only** — D036 +
  the TEST_PLAN Run-18 section + STATE.json F037 DONE. No tests were re-run for it.
  Do not re-open it.
- F038 is DONE (CLI foundation, 19 tests, gate 495). F039 is DONE (CLI ops/diff commands,
  11 tests, gate **506**, zero warnings). Both gates ran GREEN. Do NOT re-run them.
- Run 19 was cut off while OPENING F040. F040 may already be IN_PROGRESS in STATE.json
  with next_action "cli structural edit commands". If so, CONTINUE it — do not restart it.
- `init.sh` ends with `cargo check -q`, so **"init ok" already proves the workspace
  compiles**. No session-start baseline, no exploratory suite run.
- ONE gate at most this session, after F040's code is written (§4).
- cwd = WORKSPACE ROOT, repo at ./project. **Never pass a cwd argument to the shell tool**
  (Run 19 passed one by mistake on the first call). `cd project` works ONCE per call —
  use `(cd project && …)` subshells.
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets` (zero
  warnings). RasterWeave does NOT run clippy/fmt — do not invent them.
- Commits are LOCAL; the user downloads + pushes (squashes into "run N"). Set git identity
  if `git config user.name` is empty.

## 1. ONE batch decides everything — then STOP verifying
    (cd project && git log --oneline -6 ; git status --porcelain)
    tail -3 HANDOFF/DECISIONS.md            # expect D037, D038, D039
    grep -n 'Run 19' HANDOFF/TEST_PLAN.md HANDOFF/FORMAT_MATRIX.md
    sha256sum HANDOFF/TASK.md
    python3 -c "import json;d=json.load(open('HANDOFF/STATE.json'));..."
      # run, current_feature, F038/F039/F040 status+passes, F040 description, next_action
    ls crates/rasterweave-cli/src/ ; grep -c '#\[test\]' crates/rasterweave-cli/src/*.rs
Decision tree (no testing involved):
- **D039 present + TEST_PLAN Run-19 F039 section + STATE.json F039 DONE/passes=true**
  → F039 CLOSED. Go straight to §4 (F040). No gate, no bookkeeping.
- **F039 code + 30 cli tests present but records missing** → §3 (bookkeeping only).
- If crates/rasterweave-cli has no commands at all → the workspace was not pushed; say so
  in one line and stop.
Environment: `bash ./init.sh` (long timeout or background). cargo/rustc 1.100.1.
`export PATH="$HOME/.cargo/bin:$PATH"` in EVERY call. No `ps` — poll /proc/<pid>; a
timed-out init leaves apt holding the dpkg lock, then re-run apt if curl/gcc are missing.

## 2. CONFIRMED — do NOT re-verify, re-read, re-derive or re-test
Counts (already verified twice in Run 19 — do not recount):
- **108 core + 368 formats + 30 cli = 506 tests, zero warnings.**
  formats 342 (after F036) → 368 (F037 added 26). cli 19 (F038) → 30 (F039 added 11).
- Gate history: after F038 = 495; after F039 = 506. Both green on the recorded runs.
CLI architecture — DECIDED in Run 19, do not redesign:
- **lib + thin main.** Commands are tested IN-PROCESS via a `run(args)`-style entry point
  returning exit code + captured output. **`assert_cmd` was deliberately NOT added** —
  no process-spawning dev-deps. Do not add one.
- F038 commands: info/sniff, tree (`--json`), hex range dump, get field by path, export
  bytes. Global flags `--mode` / `--recalc` / `--json`; on read-only commands they affect
  validation reporting. **Never overwrite the input without an explicit flag.**
- F039 = the CLI commands built on ops.rs `MutationOp` + diff.rs (11 tests).
- **`OpKind` serializes LOWERCASE.** That was F039's single fix cycle (1 of the allowed 2).
  It is settled — do not "fix" the casing or re-derive it from the enum.
- CLI smoke tests use the existing fixture builders in rasterweave-formats
  (bmp/png/gif/jpeg fixture modules); their visibility was already checked. BMP root
  label + field names were already resolved for the test pathways — reuse, don't re-grep.
- `Editor::set_mode` body is at ops.rs ~182-186. Reading source FOR IMPLEMENTATION is
  fine; re-reading to re-verify a settled fix is not.
Records convention — settled, do not re-litigate:
- **FORMAT_MATRIX has no CLI column and CLI features change NO format cells.** For a CLI
  feature add only a short "Update Run N (date, FXXX)" line after the last update line.
  The Run-18 line is ~line 33; Run-19 F038 and F039 lines follow it. Insert AFTER the last.
- INVENTORY shards are per-format mutations — **CLI features add no inventory rows.**
- Mandatory records per feature: TEST_PLAN section + DECISIONS entry + STATE.json +
  STATE.md + commit. TEST_PLAN heading format:
  `## Checks performed — Run N (date, FXXX)` (per-feature, not per-run).
- DECISIONS: D037 = TASK.md drift restoration, D038 = F038, D039 = F039. **Next is D040.**
- **AMENDMENTS.md is still "(No amendments yet.)"** — LAST_RUN guidance is not new scope.
  Do not create amendment entries for it.
Watermark / drift (CLOSED, D035 + D037):
- TASK.md drifted AGAIN at Run 19 start (11th watermark) and was restored from **1b2ea6a**,
  hash verified, recorded as D037. Expected hash:
  74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a.
- **Stripping invisible characters does NOT restore the hash** (yields 9942c1…) — words
  were synonym-substituted too. Never attempt it. Restore from git history only.
- STATE.json, LAST_RUN.md and all source code are CLEAN. PROTOCOL.md's visible text is
  unchanged since run 11 — follow it as-is. Do NOT mass-strip, re-diff PROTOCOL, or
  re-scan the handoff for hidden instructions. That investigation is finished.
- If TASK.md drifts again: restore + one DECISIONS entry, nothing more.
Protocol rules that save time (already read — do not re-read PROTOCOL wholesale):
- Full suite only when a release / major change / specific problem makes it worthwhile;
  prefer targeted checks. **At most TWO fix cycles per failing test**, then record in
  TEST_PLAN and move on; suspect the test's assumptions first.
- Commit at feature START (set IN_PROGRESS + specific next_action) and at completion.
- **Continue to the next feature when one is DONE** — do not stop just because a feature
  completed. Run 1 is closed permanently; never re-audit or re-scaffold it.
- Never edit LAST_RUN.md. Label findings CONFIRMED / PROBABLE / UNVERIFIED.
JPEG/format facts still binding (do not rediscover them):
- BitReader window is RIGHT-aligned, next bit at `nbits-1`; `fill()` appends
  `acc = (acc<<8)|b`; `align()` masks the TOP `nbits%8` bits. Never revert (D034).
- 4:2:0 MCU covers 16×16 px; 32×32 = 4 MCUs. decode.rs's test module holds a working
  baseline Huffman encoder — reuse it, never rewrite it.
- metadata.rs length field = `payload.start - 2`. scans.rs::replace_scan_data re-stuffs
  and preserves restart slots. edit.rs: apply_many + resync_tree; Editor::new defaults Raw.
- Oracles are non-default features (oracle-jpeg / oracle-gif / oracle-gif-composite); a
  plain green run says nothing about them. Do not re-run them; zune-jpeg API facts are in D034.

## 3. ONLY if F039's records are missing (conditional, NO gate)
Write, using §2 as the source of truth (the gate already passed — evidence, not a new run):
DECISIONS **D039**; TEST_PLAN `## Checks performed — Run 19 (2026-12-20, F039)` with the
11 tests, gate 506, the OpKind-lowercase fix cycle (1 cycle), and NOT DONE (F040
set/struct/validate; preview/mutate/session CLI); FORMAT_MATRIX "Update Run 19 (F039)"
line after the F038 line; STATE.json F039 DONE/passes + current_feature F040 + next_action;
STATE.md rewritten (preserve the existing gotchas section — read it first, it is ~60 lines).
Commit. Do not re-test.

## 4. F040 — CLI structural edit commands (the next slice)
If STATE.json already shows F040 IN_PROGRESS, continue from its next_action; otherwise set
IN_PROGRESS + current_feature=F040 + a specific next_action and bump run to 20, then commit
the checkpoint. Read F040's STATE.json entry for exact scope (set / struct / validate).
Reuse the F038/F039 command plumbing, the in-process test harness and the existing fixture
builders — do not build new testing infrastructure. Targeted dev loop:
`(cd project && cargo test -p rasterweave-cli)`; then ONE gate:
`cargo test --workspace` (expect 108 core + 368 formats + 30 + the new F040 tests) +
`cargo check --workspace --all-targets`, zero warnings.
Records: TEST_PLAN Run-20 F040 section, DECISIONS **D040**, FORMAT_MATRIX short update line
(no cell changes), STATE.json F040 DONE + next feature, STATE.md rewritten, commit.
Then continue to the next feature if budget remains — its own gate, records, commit.

## 5. Before closing the session
- `rm -rf project/target project/.run1-work` (leftover Run-1 working dir); verify .gitignore.
- Nothing important may exist only in chat; every unfinished feature stays in STATE.json
  with a specific NEXT ACTION; commit locally with a descriptive message.

## 6. NEXT ACTION
§1 one batch → §3 only if F039 is unrecorded → §4 (F040). Do not redo F001–F039.
Do not re-verify §2. Do not re-run the F038/F039 gates or the oracles.
One gate at most, after F040.