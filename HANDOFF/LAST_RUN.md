# LAST_RUN.md — Run 23 hit a USAGE LIMIT mid-F044. Code is written; 7 tests fail with known fixes. Run 24 FINISHES F044 — do not restart it.

## 0. Read first
- **Run 23 DID hit a usage limit** (unlike Run 22). It wrote all F044 code, got it compiling
  with zero warnings, ran the targeted webp suite ONCE (**38 passed / 7 failed**), and was
  diagnosing the failures when it died. **Expect a DIRTY tree**: modified
  `webp/{parse,mod,fields,fixture}.rs` + untracked `webp/vp8l.rs`, on top of commit
  `e7f2b13` ("run 23 start", STATE.json F044 IN_PROGRESS). If the user squashed/pushed it
  as "run 23", the tree may be clean instead — either way the CODE IS PRESENT and the
  7 FAILURES ARE STILL THERE (fixes were never applied). Do NOT reset, restore, or rewrite
  the module. If `webp/vp8l.rs` is missing entirely → the workspace wasn't pushed; say so, stop.
- **F044 is ~95% done.** Remaining: apply §3 fixes → targeted webp run → ONE gate → records →
  commit. Do not re-plan, re-scaffold, or re-read vp8l.rs wholesale (~700 lines; grep/sed only).
- F001–F043 CLOSED. Do not re-run the F043 gate, re-read policy.rs, or re-verify Run 22.
- `init.sh` ends with `cargo check -q` → "init ok" proves compilation. No baseline suite run.
- cwd = WORKSPACE ROOT, repo ./project. **`cd project` PERSISTS within one bash call** —
  Run 23 lost two calls to this. Always `(cd project && …)` subshells; never pass cwd.
