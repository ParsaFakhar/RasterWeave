# INVENTORY — additional formats (TGA, PNM/PAM, QOI, Radiance HDR, PSD, DDS, EXR-optional)

Planned code: `crates/rasterweave-formats/src/{tga,pnm,qoi,hdr,psd,dds,exr}.rs` (F075–F081).
Specs: TGA 2.0 (S28), PNM/PAM (S29), QOI (S26), Radiance RGBE (S27); PSD/DDS/EXR specs to source at implementation.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡
Ops legend: see core.‬md.︄ Status at Run 1: UNIMPLEMENTED unless noted.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

| ID | Cat | Structure/field | Notes | Ops | Status |
|---|---|---|---|---|---|
| E01 | A/F | TGA header | id len, colormap type/spec, image type, origin, dims, bpp, descriptor | I R S V | UNIMPLEMENTED |
| E02 | Q | TGA image id field | | I R S L | UNIMPLEMENTED |
| E03 | K | TGA colormap data | entries | I R S N D L | UNIMPLEMENTED |
| E04 | I/J | TGA RLE packets + pixels | raw/literal runs; own decoder | I R S T | UNIMPLEMENTED |
| E05 | B | TGA developer/extension areas | footer signature, offsets | I R S | UNIMPLEMENTED |
| E06 | A/Q | PNM magic P1–P6 | ASCII/binary bitmap/graymap/pixmap | I R S | UNIMPLEMENTED |
| E07 | F | PNM dims/maxval | whitespace/comments preserved verbatim | I R S | UNIMPLEMENTED |
| E08 | Q | PNM comments/whitespace | text-layout-preserving edits | I R S | UNIMPLEMENTED |
| E09 | A/F | PAM P7 header | width/height/depth/maxval/tupletype/endhdr | I R S N D | UNIMPLEMENTED |
| E10 | J | PNM/PAM samples | ASCII and binary; own decoder | I R S | UNIMPLEMENTED |
| E11 | A/F | QOI header | magic, dims, channels, colorspace | I R S V | UNIMPLEMENTED |
| E12 | I | QOI op stream | INDEX/DIFF/LUMA/RUN/RGB/RGBA ops | I R S N D T | UNIMPLEMENTED |
| E13 | B | QOI end marker | 7 zero bytes + 0x01 | I R S | UNIMPLEMENTED |
| E14 | H | QOI index/hash state | running-array semantics visible | I | UNIMPLEMENTED |
| E15 | J | QOI pixels | own decoder + re-encode | I R S | UNIMPLEMENTED |
| E16 | A | HDR signature/format line | #?RADIANCE / #?RGBE; format=32-bit_rle_rgbe | I R S | UNIMPLEMENTED |
| E17 | N/K | HDR header variables | EXPOSURE, GAMMA, PRIMARIES, FORMAT | I R S N D | UNIMPLEMENTED |
| E18 | F | HDR resolution string | -Y/+X ordering | I R S | UNIMPLEMENTED |
| E19 | I | HDR RLE scanlines | old/new RLE forms, flat fallback | I R S T | UNIMPLEMENTED |
| E20 | J | RGBE float samples | shared exponent; specials (0, inf-like) | I R S | UNIMPLEMENTED |
| E21 | A/F | PSD/PSB header | signature, version, channels, dims, depth, mode | I R S V | UNIMPLEMENTED |
| E22 | K | PSD color mode data | palette/duotone | I R S | UNIMPLEMENTED |
| E23 | N/O | PSD image resources | 8BIM blocks (IPTC/ICC/thumbnails) | I R S N D U O | UNIMPLEMENTED |
| E24 | E/O | PSD layer records | count, rects, channel info, blend, names, masks | I R S N D U O | UNIMPLEMENTED |
| E25 | I | PSD channel payloads | RLE/raw/zip spans opaque | I R S T | UNIMPLEMENTED |
| E26 | J | PSD composite decode | best-effort (D013) | I | UNIMPLEMENTED |
| E27 | A/F | DDS magic/header | dims, mip count, pitch, pixelformat/FourCC/DXGI | I R S V | UNIMPLEMENTED |
| E28 | B | DDS DX10 extension | array size, resource dimension | I R S | UNIMPLEMENTED |
| E29 | O/E | DDS mipmap chain | per-level sizes/offsets; level ops | I R S N D O | UNIMPLEMENTED |
| E30 | J/I | DDS surfaces | uncompressed pixel edits; BCn raw access, decode limit noted | I R S | UNIMPLEMENTED |
| E31 | A/K | EXR header/channels (optional F080) | exr crate oracle; float samples | I R S | UNIMPLEMENTED |
| E32 | B | Round-trip fixtures | one per format, generated | X | UNIMPLEMENTED |
