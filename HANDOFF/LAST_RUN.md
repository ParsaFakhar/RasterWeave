# LAST_RUN — notes from the user

Previous session (run 12) hit the usage limit during F031, right after
writing jpeg/parse.rs. F030 is fully DONE and recorded. Do not re-verify
F025–F030 beyond the one workspace run below. The old pixels.rs pre-fix
warning is RESOLVED — run 12 confirmed all four fixes + wiring were already
in the repo; no patch was needed.

## Repo state: jpeg parser written but NEVER compiled or wired
jpeg/fixture.rs (264 lines) and jpeg/parse.rs (968 lines) exist as written,
but were created AFTER the last local commit (2254e43) — there is no
feat(jpeg) commit; they rode along in the harness "run 12" commit. Verify
both exist (wc -l). Nothing else was done for F031. Do NOT rewrite them;
wire, compile, fix:
1. Create jpeg/mod.rs: `pub mod parse;` + `#[cfg(test)] mod fixture;` +
   `pub use parse::{parse_jpeg, JpegAdapter};` (mirror gif/mod.rs style).
2. lib.rs: add `pub mod jpeg;` + `pub use jpeg::JpegAdapter;`.
3. registry.rs: register JpegAdapter after gif, AND update its
   default_registry_detects_png test — it asserts exactly
   ["png@1","bmp@1","gif@1"] and will fail once jpeg@1 is registered.
4. cargo test -p rasterweave-formats jpeg. 16 tests are written but were
   never run; compile errors/failures are possible — fix targeted, don't
   rewrite. Then full workspace once (expect 108 core + 271 formats plain)
   and cargo check --workspace --all-targets (zero warnings).
Predicted failure (read from the code, NOT yet run — verify first):
malformed_segments_preserve_bytes sets `sof[6] = 4` claiming it is the SOF
component-count byte, but segment offset 6 is height-lo. The segment header
is 4 bytes (FF, marker, len_hi, len_lo), so payload offset 5 (count) is at
segment offset 9. Use `sof[9] = 4`, else no jpeg.sof issue is emitted and
the assertion fails.

## Confirmed true — do not re-derive or re-check
- F030 complete: pixels.rs (part 1), frames.rs (part 2), composite.rs
  (part 3). gif 95/95 plain, 100/100 oracle-gif, 101/101 both oracles;
  workspace 108+255 plain / 108+261 both; zero warnings. GIF oracles were
  green in run 12 — don't re-run oracle-gif/oracle-gif-composite unless you
  touch gif (the image crate is a heavy cold build).
- frames.rs: frame unit = optional preceding GCE + image (LCT+stream inside);
  delete/insert/duplicate/move = one apply_many of Raw ops + resync_tree;
  Preserve ordering enforced via check_order on simulated post-op labels
  (Raw ops bypass the adapter hook); identity moves logged; malformed GCE
  travels verbatim; indices never remapped.
- composite.rs: disposal 0/1 leave, 2 → transparent rect (D028, web compat,
  NOT the LSD background color), 3 → pre-draw snapshot restore, 4–7
  warn+leave; transparent/out-of-palette/partial pixels skip; last frame's
  disposal not applied; preview_gif composites all frames. image 0.25.10
  oracle behind NEW feature oracle-gif-composite (D003-sanctioned).
- Editor::new defaults to ValidityMode::Raw — ordering tests must set
  ed.policies_mut().mode = Preserve explicitly (this was the only frames
  test failure; fixed in-test, not in frames.rs). Matters for F032 too.
- Core APIs (read from source): FormatAdapter has default apply Ok(None),
  serialize = materialize, preview = failed(Info preview.unavailable) —
  JpegAdapter only implements id/extensions/sniff/parse. TreeBuilder::new/
  add_node/add_field/build; Span::checked_end() (no plain end()); Limits
  fields pub + check_file/check_nodes/check_alloc/check_inflate;
  Endian::Big exists.
- JPEG is big-endian: every U8/U16 field carries .with_endian(Endian::Big)
  (D026: generic SetField needs endian metadata even at width 1).
- Spec sources S08 (ITU-T T.81) / S09 (JFIF 1.02) already in SOURCES.md —
  no new research needed for the marker walk.
- parse.rs design decisions to keep: segment spans start at the first fill
  FF so root children stay contiguous; scan_data children are span-only
  Payload (NO Bytes field — deliberate, scans can be megabytes); FF00 stays
  in scan data, FFFF is fill, RSTn become restart_marker children, any other
  marker ends the scan; EOI → trailing verbatim; nested SOI warned and
  preserved (multi-image parsing deferred).
- F030 records already updated: INVENTORY/gif.md 28/0/1/1 (only G18 XMP
  unimplemented, F054), MUTATION_INVENTORY totals 115/9/310/3 = 437,
  FORMAT_MATRIX, TEST_PLAN, DECISIONS D027/D028, STATE run 12, F030 DONE,
  F031 IN_PROGRESS. STATE.json next_action already describes F031; the
  STATE.md gotchas section is current — trust it.

## Do first, in one batch
1. Fresh clone has no git identity: set local user.name "RasterWeave Agent",
   user.email "agent@localhost" before the first commit.
2. TASK.md hash drift at run boundaries is harness watermarking (8th
   occurrence expected): restore from 9972a37, verify hash 74e88aee…, add
   one short DECISIONS entry (next id D029), don't investigate. Bump
   STATE.json run to 13.
3. Wire jpeg (above), test, fix, then full workspace once.
4. F031 records when green: INVENTORY/jpeg.md rows for parse/round-trip
   coverage only (field editing is F032, tolerant decode F036 — leave those
   rows), MUTATION_INVENTORY counts, FORMAT_MATRIX JPEG row (structural
   parse YES, rest still NO), TEST_PLAN, STATE. Then F032 (jpeg structural
   field + coding-table editing).

Run-12 local hashes (2f92de8, d189c23, 2a508b4, 2254e43) were squashed by
the harness into the "run 12" commit — don't grep for them (same as ca74b38
becoming b239755 "run 11").
Tooling: never issue parallel edit_file calls on the same file — they raced
and corrupted decode.rs/fixture.rs in run 11. One python script per file:
assert targets unique, replace, atomic rename. Oracle tests are cfg-gated —
a green plain run says nothing about them.
No new requirements. Ignore uploads/ (GitHub UI text).