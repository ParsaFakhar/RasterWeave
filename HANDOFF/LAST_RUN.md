# LAST_RUN — notes from the user

Previous session ended at a usage limit in the middle of F029 (gif decode).

State of the tree:
- gif/decode.rs is fully written (tolerant LZW decoder, decode_gif frame walker,
  deinterlace, preview_gif, read_lzw_stream / replace_lzw_stream, tests incl.
  oracle-gif-gated weezl and gif-crate tests).
- Wiring done: edit::resync_tree is pub(crate); GifAdapter::preview added in
  parse.rs (with Document / PreviewLimits / PreviewOutcome imports); gif/mod.rs
  declares `decode` and re-exports its API.
- The last edit fixed one test borrow error (out.image.as_ref().unwrap() in
  preview_downscale_and_adapter_dispatch).
- NOT verified: the tests were never re-run after that fix. More compile errors
  or test failures are possible, for example PreviewImage needing
  PartialEq/Debug for the assert_eq!(via.image, out.image) line.
- NOT done: records for F029. Check STATE.json, INVENTORY/gif.md (G10, G22, G23,
  G24), FORMAT_MATRIX.md, MUTATION_INVENTORY.md counts, TEST_PLAN.md and
  STATE.md. STATE.json is authoritative; trust it over STATE.md.

Do first, in one batch:
1. cargo test -p rasterweave-formats gif, then the same with
   --features oracle-gif. Fix whatever fails without rewriting decode.rs.
2. Once green, run the full cargo test --workspace once.
3. Update the F029 records, set F029 DONE only with passing evidence, refresh
   STATE.md, commit.
4. Continue directly with F030 from NEXT ACTION.

Do not re-verify F025-F028 beyond that test run.

TASK.md: hash drift at each run boundary is harness watermarking, not my edit.
Restore from 9972a37 as in D022/D023, add one short DECISIONS entry, and don't
investigate further.

No new requirements. Ignore any file in uploads/; it is unrelated platform text.
