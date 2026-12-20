# INVENTORY — JPEG (JFIF/EXIF, baseline/progressive/arithmetic)

Code: `crates/rasterweave-formats/src/jpeg/{parse,edit,policy,scans,metadata,progressive,decode,coefficients,pixels,fixture}.rs`
(F031 parse + F032 editing + F033 scan access + F036 baseline decode + F037 coefficient/pixel editing done).︄︄︄︄︄︄︄︄
Spec: ITU-T T.81 (S08), JFIF 1.02 (S09), Exif 3.0 (S13), ICC (S24), XMP (S25).
Ops legend: see core.‬md.︄ Status at Run 18 (2026-12-20): F037 landed — `jpeg/coefficients.rs` (J32:
per-block RAW DCT inspection with scan/component/block addressing;
coefficient/block edits re-entropy-code the whole owning scan with the
document's own DHT/DQT/geometry/restart interval; incomplete scans and
missing table symbols refused) and `jpeg/pixels.rs` (J33/J34: full-res RGBA
inspection; set_pixels region edit re-transforms only intersecting blocks,︆︆︆︆︆︆︆︆
untouched blocks keep exact RAW coefficients and untouched scans stay
byte-identical, one undoable transaction;⁯⁯⁯⁯⁯⁯⁯⁯ explicit reencode with
quality/Annex-K-scaled-or-custom quant tables/S444-S422-S420 sampling/restart
interval, Annex K Huffman tables,︈︈︈︈︈︈︈︈ coding-region splice preserving
APPn/COM/trailing bytes, Preserve re-parse+order+scan gate).﻿﻿﻿﻿﻿﻿﻿﻿ F036 (run 17) —
`jpeg/decode.rs` tolerant baseline Huffman decode: self-contained marker walk
(consistency with the structural scan map proven by test),⁭⁭⁭⁭⁭⁭⁭⁭ DHT/DQT/SOF/SOS,
dequant → float separable 8×8 IDCT with DC shortcut → nearest/box upsample →
JFIF/Adobe/grayscale color transforms;﻿﻿﻿﻿﻿﻿﻿﻿ planes pre-filled mid-gray so damaged
scans render partially with jpeg.︅︅︅︅︅︅︅︅decode.⁤* issues;⁢ power-of-two preview
downscale inside F013 PreviewLimits;⁠⁠⁠⁠⁠⁠⁠⁠ progressive/arithmetic/lossless/
hierarchical/12-bit → explicit named Unsupported;︌︌︌︌︌︌︌︌ zune-jpeg differential
oracle (OPT oracle-jpeg, ±2/px on 5 fixture cases).⁪⁪⁪⁪⁪⁪⁪⁪ 113 jpeg tests (F031 parse + F032 editing + F033 scan access + F034 metadata
+ F035 scan script + F036 decode + F037 coefficients/pixels; 114 with
oracle-jpeg).
PARTIAL = parse/fields landed, deeper feature still pending (id in Notes).

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| J01 | A/B | SOI marker | SOI node + sniff ladder (parse.rs F031); byte S via core raw engine | I R S | IMPLEMENTED |
| J02 | B | Marker segment walk | total walk; contiguous root children; segment spans start at first fill FF (F031); insert/delete/dup/reorder with Preserve ordering (F032) | I O | IMPLEMENTED |
| J03 | B | Unknown markers | verbatim + unknown flag + jpeg.unknown_marker issue; N/D/U/O via generic engine + ordering guard (F031/F032) | I R N D U O | IMPLEMENTED |
| J04 | B | EOI + trailing data | EOI + trailing verbatim + jpeg.trailing; nested SOI warned + preserved; multi-image walk deferred (F031) | I R S T | PARTIAL |
| J05 | C | Segment length fields | u16 BE field + audits (F031); in-transaction rebuild on payload resize + jpeg.segment_length export policy Recalculate/Preserve/Explicit (F032) | I R S L | IMPLEMENTED |
| J06 | N/Q | APP0 JFIF | version/units/density/thumbnail fields + edits; thumbnail resize constrained to 3×x×y in Preserve (F031/F032); read/replace thumbnail helper with length rebuild (F034) | I R S N D | IMPLEMENTED |
| J07 | O | JFXX extension | extension_code + thumbnail node (F031); unconstrained thumbnail data resize (F032); family body read/replace via the metadata helpers, no dedicated JFXX thumbnail accessor yet (F034) | I R S N D | PARTIAL |
| J08 | N | APP1 EXIF | Exif identified + raw payload span + length-consistent data resize (F031/F032); typed body read/replace with in-transaction length rebuild (F034); structured IFD editing F052 | I R S N D | PARTIAL |
| J09 | N | APP1 extended XMP | extended XMP identified + payload resize (F031/F032); typed body access (F034); chunk reassembly across segments F054 | I R S N D | PARTIAL |
| J10 | N/K | APP2 ICC multi-segment | chunk_number/chunk_count fields + per-chunk payload resize (F031/F032); whole-profile reassembly by chunk number with count/gap validation, split/merge write-back in ≤65519-byte chunks, insert when absent (F034) | I R S N D | IMPLEMENTED |
| J11 | O | APP2 FPXR | FPXR identified, stream objects opaque + payload resize (F031/F032); typed body read/replace only (F034) | I R S | PARTIAL |
| J12 | N | APP13 Photoshop/IPTC | Photoshop 3.0 identified, 8BIM payload opaque + resize (F031/F032); typed body read/replace (F034); IIM datasets F054 | I R S N D | PARTIAL |
| J13 | P | APP14 Adobe | version/flags0/flags1/color_transform fields + edits (F031/F032) | I R S N D | IMPLEMENTED |
| J14 | Q | COM comment | data Bytes field + edits; Preserve resize rebuilds length in one transaction, Structural/Raw keep stale length (F031/F032); COM text read/write helpers, lossy UTF-8 (F034) | I R S N D U | IMPLEMENTED |
| J15 | H | DQT tables | 8/16-bit value edits, table_id/precision bit edits; precision flip = reported controlled reinterpretation (F031/F032) | I R S N D U | IMPLEMENTED |
| J16 | H | DHT tables | class/id bits, l0..l15 counts, symbols data edits; Preserve resize requires byte count == sum(counts), rebuilds length (F031/F032) | I R S N D U | IMPLEMENTED |
| J17 | G | DRI restart interval | restart_interval field + edit + payload-length audit (F031/F032) | I R S N D | IMPLEMENTED |
| J18 | F | SOFn precision/dims | precision/height/width fields + edits + zero-dim warnings (F031/F032) | I R S V | IMPLEMENTED |
| J19 | F/E | SOFn components | component id/sampling bits/quant selector edits (neighbor nibble preserved); count-vs-length audit reported, never repaired (F031/F032) | I R S N D V | IMPLEMENTED |
| J20 | P | SOF variants | SOF0–15 named sofN nodes; `FrameKind` (baseline/extended/progressive/lossless/differential) + arithmetic flag resolved from the marker, one frame per script (F031/F035) | I R S | IMPLEMENTED |
| J21 | B | DHP/EXP | DHP geometry + EXP expand bit edits (F031/F032); DHP…EXP levels with their frame lists + pairing audits (EXP without DHP, DHP never closed) (F035); expansion-factor vs frame-geometry consistency not validated | I R S | PARTIAL |
| J22 | H | DAC | arithmetic conditioning field edits (F031/F032); conditioning table existence checked per scan for arithmetic frames (F035); whole-table insert/delete still pending | I R S N D | PARTIAL |
| J23 | F | DNL | number_of_lines field + edit + length audit (F031/F032) | I R S N D | IMPLEMENTED |
| J24 | G/E | SOS selectors | component selectors + DC/AC table bit edits + count audit (F031/F032) | I R S N D | IMPLEMENTED |
| J25 | G | Ss/Se/Ah/Al | spectral selection + successive approximation field/bit edits (F031/F032); scan-script classification (DC/AC initial vs refinement) and `set_scan_params` writing all four fields in one transaction, rolled back in Preserve when the resulting script is invalid (F035) | I R S V | IMPLEMENTED |
| J26 | I | Entropy-coded scan spans | per-scan entropy_coded_data span-only payload (no Bytes field); raw/logical read-replace-truncate-extend + bit edits (F031/F033); SOS+scan unit delete/dup/reorder in Preserve (F032) | I R S B T | IMPLEMENTED |
| J27 | I | FF00 byte stuffing | FF00 stays in scan data; stuffing-aware walk (F031); item layout + destuffed logical view, re-stuffing on replace, bit edits add/drop the 00 escape in one op (F033) | I R S B | IMPLEMENTED |
| J28 | I/G | RSTn markers | restart_marker children (F031); insert/delete/renumber at logical boundaries, never inside FF00; DRI + cycle reported, not enforced (F033) | I R S N D O | IMPLEMENTED |
| J29 | M | Progressive scan ordering | G.1 dependency audits: DC before AC per component, increasing non-overlapping AC bands, refinement chains (Ah = previous Al, Al = Ah-1), AC scans non-interleaved, baseline/sequential parameter constraints, per-component coverage (missing DC = error, uncoded AC = warning) (F035) | I R S V | IMPLEMENTED |
| J30 | G | Lossless SOF3 predictors | SOF3/7/11/15 classified as lossless; Ss carries the predictor and is validated as 1..=7 with Se=Ah=Al=0; lossless frames skip the DQT requirement (F035) | I R S V | IMPLEMENTED |
| J31 | I | Arithmetic-coded scans | preserved opaque like every scan; scan access works on the opaque bytes (F033); DAC table references checked instead of DHT for arithmetic frames (F035); F036 preview reports arithmetic frames as jpeg.decode.unsupported — arithmetic decode deferred (D010/D034) | I R S | PARTIAL |
| J32 | H/J | DCT coefficients | capturing decode exposes every block's RAW (pre-dequant) coefficients in natural order, addressed by scan ordinal + component id + block grid (coefficients.rs); set_coefficient/set_block_coefficients re-entropy-code the whole owning scan with the document's own DHT tables, geometry and restart interval (DC prediction forbids single-block byte patches); incomplete scans, missing table symbols and out-of-range values refused without changes; untouched scans byte-identical; one undoable op via replace_scan_raw (F037, D036) | I R S | IMPLEMENTED |
| J33 | J | Pixel samples | full-resolution RGBA inspection (lenient: partial + issues); set_pixels writes a region with the document's own tables/geometry — only intersecting blocks re-transformed (float FDCT, exact inverse of the decoder IDCT, + own DQT), untouched blocks keep exact RAW coefficients, untouched scans byte-identical, one undoable transaction, Preserve scan validation; explicit reencode replaces only the coding region, APPn/COM/trailing byte-preserved; YCCK/CMYK refused by name (pixels.rs, F037, D036) | I R S | IMPLEMENTED |
| J34 | G | Re-encode params | ReencodeParams explicit: quality 1..=100 scaling Annex K tables (libjpeg formula) or custom 8-bit quant tables (natural order, 1..=255 validated); sampling S444/S422/S420 (grayscale ignores); restart interval; Annex K.3.3 default Huffman tables; never implicit — byte/field/metadata/coefficient edits never re-encode pixels (F037, D036) | S | IMPLEMENTED |
| J35 | O | EXIF thumbnail (IFD1) | extract/replace/edit via F052 | I R S N D | UNIMPLEMENTED |
| J36 | U | Malformed variants | bad lengths/counts/tables/truncation -> issues + malformed nodes; every-truncation + garbage totality (F031) | I V | IMPLEMENTED |
| J37 | B | Round-trip fixture | generated baseline/progressive/metadata/restart/hierarchical fixtures; serialize(parse(b))==b (F031) | X | IMPLEMENTED |
| J38 | V | Lenient baseline decode | tolerant SOF0/SOF1 8-bit Huffman decode → dequant → float IDCT → upsample → YCbCr/Adobe/RGB/grayscale; mid-gray fill + partial + jpeg.decode.* issues on damaged scans; every-truncation totality; PreviewLimits downscale; zune-jpeg ±2/px oracle (OPT oracle-jpeg); progressive/arithmetic/lossless/hierarchical/12-bit → named Unsupported (F036, D034) | I | IMPLEMENTED |
| J39 | B | Animation | not a JPEG feature (use APNG/GIF/WebP/HEIF) | — | NOT APPLICABLE |
