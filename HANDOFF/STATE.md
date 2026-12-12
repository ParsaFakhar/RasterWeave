# STATE — RasterWeave

- **Run:** 10 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed; F001 DONE).
- **Current feature:** F029 (gif LZW stream access + tolerant decoder) IN_PROGRESS.
- **Completed:** F001–F028. This run: (a) session start per LAST_RUN — one workspace
  test run (green), STATE.md synced, TASK.md watermark drift restored from 9972a37
  (sixth occurrence, D025, LAST_RUN-authorized); (b) F028: new gif/edit.rs — typed
  SetField edit+re-parse proven for every F027 schema; quantized GCT/LCT
  insert/delete/resize (2^(size+1), zero padding, gct_size/lct_size bits updated
  in-transaction + re-parse); Preserve-mode block ordering (check_order/validate_op
  mirroring png: header/LSD/GCT first, trailer last, GCE immediately before its
  image/plain-text; Structural/Raw allow controlled inconsistencies); adapter apply
  hook rebuilds sub-block length prefixes and splits >255-byte data in Preserve
  (D026); fixed F027 schema gap — all 18 U8 fields now carry endian metadata.
  26 new tests; suite 108 core + 202 formats, zero warnings.
- **Gotchas:** structural ops leave the tree stale — re-parse + `set_tree` before
  using tree-derived spans (gif edit ops resync internally); generic SetField needs
  endian metadata even on U8 fields; GIF single-entry delete zero-pads (never shrinks
  a power-of-two table) — use resize_color_table to drop steps (D026); palette ops
  never remap index references; `edit_pixels` decodes the logical document, so
  length-changing metadata edits must come after pixel edits (D021); pixel/palette
  edits update dependent headers in-transaction (D024), export policies still
  override (D021); `flate2` is a normal formats dependency (D020).
- **Inventory:** GIF 21 implemented / 3 partial / 5 unimplemented / 1 N/A (30 rows);
  F028 upgraded G03/G06/G08/G09/G11–G17/G19/G21 notes; G10/G22/G23 await F029.
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F029 — new gif/decode.rs: own tolerant GIF LZW decoder
  (variable-width codes, clear/EOI, deferred clear, 12-bit cap, sub-block chain
  concat, partial output + issues), interlace 4-pass order, first-frame RGBA8 preview
  via FormatAdapter::preview (bmp/decode.rs pattern), sub-block-aware lzw_data raw
  replace; weezl 0.2.1 oracle (already a workspace dep, S04). Update INVENTORY/gif.md
  G10/G22/G23 + FORMAT_MATRIX + TEST_PLAN. Then F030.
