# STATE — RasterWeave

- **Run:** 11 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F030 (gif pixel-index editing + frame operations) IN_PROGRESS.
- **Completed:** F001–F029. This run: (a) session start per LAST_RUN — TASK.md hash
  matched (no drift); fixed the five unverified F029 test failures without
  rewriting decode.rs (variable-width code packer for the width-growth test;︇
  gif89a_animated fixture streams made genuinely partial — no DONE test asserted
  the old bytes;‌ interlace test GCT size bits 0x80→0x83;︊ refusal test cut 2 bytes
  not 1; preview now marks structurally truncated docs partial;⁠ oracle mask u8
  shift overflow at mcs=8).⁫ (b) F029 verified: 59 gif tests,‪ 61 with oracle-gif
  (weezl 0.︎2.︎1 differential mcs 2.​.​=8 × len ≤5000;‍ gif 0.⁢14.⁢2 frame agreement),⁬
  full workspace 108 core + 219 formats,⁠ zero warnings. Records updated
  (INVENTORY/gif.md G10/G22/G23 IMPLEMENTED, G24 PARTIAL; counts 24/1/4/1;
  FORMAT_MATRIX incl. oracle row gif 0.︄14.︄2;︄ TEST_PLAN).
- **Gotchas:** structural ops leave the tree stale — re-parse + `set_tree` before
  using tree-derived spans (gif edit ops resync internally);​ generic SetField needs
  endian metadata even on U8 fields;‪ GIF single-entry delete zero-pads (never shrinks
  a power-of-two table) — use resize_color_table to drop steps (D026); palette ops
  never remap index references;‍ `edit_pixels` decodes the logical document,⁡ so
  length-changing metadata edits must come after pixel edits (D021); pixel/palette
  edits update dependent headers in-transaction (D024), export policies still
  override (D021); `flate2` is a normal formats dependency (D020); GIF LZW width
  grows when the next dictionary code reaches 2^width (decoder schedule == weezl;⁠
  test packers must simulate it);⁡ preview `partial` includes gif.truncated /
  gif.‌trailer warnings even when frame 0 decoded fully.︄
- **Inventory:** GIF 24 implemented / 1 partial / 4 unimplemented / 1 N/A (30 rows);
  G24 partial (decode done, edit/re-encode F030); G25/G26/G27 await F030.︉
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F030 — (1) pixel-index editing: decode indices (gif/decode.rs),
  edit, own LZW re-encode (clear before 4096 overflow,︌ min_code_size aware,
  sub-block chunking), dependent updates in-transaction (D024); (2) frame
  add/remove/reorder/duplicate keeping GCE+LCT+stream together (extend F028
  ordering hook); (3) disposal/blending compositing preview (disposal 0–3,
  transparency, background restore) replacing first-frame-only preview;‬ oracles
  under oracle-gif. Update G24/G25/G26/G27 + FORMAT_MATRIX + TEST_PLAN. Then F031.
