//! F038 smoke tests: every foundation command exercised in-process on
//! generated fixtures (BMP/PNG/GIF built here from the public core checksum
//! helpers — the formats crate's fixture modules are test-private).

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use rasterweave_core::checksum::{adler32, crc32};
use rasterweave_core::limits::Limits;
use rasterweave_core::session::sha256_hex;
use rasterweave_formats::default_registry;
use serde_json::Value;

use crate::{execute, parse_int, parse_recalc, Cli};
use clap::Parser as _;

// ---- generated fixtures -------------------------------------------------

/// 2×2 24-bpp bottom-up BMP: 14-byte file header + 40-byte INFO + 16 pixel
/// bytes (two rows of 6 + 2 padding). 70 bytes total.
fn bmp_2x2() -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"BM");
    v.extend_from_slice(&70u32.to_le_bytes());
    v.extend_from_slice(&[0; 4]); // reserved
    v.extend_from_slice(&54u32.to_le_bytes());
    v.extend_from_slice(&40u32.to_le_bytes()); // INFO size
    v.extend_from_slice(&2i32.to_le_bytes()); // width
    v.extend_from_slice(&2i32.to_le_bytes()); // height
    v.extend_from_slice(&1u16.to_le_bytes()); // planes
    v.extend_from_slice(&24u16.to_le_bytes()); // bit count
    v.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    v.extend_from_slice(&16u32.to_le_bytes()); // size image
    v.extend_from_slice(&[0; 16]); // ppm + clrused + clrimportant
    v.extend_from_slice(&[1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0]);
    assert_eq!(v.len(), 70);
    v
}

fn png_chunk(ty: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut c = (data.len() as u32).to_be_bytes().to_vec();
    c.extend_from_slice(ty);
    c.extend_from_slice(data);
    let mut crc_input = ty.to_vec();
    crc_input.extend_from_slice(data);
    c.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    c
}

/// Valid 2×2 RGB8 PNG: IHDR + one IDAT (zlib stored block) + IEND.
fn png_2x2() -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // depth 8, RGB, comp/filter/interlace 0
    v.extend(png_chunk(b"IHDR", &ihdr));
    // Two scanlines: filter byte 0 + 6 RGB bytes each.
    let rows: Vec<u8> = vec![0, 1, 2, 3, 4, 5, 6, 0, 7, 8, 9, 10, 11, 12];
    let mut z = vec![0x78, 0x01]; // zlib: deflate, 32K window, check bits
    z.push(0x01); // BFINAL=1, BTYPE=00 (stored), pad to byte boundary
    z.extend_from_slice(&(rows.len() as u16).to_le_bytes());
    z.extend_from_slice(&(!(rows.len() as u16)).to_le_bytes());
    z.extend_from_slice(&rows);
    z.extend_from_slice(&adler32(&rows).to_be_bytes());
    v.extend(png_chunk(b"IDAT", &z));
    v.extend(png_chunk(b"IEND", &[]));
    v
}

/// 1×1 GIF89a, global 2-color table, one LZW block (clear, pixel 0, eoi at
/// 3-bit codes: 0x44 0x01), trailer.
fn gif_1x1() -> Vec<u8> {
    let mut v = b"GIF89a".to_vec();
    v.extend_from_slice(&1u16.to_le_bytes()); // width
    v.extend_from_slice(&1u16.to_le_bytes()); // height
    v.push(0x80); // GCT present, size 0 → 2 entries
    v.push(0); // bg index
    v.push(0); // aspect
    v.extend_from_slice(&[0, 0, 0, 255, 255, 255]); // GCT
    v.push(0x2C); // image descriptor
    v.extend_from_slice(&[0, 0, 0, 0]); // left, top
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.push(0); // packed: no local table
    v.push(2); // LZW min code size
    v.push(2); // sub-block length
    v.extend_from_slice(&[0x44, 0x01]);
    v.push(0); // block terminator
    v.push(0x3B); // trailer
    v
}

// ---- harness -------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "rw-cli-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).expect("create temp dir");
        TempDir(p)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        fs::write(&p, bytes).expect("write fixture");
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run the CLI in-process; returns (exit code, stdout, stderr).
fn run(args: &[&str]) -> (i32, String, String) {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let argv: Vec<String> = std::iter::once("rasterweave".to_string())
        .chain(args.iter().map(|s| (*s).to_string()))
        .collect();
    let code = match Cli::try_parse_from(argv) {
        Ok(cli) => execute(&cli, &mut out, &mut err),
        Err(e) => {
            let _ = write!(out, "{}", e.render());
            e.exit_code()
        }
    };
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn run_json(args: &[&str]) -> Value {
    let (code, out, err) = run(args);
    assert_eq!(code, 0, "stderr: {err}");
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("bad JSON ({e}): {out}"))
}

/// Stable path of the first field named `name` in a fixture's parse.
fn field_path(bytes: &[u8], adapter: &str, name: &str) -> String {
    let registry = default_registry();
    let parsed = registry.parse(adapter, bytes, &Limits::default()).expect("adapter");
    let tree = &parsed.tree;
    for id in tree.walk() {
        let node = tree.node(id).expect("node");
        for (fi, f) in node.fields.iter().enumerate() {
            if f.name == name {
                return tree.field_path(id, fi).expect("field path");
            }
        }
    }
    panic!("no field {name:?} in {adapter} parse");
}

// ---- usage / errors ------------------------------------------------------

#[test]
fn help_and_version_exit_zero() {
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("info") && out.contains("export"), "{out}");
    let (code, out, _) = run(&["--version"]);
    assert_eq!(code, 0);
    assert!(out.contains("rasterweave"), "{out}");
}

#[test]
fn unknown_flag_is_usage_error() {
    let (code, _, _) = run(&["--definitely-not-a-flag"]);
    assert_eq!(code, 2);
}

