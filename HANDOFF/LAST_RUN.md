# LAST_RUN.md — Run 15 cut off by usage limit. Run 16 = F035 bookkeeping + commit, then F036.

## 0. Read first
- F034 is DONE, recorded AND committed (3d9a2f4). F035's code + 11 tests + ALL records
  (inventory/matrix/test-plan/D033) are on disk and the gate ran GREEN, but STATE.json /
  STATE.md were NOT updated for F035 and F035 was NOT committed. That bookkeeping + commit
  is the only F035 work left (§3). Do NOT re-run the F034/F035 gates to "confirm".
- The shell cwd VARIES by environment: Run 14 started inside the repo; Run 15 started in
  the workspace root with the repo at ./project. Run `pwd` once; if HANDOFF is at
  ./project/HANDOFF use project/… paths. Never pass a cwd argument.
- Gate discipline: the ONLY full gate owed this session is after F036 (§4). F035's gate
  evidence is already recorded (108 core + 324 formats, zero warnings). No baseline re-run.
- Commits are LOCAL (no push access); the user downloads + pushes (squashes into "run N").
  Set git identity each clone. Repo object format is SHA-256.

## 1. Markers (one batch) + environment
Markers (all must hit if the push worked; else say so and stop):
- jpeg/progressive.rs exists (~1250 lines, 11 `#[test]`); jpeg/mod.rs has `pub mod progressive;`
  AND `pub mod metadata;` AND `pub mod scans;`
- DECISIONS.md ends at D033; INVENTORY/jpeg.md J29/J30 = IMPLEMENTED, J10 = IMPLEMENTED;
  MUTATION_INVENTORY totals 139/18/277/3 = 437, jpeg row 24/9/5/1 = 39
- FORMAT_MATRIX has an "Update Run 16 (2026-12-20, F035)" line; TEST_PLAN has a
  "## Checks performed — Run 16" section (these are the F035 records, MISLABELED — see §3)
- STATE.json run=15, current_feature=F035, features[F035].status still TODO;
  STATE.md says "F034 DONE … Next is F035"
Environment (does not survive; Run 15 hit these):
- `bash ./init.sh` can exceed 120 s (apt + rustup). Run it with a long timeout or in the
  background; it ends with `cargo check -q`, so "init ok" already means the workspace checks.
- A timed-out init leaves apt-get running and holding the dpkg lock. There is NO `ps`:
  poll `/proc/<pid>/cmdline` + `/proc/<pid>/status` until it exits, then re-run
  `apt-get install -y --no-install-recommends curl ca-certificates build-essential pkg-config`
  if curl/gcc are still missing, then re-run init.sh. cargo/rustc 1.100.1.
- `export PATH="$HOME/.cargo/bin:$PATH"` in EVERY shell call. python3 for edit scripts.
- TASK.md: sha256 must equal 74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a
  (clean in Runs 14 AND 15). If drifted, restore from the newest commit in THIS clone whose
  TASK.md hashes clean (9972a37 is NOT in this history) + a DECISIONS entry. If clean: nothing.

## 2. CONFIRMED in Run 15 — do NOT re-verify / re-read / re-test
F034 (metadata.rs, 12 tests, committed):
- THE length-field rule: the u16 length sits at `payload.start - 2`. Run 15 found and FIXED
  a real bug where both replace_meta_body and replace_jfif_thumbnail computed
  `span.start + (span.len - payload.len)` (= payload start, +4) and wrote the length INTO the
  payload. Both sites now use `payload.start.checked_sub(2)`. Recorded in D032. Never revert.
- ICC: read strict (counts agree, numbering 1..=count after sorting; gaps/dups → Malformed);
  write refuses empty / >255 chunks / non-contiguous chains (single RawReplace over the
  contiguous range), inserts at the post-SOI metadata block when absent; ≤65519-byte chunks.
- replace_jfif_thumbnail ALWAYS rebuilds length (synthesizes whole payload); Preserve enforces
  3×x×y. COM text lossy-UTF-8 read / UTF-8 write. Exif/XMP/IPTC bodies stay opaque (F052/F054);
  J08/J09/J12 PARTIAL, J10 IMPLEMENTED.
F035 (progressive.rs, 11 tests, UNCOMMITTED but green):
- DQT quant_table children carry `precision`, NOT `table_class` — the generic table_ids()
  filter returns nothing for DQT; use quant_table_ids() (collects table_id regardless of
  precision). This was a real bug, fixed.
