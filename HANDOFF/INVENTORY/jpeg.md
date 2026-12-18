# INVENTORY — JPEG (JFIF/EXIF, baseline/progressive/arithmetic)

Planned code: `crates/rasterweave-formats/src/jpeg/{parse,fields,decode}.rs` (F031–F037).
Spec: ITU-T T.81 (S08), JFIF 1.02 (S09), Exif 3.0 (S13), ICC (S24), XMP (S25).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| J01 | A/B | SOI marker | FFD8 | I R S | UNIMPLEMENTED |
| J02 | B | Marker segment walk | APPn/COM/DQT/DHT/DRI/SOFn/SOS/DNL… spans | I O | UNIMPLEMENTED |
| J03 | B | Unknown markers | verbatim preservation | I R N D U O | UNIMPLEMENTED |
| J04 | B | EOI + trailing data | FFD9; trailing verbatim; multi-image files | I R S T | UNIMPLEMENTED |
| J05 | C | Segment length fields | u16; recalc policy | I R S L | UNIMPLEMENTED |
| J06 | N/Q | APP0 JFIF | version, units, X/Y density, thumbnail | I R S N D | UNIMPLEMENTED |
| J07 | O | JFXX extension | embedded thumbnail (raw/jpeg/palette) | I R S N D | UNIMPLEMENTED |
| J08 | N | APP1 EXIF | raw access now; structured via F052 | I R S N D | UNIMPLEMENTED |
| J09 | N | APP1 extended XMP | reassembly via F054 | I R S N D | UNIMPLEMENTED |
| J10 | N/K | APP2 ICC multi-segment | chunk numbering, reassembly (F053) | I R S N D | UNIMPLEMENTED |
| J11 | O | APP2 FPXR | extended profile/stream objects opaque | I R S | UNIMPLEMENTED |
| J12 | N | APP13 Photoshop/IPTC | 8BIM resources, IIM datasets (F054) | I R S N D | UNIMPLEMENTED |
| J13 | P | APP14 Adobe | version, flags, color transform | I R S N D | UNIMPLEMENTED |
| J14 | Q | COM comment | text, encoding-agnostic bytes | I R S N D U | UNIMPLEMENTED |
| J15 | H | DQT tables | 8/16-bit precision, table ids, 64 values | I R S N D U | UNIMPLEMENTED |
| J16 | H | DHT tables | DC/AC class, 16 length counts, symbols | I R S N D U | UNIMPLEMENTED |
| J17 | G | DRI restart interval | MCU count | I R S N D | UNIMPLEMENTED |
| J18 | F | SOFn precision/dims | sample precision, height, width | I R S V | UNIMPLEMENTED |
| J19 | F/E | SOFn components | count, ids, sampling factors, quant table sel | I R S N D V | UNIMPLEMENTED |
| J20 | P | SOF variants | 0/1/2/3/5/6/7/9/10/11/13/14/15 semantics | I R S | UNIMPLEMENTED |
| J21 | B | DHP/EXP | hierarchical progression / expand | I R S | UNIMPLEMENTED |
| J22 | H | DAC | arithmetic conditioning params | I R S N D | UNIMPLEMENTED |
| J23 | F | DNL | number of lines | I R S N D | UNIMPLEMENTED |
| J24 | G/E | SOS selectors | component count, table selectors | I R S N D | UNIMPLEMENTED |
| J25 | G | Ss/Se/Ah/Al | spectral selection, successive approximation | I R S V | UNIMPLEMENTED |
| J26 | I | Entropy-coded scan spans | per-scan payload mapping | I R S T | UNIMPLEMENTED |
| J27 | I | FF00 byte stuffing | stuffing-aware inspection/edit | I R S B | UNIMPLEMENTED |
| J28 | I/G | RSTn markers | restart marker manipulation | I R S N D O | UNIMPLEMENTED |
| J29 | M | Progressive scan ordering | scan sequence dependencies | I O | UNIMPLEMENTED |
| J30 | G | Lossless SOF3 predictors | predictor selection fields | I R S | UNIMPLEMENTED |
| J31 | I | Arithmetic-coded scans | payload opaque; decode strategy noted | I R S | UNIMPLEMENTED |
| J32 | H/J | DCT coefficients | own entropy decode -> coefficient edit (F037) | I R S | UNIMPLEMENTED |
| J33 | J | Pixel samples | decode -> explicit re-encode (F037) | I R S | UNIMPLEMENTED |
| J34 | G | Re-encode params | quality/tables/sampling explicit | S | UNIMPLEMENTED |
| J35 | O | EXIF thumbnail (IFD1) | extract/replace/edit via F052 | I R S N D | UNIMPLEMENTED |
| J36 | U | Malformed variants | bad lengths/dims/tables/truncation | I V | UNIMPLEMENTED |
| J37 | B | Round-trip fixture | baseline + progressive + EXIF fixtures | X | UNIMPLEMENTED |
| J38 | V | Lenient baseline decode | partial renders + issues (F036) | I | UNIMPLEMENTED |
| J39 | B | Animation | not a JPEG feature (use APNG/GIF/WebP/HEIF) | — | NOT APPLICABLE |