#[test]
fn missing_file_is_runtime_error() {
    let dir = TempDir::new();
    let missing = dir.0.join("nope.bin");
    let (code, _, err) = run(&["info", missing.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("error:"), "{err}");
}

#[test]
fn parse_int_decimal_and_hex() {
    assert_eq!(parse_int("0").unwrap(), 0);
    assert_eq!(parse_int("256").unwrap(), 256);
    assert_eq!(parse_int("0x10").unwrap(), 16);
    assert_eq!(parse_int("0XFF").unwrap(), 255);
    assert!(parse_int("-1").is_err());
    assert!(parse_int("12x").is_err());
}

#[test]
fn recalc_policies_parse_and_reject() {
    use rasterweave_core::validation::RecalcPolicy;
    let ok = parse_recalc(&[
        "png.chunk_crc=recalculate".to_string(),
        "bmp.bf_size=preserve".to_string(),
        "x.y=explicit:0x2A".to_string(),
    ])
    .unwrap();
    assert_eq!(ok[0].1, RecalcPolicy::Recalculate);
    assert_eq!(ok[1].1, RecalcPolicy::Preserve);
    assert_eq!(ok[2].1, RecalcPolicy::Explicit(42));
    assert!(parse_recalc(&["noequals".to_string()]).is_err());
    assert!(parse_recalc(&["=preserve".to_string()]).is_err());
    assert!(parse_recalc(&["a=bogus".to_string()]).is_err());
}

// ---- info / sniff --------------------------------------------------------

#[test]
fn info_bmp_text_and_json() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();

    let (code, out, err) = run(&["info", p]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("bmp@1"), "{out}");
    assert!(out.contains("70 bytes"), "{out}");
    assert!(out.contains("nodes, status"), "{out}");

    let v = run_json(&["--json", "info", p]);
    assert_eq!(v["len"], 70);
    assert_eq!(v["sha256"], sha256_hex(&bmp));
    assert_eq!(v["detection"]["chosen"], "bmp@1");
    assert_eq!(v["detection"]["forced"], false);
    assert!(v["parse"]["node_count"].as_u64().unwrap() > 1);
    assert_eq!(v["parse"]["status"], "Valid");
    assert_eq!(v["extension_hint"][0], "bmp@1");
}

#[test]
fn sniff_png_gif_and_unknown() {
    let dir = TempDir::new();
    let png = dir.file("img.png", &png_2x2());
    let v = run_json(&["--json", "sniff", png.to_str().unwrap()]);
    assert_eq!(v["detection"]["chosen"], "png@1");
    assert!(!v["detection"]["matches"].as_array().unwrap().is_empty());

    let gif = dir.file("img.gif", &gif_1x1());
    let v = run_json(&["--json", "sniff", gif.to_str().unwrap()]);
    assert_eq!(v["detection"]["chosen"], "gif@1");

    let junk = dir.file("junk.bin", b"definitely not an image format at all");
    let (code, out, err) = run(&["sniff", junk.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("unknown"), "{out}");
    let v = run_json(&["--json", "sniff", junk.to_str().unwrap()]);
    assert!(v["detection"]["chosen"].is_null());
    assert!(v["detection"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["code"] == "sniff.unknown"));
}

#[test]
fn forced_format_warns_but_complies() {
    let dir = TempDir::new();
    let f = dir.file("img.png", &png_2x2());
    let p = f.to_str().unwrap();
    let v = run_json(&["--json", "--format", "bmp@1", "info", p]);
    assert_eq!(v["detection"]["chosen"], "bmp@1");
    assert_eq!(v["detection"]["forced"], true);
    assert!(v["detection"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["code"] == "sniff.forced_unrecognized"));
    // The forced adapter's total parse still produces a tree (malformed nodes).
    let (code, _, err) = run(&["--format", "bmp@1", "tree", p]);
    assert_eq!(code, 0, "{err}");
    // Unknown adapter id is an explicit error listing the registry.
    let (code, _, err) = run(&["--format", "nope@9", "info", p]);
    assert_eq!(code, 1);
    assert!(err.contains("png@1"), "{err}");
}

// ---- tree / get ----------------------------------------------------------

#[test]
fn tree_bmp_text_and_json() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let p = f.to_str().unwrap();
    let (code, out, err) = run(&["tree", p]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("bmp/"), "{out}");
    assert!(out.contains("width = 2"), "{out}");

    let v = run_json(&["--json", "tree", p]);
    assert_eq!(v["adapter"], "bmp@1");
    let tree_text = v["tree"].to_string();
    assert!(tree_text.contains("width"), "{tree_text}");
}

#[test]
fn get_field_by_path_text_and_json() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let path = field_path(&bmp, "bmp@1", "width");

    let (code, out, err) = run(&["get", p, &path]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("value: 2"), "{out}");
    assert!(out.contains("span: @"), "{out}");
    assert!(out.contains("raw: 02000000"), "{out}"); // little-endian i32

    let v = run_json(&["--json", "get", p, &path]);
    assert_eq!(v["target"], "field");
    assert_eq!(v["field"]["value"]["I64"], 2);
    assert_eq!(v["raw_hex"], "02000000");
    assert_eq!(v["raw_truncated"], false);
}

#[test]
fn get_node_by_path_lists_fields() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let p = f.to_str().unwrap();
    let path = field_path(&bmp_2x2(), "bmp@1", "width");
    let node_path = path.rsplit_once('/').unwrap().0;
    let v = run_json(&["--json", "get", p, node_path]);
    assert_eq!(v["target"], "node");
    assert!(v["field_paths"]
        .as_array()
        .unwrap()
        .iter()
        .any(|fp| fp.as_str().unwrap().ends_with("/width")));
}

#[test]
fn get_unknown_path_is_error() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let (code, _, err) = run(&["get", f.to_str().unwrap(), "bmp/no_such_thing"]);
    assert_eq!(code, 1);
    assert!(err.contains("not found"), "{err}");
}

// ---- hex -----------------------------------------------------------------

#[test]
fn hex_range_text_and_json() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let p = f.to_str().unwrap();

    let (code, out, err) = run(&["hex", p, "--start", "0", "--len", "2"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("42 4d"), "{out}");
    assert!(out.contains("|BM|"), "{out}");

    let v = run_json(&["--json", "hex", p, "--start", "0x42", "--len", "0x4"]);
    assert_eq!(v["start"], 66);
    assert_eq!(v["len"], 4);
    assert_eq!(v["hex"], "0b0c0000"); // last row's final pixels + padding

    // Default length dumps the whole 70-byte file (under the 256 cap).
    let (code, out, _) = run(&["hex", p]);
    assert_eq!(code, 0);
    assert!(out.contains("00000040"), "{out}"); // row at offset 64
}

