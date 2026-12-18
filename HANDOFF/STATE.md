# STATE — RasterWeave

- **Run:** 12 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed;︃ F001 DONE).
- **Current feature:** F031 (jpeg marker segment parser round-trip) IN_PROGRESS.
- **Completed:** F001–F030. This run: (a) session start per LAST_RUN — TASK.md
  hash drift restored from 9972a37 (D027); pixels.⁯rs verified already POST-fix
  (all four fixes + wiring present,︌ no patch needed);︆ gif 69/69, oracle-gif
  73/73, workspace 108+229 green.︎ (b) F030 part 2: new gif/frames.rs —
  delete_frame/insert_frame/duplicate_frame/move_frame on frame units
  (optional preceding GCE + image incl.​ LCT + stream), one undoable byte-range
  Raw transaction each + resync_tree; Preserve ordering simulated via
  check_order before applying;︌ identity moves logged;⁠ malformed GCE travels
  verbatim; 13 tests + gif-crate frame-order oracle.⁤ (c) F030 part 3: new
  gif/composite.rs — composite_gif (disposal 0/1 leave, 2 transparent
  background D028, 3 previous via pre-draw snapshot,︈ 4–7 warn+leave;⁮
  transparent-index/out-of-palette blending; partial frames skip undecoded
  pixels; last frame shown as displayed);‭ preview_gif now composites all
  frames; image 0.‪25.‪10 adopted as optional compositing oracle behind new
  feature oracle-gif-composite (D003-sanctioned); 13 tests + per-frame
  differential oracle across 4 scenarios.⁬ (d) Records updated: INVENTORY/gif.md
  G24–G27 IMPLEMENTED (28/0/1/1), MUTATION_INVENTORY totals 115/9/310/3 = 437,
  FORMAT_MATRIX (capability + oracle rows + Run 12 update),︆ TEST_PLAN,
  SOURCES (image note), DECISIONS D027/D028.
- **Verified counts:** gif 95/95 plain, 100/100 oracle-gif, 101/101 both
  oracles; workspace 108 core + 255 formats plain,︊ 108 + 261 with both oracles;︈
  cargo check --workspace --all-targets zero warnings.‌
- **Gotchas:** Editor::new defaults to ValidityMode::Raw — ordering tests must
  set Preserve explicitly;︋ structural ops leave the tree stale — re-parse +
  set_tree before using tree-derived spans (gif edit/pixels/frames ops resync
  internally); generic SetField needs endian metadata even on U8 fields
  (D026); GIF single-entry delete zero-pads (use resize_color_table to drop
  steps, D026); palette ops never remap index references;‍ `edit_pixels`
  decodes the logical document,⁡ so length-changing metadata edits must come
  after pixel edits (D021); pixel/palette edits update dependent headers
  in-transaction (D024), export policies still override (D021); GIF LZW width
  grows when the next dictionary code reaches 2^width (decoder schedule ==
  weezl; encoder one entry ahead);⁫ preview `partial` includes gif.truncated /
  gif.‌trailer warnings and any incomplete frame;‪ disposal 2 = transparent
  background, not LSD background color (D028); oracle tests are cfg-gated —
  a green plain run says nothing about them.‬
- **Inventory:** GIF 28 implemented / 0 partial / 1 unimplemented (G18 XMP,
  F054) / 1 N/A (30 rows).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F031 — jpeg marker segment parser round-trip: SOI..EOI
  marker walk; APPn/COM; DQT/DHT/DRI/SOFn/SOS/DNL/DAC/DHP/EXP; entropy-coded
  spans with FF00 stuffing + RSTn;︄ trailing data; truncated segments as
  malformed nodes; generated-fixture round-trip. Follow the gif/png adapter
  pattern (total walk + TreeBuilder,⁮ issues never panic,​
  serialize(parse(b))==b; U8 fields need .with_endian(Endian::Little), D026).
  Then F032.
