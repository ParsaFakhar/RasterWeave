# LAST_RUN — notes from the user

Previous session (run 11) hit the usage limit during F030, right after part 1
was committed (ca74b38). F029 is DONE and fully recorded. Do not re-verify
F025–F029 beyond the test runs below.

## Repo warning: pixels.rs may be the PRE-FIX draft — check, then patch, don't rewrite
The pixels.rs I synced is the first draft written in the sandbox; three fixes
were applied and tested afterwards and may not be in my copy. If these greps
match, apply the fix (each was a confirmed failure, not a guess):
1. `#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]` on PixelError
   → `#[derive(Debug, thiserror::Error)]`. EditError implements none of
   Clone/PartialEq/Eq (E0277/E0369). Tests use matches!, nothing else needs them.
2. Top import `use crate::gif::decode::{self, ...}` → drop `self` (unused in
   lib code, warning). In mod tests use
   `use crate::gif::decode::{self, decode_lzw, read_lzw_stream};`.
3. Test encode_repetitive_and_clear_overflow: `(i % 7)` → `(i % 4)`
   (mcs=2 literals are 0..3; index 4 → IndexTooLarge).
4. Test edit_pixels_interlaced_frame: the literal stream must be pass-order
   rows, not sequential 0..15. Replace the push loop with
   `for row in [0u16, 2, 1, 3] { for x in 0..4u16 { codes.push(row * 4 + x); } }`.
   Sequential order decodes row-major as 0,1,2,3,8,9,10,11,4,5,6,7,12..15 and
   the (2,1)==6 assert fails with 10.
Also verify this wiring exists (applied in sandbox; may be missing from my copy):
- decode.rs: `pub(crate) fn lzw_data_span`; `pub(crate) fn chunk_sub_blocks`
  (≤255-byte chunks + 0x00 terminator); replace_lzw_stream uses it.
- gif/mod.rs: `pub mod pixels;` + re-exports edit_pixels, encode_lzw, get_index,
  interlace, reencode_frame, rgba8, PixelEditOutcome, PixelError.

## Confirmed true — do not re-derive or re-check
- gif/decode.rs decoder is spec-correct; all five original F029 test failures
  were test/fixture bugs, fixed and committed (93a1d95). Both oracles pass.
- gif89a_animated fixture streams are DELIBERATELY partial (frame0
  [0x44,0x34,0xFF,0xFF], frame1 [0x44,0x02]). edit_pixels_refusals depends on
  frame 0 being partial. Do not "repair" the fixture.
- LZW width schedules are settled (weezl-verified both directions, mcs 2..=8,
  len ≤20000, plus 30000-pixel clear overflow): decoder grows width when its
  next == 2^width after adding an entry; the encoder is one entry ahead (adds
  on every emit incl. the first after clear) and grows when next == 2^width + 1;
  at next == 4096 it emits CC at width 12, resets, drops the pending pair.
- interlace() is the exact inverse of deinterlace() (identity tested 1x1, 4x4,
  5x7, 2x3, 8x9); 4x4 pass order = rows [0,2,1,3].
- edit_pixels: SetField(min_code_size) before RawReplace(chunked stream) in one
  apply_many = one undoable tx; the mcs byte precedes the payload so spans stay
  valid; resync_tree after. Index 200 → mcs 8 + header update + single-undo
  restore all tested. Partial/Error frames and pixel-count changes refused.
- Core APIs (read from source): apply_many wraps begin_tx/commit_tx with
  rollback; resolve_path supports `gif/image[i]` and trailing field names;
  PathTarget::Field(NodeId, field_idx); Field{name,span,value,endian,bit_offset};
  PreviewImage already derives PartialEq/Debug; edit.rs resync_tree is
  pub(crate); check_order/validate_op enforce Preserve ordering (header/LSD/GCT
  first, trailer last, GCE immediately before its image/plain-text) and pass
  through in Structural/Raw. bmp/pixels.rs edit_pixels is the pattern to mirror.
- Deps: weezl 0.2.1, gif 0.14.2 (workspace, optional, feature oracle-gif).
  Oracle tests are cfg-gated: a green plain run says nothing about them.

## Verified test state
- After F029 fixes: full workspace 108 core + 219 formats, zero warnings.
- After pixels.rs fixes: gif 69/69; with --features oracle-gif 73/73.
  Full workspace NOT re-run after pixels.rs — run it once (expect 229 formats).

## Do first, in one batch
1. Fresh clone has no git identity: set local user.name "RasterWeave Agent",
   user.email "agent@localhost" before the first commit.
2. Apply/verify the pixels.rs fixes + wiring, then cargo test -p
   rasterweave-formats gif, then --features oracle-gif, then full workspace once.
3. STATE.json's next_action was edited AFTER commit ca74b38 and may be lost.
   If it still describes all of F030: part 1 (encode_lzw + edit_pixels) is
   nonetheless DONE — don't redo it. F030 stays IN_PROGRESS.
4. Continue F030 part 2: new gif/frames.rs — delete_frame/duplicate_frame/
   move_frame treating the optional preceding GCE + image block as one unit
   (unit span = GCE start..image end; byte-range Raw ops + resync_tree; keep
   Preserve ordering; root labels per edit.rs BLOCK_LABELS). Then part 3:
   disposal/blending compositing preview (0/1 leave, 2 background, 3 previous,
   transparent index) replacing first-frame-only preview_gif.
5. F030 records NOT yet updated: INVENTORY/gif.md G24 (still PARTIAL) /
   G25/G26/G27, MUTATION_INVENTORY counts (currently gif 24/1/4/1, totals
   111/10/313/3 = 437), FORMAT_MATRIX pixel-edit cell, TEST_PLAN, STATE.md.
   Update when the work lands. Then F031 (jpeg marker parser).

TASK.md: hash drift at run boundaries is harness watermarking, not my edit.
Restore from 9972a37 as in D022/D023/D025, add one short DECISIONS entry, don't
investigate. (Hash matched 74e88aee… at run 11 start.)
Tooling: never issue parallel edit_file calls on the same file — they raced and
corrupted decode.rs/fixture.rs last run (duplicated fragments appended). One
python script per file: assert targets unique, replace, atomic rename.
No new requirements. Ignore uploads/.