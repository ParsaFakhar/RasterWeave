# INVENTORY — JPEG 2000 (JP2)

Planned code: `crates/rasterweave-formats/src/jp2/{parse,fields}.rs` (F070–F072).
Spec: ISO/IEC 15444-1 (paywalled; overview S20).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| Q01 | A/B | JP2 signature box | fixed magic content | I R S | UNIMPLEMENTED |
| Q02 | A | ftyp jp2 | brand/compat list | I R S | UNIMPLEMENTED |
| Q03 | B | jp2h header box | children order | I R S | UNIMPLEMENTED |
| Q04 | F/E | ihdr | height/width/nc/bpc/comp/unkc/ipr | I R S V | UNIMPLEMENTED |
| Q05 | F | bpcc | per-component bit depths | I R S | UNIMPLEMENTED |
| Q06 | K | colr | method enum/ICC | I R S | UNIMPLEMENTED |
| Q07 | K | pclr/cmap/cdef | palette, component mapping, channel defs | I R S N D | UNIMPLEMENTED |
| Q08 | F | res box | capture/display resolution | I R S | UNIMPLEMENTED |
| Q09 | B/N | uuid/xml boxes | metadata, XMP via F054 | I R S N D | UNIMPLEMENTED |
| Q10 | A | SOC marker | codestream start | I R S | UNIMPLEMENTED |
| Q11 | F | SIZ | grid/image/tile offsets, tile size, components, precision/sign | I R S V | UNIMPLEMENTED |
| Q12 | G | COD | progression order, layers, MCT, codeblock dims, precincts, SOP/EPH | I R S | UNIMPLEMENTED |
| Q13 | G | COC | component-specific coding style | I R S N D | UNIMPLEMENTED |
| Q14 | H/G | QCD/QCC | quantization style + step sizes | I R S N D | UNIMPLEMENTED |
| Q15 | G | RGN/POC | region of interest, progression order change | I R S N D | UNIMPLEMENTED |
| Q16 | C | TLM/PLM | tile-part/packet length markers | I R S L | UNIMPLEMENTED |
| Q17 | B | PPM/PPT | packed packet headers | I R S | UNIMPLEMENTED |
| Q18 | F | CRG | component registration | I R S | UNIMPLEMENTED |
| Q19 | Q | COM | comment (Latin-1/UTF-8 registration) | I R S N D | UNIMPLEMENTED |
| Q20 | C/E | SOT | tile index, tile-part length, part index/count | I R S L | UNIMPLEMENTED |
| Q21 | I | SOD..tile-part payload | packet data opaque raw ops | I R S T | UNIMPLEMENTED |
| Q22 | B | EOC | codestream end | I R S | UNIMPLEMENTED |
| Q23 | S | Tile-part dependencies | SOT lengths vs actual; recalc policy | I S | UNIMPLEMENTED |
| Q24 | J | Pixel editing | decode strategy F072; no pure-Rust decoder known yet | I | UNIMPLEMENTED |
| Q25 | U | Malformed variants | bad lengths/marker order | I V | UNIMPLEMENTED |
| Q26 | B | Round-trip fixture | minimal JP2 (generated) | X | UNIMPLEMENTED |
