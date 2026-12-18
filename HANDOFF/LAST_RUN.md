# LAST_RUN — notes from the user

Previous session (run 13) hit the usage limit at the very START of F033
(it only read the gif stream-access analog; nothing was written). F031
AND F032 are both fully DONE, tested, recorded, and committed (d2d696f).
Do not re-verify F025–F032 beyond the one workspace run below.

## ⚠ STATE.md is STALE — STATE.json is authoritative
STATE.md was last written at F031 completion and still says "Current
feature: F032 IN_PROGRESS / Completed F001–F031 / NEXT ACTION F032".
That is WRONG. STATE.json (committed) says F031 DONE, F032 DONE,
F033 IN_PROGRESS, current_feature F033. F032 is FINISHED — do NOT redo
it. Rewrite STATE.md when you next update records.

## Repo state
- jpeg/ = {parse,edit,policy,fixture,mod}.rs. NO scans.rs yet (that's F033).
- All run-13 work is committed; nothing dangling. Run-13 local hashes
  (1a4ee1c, 10c8a8a, 2d991bb, d2d696f) were squashed by the harness into
  the "run 13" commit — don't grep for them.
- F031: run-12's parse.rs/fixture.rs wired (mod.rs/lib.rs/registry.rs;
  registry test ids now include jpeg@1); compiled clean first try; the
  ONLY failure was the predicted sof[6]→sof[9] test offset (one-line test
  fix, parser untouched). 16/16.
- F032: new edit.rs + policy.rs + JpegAdapter apply/serialize hooks.
  35/35 jpeg; workspace 108 core + 290 formats plain; zero warnings.
  (The last full run preceded a comment-only edit to edit.rs — re-run once.)

## Confirmed true — do not re-derive or re-check
F032 mechanics (jpeg/edit.rs apply_hook = JpegAdapter.apply):
- Preserve mode intercepts (a) size-changing SetField on a "data" Bytes
  field under a length-prefixed segment → rebuilds the segment length in
  ONE apply_many tx (length field first, then data) + resync; (b) Delete/
  Duplicate/Reorder on a SOS → moves the SOS+scan unit as one Raw tx +
  resync. Everything else → validate_op → generic engine. Raw/Structural
  keep generic single-node ops (stale length / orphaned scan = controlled,
  D021/D030).
- DHT symbols resize: new len must == sum(l0..l15) else UnsupportedValue
  (edit the counts first). JFIF thumbnail: len must == 3×x_thumbnail×
  y_thumbnail (JFXX unconstrained). Same-size data edits = plain SetField.
- InsertNode label "sos" in Preserve requires bytes = a complete SOS
  segment (FFDA, len≥2) + ≥1 scan byte; a bare SOS is rejected.
- SOS unit reorder: `to` = insertion index in the POST-removal child list,
  validated < pre-move len; to==index → UNLOGGED noop (seq 0). (Unlike
  gif frames, which logged identity moves.)
- jpeg.segment_length export policy: Recalculate = segment.span.end −
  length_field.span.start; Explicit(v) writes v into EVERY segment length
  (PNG chunk_length precedent); Preserve leaves stale; malformed/trailing/
  no-length nodes skipped; export-copy only (D021); out-of-range Explicit
  = Policy error.
check_order settled rules (D030): SOI first; ≤1 trailing, last; EOI
required, last EOI ends the file (trailing may follow), earlier EOIs
tolerated (multi-image); SOS↔scan adjacency; sof*/dhp before first SOS;
tables before first SOS OR after ANY scan; DNL right after its scan; EXP
right after DHP.
  ⚠ Trailing tables after the LAST scan are TOLERATED. A "must sit between
  scans (require a following SOS)" tightening was tried and REVERTED — it
  rejected legitimate last-scan deletion (orphaned tables). Don't re-tighten.
