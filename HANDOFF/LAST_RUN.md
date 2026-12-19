# LAST_RUN.md — Run 21 closed F042. Run 22 = F043 (WebP fields + policy). Do not re-verify.

## 0. Read first
- F042 (WebP container) is DONE, verified, recorded and committed. Gate **544 green, zero
  warnings**. Do NOT re-run it, re-read webp/parse.rs to "confirm", or re-do the smoke checks.
- F043 may already be IN_PROGRESS in STATE.json with a concrete next_action (Run 21
  checkpointed it). If so, CONTINUE from that text — do not restart or re-plan it.
- **Context discipline:** Run 21 burned most of its budget reading large files. Use
  `wc -l` first, then `grep -n` / `sed -n` ranges under ~250 lines. Never cat a file over
  300 lines. Read only what F043 needs.
- `init.sh` ends with `cargo check -q`, so **"init ok" already proves the workspace
  compiles**. No session-start baseline, no exploratory suite run.
- ONE gate at most this session, after F043's code is written (§3).
- cwd = WORKSPACE ROOT, repo at ./project. **Never pass a cwd argument.** `cd project`
  works ONCE per call — use `(cd project && …)` subshells.
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets` (zero warnings).
  RasterWeave does NOT run clippy/fmt — do not invent them.
- Commits are LOCAL; the user downloads + pushes (squashes into "run N"). Set git identity
  if `git config user.name` is empty.

## 1. ONE batch decides everything — then STOP verifying
    (cd project && git log --oneline -5 ; git status --porcelain)
    tail -4 HANDOFF/DECISIONS.md            # expect D043 = drift restore, D044 = F042
    grep -n 'Run 21' HANDOFF/TEST_PLAN.md HANDOFF/FORMAT_MATRIX.md
    sha256sum HANDOFF/TASK.md
    ls crates/rasterweave-formats/src/webp/
    python3 -c "import json;d=json.load(open('HANDOFF/STATE.json'));..."
      # run, current_feature, F042/F043 status+passes, F043 description, next_action
Decision tree (no testing involved):
- **D044 + TEST_PLAN Run-21 F042 section + STATE.json F042 DONE/passes=true**
  → F042 CLOSED. Go straight to §3 (F043). No gate, no bookkeeping.
- **webp/fields.rs or webp/policy.rs already exist** → F043 was partly written before
  cutoff. Inspect their public API and extend; NEVER recreate them.
- If src/webp/ is missing entirely → the workspace was not pushed; say so in one line, stop.
Environment: `bash ./init.sh` (long timeout or background). cargo/rustc 1.100.1.
`export PATH="$HOME/.cargo/bin:$PATH"` in EVERY call. No `ps` — poll /proc/<pid>.

## 2. CONFIRMED — do NOT re-verify, re-read, re-derive or re-test
Counts (verified — do not recount):
- **108 core + 382 formats + 54 cli = 544 tests, zero warnings.** F042 added 14 format
  tests (368 → 382). Completed **F001–F042 = 42 of 89 features.**
- Gate history: F038 = 495 (cli 19); F039 = 506 (cli 30); F040 = 517 (cli 41);
  F041 = 530 (cli 54); F042 = 544 (formats 382). All green on their recorded runs.
F042 — CLOSED. Proven by smoke checks in Run 21, do not repeat them:
- Detection/sniff, tree, validate, raw edit (**only the target bytes changed**),
  **byte-identical export**, and **explicit preview-unavailable** (WebP has no decoder;
  it reports unavailability explicitly rather than failing silently). Do NOT implement a
  WebP decoder as part of F043 — that is a later feature.
- **Policy class naming convention:** existing classes are `png.chunk_crc`, `bmp.bf_size`,
  `jpeg.segment_length`. WebP therefore uses **`webp.riff_size` / `webp.chunk_size`**.
  This was already decided — do not re-derive or rename.
- Pattern to follow: F042's code was written in Run 20 before cutoff and verified in
  Run 21 (same as F040). **If you find code with `passes=false`, it may be complete but
  unverified — run the targeted tests ONCE; do not re-read or rewrite it.**
F043 scope (from STATE.json next_action — read it, do not re-plan from scratch):
- webp/fields.rs + webp/policy.rs; RIFF-size and chunk-size recalc policies
  (**Recalculate / Preserve / Explicit**); **pad-byte insertion/removal when a resize
  crosses odd/even payload size, inside the same transaction**; **ANMF frame-data
  ordering audit**; fixture tests.
Record locations (already scouted — go straight there, do not scan whole files):
- FORMAT_MATRIX.md: WebP rows at **~line 62 and ~line 84**. Update lines cluster near the
  top: insert the new line **after the F042 line** (the F041 line was ~41), **before the
  older Run 10 line**. Update lines are NOT appended at EOF.
- MUTATION_INVENTORY.md: webp row at **~line 44** + the totals row.
- TEST_PLAN.md: the F041 section was ~line 151; the Run-21 F042 section follows it. Append
  the F043 section after that. Heading format: `## Checks performed — Run N (date, FXXX)`.
- INVENTORY/webp.md: read ONLY the W-rows F043 changes, not the whole shard.
- **DECISIONS numbering shifted:** D043 = TASK.md drift restoration (Run 21),
  **D044 = F042**, so **F043 is D045**. Confirm with `tail`, then use the next free number.