- **The edit_file tool is UNRELIABLE here**: it silently no-oped several edits (reported
  success, changed nothing) and once corrupted mod.rs (duplicated tail). Run 23 switched to
  **python edits with `assert s.count(old)==1` + atomic rename** — those all worked. Use ONLY
  that method. After any edit, verify with grep. mod.rs was rewritten whole and is clean (37 lines).
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets`, zero warnings.
  No clippy/fmt. Oracles are non-default features — do not run. Targeted webp dev runs are fine;
  the FULL gate exactly once, at the end.
- Commits LOCAL; user downloads + pushes (squashes "run N"). Set git identity if empty
  (`RasterWeave Agent` / `agent@localhost`, local only).
- Context discipline: `wc -l` first, grep -n / sed -n ranges < 250 lines, never cat > 300.

## 1. ONE batch decides everything — then STOP verifying
    (cd project && git log --oneline -3 ; git status --porcelain)   # dirty OR "run 23" squash
    ls crates/rasterweave-formats/src/webp/                          # vp8l.rs MUST exist
    sha256sum HANDOFF/TASK.md                                        # expect 74e88aee… (clean at Run-23 start)
    tail -2 HANDOFF/DECISIONS.md                                     # last = D046; D047 is FREE, unwritten
    python3 -c "import json;d=json.load(open('HANDOFF/STATE.json'));print(d['run'],d['current_feature'],[f['status'] for f in d['features'] if f['id']=='F044'])"
Decision tree (no testing):
- vp8l.rs present + F044 IN_PROGRESS → go straight to §3. Bump run to 24, keep IN_PROGRESS,
  rewrite next_action to "apply LAST_RUN §3 fixes, gate, records", commit checkpoint.
- TASK.md drifted → restore from 2bc44d8 (run 17, known clean), ONE DECISIONS entry, move on.
  Never strip invisible chars (D035/D037/D040 — settled, yields wrong hash).
- Upload attachment is GitHub UI boilerplate again → ignore, no amendments. AMENDMENTS still empty.
Environment: `bash ./project/init.sh` (long timeout). cargo/rustc 1.100.1.
`export PATH="$HOME/.cargo/bin:$PATH"` in EVERY Rust call.

## 2. CONFIRMED — do NOT re-verify, re-read, re-derive, or re-test
API facts (checked against core source — settled):
- **Generic `Bits` encoder is SINGLE-BYTE ONLY**: `encode_field_value` requires
  `field.span.len == 1` and `shift + width <= 8` (ops.rs ~L684). The 14-bit VP8L dims cross
  bytes → adapter lowering (`vp8l_dims_edit`) is REQUIRED and already written. alpha_is_used
  (byte 4 bit 4) and version (byte 4 bits 5–7) fit the generic encoder. Do not re-check ops.rs.
- **`TreeBuilder` has NO `node_mut` and its `tree` field is PRIVATE.** `StructureTree::node_mut`
  exists but is unreachable from the builder. vp8l.rs therefore adds nodes AFTER walking their
  contents (span known up front). Do not retry `b.tree.node_mut` — it will not compile.
- **`to_usize` returns `Result<usize, LimitError>`**, not Option → `let Ok(x) = … else`.
- `LimitError::InflateTooLarge { total, max }` — BOTH fields required.
- **`check_integrity` checks only parent/child links + depth** — overlapping sibling spans are
  LEGAL. `TreeBuilder::build` only rejects field names colliding with child labels. The design
  (whole-payload `data` node kept as a sibling of transform/huffman/lz77) is valid — do not
  "fix" the overlap. `node_at_offset` tie-break: deepest, smallest span, lowest id.
- **`ParseOutcome` = { tree, issues } + `.status()`; NO `serialize_bytes`.** Roundtrip tests use
  `Editor::new(Arc::from(bytes.to_vec())).with_tree(out.tree.clone())` + `WebpAdapter.serialize(&ed)`.
- `Issue::new(severity, code, message)` (both impl Into<String>), `.at_span()`; `Issue.code` is String.
- `MutationError::UnsupportedValue { target: String, what: &'static str }`.
- fields.rs test helpers: `editor_for(bytes, mode)`, `apply(ed, op)` (dispatches WebpAdapter.apply
  then falls back to ed.apply), `reparse(ed)`, `field_u64(ed, path)`. Use them; don't reinvent.
- `payload_edit` now accepts Payload nodes labeled **"data" OR "lz77"**; prefix =
  chunk_payload_len − node.span.len (works for the lz77 tail). See §3 fix 7 for the catch.
VP8L spec facts (S15 re-fetched and CONFIRMED this run — DO NOT fetch again):
- LSB-first everywhere; core BitReader is MSB-first (D034) — vp8l.rs owns `LsbReader`. Correct as written.
- Header 40 bits: sig 0x2F(8), width−1(14), height−1(14), alpha(1), version(3, must be 0).
  width span = payload bytes 1..3 shift 0; height = bytes 2..5 shift 6; alpha byte 4 shift 4; version byte 4 shift 5.
- Transforms: present(1)+type(2); predictor/cross-color size_bits=ReadBits(3)+2 then nested image
  ceil(x/2^sb)×ceil(y/2^sb); subtract-green no data; color-indexing ReadBits(8)+1 colors, palette
  image n×1, width packing (n≤2→3, ≤4→2, ≤16→1, else 0) updates xsize for LATER transforms.
  **Each type at most once, max 4** — enforced as issues. Nested images = cache flag + 5 codes +
  LZ77 (NO transforms, NO meta bit).
- Color cache: flag(1)+bits(4), valid **1..=11**. Meta prefix (top-level, AFTER cache): flag(1),
  prefix_bits=ReadBits(3)+2, entropy image; **num_groups = max((red<<8)|green) over literals + 1**
  — 16-bit meta from RED AND GREEN, not green alone. Do not "simplify" this.
- Simple code bit order: simple(1), num_symbols−1(1), is_first_8bits(1), sym0(1 or 8), sym1(8).
  **Duplicate symbols are LEGAL** (both codes → same symbol, 1 bit consumed) — handled.
- Normal code: num_code_lengths=4+ReadBits(4); order [17,18,0,1,2,3,4,5,16,6,7,8,9,10,11,12,13,14,15],
  3 bits each; max_symbol flag, length_nbits=2+2·ReadBits(3), max_symbol=2+ReadBits(nbits);
  repeats 16=3+ReadBits(2) prev (default 8), 17=3+ReadBits(3) zeros, 18=11+ReadBits(7) zeros.
  **Kraft sum must == 1 except single-leaf (one length 1).** Alphabets: green 256+24+cache, RGBA 256, dist 40.
- LZ77 prefix value: pc<4 → pc+1; else extra=(pc−2)>>1, offset=(2+(pc&1))<<extra, +ReadBits(extra)+1.
  Nested streams are symbol-COUNTED (no pixels stored); distance validity is F046's concern —
  no distance-map table needed. Budgets: nested pixels ≤ max_inflate/4, derived code-length bytes ≤ max_alloc.
- version≠0 → Error issue but walk CONTINUES; signature≠0x2F → Error, stop, payload stays opaque.
Fixture facts (bit-math CONFIRMED):
- **`vp8l_data()` = [2f,01,00,00,00,88,88,08]** — identical to the old stub (the stub happened to be
  a valid minimal 2×1 stream: 40 header + 3 flags + 5×4 code bits = 63 bits → 8 bytes). Byte 5 = 0x88:
  bit43 = green simple flag, bit47 = red simple flag. A complete 5-code stream needs ≥63 bits →
  **a 7-byte valid payload is IMPOSSIBLE** with this layout — don't try to build one (fix 5).
- vp8l_transforms: 4×4, subtract-green + color-indexing(4) + predictor(sb 2); prologue ends at
  **bit 125** (125%8=5), payload 18 bytes even, lz77 span = bytes 15..18 (len 3, SHARES byte 15
  with the prologue). vp8l_meta2 payload 17 bytes (odd → pad). These numbers matter for fixes 3 and 7.
Counts / history (verified — do not recount):
- Run 22 gate 561 = 108 core + 399 formats + 54 cli. F044 adds **14** formats tests
  (9 in vp8l.rs + 5 in fields.rs) → webp 31→45, formats 399→**413**, expected gate **575**.
  The targeted run already showed exactly 45 webp tests (38+7). 43 of 89 features done (F001–F043).
- F043 CLOSED: fields.rs/policy.rs, `webp.riff_size`/`webp.chunk_size`, in-transaction size fixups
  (D046). Never re-debug. CLI facts settled: in-process run(args), no assert_cmd, OpKind lowercase,
  allow_hyphen_values, text:/hex: prefixes, PNG insert index 2, Editor::new defaults Raw.
- TASK.md hash was CLEAN at Run-23 start (74e88aee…). STATE.json/sources clean. PROTOCOL unchanged
  since run 11 — follow as-is, no re-diff, no hidden-char scans.

## 3. The 7 failures — fixes 1–6 are FULLY DIAGNOSED (apply blind), fix 7 needs one look
Run 23's last targeted run: 38 passed / 7 failed. The 38 are settled — don't touch them.
1. **vp8l::normal_code_length_tree** — FIXTURE BUG. In `vp8l_normal()` the two code-length symbols
   after max_symbol are `push(0,1); push(1,1)` → main lengths [0,1] → single leaf (num_symbols 1).
   The cl symbol VALUE is the length: emit **`push(1,1); push(1,1)`** (length 1 for main symbols 0 AND 1).
   The later LZ77 pixel bits `push(0,1); push(1,1)` are CORRECT — leave them.
2. **vp8l::bad_signature_version_cache…** — TEST MUTATION BUG. `p[5] |= 0b0000_0010` sets the cache
   flag but bit43 (green simple flag) becomes cache-bit 1 → cache_bits=2 (VALID, no issue).
   Fix: **`p[5] = (p[5] | 0b0000_0010) & !0b0000_1000;`** → cache_bits=0 → webp.vp8l.cache_bits. ✓
3. **vp8l::every_truncation_cut…** — TEST ASSERTION BUG. Cut 37 of vp8l_meta2 removes ONLY the pad
   byte; the chunk is complete and valid → issues [riff_size, pad] are CORRECT. Restrict the
   issue-presence assertion to the declared payload region: **`cut >= 20 && cut < 20 + fixture.len()`**
   (instead of `cut < full.len()`). Byte-preservation (the real contract) is asserted by the helper.
4. **parse::roundtrip_simple_formats_valid** (~L460) — F042 TEST ASSUMPTION, legitimate evolution.
   Asserts node_count==4 for both fixtures; simple_lossless now has **6** (root, riff_header, VP8L,
   huffman[0], lz77, data). Split the assertion: lossy 4, lossless 6. Note in TEST_PLAN + D047.
5. **fields::payload_resize_even_to_odd_adds_pad** (~L634) — F043 TEST ASSUMPTION. Sets data to
   [2f,01,00,00,00,88,88] (7 bytes, deliberately arbitrary) then asserts status==Valid. F044 now
   correctly reports webp.vp8l.truncated (red code's 8-bit symbol runs past bit 56). The container
   mechanics (chunk_size 7, pad present, total length unchanged) are the test's real subject and
   still pass. **Relax the status assert to "no Error issues outside webp.vp8l.*"** — keep all
   size/pad asserts. A valid 7-byte payload is impossible (see §2) — do not attempt one.
6. **fields::payload_growth_updates_riff_size** (~L733) — SAME CATEGORY. Payload vec![0x2f; n] is
   garbage bitstream; F044 legitimately reports webp.vp8l.* errors. Relax the status assert the
   same way; the RIFF-size assert is the point. Record both relaxations in D047/TEST_PLAN.
7. **fields::vp8l_lz77_resize_keeps_sizes_consistent** — PROBABLE, not yet confirmed (limit hit
   before diagnosis). The lz77 span is byte-rounded and SHARES its first byte with the Huffman
   prologue (bit 125, byte 15): replacing the span wholesale with 0x5A bytes clobbers the prologue's
   last 5 bits → reparse errors / missing huffman[0]. Run THIS ONE TEST to see the actual assert,
   then pick ONE: (a) payload_edit merges the shared first byte for lz77 (read-modify-write using
   the start_bit field, keep low start_bit%8 bits); (b) gate unaligned lz77 Bytes edits in Preserve
   and retarget the test at a byte-aligned fixture; (c) drop the lz77 payload_edit extension
   (revert to data-only) and adjust the test. Record the choice in D047. Max TWO fix cycles,
   then record in TEST_PLAN and move on — suspect the test's assumptions first.

## 4. Finish sequence (Run 24)
1. Checkpoint: run→24, F044 stays IN_PROGRESS, next_action = "apply §3 fixes → gate → records", commit.
2. Apply fixes 1–6 via python (count-asserted). Diagnose + fix 7 (one single-test run).
3. Targeted: `(cd project && cargo test -p rasterweave-formats webp)` → expect 45/45.
4. ONE gate: `cargo test --workspace` (expect **575 = 108 + 413 + 54**) +
   `cargo check --workspace --all-targets`, zero warnings. `grep -c` exits 1 on zero — use `|| true`.
5. Records (NONE were written in Run 23 — all of this is outstanding):
   - **D047** (next free number, confirmed D046 is last): LSB reader rationale; nested entropy walk
     with pixel/alloc budgets; byte-rounded spans + overlapping `data` sibling (legal per
     check_integrity); dims lowering + Preserve gates (signature 0x2F / version 0 locked,
     transform/Huffman/cache read-only); transform-once/max-4; meta=(red<<8|green); version≠0
     reports-but-continues; the lz77 decision from fix 7; the 3 test-assumption updates (fixes 4–6).
   - TEST_PLAN: `## Checks performed — Run 24 (date, F044 — code written Run 23)` after the Run-22 section.
   - FORMAT_MATRIX: WebP cells + "Update Run 24" line inserted AFTER the Run-22/F043 line (~L45),
     BEFORE older lines — NOT at EOF.
   - INVENTORY/webp.md **W13–W19** → IMPLEMENTED (W19 = opaque lz77 span + start_bit; decoding is F046)
     + shard counts; MUTATION_INVENTORY webp row + totals (read current values, don't recount).
   - STATE.json: F044 DONE/passes=true, current_feature=F045, concrete next_action (read F045's
     description — VP8 lossy bitstream header). STATE.md rewritten — PRESERVE the gotchas section,
     append F044's (single-byte Bits encoder, private TreeBuilder.tree, edit_file unreliable, cd persistence).
6. Commit code + records. `rm -rf project/target project/.run1-work`. Verify .gitignore. Do not push.
7. Continue to F045 only if budget genuinely remains; else stop cleanly with a specific next_action.

## 5. NEXT ACTION
§1 one batch → §3 fixes (1–6 blind, 7 one look) → targeted webp → ONE gate → §4 records → commit.
Do not redo F001–F043. Do not re-verify §2. Do not re-fetch S15. Do not rewrite vp8l.rs.