# LAST_RUN.md — F045 (VP8 lossy bitstream): parser + fixtures written & compiling. ONE confirmed BoolWriter bug (fix §3, verified). fields.rs editing surface designed, not yet applied (§4).

## 0. State of the tree (facts)
- `webp/vp8.rs` (new, ~623 lines), `fixture.rs`, `parse.rs`, `mod.rs` carry the F045 code.
  It may be uncommitted or squashed into "run 25" — either way the code IS present.
- **`BoolReader` (vp8.rs) is CORRECT** — it is the RFC 6386 §20.2 reference algorithm.
  **`BoolWriter` (fixture.rs) is BROKEN** — exact fix in §3, verified end-to-end. All 5
  failing `webp::vp8` tests stem from it; the parser and every test expectation are right.
  Do NOT edit the tests or the parser to chase those failures.
- **`fields.rs` has NO F045 edits yet.** The full editing-surface design is in §4 — apply it.
- F001–F044 DONE. Gate **575 = 108 core + 413 formats + 54 cli**, zero warnings. Do not
  re-run F043/F044 gates or re-read vp8l.rs / policy.rs / fields.rs's F043 parts to "confirm".
- **D048 = the run-25 TASK.md drift entry (already committed).** The F045 feature decision
  is the next free number (**D049** unless a new drift entry intervenes).
- `init.sh` ends with `cargo check -q` → "init ok" proves compilation. No baseline suite run.
- Gate = `cargo test --workspace` + `cargo check --workspace --all-targets`, zero warnings.
  No clippy/fmt. Oracles are non-default — do not run. Targeted webp dev runs are fine; the
  FULL gate once, at the end.
- cwd = WORKSPACE ROOT, repo ./project. `cd project` PERSISTS within one bash call — always
  `(cd project && …)` subshells; never pass cwd. `export PATH="$HOME/.cargo/bin:$PATH"` every Rust call.