#[test]
fn hex_out_of_range_is_explicit_error() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let p = f.to_str().unwrap();
    let (code, _, err) = run(&["hex", p, "--start", "60", "--len", "100"]);
    assert_eq!(code, 1);
    assert!(err.contains("exceeds file length"), "{err}");
    let (code, _, _) = run(&["hex", p, "--start", "71"]);
    assert_eq!(code, 1);
}

// ---- export --------------------------------------------------------------

#[test]
fn export_roundtrip_is_byte_identical() {
    let dir = TempDir::new();
    for (name, bytes) in [("img.bmp", bmp_2x2()), ("img.png", png_2x2()), ("img.gif", gif_1x1())] {
        let f = dir.file(name, &bytes);
        let out_path = dir.0.join(format!("out-{name}"));
        let v = run_json(&[
            "--json",
            "export",
            f.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
        ]);
        assert_eq!(v["len"], bytes.len());
        assert_eq!(v["sha256"], sha256_hex(&bytes));
        assert_eq!(fs::read(&out_path).unwrap(), bytes, "{name}");
    }
}

#[test]
fn export_refuses_input_overwrite_without_flag() {
    let dir = TempDir::new();
    let bytes = bmp_2x2();
    let f = dir.file("img.bmp", &bytes);
    let p = f.to_str().unwrap();

    let (code, _, err) = run(&["export", p, "-o", p]);
    assert_eq!(code, 1);
    assert!(err.contains("--in-place"), "{err}");
    assert_eq!(fs::read(&f).unwrap(), bytes); // untouched

    // Explicit in-place export succeeds and is byte-identical (no edits yet).
    let (code, out, err) = run(&["export", p, "--in-place"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("exported 70 bytes"), "{out}");
    assert_eq!(fs::read(&f).unwrap(), bytes);
}

#[test]
fn export_requires_destination() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let (code, _, _) = run(&["export", f.to_str().unwrap()]);
    assert_eq!(code, 2); // clap: required arg group
}

#[test]
fn export_preserve_mode_recalculates_to_identical_bytes() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let out_path = dir.0.join("out.png");
    let v = run_json(&[
        "--json",
        "--mode",
        "preserve",
        "--recalc",
        "png.chunk_crc=recalculate",
        "export",
        f.to_str().unwrap(),
        "-o",
        out_path.to_str().unwrap(),
    ]);
    assert_eq!(v["mode"], "Preserve");
    assert_eq!(fs::read(&out_path).unwrap(), png); // correct CRCs recalc to themselves
}

#[test]
fn unknown_format_raw_paths_still_work() {
    let dir = TempDir::new();
    let bytes = b"no magic here, just bytes".to_vec();
    let f = dir.file("blob.dat", &bytes);
    let p = f.to_str().unwrap();

    // info succeeds and reports unknown; tree is an explicit error.
    let v = run_json(&["--json", "info", p]);
    assert!(v["detection"]["chosen"].is_null());
    assert!(v["parse"].is_null());
    let (code, _, err) = run(&["tree", p]);
    assert_eq!(code, 1);
    assert!(err.contains("--format"), "{err}");

    // hex and export work without any adapter.
    let v = run_json(&["--json", "hex", p, "--len", "4"]);
    assert_eq!(v["hex"], "6e6f206d"); // "no m"
    let out_path = dir.0.join("out.dat");
    run_json(&["--json", "export", p, "-o", out_path.to_str().unwrap()]);
    assert_eq!(fs::read(&out_path).unwrap(), bytes);

    // --recalc without an adapter is refused, never silently ignored.
    let (code, _, err) = run(&["--recalc", "x.y=recalculate", "export", p, "--in-place"]);
    assert_eq!(code, 1);
    assert!(err.contains("--recalc"), "{err}");
}

// ---- F039: raw binary commands + diff ------------------------------------

#[test]
fn raw_replace_same_length_reports_validation() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let o = dir.0.join("out.bmp");
    let v = run_json(&[
        "--json", "raw", "replace", f.to_str().unwrap(),
        "--at", "54", "--len", "1", "--hex", "ff", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "replace");
    assert_eq!(v["seq"], 1);
    assert_eq!(v["validation"]["status"], "Valid");
    let out = fs::read(&o).unwrap();
    assert_eq!(out.len(), 70);
    assert_eq!(out[54], 0xff);
    assert_eq!(out[..54], bmp[..54]);
    assert_eq!(out[55..], bmp[55..]);
    assert_eq!(fs::read(&f).unwrap(), bmp); // input untouched
}

#[test]
fn raw_replace_length_change_is_reported_not_hidden() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let o = dir.0.join("out.bmp");
    let v = run_json(&[
        "--json", "raw", "replace", f.to_str().unwrap(),
        "--at", "54", "--len", "2", "--hex", "aa bb cc", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["len"], 71);
    // bfSize now disagrees with the actual length: the re-parse must say so.
    assert!(!v["validation"]["issues"].as_array().unwrap().is_empty());
    let out = fs::read(&o).unwrap();
    assert_eq!(&out[54..57], &[0xaa, 0xbb, 0xcc]);
}