Core APIs (read from source): Editor::new defaults Raw; ed.set_mode(m)
REBUILDS PolicySet::for_mode(m) (Preserve/Combined→Recalculate default,
Structural/Raw→Preserve) — policies_mut().mode=X only flips mode and leaves
stale defaults, so use set_mode for policy tests. SetField on Bytes allows
ANY length (generic write leaves stale length). ReorderNode: to < pre-move
len, remove-at-from/insert-at-to, from==to unlogged noop. apply_many = one
tx with rollback. resolve_path: bare label only when UNIQUE among siblings,
else label[i]; last segment may be a field. FieldValue::as_u64(),
Document::len(), NodeFlags.trailing, OpKind (log.rs) all pub;
Span::checked_end() (no plain end()). FormatAdapter defaults: apply
Ok(None), serialize materialize, preview failed(Info preview.unavailable).
JPEG parse facts (still true): big-endian .with_endian(Endian::Big) on all
U8/U16 (D026); segment spans start at first fill FF; scan_data children are
span-only Payload (NO Bytes field); FF00 stays in data, FFFF fill, RSTn
restart_marker children, any other marker ends the scan; EOI→trailing
verbatim; nested SOI warned+preserved (multi-image deferred); SOF count
byte at segment offset 9.
Records: INVENTORY/jpeg.md 19 impl/12 partial/7 unimpl/1 N/A (39);
MUTATION_INVENTORY totals 134/21/279/3 = 437; gif 28/0/1/1; FORMAT_MATRIX
JPEG parse/raw/field/serialize YES, compressed/pixel/metadata NO;
DECISIONS through D030; TEST_PLAN has run-13 F031+F032 entries.
GIF F027–F030 done: 95 plain / 100 oracle-gif / 101 both (run 12). Oracles
NOT re-run in run 13 (gif untouched) — don't re-run unless you touch gif
(the image crate is a heavy cold build).

## F033 — next work (NOTHING implemented yet)
Scope (STATE.json): new jpeg/scans.rs — scan payload read/replace/truncate/
extend, stuffing-aware inspection, RSTn manipulation, bit-level edits,
multi-scan span mapping. Design sketch from run-13 thinking (UNVERIFIED —
not coded/tested; confirm against the source as you build):
- Pattern = gif/decode.rs read_lzw_stream/replace_lzw_stream (~lines
  567/583): locate span → RawReplace → resync_tree; they return EditError.
- Scans = root entropy_coded_data children in order; owning SOS = the
  preceding sibling.
- Pure inspect_scan(bytes): classify FF00 (stuffed data), FFFF (fill),
  FFD0–D7 (RSTn), other FFxx (end/invalid); logical data = destuffed bytes.
- replace/truncate/extend: Preserve validates the RESULTING scan bytes —
  every FF followed by 00/FF/D0–D7, no dangling trailing FF, non-empty
  (empty breaks SOS adjacency); Raw/Structural allow anything.
- Bit/byte edits on logical data: map logical→physical via inspection;
  handle stuffing transitions in one tx — byte becomes FF → insert 00
  after it; a stuffed FF becomes non-FF → remove the 00; then resync.
- RSTn: delete/insert at data boundaries (never inside an FF00 pair);
  renumber cycles D0..D7; DRI consistency reported, not enforced.
- Keep scan payloads span-only (materialize ranges; never store megabyte
  Bytes fields in the tree).

## Do first, in one batch
1. Fresh clone has no git identity: set local user.name "RasterWeave Agent",
   user.email "agent@localhost" before the first commit.
2. TASK.md hash drift at run boundaries is harness watermarking (9th
   occurrence expected): restore from 9972a37, verify hash 74e88aee…, add
   one short DECISIONS entry (next id D031), don't investigate. Bump
   STATE.json run to 14.
3. cargo test --workspace once (expect 108 core + 290 formats) + cargo
   check --workspace --all-targets (zero warnings).
4. Build F033 (jpeg/scans.rs) per above; wire mod.rs; tests; full
   workspace; then records (J27/J28 → IMPLEMENTED, J26 note,
   MUTATION_INVENTORY, FORMAT_MATRIX compressed-access cell, TEST_PLAN,
   STATE.json AND the stale STATE.md). Then F034.

Tooling: never issue parallel edit_file calls on the same file — they
raced and corrupted decode.rs/fixture.rs in run 11. One python script per
file: assert targets unique, replace, atomic rename. Oracle tests are
cfg-gated — a green plain run says nothing about them.
No new requirements; AMENDMENTS empty. Ignore uploads/ (GitHub UI text).