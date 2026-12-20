# INVENTORY — ICO / CUR

Planned code: `crates/rasterweave-formats/src/ico/{parse,fields}.rs` (F055–F056).
Spec: Microsoft "Icons" (S23); entries embed BMP (S22) or PNG (S06).
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| I01 | A/P | ICONDIR reserved/type | type 1=ICO 2=CUR | I R S | UNIMPLEMENTED |
| I02 | E | ICONDIR count | entry count; recalc policy | I R S L | UNIMPLEMENTED |
| I03 | F | ICONDIRENTRY width/height | 0 means 256 | I R S V | UNIMPLEMENTED |
| I04 | E/P | colorcount/reserved | | I R S | UNIMPLEMENTED |
| I05 | F | planes/bitcount | BMP-derived hints | I R S | UNIMPLEMENTED |
| I06 | C | bytesize | entry payload size; recalc | I R S L | UNIMPLEMENTED |
| I07 | D | image offset | recalc on entry ops | I R S | UNIMPLEMENTED |
| I08 | F | CUR hotspot x/y | planes/bitcount reused as hotspot | I R S | UNIMPLEMENTED |
| I09 | O | Embedded BMP entry | doubled height (XOR+AND), no fileheader | I R S | UNIMPLEMENTED |
| I10 | O | Embedded PNG entry | full PNG datastream | I R S N D | UNIMPLEMENTED |
| I11 | B | Entry ops | insert/delete/dup/reorder/replace | N D U O S | UNIMPLEMENTED |
| I12 | J | XOR pixel editing | via BMP/PNG engines | I R S | UNIMPLEMENTED |
| I13 | J/K | AND mask editing | 1bpp transparency mask | I R S | UNIMPLEMENTED |
| I14 | K | Entry palette | BMP palette entries | I R S N D | UNIMPLEMENTED |
| I15 | U | Malformed variants | offset/size/count mismatch, mixed containers | I V | UNIMPLEMENTED |
| I16 | B | Round-trip fixture | multi-entry ICO + CUR + PNG-in-ICO | X | UNIMPLEMENTED |