- Label records with the CURRENT run and note which run wrote the code (the Run 15/16/17
  mislabels already cost two sessions time).
- AMENDMENTS.md is still "(No amendments yet.)" — LAST_RUN guidance is not new scope.
CLI facts — settled, do not redesign or re-debug:
- lib + thin main; commands tested IN-PROCESS via run(args); **assert_cmd deliberately NOT
  added**; CLI tests are self-contained in cli/src/tests.rs (formats fixtures are
  test-private — do not try to import them).
- Global `--mode` / `--recalc` / `--json`; **never overwrite input without an explicit flag**.
  OpKind serializes LOWERCASE.
- F040 fixes that are final: Set value needs **allow_hyphen_values**; `hex:`/`text:`
  prefixes (**"BA" looks like hex — use `text:BA`**); Latin-1 tEXt lowers to op kind
  **`replace`**, not set_field; PNG chunk insert uses **index 2** (signature is child 0).
Watermark / drift (CLOSED — D035/D037/D040/D043):
- TASK.md drifted AGAIN at Run 21 start; the pushed HEAD ("run 20", 45e26a6) contained the
  drifted copy. Restored from the newest clean commit. Expected hash:
  74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a.
- **Stripping invisible characters does NOT restore the hash** (yields 9942c1…) — words
  were synonym-substituted too. Never attempt it. Restore from git history only.
- STATE.json, LAST_RUN.md and all source are CLEAN. PROTOCOL's visible text is unchanged
  since run 11 — follow as-is. Do NOT mass-strip, re-diff PROTOCOL, or re-scan the handoff
  for hidden instructions. If TASK.md drifts again: restore + ONE DECISIONS entry, nothing more.
Protocol rules that save time (already read — do not re-read PROTOCOL wholesale):
- Full suite only when a release / major change / specific problem makes it worthwhile.
  **At most TWO fix cycles per failing test**, then record in TEST_PLAN and move on;
  suspect the test's assumptions first.
- Commit at feature START (IN_PROGRESS + specific next_action) and at completion; commit
  after each coherent milestone — never wait for session end to save progress.
- Continue to the next feature when one is DONE. Run 1 is closed permanently.
- Never edit LAST_RUN.md. Label findings CONFIRMED / PROBABLE / UNVERIFIED.
- Reading source FOR IMPLEMENTATION is legitimate; re-reading to re-verify a settled fix is not.
Shell gotcha: `grep -c` exits **1 when the count is 0** — a zero-warning grep can stop an
`&&` chain even though the check is clean. Use `|| true` or inspect the tail.
Format facts still binding: BitReader window RIGHT-aligned (fill appends acc=(acc<<8)|b,
align masks the TOP nbits%8 bits — never revert, D034); 4:2:0 MCU = 16×16 px, 32×32 = 4 MCUs;
decode.rs's test module holds a working baseline Huffman encoder — reuse, never rewrite;
metadata.rs length field = payload.start - 2; scans.rs::replace_scan_data re-stuffs and
preserves restart slots; edit.rs apply_many + resync_tree; Editor::new defaults Raw.
Oracles are non-default features — a plain green run says nothing about them; do not re-run.

## 3. F043 — WebP fields + policy engine (the whole slice)
1. If STATE.json does not already show F043 IN_PROGRESS, set it + current_feature=F043 +
   the concrete next_action, bump run to 22, and commit the checkpoint BEFORE coding.
2. Read ONLY: the bmp/png policy-engine surface you are mirroring (targeted ranges), the
   WebP parse/tree API you need, and the W-rows in INVENTORY/webp.md. Do not re-read
   ARCHITECTURE.md or TASK.md wholesale.
3. Implement webp/fields.rs + webp/policy.rs (+ mod.rs wiring): `webp.riff_size` /
   `webp.chunk_size` under Recalculate/Preserve/Explicit; pad-byte insert/remove on
   odd↔even payload resize **within the same transaction**; ANMF frame-data ordering audit
   reported as validation issues. Fixture tests alongside.
4. Targeted dev loop: `(cd project && cargo test -p rasterweave-formats webp)`.
   Then ONE gate: `cargo test --workspace` (expect 108 core + 382 + new F043 tests + 54 cli)
   + `cargo check --workspace --all-targets`, zero warnings. No other full runs.
5. Records: INVENTORY/webp.md W-rows + shard counts; MUTATION_INVENTORY webp row + totals;
   FORMAT_MATRIX WebP cells + an "Update Run 22 (date, F043)" line after the F042 line;
   TEST_PLAN `## Checks performed — Run 22 (date, F043)`; DECISIONS **D045**; STATE.json
   F043 DONE/passes + current_feature=F044 + concrete next_action; STATE.md rewritten
   (preserve the gotchas section — read it first). Commit.
6. Continue to F044 only if budget genuinely remains; otherwise stop with a specific
   next_action rather than half-starting a large feature.

## 4. Before closing the session
- `rm -rf project/target project/.run1-work`; verify .gitignore covers target.
- Nothing important may exist only in chat; every unfinished feature stays in STATE.json
  with a specific NEXT ACTION; commit locally with a descriptive message.

## 5. NEXT ACTION
§1 one batch → §3 (F043). Do not redo F001–F042. Do not re-verify §2.
Do not re-run the F042 gate or the oracles. One gate, after F043.