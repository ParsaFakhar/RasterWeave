# LAST_RUN.md — Run 14 cut off by usage limit. Run 15 = finish F034.

## 0. Read first
- F033 is DONE, committed and fully recorded. F034's code is WRITTEN but has ONE
  compile error, NO tests, NO records. That is the whole remaining slice (§3).
- Run-14 commits are LOCAL: 7e643c8 (session start), 1226953 (F033 code), f5950bb
  (F033 records), plus a STATE.md resync commit — on top of 1b2ea6a "run 13". I
  pushed the workspace. Verify §1 markers; if absent, say so in one line and stop.
- The shell cwd IS the repo root (workspace/project). `cd project` FAILS — this
  cost Run 14 two calls. Relative paths from cwd, never a cwd argument.
- Do NOT re-run a session-start baseline. Run 14 verified 108 core + 290 formats /
  zero warnings, then 108 + 301 after F033. The only uncommitted change is
  metadata.rs (broken). ONE gate is owed, after the F034 tests (§3 step 3).

## 1. Markers (one batch) + environment
- jpeg/scans.rs exists with 11 `#[test]`; jpeg/metadata.rs exists (~600 lines, ZERO
  tests); jpeg/mod.rs has `pub mod metadata;` AND `pub mod scans;`; DECISIONS.md
  ends at D031; INVENTORY/jpeg.md J27/J28 = IMPLEMENTED; MUTATION_INVENTORY totals
  136/19/279/3 = 437; STATE.json run=14, current_feature=F034; STATE.md says F033
  DONE / F034 IN_PROGRESS.
- `git config user.name "RasterWeave Agent"` + `user.email agent@localhost` (a
  fresh clone loses it; commits are local only, no push access).
- TASK.md: `sha256sum HANDOFF/TASK.md` → expect
  74e88aee8abccff0d8e38c5719aea696e56449690da5b54a8b95fd0ea2983b2a. Run 14 found it
  CLEAN (the ninth watermark never appeared). If drifted: restore from the newest
  commit in THIS clone whose TASK.md hashes clean — 9972a37 is NOT in this history,
  do not reference it — and add a DECISIONS entry. If clean: no restore, no entry.
- `bash ./init.sh` → cargo/rustc 1.100.1. `export PATH="$HOME/.cargo/bin:$PATH"` in
  EVERY shell call. python3 available for edit scripts.
- STATE.json features[F034].status may still say TODO (Run 14 set current_feature
  but not the status) — set IN_PROGRESS on resume.

## 2. CONFIRMED in Run 14 — do NOT re-verify, re-read or re-test
F033 (scans.rs is finished; never re-debug it):
- 11 tests green; semantics recorded in D031. jpeg total = 46 (16 F031 + 19 F032 +
  11 F033). Workspace after F033: 108 core + 301 formats, zero warnings.
- A restart marker at logical offset == new data length is LEGAL (trailing
  restart); RestartBeyondData fires only when offset > len.
- progressive fixture: scan0 physical 5 / logical 4 ([11,22,FF,33]); scan1 physical
  4 / logical 2 with RST1 first → sequence_ok FALSE (T.81 B.2.1: a scan's markers
  start at RST0; reported, never enforced). jpeg_restart_dnl: DRI 4, RST0 → true.
- ParseOutcome comes from rasterweave_core::adapter — jpeg::parse's import is
  private (E0603 if you copy it).
- Preserve validates the resulting scan SLICE (conservative dangling-FF rule,
  deliberate per D031); Raw/Structural accept anything (D021). Restart slots are
  kept at logical offsets on replace; fill is dropped on rebuild; bit edits are a
  single RawReplace growing 1→2 / shrinking 2→1; unchanged bits → Bits noop seq 0.

JPEG parse/fixture facts (do NOT re-read parse.rs 988l / fixture.rs 264l / edit.rs):
- Segment layout: [fill FFs][FF][marker][u16 BE length, counts itself][payload].
  payload start = length-field span end. len_span start = segment.span.start +
  (segment.span.len - payload.len), 2 bytes. Max payload 65533 (MAX_PAYLOAD).
- identifier Text values: "JFIF", "JFXX", "Exif\0" (TRAILING NUL — parse stores
  id[..len-1] of the 6-byte Exif\0\0; metadata.rs ident_of() trims it; do NOT
  "fix" parse.rs), "ICC_PROFILE", "FPXR", "Photoshop 3.0", "Adobe"; XMP URL
  contains "xap/1.0", extended XMP "xmp/extension".
- body start = identifier span end (+2 for ICC numbering). COM has no identifier →
  body = whole payload. Payload child labels: exif, xmp, extended_xmp,
  icc_profile, fpxr, photoshop; JFIF/JFXX child "thumbnail".
- ICC payload = "ICC_PROFILE\0" (12) + number u8 + count u8 + data; max data per
  chunk 65519 (ICC_CHUNK_DATA). JFIF: 14-byte header, x/y at payload offsets
  12/13, RGB at 14, Preserve requires 3*x*y.