- **edit_file tool is UNRELIABLE** (silent no-ops; once duplicated mod.rs's tail). Use python
  edits with `assert s.count(old)==1` + atomic rename, verify with grep. (D047 / STATE gotchas.)
- Commits LOCAL; user downloads + squashes "run N". Set git identity if empty
  (`RasterWeave Agent` / `agent@localhost`, local only).
- Context discipline: `wc -l` first, grep/sed ranges < 250 lines, never cat > 300.

## 1. ONE batch decides everything — then STOP verifying
    (cd project && git log --oneline -3 ; git status --porcelain)
    ls crates/rasterweave-formats/src/webp/                 # vp8.rs MUST exist
    sha256sum HANDOFF/TASK.md                               # expect 74e88aee…
    tail -2 HANDOFF/DECISIONS.md                            # D048 (drift) last; D049 free
    python3 -c "import json;d=json.load(open('HANDOFF/STATE.json'));print(d['run'],d['current_feature'],[f['status'] for f in d['features'] if f['id']=='F045'])"
- vp8.rs present + F045 IN_PROGRESS → go to §3. Bump run to 26, keep IN_PROGRESS, commit checkpoint.
- **TASK.md drift is RECURRING** (15th handled in run 25, D048): the user's squash re-injects
  invisible Cf/variation-selector chars + synonym paraphrase (hash oscillates b6c23181…↔74e88aee…).
  If drifted: restore verbatim from the newest clean commit (`dc25416` run 22, or `2bc44d8` run 17),
  verify 74e88aee…, ONE drift DECISIONS entry, commit. **Never strip invisible chars** (lossy —
  synonyms differ; D035/D037/D040). Do not re-investigate the oscillation or re-hash every commit.
- Upload attachment is GitHub UI boilerplate → ignore, no amendments. AMENDMENTS still empty.

## 2. CONFIRMED — do NOT re-fetch S16, re-derive, or re-verify
RFC 6386 layout (verified via S16 Annex A §19.1/19.2 + §20.2 reference decoder + dixie.c):
- **Frame tag** LE24: bit0 frame_type (0=key), 1–3 version, 4 show_frame, 5–23 first_partition_size.
  Keyframe: start code **9D 01 2A**, then 2× LE16: dim = v & 0x3FFF, scale = v >> 14.
- **Bool header order** (Annex A — note the corrections vs naive recall):
  1. key only: color_space L1, clamping_type L1
  2. segmentation_enabled L1; if set: update_map L1, update_data L1; if update_data:
     feature_mode L1, 4×(quant flag L1 + if set L7+sign), 4×(lf flag L1 + if set L6+sign);
     **THEN** if update_map: 3×(tree-prob flag L1 + if set L8).  ← feature data BEFORE tree probs.
  3. filter_type L1, loop_filter_level L6, sharpness L3; lf_adjust L1; if set: lf_delta_update L1;
     if set: 4×ref(flag+L6+sign) + 4×mode(flag+L6+sign).
  4. log2_partitions L2 → n = 1<<v.
  5. quant_indices: **y_ac_qi L7 always**, then 5 deltas (flag L1 + if set L4+sign) in order
     **y_dc, y2_dc, y2_ac, uv_dc, uv_ac**.
  6. key: refresh_entropy_probs L1. inter: refresh_golden L1, refresh_alternate L1,
     if !golden copy_buffer_to_golden L2, if !alt copy_buffer_to_alternate L2, sign_bias_golden L1,
     sign_bias_alternate L1, refresh_entropy_probs L1, refresh_last L1.
  7. **STOP before token_prob_update()** — its 1056 context-dependent flags (4×8×3×11) need the
     kCoeffUpdateProbs table = F046. mb_no_skip_coeff/prob_skip_false come after → stay opaque.
- **Partition sizes**: raw uint24 LE ×(n−1) at the **END of partition 0** (last 3(n−1) bytes);
  last partition = remainder. NOT bool-coded.
- **Bool decoder (§20.2, left-aligned)**: init value=(b0<<8)|b1, range=255, bit_count=0 (len<2 →
  value 0, eof). get(prob): split=1+((range−1)*prob)>>8; big=split<<8; value≥big → range−=split,
  value−=big, bit 1 else range=split, bit 0; while range<128 { value<<=1; range<<=1; bit_count++;
  if bit_count==8 { bit_count=0; load next byte OR into low 8 bits, else eof } }. value is u32
  (CAN exceed 2^16 — that is fine, do not "fix" it). uint(n)=MSB-first n×get(128).
  **int(n): magnitude then sign bit ALWAYS read, even for 0.** maybe_int = flag ? int : 0.
- segment_feature_mode: Annex A/libwebp say 1=absolute (§9.3 prose is reversed — known RFC
  inconsistency). Store the raw bit; don't interpret it in the field name.
API facts (checked against core — settled):
- Generic `Bits` encoder is SINGLE-BYTE only (span.len==1, shift+width≤8). So VP8 `width`/`height`
  (14-bit, span 2) and `first_partition_size` (19-bit, span 3) need adapter lowering;
  frame_type/version/show_frame/horizontal_scale/vertical_scale (single byte) use the generic
  encoder; `partition_size_i` U32 span 3 LE uses the generic uint24 encoder (D046).
- **TreeBuilder has NO node_mut and its `tree` field is PRIVATE** → buffer fields, add nodes
  AFTER walking their contents (D047). vp8.rs already does this.
- Generic `set_field` resolves ONLY `PathTarget::Field`; node-target `SetField{Bytes}` goes
  through `payload_edit` exclusively. `check_integrity` checks only links/depth — sibling span
  overlap is legal; field spans need not lie inside the owning node's span.
- `payload_edit` (fields.rs) currently accepts labels "data"|"lz77" and requires the DIRECT parent
  to be a chunk with `chunk_size`; lz77 shared-first-byte Bits merge (D047). §4 extends it.
- `resync` = full re-parse (materialize + parse_webp + set_tree). `Editor::read_range` → Vec<u8>.
  `MutationOp::Bits{at,mask,value}` exists. `to_usize` → Result. `FieldValue::I64` for signed values.
- Bool-coded field spans are byte-rounded consumed regions (approximate) — there is NO
  byte-addressable bit position, which is WHY typed SetField on them is refused in ALL modes (§4).
  Per-element update flags are not exposed; an absent value field = decoder default (0 / prob 255).
Counts / history (do not recount):
- F045 adds **9 vp8.rs tests** (4 passed / 5 failed only because of the writer) + the fields tests
  you add in §4. Gate = 575 + those. `webp::vp8` filter matches vp8 AND vp8l (18 tests = 9+9).
- 44 of 89 features done (F001–F044). CLI facts settled: in-process run(args), no assert_cmd,
  OpKind lowercase, allow_hyphen_values, text:/hex: prefixes, PNG insert index 2, Editor::new Raw.

## 3. The BoolWriter bug — CONFIRMED fix (apply blind; verified end-to-end)
Root cause: `finish()` right-aligns `low` in the byte array, but the stream is the FRACTION
low / 2^(8+shifts) and must be **LEFT-aligned**. Trace: put(1,225) → low=1792, range=248,
shifts=3; correct first byte = 1792>>3 = **0xE0**, current code emits 0x07. ALSO the current
`put` renormalizes by growing `shifts` and shifting only `range` (low unshifted, boundary
split<<shifts) — wrong. The correct explicit formulation shifts BOTH low and range on renorm
and uses boundary low+split. Replace `put`/`add_low`/`finish` and ADD `shl1` in fixture.rs:
```rust
pub fn put(&mut self, bit: u32, prob: u8) {
    let split = 1 + (((self.range - 1) * u32::from(prob)) >> 8);
    if bit == 1 { self.add_low(split); self.range -= split; } else { self.range = split; }
    while self.range < 128 { self.shl1(); self.range <<= 1; self.shifts += 1; }
}
/// low += v (small integer at the least-significant end).
fn add_low(&mut self, v: u32) {
    let mut carry = u64::from(v);
    let mut i = 0;
    while carry != 0 {
        if i == self.low.len() { self.low.push(0); }
        let s = u64::from(self.low[i]) + (carry & 0xFF);
        self.low[i] = s as u8;
        carry = (carry >> 8) + (s >> 8);
        i += 1;
    }
}
/// low <<= 1 across the little-endian byte vector (u16 math — no debug overflow).
fn shl1(&mut self) {
    let mut carry = 0u8;
    for b in self.low.iter_mut() {
        let v = (u16::from(*b) << 1) | u16::from(carry);
        carry = (v >> 8) as u8;
        *b = v as u8;
    }
    if carry != 0 { self.low.push(carry); }
}
pub fn finish(self) -> Vec<u8> {
    let total = ((8 + self.shifts + 7) / 8) as usize;
    let pad = (8 - self.shifts % 8) % 8;
    // LEFT-align low within `total` bytes (the stream is a fraction, not an integer).
    let mut x = self.low.clone();
    if pad > 0 {
        let mut carry = 0u8;
        for b in x.iter_mut() {
            let v = (u16::from(*b) << pad) | u16::from(carry);
            carry = (v >> 8) as u8;
            *b = v as u8;
        }
        if carry != 0 { x.push(carry); }
    }
    x.resize(total, 0);
    let mut out: Vec<u8> = x.into_iter().rev().collect();
    out.extend_from_slice(&[0, 0]); // pad so the decoder's lazy loads never run past the buffer
    out
}
```
**Verified** (independent Python sim of this exact writer + the §20.2 reader): 4000-bit
round-trip OK; segmented fixture decodes to quant_0=37, quant_2=−12, lf_1=−5, probs 200/100,
level 9, sharp 3, ref_lf_0=7, y_ac_qi 4, y_dc −2 (absent flags absent); inter refresh_last=1,
no color_space/copy_golden; multipart log2=2. Header sizes: minimal 7B (p0 16 ✓), segmented 16B
(p0 24 ✓), inter 7B (p0 12 ✓), multipart 7B (≤15 ✓). **After this fix `webp::vp8` = 18/18 with
NO test or parser edits.** The u16 math in shl1/finish is required (u8<<1 / u8<<7 panic in debug).

## 4. fields.rs F045 editing surface — designed, NOT yet applied (apply via python)
- Add `Node` to the tree import.
- `preserve_min_payload(chunk: &Node) -> u64` (was `&str`): VP8X 10, ANIM 6, **"VP8 " → 10 if
  frame_type field raw==0 (keyframe) else 3**, none→0. Update the call site to pass `chunk`.
- `payload_edit`: replace the direct-parent chunk lookup with a walk UP through Structure
  ancestors to the nearest node with a `chunk_size` field (len 4) — VP8 partition data is nested
  under partition[i]. Prefix arithmetic (chunk_payload_len − payload.len) still holds.
- `validate_op` SetField arm: `vp8l_field_gate(...)?; return vp8_field_gate(...)`.
- `vp8_field_gate` (Preserve): climb to "VP8 " Structure ancestor; non-chunk descendant fields
  refused; on the chunk: frame_type refused (layout change); start_code locked to Bytes[9d,01,2a];
  version allowed iff ≤3; show_frame/horizontal_scale/vertical_scale/first_partition_size allowed;
  width/height allowed iff ≥1; `partition_size_*` allowed; everything else refused.
- `vp8_bool_field_refusal` (**ALL modes**): SetField resolving to a field on a "header" Structure
  node with a "VP8 " ancestor → `UnsupportedValue` ("bool-coded, no byte-addressable encoding;
  edit the partition payload raw"). J31 named-Unsupported precedent. Call it in apply_hook for
  SetField BEFORE payload_edit.
- `vp8_dims_edit`: width at payload+6 / height at +8, RMW 2 bytes preserving scale (`& 0xC000`),
  raw ≤ 0x3FFF, RawReplace + resync. `vp8_first_part_size_edit`: RMW 3 bytes at payload start,
  preserve low 5 bits (`& 0x1F`), raw ≤ 0x7FFFF, RawReplace + resync. Mirror vp8l_dims_edit.
- `apply_hook` order: SetField → bool refusal (all modes) → payload_edit(Bytes) → validate_op →
  vp8l_dims_edit → vp8_dims_edit → vp8_first_part_size_edit → Preserve structural dispatch.
- Tests to add: typed width set touches exactly 2 bytes & keeps scale; first_partition_size 3 bytes;
  version/show/scale generic; partition_size_1 uint24; Preserve refusals (frame_type, start_code
  change, width 0, bool field); Raw-mode bool refusal; partition[0]/data resize rebuilds
  chunk_size + RIFF. parse.rs dispatch (`"VP8 " if size>=3`) and mod.rs (`mod vp8;`) are ALREADY wired.

## 5. Finish sequence (Run 26)
1. Checkpoint: run→26, F045 IN_PROGRESS, next_action = "apply §3 writer fix + §4 fields, gate, records", commit.
2. Apply §3 (python). `(cd project && cargo test -p rasterweave-formats webp::vp8)` → expect 18/18.
3. Apply §4 (python). Targeted `cargo test -p rasterweave-formats webp` → all green.
4. ONE gate: `cargo test --workspace` (575 + 9 vp8 + new fields tests) + `cargo check --workspace
   --all-targets`, zero warnings. `grep -c` exits 1 on zero — use `|| true`.
5. Records (none written yet): **D049** (bool-coded fields = read-only interpretations, all-mode
   typed refusal; walk stops before token_prob_update → F046; partition sizes raw at p0 tail;
   dims/first_part_size lowering; payload_edit ancestor walk; the writer fix); TEST_PLAN Run 26;
   FORMAT_MATRIX WebP cells + update line after the Run-24 line (not EOF); INVENTORY/webp.md
   **W08–W12** → IMPLEMENTED (W11 bool fields read-only; W12 opaque partition spans); MUTATION_INVENTORY
   webp row + totals (read current, don't recount); STATE.json F045 DONE/passes + current_feature
   F046 + concrete next_action; STATE.md rewritten (PRESERVE gotchas, append F045's). Commit.
6. CLI smoke: `tree` shows partition[0]/header; `set webp/VP8 [0]/width 3 --mode preserve` touches
   exactly 2 bytes, Valid. Then `rm -rf project/target project/.run1-work`; verify .gitignore; no push.
7. Continue to F046 only if budget genuinely remains; else stop cleanly with a specific next_action.

## 6. NEXT ACTION
§1 one batch → §3 writer fix (blind) → §4 fields edits → targeted webp → ONE gate → §5 records → commit.
Do not redo F001–F044. Do not re-fetch S16 or re-derive §2. Do not edit the vp8 tests/parser to chase
the 5 failures — they are the writer bug. Do not re-investigate TASK.md drift.