- 1-component SOS byte layout: FF DA 00 08 | count sel tables | ss se ahal. Test anchor is the
  6-byte [0xDA,0x00,0x08,0x01,0x01,0x00]; ss@+6, se@+7, ahal@+8. (A 7-byte anchor assuming ss=0
  fails on the lossless fixture where ss=1.)
- Successive approximation: a first pass with Al=0 is FULL precision and cannot be refined;
  a valid chain is initial Al=1 → refinement Ah=1/Al=0 (Ah must equal previous Al, Al=Ah-1).
- Arithmetic sequential scans need DAC class 0 AND class 1 entries (fixture:
  segment(0xCC,&[0x00,0x01,0x10,0x01])); dac() alone (class 0) fails the AC check.
- Issue builder is `.at_target(...)` (NOT with_target); OpKind lives in rasterweave_core::log;
  ParseOutcome in rasterweave_core::adapter; FieldValue::Bits.as_u64() returns raw.
- set_scan_params: ss/se ≤ 63, ah/al ≤ 15; Preserve wraps begin_tx → SetField per changed field
  → resync → validate_scan_script; any Error → rollback + resync + InvalidScript; Raw/Structural
  unconstrained. validate_scan_script is deliberately NOT wired into parse_jpeg (minimal
  fixtures would gain cross-reference errors); it gates edits and will surface via CLI (F038).
  Recorded in D033. J21 stays PARTIAL (expansion-factor vs frame geometry not checked);
  J22 stays PARTIAL (DAC whole-table insert/delete pending).
Counts (already verified, do not recount): jpeg 69 tests = 16 F031 + 19 F032 + 11 F033 +
12 F034 + 11 F035; workspace 108 core + 324 formats; cargo check --workspace --all-targets
zero warnings. Gate = cargo test --workspace + cargo check --workspace --all-targets (this
project does NOT run clippy/fmt in its gate — do not invent them).
Binding gotchas: Editor::new defaults Raw (set_mode(Preserve) for guards); tree stale after
byte edits → resync_tree (D015); Span.len is a FIELD; edit scripts assert count==1 BEFORE
writing (a failed assert writes nothing); rustfmt reshapes Rust targets — grep current text
first; integration tests see only dev-deps + lib (unit tests inside modules for clap/serde).

## 3. F035 bookkeeping + commit (do this FIRST, no gate)
1. Normalize the mislabeled F035 record headings (assert count==1 each):
   FORMAT_MATRIX "Update Run 16 (2026-12-20, F035)" → "Update Run 15 (2026-12-20, F035)";
   TEST_PLAN "## Checks performed — Run 16 (2026-12-20)" → "… Run 15 …". (D033 already says
   Run 15.) This frees "Run 16" for this session's F036 records.
2. STATE.json: run=16; features[F035].status=DONE, passes=true; current_feature=F036;
   next_action = F036 plan (§4). Keep everything else.
3. Rewrite STATE.md whole: Run 16; F001–F035 DONE; F035 summary = progressive.rs scan-script
   model + T.81 G.1 audits + DQT/DHT/DAC dependency checks + DHP/EXP pairing + guarded
   set_scan_params, 11 tests, 69 jpeg, 108+324 green, D033; J21/J22 PARTIAL reasons; next F036.
4. Commit locally: "feat(jpeg): progressive/multi-scan script model, T.81 G.1 validation and
   guarded scan-parameter editing (F035)" (code + records + state). No gate needed — evidence
   is in TEST_PLAN.

## 4. Then F036 — jpeg lenient baseline decode (next eligible feature)
Set features[F036] IN_PROGRESS + current_feature F036 + a specific next_action BEFORE coding.
Scope (STATE.json): own tolerant baseline Huffman decode + dequant + IDCT + upsample + color
convert; partial renders on truncated/malformed scans; zune-jpeg oracle comparison on valid
fixtures; progressive decode deferred (note it). Depends on F033 + F013.
Known starting points (do not re-derive): jpeg/scans.rs read_scan_data/inspect_scan give the
destuffed entropy bytes; parse.rs exposes DHT huff_table (lengths+symbols), DQT quant_table
(per-value nodes), SOF components (sampling), SOS selectors; preview contract = core
PreviewOutcome/PreviewLimits (F013), adapter `preview` hook (see gif/png decode.rs precedent);
zune-jpeg 0.5.15 is the oracle (FORMAT_MATRIX decode table) — follow