- jpeg_metadata() = jfif_app0 + exif_app1 + icc_app2(1,2,[AA;8]) +
  icc_app2(2,2,[BB;8]) + adobe_app14 + photoshop_app13 + com("hello") + dqt +
  sof0(8,8) + dht_dc + sos3 + scan_bytes + EOI. jfif_app0 thumbnail is 0×0.
- Paths: jpeg/app0, jpeg/app1[0..1], jpeg/app2[0..1], jpeg/app13, jpeg/app14,
  jpeg/com (index among same-label siblings).
- Length-rebuild transaction (D024/D030 pattern): apply_many([RawReplace(len_span,
  new_len BE), RawReplace(body_span, bytes)]) then resync_tree — length precedes
  payload so both spans stay valid. jpeg::edit::validate_op is pub (call it in
  Preserve before InsertNode/DeleteNode); resync_tree is pub(crate).
- metadata_segments skips segments with no usable length field (malformed nodes
  stay byte-preserving, not addressable).

metadata.rs design — already decided, do NOT redesign:
- replace_meta_body: Preserve rebuilds length in-tx; Raw/Structural keep stale
  length (D021). replace_jfif_thumbnail ALWAYS rebuilds length (it synthesizes
  the whole payload) — deliberate; Preserve enforces 3*x*y.
- read_icc_profile: strict — counts must agree, numbering 1..=count after sorting
  by chunk_number (document order irrelevant); gaps/dups/mismatch → Malformed.
- write_icc_profile: empty refused; >255 chunks refused; existing ICC must be
  CONTIGUOUS (one RawReplace over the range; non-contiguous → Unsupported, never
  silently reordered); none existing → one InsertNode of concatenated segments at
  the metadata block after SOI.
- insert_meta_segment: marker 0xE0..=0xEF or 0xFE only; payload >65533 →
  PayloadTooLarge; index = after SOI's leading APPn/COM block.
- COM text: lossy UTF-8 read, UTF-8 write (documented). Structured Exif/XMP/IPTC
  stays F052/F054 — bodies opaque by design (J08/J09/J12 remain PARTIAL).

Binding gotchas:
- Editor::new defaults to Raw; guards need set_mode(Preserve). Tree is stale after
  byte edits → resync_tree (D015). Generic SetField needs endian metadata (D026).
- Span.len is a FIELD, not a method — that is the compile error (§3).
- Run 14's gate was cargo test --workspace + cargo check --workspace --all-targets
  (zero warnings). clippy/fmt were never part of it — follow PROTOCOL, do not
  invent extra gates.
- GIF oracles are cfg-gated (oracle-gif / oracle-gif-composite), green since Run
  12, untouched — do not re-run; a plain green run says nothing about them.
- Tests are in-crate unit tests (#[cfg(test)] mod tests) with
  crate::jpeg::fixture::* — no dev-dep restriction. Edit scripts: assert count==1
  BEFORE writing, temp+rename; new files via quoted heredoc.

## 3. Remaining F034 work — exactly this, in order
1. THE repair: metadata.rs ~line 580, inside replace_jfif_thumbnail:
   `seg.span.len.checked_sub(seg.payload.len())` → `seg.payload.len` (drop the
   parens; assert count==1). Then `cargo check -p rasterweave-formats`. If more
   errors surface they are in metadata.rs only — everything else compiled clean
   before it was added. Do not touch scans.rs or any other module.
2. Append the test module (~10 tests): segment listing/kinds/bodies on
   jpeg_metadata; COM body replace in Preserve (length 16, reparse clean, undo)
   vs Raw stale length; insert/delete segment + bad-marker and oversize-payload
   refusals; ICC reassembly (AA×8+BB×8, chunks 2); ICC count mismatch → Malformed;
   write_icc_profile 70000 bytes → 2 chunks (65519+4481), 2→1 contiguous replace,
   non-contiguous refusal; JFIF thumbnail None at 0×0 → 2×2 (12 bytes) round-trip
   + size-mismatch refusal; COM text; NotMetadata (jpeg/dqt, unknown path) +
   NoTree. Dev loop: `cargo test -p rasterweave-formats jpeg::metadata` (filtered).
3. ONE gate: cargo test --workspace (expect 108 core + 301 formats + the new
   metadata tests) + cargo check --workspace --all-targets, zero warnings. No
   other full-suite runs this slice.
4. Records: INVENTORY/jpeg.md J07–J12 per what landed (J10 ICC → IMPLEMENTED;
   J08/J09/J12 stay PARTIAL, notes updated); recount the shard (currently
   21/10/7/1 = 39) and MUTATION totals (currently 136/19/279/3 = 437);
   FORMAT_MATRIX JPEG metadata cell + update line; TEST_PLAN new Run-15 section;
   DECISIONS D032 (the metadata semantics in §2); STATE.json F034 DONE/passes +
   F035 next; STATE.md rewritten whole. Commit locally (feat(jpeg): … /
   docs(handoff): …).
5. Then F035 (progressive/multi-scan structures) if budget allows — its own
   slice, its own gate. Do not start it before F034 is committed.

## 4. NEXT ACTION
§3 in order. Do not redo F001–F033. Do not re-verify anything in §2. One gate.