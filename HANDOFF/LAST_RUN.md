# LAST_RUN — notes from the user

Session 9 stopped at a usage limit before STATE.md was refreshed.
STATE.json is authoritative and already correct (current_feature F028).
The user committed the working tree after the interruption, so F027 is in git.

Status:
- F025 verified DONE; F026 DONE.
- F027 DONE: gif/{mod,parse,fixture}.rs, GifAdapter registered as gif@1,
  16 gif tests passed last session (expect ~108 core + 176 formats, zero warnings).
- Records already updated for F027: STATE.json, INVENTORY/gif.md,
  MUTATION_INVENTORY.md (gif 21/3/5/1/30), FORMAT_MATRIX.md, TEST_PLAN.md.
- NOT done: STATE.md still says "F027 starting".

Do first, in one batch:
1. Run cargo test --workspace ONCE. Do not re-verify F025/F026/F027 beyond that.
2. Rewrite STATE.md to match STATE.json (F027 DONE, current F028).
3. Continue directly with F028 from NEXT ACTION in STATE.json.

TASK.md: the hash drift at each run boundary is harness watermarking,
not my edit. Restore from 9972a37 as in D022/D023, add one short
DECISIONS entry, and don't investigate further.

No new requirements. Any attached upload is not a LAST_RUN; ignore it.