#[test]
fn raw_insert_at_eof_and_delete() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let o = dir.0.join("out.bmp");
    let v = run_json(&[
        "--json", "raw", "insert", f.to_str().unwrap(),
        "--at", "70", "--hex", "deadbeef", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "insert");
    assert_eq!(v["len"], 74);
    assert_eq!(&fs::read(&o).unwrap()[70..], &[0xde, 0xad, 0xbe, 0xef]);

    let o2 = dir.0.join("out2.bmp");
    let v = run_json(&[
        "--json", "raw", "delete", f.to_str().unwrap(),
        "--at", "54", "--len", "16", "-o", o2.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "delete");
    assert_eq!(v["len"], 54);
    assert_eq!(fs::read(&o2).unwrap().len(), 54);
}

#[test]
fn raw_bits_mask_value() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let o = dir.0.join("out.bmp");
    let v = run_json(&[
        "--json", "raw", "bits", f.to_str().unwrap(),
        "--at", "54", "--mask", "0x0f", "--value", "0x0a", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "bits");
    assert_eq!(fs::read(&o).unwrap()[54], 0x0a); // (1 & !0x0f) | (0x0a & 0x0f)
    let (code, _, err) = run(&[
        "raw", "bits", f.to_str().unwrap(),
        "--at", "54", "--mask", "256", "--value", "0", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("0..=255"), "{err}");
}

#[test]
fn raw_extract_stdout_file_and_protection() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let (code, out, err) = run(&["raw", "extract", p, "--at", "0", "--len", "2"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out.trim(), "424d");
    let v = run_json(&["--json", "raw", "extract", p, "--at", "0", "--len", "2"]);
    assert_eq!(v["hex"], "424d");
    assert_eq!(v["len"], 2);

    let o = dir.0.join("sig.bin");
    run_json(&["--json", "raw", "extract", p, "--at", "0", "--len", "2", "-o", o.to_str().unwrap()]);
    assert_eq!(fs::read(&o).unwrap(), b"BM");
    assert_eq!(fs::read(&f).unwrap(), bmp); // read-only

    // Extracting onto the input is refused; --in-place is not an extract flag.
    let (code, _, _) = run(&["raw", "extract", p, "--at", "0", "--len", "2", "-o", p]);
    assert_eq!(code, 1);
    let (code, _, _) = run(&["raw", "extract", p, "--at", "0", "--len", "2", "--in-place"]);
    assert_eq!(code, 2);
}

#[test]
fn raw_move_truncate_extend() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let p = f.to_str().unwrap();

    let o = dir.0.join("moved.bmp");
    let v = run_json(&[
        "--json", "raw", "move", p, "--at", "54", "--len", "4", "--to", "70",
        "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "relocate");
    assert_eq!(v["len"], 70);
    let moved = fs::read(&o).unwrap();
    assert_eq!(&moved[66..], &[1, 2, 3, 4]); // moved bytes land at to - len

    let o = dir.0.join("trunc.bmp");
    let v = run_json(&[
        "--json", "raw", "truncate", p, "--at", "54", "--len", "16", "--new-len", "4",
        "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "truncate");
    assert_eq!(v["len"], 58);

    let o = dir.0.join("ext.bmp");
    let v = run_json(&[
        "--json", "raw", "extend", p, "--at", "54", "--len", "16", "--new-len", "20",
        "--hex", "aa", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "extend");
    assert_eq!(v["len"], 74);
    assert_eq!(&fs::read(&o).unwrap()[70..], &[0xaa; 4]);

    // new-len larger than the range is an explicit truncate error.
    let (code, _, _) = run(&[
        "raw", "truncate", p, "--at", "54", "--len", "16", "--new-len", "99",
        "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
}

#[test]
fn raw_from_file_and_hex_validation() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let data = dir.file("data.bin", &[0x99; 3]);
    let o = dir.0.join("out.bmp");
    run_json(&[
        "--json", "raw", "replace", f.to_str().unwrap(),
        "--at", "54", "--len", "3", "--from-file", data.to_str().unwrap(),
        "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(&fs::read(&o).unwrap()[54..57], &[0x99; 3]);

    let p = f.to_str().unwrap();
    let op = o.to_str().unwrap();
    let (code, _, err) = run(&["raw", "replace", p, "--at", "0", "--len", "1", "--hex", "abc", "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("even"), "{err}");
    let (code, _, _) = run(&[
        "raw", "replace", p, "--at", "0", "--len", "1",
        "--hex", "aa", "--from-file", data.to_str().unwrap(), "-o", op,
    ]);
    assert_eq!(code, 2); // data group: exactly one source
    let (code, _, _) = run(&["raw", "replace", p, "--at", "0", "--len", "1", "-o", op]);
    assert_eq!(code, 2); // data group: required
}

#[test]
fn raw_edit_input_protection() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let (code, _, err) = run(&["raw", "replace", p, "--at", "54", "--len", "1", "--hex", "ff", "-o", p]);
    assert_eq!(code, 1);
    assert!(err.contains("--in-place"), "{err}");
    assert_eq!(fs::read(&f).unwrap(), bmp);
    let (code, _, err) = run(&["raw", "replace", p, "--at", "54", "--len", "1", "--hex", "ff", "--in-place"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(fs::read(&f).unwrap()[54], 0xff);
}

#[test]
fn raw_on_unknown_format_skips_validation() {
    let dir = TempDir::new();
    let f = dir.file("blob.dat", b"no magic here, just bytes");
    let o = dir.0.join("out.dat");
    let v = run_json(&[
        "--json", "raw", "replace", f.to_str().unwrap(),
        "--at", "0", "--len", "2", "--hex", "4142", "-o", o.to_str().unwrap(),
    ]);
    assert!(v["validation"].is_null());
    assert!(v["adapter"].is_null());
    assert!(fs::read(&o).unwrap().starts_with(b"AB"));
}

#[test]
fn preserve_mode_recalculates_crc_after_raw_edit() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let p = f.to_str().unwrap();
    // IHDR width lives at 16..20; change its last byte 02 -> 03.
    let o_raw = dir.0.join("raw.png");
    let v = run_json(&[
        "--json", "raw", "replace", p, "--at", "19", "--len", "1", "--hex", "03",
        "-o", o_raw.to_str().unwrap(),
    ]);
    assert_eq!(v["validation"]["status"], "Errors"); // stale IHDR CRC reported
    assert!(v["validation"]["issues"].as_array().unwrap().iter().any(|i| i["code"] == "png.crc"));
    assert_eq!(&fs::read(&o_raw).unwrap()[29..33], &png[29..33]); // CRC untouched in raw mode

    let o_fix = dir.0.join("fix.png");
    let v = run_json(&[
        "--json", "--mode", "preserve", "raw", "replace", p,
        "--at", "19", "--len", "1", "--hex", "03", "-o", o_fix.to_str().unwrap(),
    ]);
    assert_eq!(v["validation"]["status"], "Valid"); // CRC recalculated on request
    let fixed = fs::read(&o_fix).unwrap();
    assert_ne!(&fixed[29..33], &png[29..33]);
    assert_eq!(fixed[19], 3);
}

#[test]
fn diff_identical_changed_and_cross_format() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();

    let (code, out, err) = run(&["diff", p, p]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("byte-identical"), "{out}");
    let v = run_json(&["--json", "diff", p, p]);
    assert_eq!(v["identical"], true);
    assert!(v["structure_diff"].is_object());

    let o = dir.0.join("mod.bmp");
    run_json(&[
        "--json", "raw", "replace", p, "--at", "54", "--len", "1", "--hex", "ff",
        "-o", o.to_str().unwrap(),
    ]);
    let v = run_json(&["--json", "diff", p, o.to_str().unwrap()]);
    assert_eq!(v["identical"], false);
    assert!(!v["byte_diff"]["regions"].as_array().unwrap().is_empty());
    assert!(v["structure_diff"].is_object()); // same adapter: structure compared
    let (code, out, _) = run(&["diff", p, o.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(out.contains("changed"), "{out}");

    let png = dir.file("img.png", &png_2x2());
    let v = run_json(&["--json", "diff", p, png.to_str().unwrap()]);
    assert!(v["structure_diff"].is_null());
    assert!(v["note"].as_str().unwrap().contains("adapters differ"));
    assert!(!v["byte_diff"]["regions"].as_array().unwrap().is_empty());
}

// ---- F040: set / struct / validate ----------------------------------------

use crate::render::hex_string;

/// Stable path of the root's last child (BMP pixel data in these fixtures).
fn last_child_path(bytes: &[u8], adapter: &str) -> String {
    let registry = default_registry();
    let parsed = registry.parse(adapter, bytes, &Limits::default()).unwrap();
    let tree = &parsed.tree;
    let root = tree.node(tree.root()).unwrap();
    let last = *root.children.last().unwrap();
    tree.node_path(last).unwrap()
}

/// png_2x2 with a tEXt chunk (Title\0hello) inserted before IEND.
fn png_with_text() -> Vec<u8> {
    let v = png_2x2();
    let iend = v.len() - 12;
    let mut out = v[..iend].to_vec();
    out.extend(png_chunk(b"tEXt", b"Title\0hello"));
    out.extend(&v[iend..]);
    out
}

#[test]
fn set_bmp_width_and_negative_height() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let width = field_path(&bmp, "bmp@1", "width");
    let height = field_path(&bmp, "bmp@1", "height");

    let o = dir.0.join("w.bmp");
    let v = run_json(&["--json", "set", p, &width, "3", "-o", o.to_str().unwrap()]);
    assert_eq!(v["kind"], "set_field");
    assert_eq!(&fs::read(&o).unwrap()[18..22], &3i32.to_le_bytes());
    assert!(v["validation"].is_object()); // always reported

    let o = dir.0.join("h.bmp");
    let v = run_json(&["--json", "set", p, &height, "-2", "-o", o.to_str().unwrap()]);
    assert_eq!(v["kind"], "set_field");
    assert_eq!(&fs::read(&o).unwrap()[22..26], &(-2i32).to_le_bytes());
}

#[test]
fn set_out_of_range_and_bad_paths() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let width = field_path(&bmp, "bmp@1", "width");
    let o = dir.0.join("out.bmp");
    let op = o.to_str().unwrap();

    let (code, _, err) = run(&["set", p, &width, "4294967296", "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("out of range"), "{err}");
    let (code, _, err) = run(&["set", p, "bmp", "3", "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("node"), "{err}");
    let (code, _, err) = run(&["set", p, "bmp/nope", "3", "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("not found"), "{err}");
    assert!(!o.exists()); // nothing written on error
}

#[test]
fn set_png_width_modes() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let p = f.to_str().unwrap();
    let width = field_path(&png, "png@1", "width");

    let o = dir.0.join("raw.png");
    let v = run_json(&["--json", "set", p, &width, "3", "-o", o.to_str().unwrap()]);
    assert_eq!(v["validation"]["status"], "Errors"); // stale IHDR CRC reported
    assert!(v["validation"]["issues"].as_array().unwrap().iter().any(|i| i["code"] == "png.crc"));

    let o = dir.0.join("fix.png");
    let v = run_json(&[
        "--json", "--mode", "preserve", "set", p, &width, "3", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["validation"]["status"], "Valid"); // CRC recalculated on request
    let fixed = fs::read(&o).unwrap();
    assert_eq!(&fixed[16..20], &3u32.to_be_bytes());
    assert_ne!(&fixed[29..33], &png[29..33]);
}

#[test]
fn set_text_field_latin1() {
    let dir = TempDir::new();
    let png = png_with_text();
    let f = dir.file("img.png", &png);
    let p = f.to_str().unwrap();
    let text = field_path(&png, "png@1", "text");
    let o = dir.0.join("out.png");
    let v = run_json(&[
        "--json", "--mode", "preserve", "set", p, &text, "world", "-o", o.to_str().unwrap(),
    ]);
    // The PNG adapter lowers Latin-1 text sets to a raw replace (F017),
    // so the reported op kind is the lowered one.
    assert_eq!(v["kind"], "replace");
    assert_eq!(v["validation"]["status"], "Valid");
    let out = fs::read(&o).unwrap();
    assert!(out.windows(5).any(|w| w == b"world"));
    assert!(!out.windows(5).any(|w| w == b"hello"));
}

#[test]
fn set_bytes_field_bftype() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let bftype = field_path(&bmp, "bmp@1", "bfType");

    // Bare non-hex text goes through the BMP adapter's bfType ergonomics
    // (F025; lowered to a raw replace, so the reported kind is "replace").
    let o = dir.0.join("bm.bmp");
    let v = run_json(&["--json", "set", p, &bftype, "BM", "-o", o.to_str().unwrap()]);
    assert_eq!(v["kind"], "replace");
    assert_eq!(&fs::read(&o).unwrap()[..2], b"BM");

    // "BA" is itself a valid hex string, so forcing text needs text:.
    let o = dir.0.join("ba.bmp");
    run_json(&["--json", "set", p, &bftype, "text:BA", "-o", o.to_str().unwrap()]);
    assert_eq!(&fs::read(&o).unwrap()[..2], b"BA");

    // Explicit hex: prefix writes raw bytes.
    let o = dir.0.join("hex.bmp");
    run_json(&["--json", "set", p, &bftype, "hex:4241", "-o", o.to_str().unwrap()]);
    assert_eq!(&fs::read(&o).unwrap()[..2], b"BA");
}

#[test]
fn struct_insert_png_chunk() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let chunk = png_chunk(b"tEXt", b"Title\0hello");
    let o = dir.0.join("out.png");
    let v = run_json(&[
        "--json", "--mode", "preserve", "struct", "insert", f.to_str().unwrap(),
        // Root child 0 is the signature node; index 2 = right after IHDR.
        "--parent", "png", "--index", "2", "--label", "tEXt",
        "--hex", &hex_string(&chunk), "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(v["kind"], "insert_node");
    assert_eq!(v["len"], png.len() + chunk.len());
    assert_eq!(v["validation"]["status"], "Valid"); // legal position + correct CRC
    let out = fs::read(&o).unwrap();
    assert!(out.windows(4).any(|w| w == b"tEXt"));
}

#[test]
fn struct_dup_and_delete_bmp_pixels() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let pixels = last_child_path(&bmp, "bmp@1");

    let o = dir.0.join("dup.bmp");
    let v = run_json(&["--json", "struct", "dup", p, &pixels, "-o", o.to_str().unwrap()]);
    assert_eq!(v["kind"], "duplicate_node");
    assert_eq!(v["len"], 86); // 70 + 16 pixel bytes
    assert!(!v["validation"]["issues"].as_array().unwrap().is_empty()); // bfSize now stale

    let o = dir.0.join("del.bmp");
    let v = run_json(&["--json", "struct", "delete", p, &pixels, "-o", o.to_str().unwrap()]);
    assert_eq!(v["kind"], "delete_node");
    assert_eq!(v["len"], 54);
}

#[test]
fn struct_reorder_preserve_rejects() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let p = f.to_str().unwrap();
    let o = dir.0.join("out.png");
    let (code, _, err) = run(&[
        "--mode", "preserve", "struct", "reorder", p, "png/IDAT[0]", "--to", "0",
        "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("ordering"), "{err}");
    assert!(!o.exists());
    assert_eq!(fs::read(&f).unwrap(), png); // refused without changes
}

#[test]
fn validate_command() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let v = run_json(&["--json", "validate", f.to_str().unwrap()]);
    assert_eq!(v["status"], "Valid");
    assert_eq!(v["adapter"], "png@1");

    let mut bad = png.clone();
    bad[20] ^= 0xff; // inside IHDR data: CRC now wrong
    let fb = dir.file("bad.png", &bad);
    let (code, out, err) = run(&["validate", fb.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}"); // reporting is success even with errors found
    assert!(out.contains("Errors"), "{out}");
    assert!(out.contains("png.crc"), "{out}");
}

#[test]
fn set_input_protection() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let width = field_path(&bmp, "bmp@1", "width");
    let (code, _, err) = run(&["set", p, &width, "3", "-o", p]);
    assert_eq!(code, 1);
    assert!(err.contains("--in-place"), "{err}");
    assert_eq!(fs::read(&f).unwrap(), bmp);
}

#[test]
fn struct_bad_index_and_unknown_format() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let o = dir.0.join("out.png");
    let chunk = png_chunk(b"tEXt", b"a\0b");
    let (code, _, err) = run(&[
        "struct", "insert", f.to_str().unwrap(),
        "--parent", "png", "--index", "99", "--label", "tEXt",
        "--hex", &hex_string(&chunk), "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("out of range"), "{err}");

    let blob = dir.file("blob.dat", b"no magic here");
    let (code, _, err) = run(&[
        "struct", "delete", blob.to_str().unwrap(), "whatever", "-o", o.to_str().unwrap(),
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("--format"), "{err}");
}

// ---- F041: mutate / session / preview -------------------------------------

#[test]
fn mutate_seed_reproducible() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let o1 = dir.0.join("m1.bmp");
    let o2 = dir.0.join("m2.bmp");
    let v1 = run_json(&["--json", "mutate", p, "--seed", "42", "--ops", "6", "-o", o1.to_str().unwrap()]);
    let v2 = run_json(&["--json", "mutate", p, "--seed", "0x2a", "--ops", "6", "-o", o2.to_str().unwrap()]);
    assert_eq!(v1["seed"], 42);
    assert_eq!(v1["applied_ops"], v1["steps"].as_array().unwrap().len());
    assert!(v1["applied_ops"].as_u64().unwrap() >= 1);
    assert_eq!(fs::read(&o1).unwrap(), fs::read(&o2).unwrap());
    assert_eq!(v1["sha256"], v2["sha256"]);
    assert!(v1["validation"].is_object());
    assert_eq!(fs::read(&f).unwrap(), bmp); // input untouched
}

#[test]
fn mutate_strategy_and_session_capture() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let p = f.to_str().unwrap();
    let o = dir.0.join("m.png");
    let s = dir.0.join("m.rws.json");
    let v = run_json(&[
        "--json", "mutate", p, "--seed", "7", "--ops", "3", "--strategy", "bit_flips",
        "--session", s.to_str().unwrap(), "-o", o.to_str().unwrap(),
    ]);
    for step in v["steps"].as_array().unwrap() {
        assert_eq!(step["strategy"], "bit_flips");
    }
    let sess = rasterweave_core::session::SessionFile::load(&s).unwrap();
    assert_eq!(sess.seed, Some(7));
    assert_eq!(sess.original.sha256, sha256_hex(&png));
    assert!(!sess.ops.is_empty());
    // The session records the edit-log state; replay reproduces it exactly.
    let arc: std::sync::Arc<[u8]> = png.clone().into();
    let replay = rasterweave_core::session::replay(&sess, arc, false).unwrap();
    assert!(replay.hash_match);
}

#[test]
fn mutate_bad_strategy_ops_and_unknown() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let p = f.to_str().unwrap();
    let o = dir.0.join("m.bmp");
    let op = o.to_str().unwrap();
    let (code, _, err) = run(&["mutate", p, "--seed", "1", "--strategy", "nope", "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("unknown strategy"), "{err}");
    let (code, _, err) = run(&["mutate", p, "--seed", "1", "--ops", "0", "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("at least 1"), "{err}");
    let blob = dir.file("blob.dat", b"no magic here");
    let (code, _, err) = run(&["mutate", blob.to_str().unwrap(), "--seed", "1", "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("--format"), "{err}");
    // session path may not clobber the output image
    let (code, _, err) = run(&["mutate", p, "--seed", "1", "--session", op, "-o", op]);
    assert_eq!(code, 1);
    assert!(err.contains("session path"), "{err}");
    assert!(!o.exists());
}

#[test]
fn session_save_and_import() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let s = dir.0.join("run.rws.json");
    let v = run_json(&["--json", "session", "save", p, "--seed", "9", "--ops", "4", "-o", s.to_str().unwrap()]);
    assert_eq!(v["seed"], 9);
    assert!(v["ops"].as_u64().unwrap() >= 1);
    assert_eq!(v["original"]["sha256"], sha256_hex(&bmp));
    let imp = run_json(&["--json", "session", "import", s.to_str().unwrap()]);
    assert_eq!(imp["schema_version"], 1);
    assert_eq!(imp["seed"], 9);
    assert_eq!(imp["original"]["sha256"], sha256_hex(&bmp));
    let (code, out, err) = run(&["session", "import", s.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("schema"), "{out}");
    assert!(out.contains("ops:"), "{out}");
    // the session JSON must not overwrite the input image
    let (code, _, err) = run(&["session", "save", p, "--seed", "1", "-o", p]);
    assert_eq!(code, 1);
    assert!(err.contains("--in-place"), "{err}");
    assert_eq!(fs::read(&f).unwrap(), bmp);
}

#[test]
fn session_replay_match_mismatch_and_force() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let s = dir.0.join("run.rws.json");
    run_json(&["--json", "session", "save", p, "--seed", "3", "--ops", "3", "-o", s.to_str().unwrap()]);
    let v = run_json(&["--json", "session", "replay", p, s.to_str().unwrap()]);
    assert_eq!(v["hash_match"], true);
    assert_eq!(v["forced"], false);
    // Same length, different bytes: ops still apply, but the hash differs.
    let mut other = bmp.clone();
    other[60] ^= 0xff;
    let fo = dir.file("other.bmp", &other);
    let (code, _, err) = run(&["session", "replay", fo.to_str().unwrap(), s.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("hash mismatch"), "{err}");
    let v = run_json(&["--json", "session", "replay", fo.to_str().unwrap(), s.to_str().unwrap(), "--force"]);
    assert_eq!(v["forced"], true);
    assert!(!v["warnings"].as_array().unwrap().is_empty());
}

#[test]
fn session_export_writes_replayed_bytes() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let p = f.to_str().unwrap();
    let s = dir.0.join("run.rws.json");
    let saved = run_json(&["--json", "session", "save", p, "--seed", "5", "--ops", "4", "-o", s.to_str().unwrap()]);
    let o = dir.0.join("out.bmp");
    let v = run_json(&["--json", "session", "export", s.to_str().unwrap(), "--original", p, "-o", o.to_str().unwrap()]);
    assert_eq!(v["hash_match"], true);
    assert_eq!(v["sha256"], saved["modified"]["sha256"]);
    assert_eq!(sha256_hex(&fs::read(&o).unwrap()), saved["modified"]["sha256"].as_str().unwrap());
    let (code, _, err) = run(&["session", "export", s.to_str().unwrap(), "--original", p, "-o", p]);
    assert_eq!(code, 1);
    assert!(err.contains("--in-place"), "{err}");
    assert_eq!(fs::read(&f).unwrap(), bmp);
}

#[test]
fn session_compare_ops_and_bytes() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let p = f.to_str().unwrap();
    let sa = dir.0.join("a.rws.json");
    let sb = dir.0.join("b.rws.json");
    run_json(&["--json", "session", "save", p, "--seed", "1", "--ops", "4", "-o", sa.to_str().unwrap()]);
    run_json(&["--json", "session", "save", p, "--seed", "2", "--ops", "4", "-o", sb.to_str().unwrap()]);
    let v = run_json(&["--json", "session", "compare", sa.to_str().unwrap(), sb.to_str().unwrap(), "--original", p]);
    assert_eq!(v["same_original"], true);
    assert!(v["byte_diff"].is_object());
    assert!(v["a_ops"].as_u64().unwrap() >= 1);
    // Without originals: ops-level comparison + explicit note, no byte diff.
    let v = run_json(&["--json", "session", "compare", sa.to_str().unwrap(), sb.to_str().unwrap()]);
    assert!(v["byte_diff"].is_null());
    assert!(v["note"].as_str().unwrap().contains("--original"));
    assert_eq!(v["same_original"], true);
    // A session compared with itself is fully equal.
    let v = run_json(&["--json", "session", "compare", sa.to_str().unwrap(), sa.to_str().unwrap(), "--original", p]);
    assert_eq!(v["ops_equal"], true);
    assert_eq!(v["same_modified"], true);
}

#[test]
fn session_import_bad_schema_and_json() {
    let dir = TempDir::new();
    let f = dir.file("img.bmp", &bmp_2x2());
    let s = dir.0.join("ok.rws.json");
    run_json(&["--json", "session", "save", f.to_str().unwrap(), "--seed", "1", "--ops", "2", "-o", s.to_str().unwrap()]);
    let mut v: Value = serde_json::from_str(&fs::read_to_string(&s).unwrap()).unwrap();
    v["schema_version"] = serde_json::json!(99);
    let bad = dir.file("bad.rws.json", v.to_string().as_bytes());
    let (code, _, err) = run(&["session", "import", bad.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("schema"), "{err}");
    let junk = dir.file("junk.rws.json", b"not json");
    let (code, _, err) = run(&["session", "import", junk.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("JSON"), "{err}");
}

#[test]
fn preview_bmp_writes_valid_png() {
    let dir = TempDir::new();
    let bmp = bmp_2x2();
    let f = dir.file("img.bmp", &bmp);
    let o = dir.0.join("p.png");
    let v = run_json(&["--json", "preview", f.to_str().unwrap(), "-o", o.to_str().unwrap()]);
    assert_eq!(v["width"], 2);
    assert_eq!(v["height"], 2);
    assert_eq!(v["partial"], false);
    let png = fs::read(&o).unwrap();
    let registry = default_registry();
    let parsed = registry.parse("png@1", &png, &Limits::default()).unwrap();
    assert_eq!(parsed.status(), rasterweave_core::validation::ValidationStatus::Valid);
    // Round trip: decoding our PNG yields exactly the BMP preview pixels.
    let lim = rasterweave_core::preview::PreviewLimits::default();
    let bmp_doc = rasterweave_core::ops::Editor::new(bmp.clone().into());
    let expected = rasterweave_core::preview::guarded_preview(
        registry.get("bmp@1").unwrap(), bmp_doc.document(), &lim,
    ).image.expect("bmp preview");
    let png_doc = rasterweave_core::ops::Editor::new(png.into());
    let got = rasterweave_core::preview::guarded_preview(
        registry.get("png@1").unwrap(), png_doc.document(), &lim,
    ).image.expect("our PNG must decode");
    assert_eq!(got.rgba, expected.rgba);
}

#[test]
fn preview_png_encoder_multiblock_roundtrip() {
    // 300×200 RGBA → 200*(1+1200) = 240200 raw bytes → 4 stored zlib blocks.
    let (w, h) = (300u32, 200u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..(w * h) {
        let b = (i % 251) as u8;
        rgba.extend_from_slice(&[b, ((i + 1) % 251) as u8, ((i + 2) % 251) as u8, 255]);
    }
    let png = crate::png_out::encode_png(w, h, &rgba).unwrap();
    let registry = default_registry();
    let parsed = registry.parse("png@1", &png, &Limits::default()).unwrap();
    assert_eq!(parsed.status(), rasterweave_core::validation::ValidationStatus::Valid);
    let doc = rasterweave_core::ops::Editor::new(png.into());
    let out = rasterweave_core::preview::guarded_preview(
        registry.get("png@1").unwrap(), doc.document(),
        &rasterweave_core::preview::PreviewLimits::default(),
    );
    assert!(!out.partial, "{:?}", out.issues);
    assert_eq!(out.image.unwrap().rgba, rgba);
    // Buffer/dimension mismatches are explicit errors.
    assert!(crate::png_out::encode_png(0, 5, &[]).is_err());
    assert!(crate::png_out::encode_png(2, 2, &[0; 15]).is_err());
}

#[test]
fn preview_broken_png_reports_explicitly() {
    let dir = TempDir::new();
    let mut png = png_2x2();
    let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
    png[idat + 4] ^= 0xff; // corrupt the first zlib byte inside IDAT
    let f = dir.file("bad.png", &png);
    let o = dir.0.join("p.png");
    let (code, out, err) = run(&["preview", f.to_str().unwrap(), "-o", o.to_str().unwrap()]);
    if code == 0 {
        assert!(out.contains("partial"), "{out}"); // partial image, explicitly flagged
        assert!(o.exists());
    } else {
        assert_eq!(code, 1);
        assert!(err.contains("preview failed"), "{err}");
        assert!(!o.exists());
    }
}

#[test]
fn preview_unknown_format_errors() {
    let dir = TempDir::new();
    let f = dir.file("blob.dat", b"no magic here");
    let o = dir.0.join("p.png");
    let (code, _, err) = run(&["preview", f.to_str().unwrap(), "-o", o.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("--format"), "{err}");
    assert!(!o.exists());
}

#[test]
fn end_to_end_session_pipeline() {
    let dir = TempDir::new();
    let png = png_2x2();
    let f = dir.file("img.png", &png);
    let p = f.to_str().unwrap();
    let mutated = dir.0.join("m.png");
    let sess = dir.0.join("m.rws.json");
    let m = run_json(&[
        "--json", "mutate", p, "--seed", "11", "--ops", "5",
        "--session", sess.to_str().unwrap(), "-o", mutated.to_str().unwrap(),
    ]);
    assert!(m["applied_ops"].as_u64().unwrap() >= 1);
    let r = run_json(&["--json", "session", "replay", p, sess.to_str().unwrap()]);
    assert_eq!(r["hash_match"], true);
    let exported = dir.0.join("e.png");
    let e = run_json(&["--json", "session", "export", sess.to_str().unwrap(), "--original", p, "-o", exported.to_str().unwrap()]);
    assert_eq!(e["hash_match"], true);
    let d = run_json(&["--json", "diff", p, exported.to_str().unwrap()]);
    assert_eq!(d["identical"], false);
    // Mutation may destroy the signature: validate then reports the
    // unknown-format error explicitly (same best-effort ethos as preview).
    let (code, out, err) = run(&["--json", "validate", exported.to_str().unwrap()]);
    if code == 0 {
        let val: Value = serde_json::from_str(&out).unwrap();
        assert!(val["status"].is_string());
    } else {
        assert_eq!(code, 1);
        assert!(err.contains("--format"), "{err}");
    }
    // Preview of a mutated file is best-effort: success OR explicit failure.
    let prev = dir.0.join("p.png");
    let (code, out, err) = run(&["preview", exported.to_str().unwrap(), "-o", prev.to_str().unwrap()]);
    if code == 0 {
        assert!(out.contains("preview"), "{out}");
        assert!(prev.exists());
    } else {
        assert_eq!(code, 1);
        // Decode failure OR unrecognizable input — both explicit, never a panic.
        assert!(err.contains("preview failed") || err.contains("--format"), "{err}");
    }
}
