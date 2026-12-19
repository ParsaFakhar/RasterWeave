# STATE — RasterWeave

- **Run:** 15 (in progress).
- **Phase:** IMPLEMENTATION (Run 1 closed; F001 DONE).
- **Current feature:** none in flight; F034 DONE. Next is F035.
- **Completed:** F001–F034. This run: F034 finished (run 14 left it
  written-but-broken). Two defects fixed in `jpeg/metadata.rs`: the known
  compile error, and a real offset bug the new tests exposed — the rebuilt
  segment length was addressed with `span.len - payload.len` (4 bytes in,
  i.e. the *payload* start) instead of `payload.start - 2`, so `Preserve`
  rewrites silently clobbered the first identifier bytes. 12 new tests
  (58 jpeg total), workspace 108 core + 313 formats, zero warnings.
  Records updated: INVENTORY/jpeg.md J06–J14 (J10 ICC → IMPLEMENTED;
  shard now 22/9/7/1 = 39), MUTATION_INVENTORY totals 137/18/279/3 = 437,
  FORMAT_MATRIX JPEG metadata cell → PARTIAL + Run-15 update line,
  TEST_PLAN Run-15 section, DECISIONS D032.
- **Gotchas:** Editor::new defaults to Raw — Preserve guards only apply after
  `set_mode(Preserve)`; the tree is stale after byte edits → `resync_tree`
  (D015). The segment length field is always `payload.start - 2` (the span
  may start on fill bytes). ICC is strict on purpose: counts must agree and
  numbering must be 1..=count; document order is irrelevant. `write_icc_profile`
  only replaces a *contiguous* chain (non-contiguous → Unsupported, never
  reordered) and always writes ≤65519-byte chunks. `replace_jfif_thumbnail`
  rebuilds the length in every mode (it synthesizes the payload) and Preserve
  enforces 3×x×y. Exif/XMP/IPTC bodies stay opaque by design (F052/F054).
- **Inventory:** JPEG 22 implemented / 9 partial / 7 unimplemented / 1 N/A
  (39 rows). GIF 28/0/1/1 (G18 XMP unimplemented, F054).
- **Blockers:** none.
- **Authoritative tracker:** HANDOFF/STATE.json.
- **NEXT ACTION:** F035 — JPEG progressive and multi-scan structures:
  progressive scan script visibility/editing (Ss/Se/Ah/Al, spectral-band
  and successive-approximation coverage audits, T.81 G.1 scan ordering),
  cross-scan dependency validation, hierarchical DHP/EXP nesting, DAC
  fields, SOF3 predictor fields. Then its records and F036.
