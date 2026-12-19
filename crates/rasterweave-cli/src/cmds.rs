//! Command bodies (F038 foundation, F039 raw/diff, F040 structural,
//! F041 mutate/session/preview). Every command is a thin shell over the
//! core APIs: registry detection, guarded parse, tree paths, document bytes,
//! adapter serialize. No format or engine logic lives here.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rasterweave_core::adapter::ParseOutcome;
use rasterweave_core::diff::{diff_bytes, structure_diff, DiffKind};
use rasterweave_core::document::Document;
use rasterweave_core::limits::{guarded_parse, to_usize, Limits};
use rasterweave_core::ops::{Editor, MutationOp, OpOutcome};
use rasterweave_core::preview::{guarded_preview, PreviewLimits};
use rasterweave_core::session::{compare_sessions, replay as replay_session, sha256_hex, SessionFile};
use rasterweave_core::tree::{Field, FieldValue, PathTarget, Span, StructureTree};
use rasterweave_core::validation::{RecalcPolicy, ValidityMode, ValidationReport};
use rasterweave_core::vary::{
    apply_variation, StrategyWeight, VariationConfig, VariationStep, VariationStrategy,
};
use serde_json::json;

use crate::load::{load, parse, Loaded};
use crate::png_out::encode_png;
use crate::render::{
    detection_lines, flags_str, hex_string, hexdump, issue_line, show_value, span_str, tree_lines,
};
use crate::{
    parse_int, parse_recalc, Cli, CliResult, DataArgs, DestArgs, RawCmd, SessionCmd, StructCmd,
};

/// Raw-byte display caps: text 64 bytes, JSON 4096 bytes — always with an
/// explicit total/truncation marker, never silent.
const RAW_TEXT_CAP: usize = 64;
const RAW_JSON_CAP: usize = 4096;

fn print_json(out: &mut dyn Write, v: &serde_json::Value) -> CliResult<()> {
    serde_json::to_writer_pretty(&mut *out, v)?;
    writeln!(out)?;
    Ok(())
}

fn extension_hint(file: &Path, registry: &rasterweave_core::adapter::AdapterRegistry) -> Vec<String> {
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    registry.extension_hint(ext)
}

pub(crate) fn info(cli: &Cli, file: &Path, out: &mut dyn Write) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let parsed = if loaded.detection.chosen.is_some() { Some(parse(&loaded)?) } else { None };
    let hint = extension_hint(file, &loaded.registry);
    if cli.json {
        let parse_v = match &parsed {
            Some(p) => json!({
                "adapter": p.adapter,
                "node_count": p.outcome.tree.node_count(),
                "status": p.outcome.status(),
                "issues": p.outcome.issues,
                "panicked": p.panicked,
            }),
            None => serde_json::Value::Null,
        };
        return print_json(out, &json!({
            "file": file.display().to_string(),
            "len": loaded.bytes.len(),
            "sha256": sha256_hex(&loaded.bytes),
            "mode": ValidityMode::from(cli.mode),
            "detection": loaded.detection,
            "extension_hint": hint,
            "parse": parse_v,
        }));
    }
    writeln!(out, "file: {} ({} bytes)", file.display(), loaded.bytes.len())?;
    writeln!(out, "sha256: {}", sha256_hex(&loaded.bytes))?;
    detection_lines(&loaded.detection, out)?;
    if !hint.is_empty() {
        writeln!(out, "extension hint: {}", hint.join(", "))?;
    }
    match &parsed {
        Some(p) => {
            writeln!(
                out,
                "parse: {} — {} nodes, status {:?}",
                p.adapter,
                p.outcome.tree.node_count(),
                p.outcome.status()
            )?;
            for i in &p.outcome.issues {
                writeln!(out, "  {}", issue_line(i))?;
            }
            if p.panicked {
                writeln!(out, "  note: adapter panic was caught; fallback tree shown")?;
            }
        }
        None => writeln!(out, "parse: skipped (no adapter matched; raw hex/export available)")?,
    }
    Ok(())
}

pub(crate) fn sniff(cli: &Cli, file: &Path, out: &mut dyn Write) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let hint = extension_hint(file, &loaded.registry);
    if cli.json {
        return print_json(out, &json!({
            "file": file.display().to_string(),
            "len": loaded.bytes.len(),
            "detection": loaded.detection,
            "extension_hint": hint,
        }));
    }
    writeln!(out, "file: {} ({} bytes)", file.display(), loaded.bytes.len())?;
    detection_lines(&loaded.detection, out)?;
    if !hint.is_empty() {
        writeln!(out, "extension hint: {}", hint.join(", "))?;
    }
    Ok(())
}

pub(crate) fn tree(cli: &Cli, file: &Path, out: &mut dyn Write) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let p = parse(&loaded)?;
    if cli.json {
        return print_json(out, &json!({
            "adapter": p.adapter,
            "status": p.outcome.status(),
            "issues": p.outcome.issues,
            "tree": p.outcome.tree,
        }));
    }
    tree_lines(&p.outcome.tree, out)?;
    if !p.outcome.issues.is_empty() {
        writeln!(out, "issues:")?;
        for i in &p.outcome.issues {
            writeln!(out, "  {}", issue_line(i))?;
        }
    }
    Ok(())
}

pub(crate) fn hex(
    cli: &Cli,
    file: &Path,
    start: &str,
    len: Option<&str>,
    all: bool,
    out: &mut dyn Write,
) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let total = loaded.bytes.len() as u64;
    let start = parse_int(start)?;
    if start > total {
        return Err(format!("start {start} is beyond file length {total}").into());
    }
    let len = if all {
        total - start
    } else if let Some(l) = len {
        let l = parse_int(l)?;
        start
            .checked_add(l)
            .filter(|end| *end <= total)
            .ok_or_else(|| format!("range {start}+{l} exceeds file length {total}"))?;
        l
    } else {
        // Display default only (explicit note below); an explicit --len is
        // never clamped.
        (total - start).min(256)
    };
    let data = loaded
        .bytes
        .get(to_usize(start)?..to_usize(start + len)?)
        .ok_or("range outside file")?;
    if cli.json {
        return print_json(out, &json!({
            "file": file.display().to_string(),
            "start": start,
            "len": len,
            "total": total,
            "hex": hex_string(data),
        }));
    }
    hexdump(data, start, out)?;
    if len < total - start {
        writeln!(
            out,
            "… showing {len} of {} bytes from {start} (use --len or --all for more)",
            total - start
        )?;
    }
    Ok(())
}

pub(crate) fn get(cli: &Cli, file: &Path, path: &str, out: &mut dyn Write) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let p = parse(&loaded)?;
    let tree = &p.outcome.tree;
    let target = tree
        .resolve_path(path)
        .ok_or_else(|| format!("path {path:?} not found (see `tree` for addressable paths)"))?;
    match target {
        PathTarget::Field(nid, fi) => {
            let node = tree.node(nid).ok_or("node vanished")?;
            let field = node.fields.get(fi).ok_or("field vanished")?;
            let end = field.span.checked_end().ok_or("field span overflows u64")?;
            let raw = loaded
                .bytes
                .get(to_usize(field.span.start)?..to_usize(end)?)
                .ok_or_else(|| format!("field span {} lies outside the file", span_str(&field.span)))?;
            if cli.json {
                let capped = raw.get(..RAW_JSON_CAP).unwrap_or(raw);
                return print_json(out, &json!({
                    "path": path,
                    "target": "field",
                    "field": field,
                    "raw_len": raw.len(),
                    "raw_hex": hex_string(capped),
                    "raw_truncated": raw.len() > RAW_JSON_CAP,
                }));
            }
            writeln!(out, "path: {path}")?;
            writeln!(out, "type: {:?}", field.value.ty())?;
            writeln!(out, "value: {}", show_value(&field.value))?;
            if let Some(e) = field.endian {
                writeln!(out, "endian: {e:?}")?;
            }
            if let Some(b) = field.bit_offset {
                writeln!(out, "bit offset: {b}")?;
            }
            writeln!(out, "span: {}", span_str(&field.span))?;
            let shown = hex_string(raw.get(..RAW_TEXT_CAP).unwrap_or(raw));
            if raw.len() > RAW_TEXT_CAP {
                writeln!(out, "raw: {shown}… ({} bytes)", raw.len())?;
            } else {
                writeln!(out, "raw: {shown}")?;
            }
            Ok(())
        }
        PathTarget::Node(id) => {
            let node = tree.node(id).ok_or("node vanished")?;
            let child_paths: Vec<String> = node
                .children
                .iter()
                .filter_map(|&c| tree.node_path(c))
                .collect();
            let field_paths: Vec<String> = (0..node.fields.len())
                .filter_map(|fi| tree.field_path(id, fi))
                .collect();
            if cli.json {
                return print_json(out, &json!({
                    "path": path,
                    "target": "node",
                    "node": node,
                    "children": child_paths,
                    "field_paths": field_paths,
                }));
            }
            writeln!(out, "path: {path}")?;
            writeln!(out, "kind: {:?}", node.kind)?;
            writeln!(out, "span: {}{}", span_str(&node.span), flags_str(&node.flags))?;
            writeln!(out, "children: {}", child_paths.len())?;
            for c in &child_paths {
                writeln!(out, "  {c}")?;
            }
            writeln!(out, "fields: {}", node.fields.len())?;
            for (fi, f) in node.fields.iter().enumerate() {
                let fp = tree.field_path(id, fi).unwrap_or_else(|| f.name.clone());
                writeln!(out, "  {fp} = {}  {}", show_value(&f.value), span_str(&f.span))?;
            }
            Ok(())
        }
    }
}

/// Whether two paths refer to the same file (same path, canonicalized path,
/// or — on unix — same device+inode, catching hard links).
fn same_file(a: &Path, b: &Path) -> CliResult<bool> {
    if a == b {
        return Ok(true);
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        if ca == cb {
            return Ok(true);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) {
            if ma.dev() == mb.dev() && ma.ino() == mb.ino() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) fn export(
    cli: &Cli,
    file: &Path,
    output: Option<&Path>,
    in_place: bool,
    out: &mut dyn Write,
) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let overrides = parse_recalc(&cli.recalc)?;
    let mode = ValidityMode::from(cli.mode);
    let (bytes, adapter) = match loaded.detection.chosen.as_deref() {
        Some(id) => {
            let p = parse(&loaded)?;
            let adapter = loaded
                .registry
                .get(id)
                .ok_or_else(|| format!("adapter {id} is not registered"))?;
            let mut editor = Editor::new(loaded.bytes.clone()).with_tree(p.outcome.tree);
            editor.set_mode(mode);
            // set_mode resets the PolicySet, so overrides are applied after.
            for (class, policy) in &overrides {
                editor.policies_mut().set(class.clone(), *policy);
            }
            (adapter.serialize(&editor)?, Some(id.to_string()))
        }
        None => {
            if !overrides.is_empty() {
                return Err("--recalc needs a format adapter to apply policies; \
                            force one with --format <id> or drop the overrides"
                    .into());
            }
            // Unknown format: pure materialization (raw editing stays available).
            (Document::new(loaded.bytes.clone()).materialize()?, None)
        }
    };
    let dest = write_protected(file, &bytes, output, in_place)?;
    if cli.json {
        return print_json(out, &json!({
            "output": dest.display().to_string(),
            "len": bytes.len(),
            "sha256": sha256_hex(&bytes),
            "adapter": adapter,
            "mode": mode,
            "in_place": in_place,
        }));
    }
    writeln!(
        out,
        "exported {} bytes to {} (sha256 {})",
        bytes.len(),
        dest.display(),
        sha256_hex(&bytes)
    )?;
    Ok(())
}

/// Write bytes to the destination under the input-overwrite guard (F038).
fn write_protected(
    file: &Path,
    bytes: &[u8],
    output: Option<&Path>,
    in_place: bool,
) -> CliResult<PathBuf> {
    let dest: PathBuf = if in_place {
        file.to_path_buf()
    } else {
        output.ok_or("specify -o <path> or --in-place")?.to_path_buf()
    };
    if !in_place && same_file(file, &dest)? {
        return Err("refusing to overwrite the input file; pass --in-place to do that explicitly".into());
    }
    fs::write(&dest, bytes).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(dest)
}

// ---- F039: raw binary commands + diff ------------------------------------

/// Decode `--hex` (whitespace tolerated) or read `--from-file` bytes.
fn data_bytes(data: &DataArgs) -> CliResult<Vec<u8>> {
    if let Some(h) = &data.hex {
        decode_hex(h)
    } else if let Some(p) = &data.from_file {
        let meta = fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        rasterweave_core::limits::Limits::default().check_file(meta.len())?;
        Ok(fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?)
    } else {
        Err("specify --hex or --from-file".into())
    }
}

fn range_arg(at: &str, len: &str) -> CliResult<Span> {
    Ok(Span::new(parse_int(at)?, parse_int(len)?))
}

fn byte_arg(s: &str, what: &str) -> CliResult<u8> {
    let v = parse_int(s)?;
    u8::try_from(v).map_err(|_| format!("{what} must be 0..=255, got {v}").into())
}

/// Apply one raw op and produce the final bytes + post-edit validation.
///
/// Byte edits stale the original tree (D015), so for recognized formats the
/// EDITED bytes are re-parsed and the requested policy fixups are applied to
/// that fresh structure via adapter.serialize — never to stale spans. The
/// final bytes are then re-parsed once more for the reported validation.
fn edited_document(
    cli: &Cli,
    file: &Path,
    op: &MutationOp,
) -> CliResult<(Loaded, OpOutcome, Vec<u8>, Option<ParseOutcome>)> {
    let loaded = load(cli, file)?;
    let overrides = parse_recalc(&cli.recalc)?;
    let mode = ValidityMode::from(cli.mode);
    let adapter_id = loaded.detection.chosen.clone();
    if adapter_id.is_none() && !overrides.is_empty() {
        return Err("--recalc needs a format adapter to apply policies; \
                    force one with --format <id> or drop the overrides"
            .into());
    }
    let mut editor = Editor::new(loaded.bytes.clone());
    let outcome = editor.apply(op)?;
    let edited = editor.materialize()?;
    let (bytes, validation) = finalize_edit(&loaded, adapter_id.as_deref(), edited, mode, &overrides)?;
    Ok((loaded, outcome, bytes, validation))
}

pub(crate) fn raw(cli: &Cli, cmd: &RawCmd, out: &mut dyn Write) -> CliResult<()> {
    let (file, op, dest): (&Path, MutationOp, Option<&DestArgs>) = match cmd {
        RawCmd::Replace { file, at, len, data, dest } => (
            file,
            MutationOp::RawReplace { range: range_arg(at, len)?, bytes: data_bytes(data)? },
            Some(dest),
        ),
        RawCmd::Insert { file, at, data, dest } => (
            file,
            MutationOp::RawInsert { at: parse_int(at)?, bytes: data_bytes(data)? },
            Some(dest),
        ),
        RawCmd::Delete { file, at, len, dest } => {
            (file, MutationOp::RawDelete { range: range_arg(at, len)? }, Some(dest))
        }
        RawCmd::Bits { file, at, mask, value, dest } => (
            file,
            MutationOp::Bits {
                at: parse_int(at)?,
                mask: byte_arg(mask, "mask")?,
                value: byte_arg(value, "value")?,
            },
            Some(dest),
        ),
        RawCmd::Move { file, at, len, to, dest } => (
            file,
            MutationOp::Relocate { range: range_arg(at, len)?, to: parse_int(to)? },
            Some(dest),
        ),
        RawCmd::Truncate { file, at, len, new_len, dest } => (
            file,
            MutationOp::Truncate { range: range_arg(at, len)?, new_len: parse_int(new_len)? },
            Some(dest),
        ),
        RawCmd::Extend { file, at, len, new_len, data, dest } => (
            file,
            MutationOp::Extend {
                range: range_arg(at, len)?,
                new_len: parse_int(new_len)?,
                pattern: data_bytes(data)?,
            },
            Some(dest),
        ),
        RawCmd::Extract { file, at, len, output } => {
            let (_loaded, outcome, _bytes, _validation) =
                edited_document(cli, file, &MutationOp::Extract { range: range_arg(at, len)? })?;
            let extracted = outcome.extracted.ok_or("extract produced no bytes")?;
            return match output {
                Some(dest) => {
                    let dest = write_protected(file, &extracted, Some(dest), false)?;
                    if cli.json {
                        print_json(out, &json!({
                            "output": dest.display().to_string(),
                            "len": extracted.len(),
                            "sha256": sha256_hex(&extracted),
                        }))
                    } else {
                        writeln!(out, "extracted {} bytes to {}", extracted.len(), dest.display())?;
                        Ok(())
                    }
                }
                None => {
                    if cli.json {
                        print_json(out, &json!({ "len": extracted.len(), "hex": hex_string(&extracted) }))
                    } else {
                        writeln!(out, "{}", hex_string(&extracted))?;
                        Ok(())
                    }
                }
            };
        }
    };
    let dest = dest.ok_or("missing destination arguments")?;
    let (loaded, outcome, bytes, validation) = edited_document(cli, file, &op)?;
    let dest_path = write_protected(file, &bytes, dest.output.as_deref(), dest.in_place)?;
    report_edit(cli, &loaded, &outcome, &bytes, validation.as_ref(), &dest_path, dest.in_place, out)
}

fn hex_capped(bytes: &[u8]) -> String {
    const CAP: usize = 32;
    let shown = hex_string(bytes.get(..CAP).unwrap_or(bytes));
    if bytes.len() > CAP {
        format!("{shown}… ({} bytes)", bytes.len())
    } else {
        shown
    }
}

pub(crate) fn diff(
    cli: &Cli,
    original: &Path,
    modified: &Path,
    out: &mut dyn Write,
) -> CliResult<()> {
    let a = load(cli, original)?;
    let b = load(cli, modified)?;
    let byte_diff = diff_bytes(&a.bytes, &b.bytes);
    // Structure diff only when both inputs parse with the SAME adapter;
    // anything else is reported explicitly, never guessed.
    let (structure, note) = match (a.detection.chosen.as_deref(), b.detection.chosen.as_deref()) {
        (Some(ia), Some(ib)) if ia == ib => {
            let pa = parse(&a)?;
            let pb = parse(&b)?;
            (Some(structure_diff(&pa.outcome.tree, &pb.outcome.tree)), None)
        }
        (Some(ia), Some(ib)) => {
            (None, Some(format!("structure diff skipped: adapters differ ({ia} vs {ib})")))
        }
        _ => (
            None,
            Some("structure diff skipped: format not recognized for one or both inputs".to_string()),
        ),
    };
    if cli.json {
        return print_json(out, &json!({
            "original": original.display().to_string(),
            "modified": modified.display().to_string(),
            "identical": byte_diff.is_empty(),
            "byte_diff": byte_diff,
            "structure_diff": structure,
            "note": note,
        }));
    }
    if byte_diff.is_empty() {
        writeln!(out, "files are byte-identical ({} bytes)", a.bytes.len())?;
    } else {
        writeln!(
            out,
            "byte diff: {} changed, {} inserted, {} deleted region(s)",
            byte_diff.count(DiffKind::Changed),
            byte_diff.count(DiffKind::Inserted),
            byte_diff.count(DiffKind::Deleted)
        )?;
        for r in &byte_diff.regions {
            writeln!(
                out,
                "  {:?}  orig {} → cur {}  before {}  after {}  ctx {}",
                r.kind,
                span_str(&r.original),
                span_str(&r.current),
                hex_capped(&r.before),
                hex_capped(&r.after),
                hex_string(&r.context)
            )?;
        }
    }
    match &structure {
        Some(s) if s.is_empty() => writeln!(out, "structure: no changes")?,
        Some(s) => {
            writeln!(
                out,
                "structure: +{}/-{} nodes, +{}/-{} fields, {} changed fields, {} moved nodes, {} kind/flag changes",
                s.added_nodes.len(),
                s.removed_nodes.len(),
                s.added_fields.len(),
                s.removed_fields.len(),
                s.changed_fields.len(),
                s.moved_nodes.len(),
                s.changed_nodes.len()
            )?;
            for p in &s.added_nodes {
                writeln!(out, "  + node {p}")?;
            }
            for p in &s.removed_nodes {
                writeln!(out, "  - node {p}")?;
            }
            for p in &s.added_fields {
                writeln!(out, "  + field {p}")?;
            }
            for p in &s.removed_fields {
                writeln!(out, "  - field {p}")?;
            }
            for fc in &s.changed_fields {
                writeln!(out, "  ~ {} : {} → {}", fc.path, show_value(&fc.before), show_value(&fc.after))?;
            }
            for m in &s.moved_nodes {
                writeln!(out, "  > {} : {} → {}", m.path, span_str(&m.before), span_str(&m.after))?;
            }
            for nc in &s.changed_nodes {
                writeln!(
                    out,
                    "  ~ node {} : {:?}{} → {:?}{}",
                    nc.path,
                    nc.before_kind,
                    flags_str(&nc.before_flags),
                    nc.after_kind,
                    flags_str(&nc.after_flags)
                )?;
            }
        }
        None => writeln!(out, "structure: {}", note.as_deref().unwrap_or("skipped"))?,
    }
    Ok(())
}

// ---- F040: structural editing (set / struct / validate) ------------------

/// Decode a hex string (whitespace tolerated) into bytes.
fn decode_hex(h: &str) -> CliResult<Vec<u8>> {
    let compact: String = h.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return Err("hex input is empty".into());
    }
    if compact.len() % 2 != 0 {
        return Err("hex input needs an even number of hex digits".into());
    }
    let mut out = Vec::with_capacity(compact.len() / 2);
    for pair in compact.as_bytes().chunks(2) {
        let s = std::str::from_utf8(pair)?;
        out.push(u8::from_str_radix(s, 16).map_err(|_| format!("invalid hex byte {s:?}"))?);
    }
    Ok(out)
}

fn looks_hex(s: &str) -> bool {
    let c: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    !c.is_empty() && c.len() % 2 == 0 && c.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Type a CLI value string by the field's CURRENT interpreted type; the
/// core encoder enforces widths, signed ranges, endianness and bit masks.
fn parse_set_value(field: &Field, raw: &str) -> CliResult<FieldValue> {
    match &field.value {
        FieldValue::U8(_)
        | FieldValue::U16(_)
        | FieldValue::U32(_)
        | FieldValue::U64(_)
        | FieldValue::Enum { .. }
        | FieldValue::Bits { .. } => Ok(FieldValue::U64(parse_int(raw)?)),
        FieldValue::I64(_) => {
            let v = match raw.trim().parse::<i64>() {
                Ok(v) => v,
                Err(_) => i64::try_from(parse_int(raw)?)
                    .map_err(|_| format!("value {raw:?} out of range for a signed field"))?,
            };
            Ok(FieldValue::I64(v))
        }
        FieldValue::F32(_) => Ok(FieldValue::F32(
            raw.trim().parse().map_err(|_| format!("invalid f32 value {raw:?}"))?,
        )),
        FieldValue::F64(_) => Ok(FieldValue::F64(
            raw.trim().parse().map_err(|_| format!("invalid f64 value {raw:?}"))?,
        )),
        FieldValue::Text(_) => Ok(FieldValue::Text(raw.to_string())),
        FieldValue::Bytes(_) => {
            if let Some(h) = raw.strip_prefix("hex:") {
                Ok(FieldValue::Bytes(decode_hex(h)?))
            } else if let Some(t) = raw.strip_prefix("text:") {
                Ok(FieldValue::Text(t.to_string()))
            } else if looks_hex(raw) {
                Ok(FieldValue::Bytes(decode_hex(raw)?))
            } else {
                // Adapters may accept text for byte fields (e.g. BMP bfType).
                Ok(FieldValue::Text(raw.to_string()))
            }
        }
        FieldValue::Array(_) => {
            Err("array fields are edited element-wise by adapters; `set` cannot write them".into())
        }
    }
}

fn usize_arg(s: &str) -> CliResult<usize> {
    let v = parse_int(s)?;
    usize::try_from(v).map_err(|_| format!("index {v} is too large").into())
}

/// Re-parse edited bytes, apply REQUESTED policy fixups to the fresh
/// structure, serialize, and re-parse the final bytes for validation.
fn finalize_edit(
    loaded: &Loaded,
    adapter_id: Option<&str>,
    edited: Vec<u8>,
    mode: ValidityMode,
    overrides: &[(String, RecalcPolicy)],
) -> CliResult<(Vec<u8>, Option<ParseOutcome>)> {
    match adapter_id {
        Some(id) => {
            let adapter = loaded
                .registry
                .get(id)
                .ok_or_else(|| format!("adapter {id} is not registered"))?;
            let reparsed = guarded_parse(adapter, &edited, &loaded.limits);
            let edited_arc: Arc<[u8]> = edited.into();
            let mut fixup = Editor::new(edited_arc).with_tree(reparsed.outcome.tree);
            fixup.set_mode(mode);
            for (class, policy) in overrides {
                fixup.policies_mut().set(class.clone(), *policy);
            }
            let final_bytes = adapter.serialize(&fixup)?;
            let validation = guarded_parse(adapter, &final_bytes, &loaded.limits).outcome;
            Ok((final_bytes, Some(validation)))
        }
        None => Ok((edited, None)),
    }
}

/// Structural ops need the INITIAL tree; format-aware handling goes through
/// adapter.apply first (Ok(None) = generic engine). Same finalize tail as
/// raw edits: re-parse → requested fixups → serialize → validation.
fn structural_edit(
    cli: &Cli,
    file: &Path,
    build_op: impl FnOnce(&StructureTree) -> CliResult<MutationOp>,
) -> CliResult<(Loaded, OpOutcome, Vec<u8>, Option<ParseOutcome>)> {
    let loaded = load(cli, file)?;
    let overrides = parse_recalc(&cli.recalc)?;
    let mode = ValidityMode::from(cli.mode);
    let p = parse(&loaded)?;
    let op = build_op(&p.outcome.tree)?;
    let adapter = loaded
        .registry
        .get(&p.adapter)
        .ok_or_else(|| format!("adapter {} is not registered", p.adapter))?;
    let mut editor = Editor::new(loaded.bytes.clone()).with_tree(p.outcome.tree);
    editor.set_mode(mode);
    for (class, policy) in &overrides {
        editor.policies_mut().set(class.clone(), *policy);
    }
    let outcome = match adapter.apply(&mut editor, &op)? {
        Some(o) => o,
        None => editor.apply(&op)?,
    };
    let edited = editor.materialize()?;
    let (bytes, validation) = finalize_edit(&loaded, Some(&p.adapter), edited, mode, &overrides)?;
    Ok((loaded, outcome, bytes, validation))
}

/// Shared edit report: op kind/seq, affected range, output identity, and the
/// post-edit validation (always shown, never silent).
fn report_edit(
    cli: &Cli,
    loaded: &Loaded,
    outcome: &OpOutcome,
    bytes: &[u8],
    validation: Option<&ParseOutcome>,
    dest: &Path,
    in_place: bool,
    out: &mut dyn Write,
) -> CliResult<()> {
    if cli.json {
        return print_json(out, &json!({
            "output": dest.display().to_string(),
            "kind": outcome.kind,
            "seq": outcome.seq,
            "affected": outcome.range,
            "len": bytes.len(),
            "sha256": sha256_hex(bytes),
            "adapter": loaded.detection.chosen,
            "mode": ValidityMode::from(cli.mode),
            "in_place": in_place,
            "validation": validation.map(|v| json!({"status": v.status(), "issues": v.issues})),
        }));
    }
    writeln!(
        out,
        "applied {:?} (seq {}) → {} bytes to {}",
        outcome.kind,
        outcome.seq,
        bytes.len(),
        dest.display()
    )?;
    match validation {
        Some(v) => {
            writeln!(out, "validation: {:?}", v.status())?;
            for i in &v.issues {
                writeln!(out, "  {}", issue_line(i))?;
            }
        }
        None => writeln!(out, "validation: skipped (no format adapter)")?,
    }
    Ok(())
}

pub(crate) fn set(
    cli: &Cli,
    file: &Path,
    path: &str,
    value: &str,
    dest: &DestArgs,
    out: &mut dyn Write,
) -> CliResult<()> {
    let target = path.to_string();
    let raw_value = value.to_string();
    let (loaded, outcome, bytes, validation) = structural_edit(cli, file, |tree| {
        let field = match tree.resolve_path(&target) {
            Some(PathTarget::Field(nid, fi)) => tree
                .node(nid)
                .and_then(|n| n.fields.get(fi))
                .ok_or("field vanished")?,
            Some(PathTarget::Node(_)) => {
                return Err(format!("{target:?} is a node; `set` needs a field path").into());
            }
            None => return Err(format!("path {target:?} not found (see `tree`)").into()),
        };
        let v = parse_set_value(field, &raw_value)?;
        Ok(MutationOp::SetField { target: target.clone(), value: v })
    })?;
    let dest_path = write_protected(file, &bytes, dest.output.as_deref(), dest.in_place)?;
    report_edit(cli, &loaded, &outcome, &bytes, validation.as_ref(), &dest_path, dest.in_place, out)
}

pub(crate) fn struct_cmd(cli: &Cli, cmd: &StructCmd, out: &mut dyn Write) -> CliResult<()> {
    let (file, op, dest): (&Path, MutationOp, &DestArgs) = match cmd {
        StructCmd::Insert { file, parent, index, label, data, dest } => (
            file,
            MutationOp::InsertNode {
                parent: parent.clone(),
                index: usize_arg(index)?,
                label: label.clone(),
                bytes: data_bytes(data)?,
            },
            dest,
        ),
        StructCmd::Delete { file, path, dest } => {
            (file, MutationOp::DeleteNode { target: path.clone() }, dest)
        }
        StructCmd::Dup { file, path, dest } => {
            (file, MutationOp::DuplicateNode { target: path.clone() }, dest)
        }
        StructCmd::Reorder { file, path, to, dest } => (
            file,
            MutationOp::ReorderNode { target: path.clone(), to: usize_arg(to)? },
            dest,
        ),
    };
    let (loaded, outcome, bytes, validation) = structural_edit(cli, file, |_| Ok(op))?;
    let dest_path = write_protected(file, &bytes, dest.output.as_deref(), dest.in_place)?;
    report_edit(cli, &loaded, &outcome, &bytes, validation.as_ref(), &dest_path, dest.in_place, out)
}

pub(crate) fn validate(cli: &Cli, file: &Path, out: &mut dyn Write) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let p = parse(&loaded)?;
    if cli.json {
        return print_json(out, &json!({
            "file": file.display().to_string(),
            "adapter": p.adapter,
            "status": p.outcome.status(),
            "issues": p.outcome.issues,
            "panicked": p.panicked,
            "mode": ValidityMode::from(cli.mode),
        }));
    }
    writeln!(out, "validation: {:?} ({} issues)", p.outcome.status(), p.outcome.issues.len())?;
    for i in &p.outcome.issues {
        writeln!(out, "  {}", issue_line(i))?;
    }
    Ok(())
}

// ---- F041: seeded mutation, session tools, preview ------------------------

/// Read a file under the resource limits WITHOUT format detection (session
/// replay/export work on any bytes, recognized or not).
fn read_limited(path: &Path) -> CliResult<Arc<[u8]>> {
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Limits::default().check_file(meta.len())?;
    Ok(fs::read(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into())
}

/// Parse a strategy name (the serde snake_case spelling).
fn strategy_arg(s: &str) -> CliResult<VariationStrategy> {
    Ok(match s {
        "field_jitter" => VariationStrategy::FieldJitter,
        "enum_sweep" => VariationStrategy::EnumSweep,
        "structure_shuffle" => VariationStrategy::StructureShuffle,
        "structure_duplicate" => VariationStrategy::StructureDuplicate,
        "structure_drop" => VariationStrategy::StructureDrop,
        "bit_flips" => VariationStrategy::BitFlips,
        "payload_corruption" => VariationStrategy::PayloadCorruption,
        _ => {
            return Err(format!(
                "unknown strategy {s:?}; expected field_jitter, enum_sweep, structure_shuffle, \
                 structure_duplicate, structure_drop, bit_flips or payload_corruption"
            )
            .into())
        }
    })
}

fn variation_config(seed: &str, ops: &str, strategies: &[String]) -> CliResult<VariationConfig> {
    let seed = parse_int(seed)?;
    let ops = usize_arg(ops)?;
    if ops == 0 {
        return Err("--ops must be at least 1".into());
    }
    let strategies = if strategies.is_empty() {
        VariationConfig::new(seed, ops).strategies
    } else {
        strategies
            .iter()
            .map(|s| strategy_arg(s).map(|strategy| StrategyWeight { strategy, weight: 1 }))
            .collect::<CliResult<Vec<_>>>()?
    };
    Ok(VariationConfig { seed, ops, strategies })
}

/// Everything the mutate / session-save reports need.
struct MutationRun {
    adapter: String,
    config: VariationConfig,
    steps: Vec<VariationStep>,
    /// Captured from the edit-log state: export-time policy fixups are NOT
    /// log ops, so `session.modified` is the pre-fixup materialization.
    session: SessionFile,
    bytes: Vec<u8>,
    validation: Option<ParseOutcome>,
}

/// Generate + apply a seeded variation, capture the session, then run the
/// shared finalize tail (re-parse → requested fixups → serialize → validate).
fn run_mutation(
    cli: &Cli,
    file: &Path,
    seed: &str,
    ops: &str,
    strategies: &[String],
) -> CliResult<MutationRun> {
    let config = variation_config(seed, ops, strategies)?;
    let loaded = load(cli, file)?;
    let overrides = parse_recalc(&cli.recalc)?;
    let mode = ValidityMode::from(cli.mode);
    let p = parse(&loaded)?;
    let mut editor = Editor::new(loaded.bytes.clone()).with_tree(p.outcome.tree);
    // apply_variation tags each step with its own mode and restores this one.
    editor.set_mode(mode);
    let steps = apply_variation(&mut editor, &config)?;
    let edited = editor.materialize()?;
    let adapter = loaded
        .registry
        .get(&p.adapter)
        .ok_or_else(|| format!("adapter {} is not registered", p.adapter))?;
    let edited_parse = guarded_parse(adapter, &edited, &loaded.limits);
    let report = ValidationReport { issues: edited_parse.outcome.issues.clone() };
    let session = SessionFile::capture(&editor, Some(p.adapter.clone()), Some(config.seed), &report)?;
    let (bytes, validation) = finalize_edit(&loaded, Some(&p.adapter), edited, mode, &overrides)?;
    Ok(MutationRun { adapter: p.adapter, config, steps, session, bytes, validation })
}

pub(crate) fn mutate(
    cli: &Cli,
    file: &Path,
    seed: &str,
    ops: &str,
    strategies: &[String],
    session_path: Option<&Path>,
    dest: &DestArgs,
    out: &mut dyn Write,
) -> CliResult<()> {
    if let Some(sp) = session_path {
        let image_dest: &Path = if dest.in_place {
            file
        } else {
            dest.output.as_deref().ok_or("specify -o <path> or --in-place")?
        };
        if same_file(sp, image_dest)? {
            return Err("session path must differ from the output image path".into());
        }
    }
    let run = run_mutation(cli, file, seed, ops, strategies)?;
    let dest_path = write_protected(file, &run.bytes, dest.output.as_deref(), dest.in_place)?;
    if let Some(sp) = session_path {
        let json = run.session.to_json()?;
        write_protected(file, json.as_bytes(), Some(sp), false)?;
    }
    if cli.json {
        return print_json(out, &json!({
            "output": dest_path.display().to_string(),
            "seed": run.config.seed,
            "requested_ops": run.config.ops,
            "applied_ops": run.steps.len(),
            "steps": run.steps,
            "session": session_path.map(|p| p.display().to_string()),
            "len": run.bytes.len(),
            "sha256": sha256_hex(&run.bytes),
            "adapter": run.adapter,
            "mode": ValidityMode::from(cli.mode),
            "in_place": dest.in_place,
            "validation": run.validation.as_ref().map(|v| json!({"status": v.status(), "issues": v.issues})),
        }));
    }
    writeln!(
        out,
        "mutated with seed {}: {}/{} ops applied → {} bytes to {}",
        run.config.seed,
        run.steps.len(),
        run.config.ops,
        run.bytes.len(),
        dest_path.display()
    )?;
    for s in &run.steps {
        writeln!(out, "  [{:?}] {}", s.strategy, s.note)?;
    }
    if let Some(sp) = session_path {
        writeln!(out, "session: {} (edit-log state; export fixups are not log ops)", sp.display())?;
    }
    match &run.validation {
        Some(v) => {
            writeln!(out, "validation: {:?}", v.status())?;
            for i in &v.issues {
                writeln!(out, "  {}", issue_line(i))?;
            }
        }
        None => writeln!(out, "validation: skipped (no format adapter)")?,
    }
    Ok(())
}

fn load_session(path: &Path) -> CliResult<SessionFile> {
    SessionFile::load(path).map_err(|e| format!("{}: {e}", path.display()).into())
}

fn report_replay(
    cli: &Cli,
    path: &Path,
    s: &SessionFile,
    r: &rasterweave_core::session::ReplayOutcome,
    out: &mut dyn Write,
) -> CliResult<()> {
    if cli.json {
        return print_json(out, &json!({
            "session": path.display().to_string(),
            "hash_match": r.hash_match,
            "forced": r.forced,
            "modified_sha256": r.modified_sha256,
            "recorded_sha256": s.modified.sha256,
            "warnings": r.warnings,
        }));
    }
    writeln!(out, "replay: {} ({} ops)", path.display(), s.ops.len())?;
    writeln!(out, "modified sha256 {} — hash match: {}", r.modified_sha256, r.hash_match)?;
    for w in &r.warnings {
        writeln!(out, "warning: {w}")?;
    }
    Ok(())
}

pub(crate) fn session_cmd(cli: &Cli, cmd: &SessionCmd, out: &mut dyn Write) -> CliResult<()> {
    match cmd {
        SessionCmd::Save { file, seed, ops, strategies, output } => {
            let run = run_mutation(cli, file, seed, ops, strategies)?;
            let json = run.session.to_json()?;
            let dest = write_protected(file, json.as_bytes(), Some(output.as_path()), false)?;
            if cli.json {
                return print_json(out, &json!({
                    "session": dest.display().to_string(),
                    "seed": run.config.seed,
                    "ops": run.session.ops.len(),
                    "original": run.session.original,
                    "modified": run.session.modified,
                    "validation": {
                        "status": run.session.validation.status,
                        "issues": run.session.validation.issues,
                    },
                }));
            }
            writeln!(out, "session saved: {} ({} ops, seed {})", dest.display(), run.session.ops.len(), run.config.seed)?;
            writeln!(out, "original {} ({} bytes)", run.session.original.sha256, run.session.original.len)?;
            writeln!(out, "modified {} ({} bytes)", run.session.modified.sha256, run.session.modified.len)?;
            writeln!(out, "validation: {:?}", run.session.validation.status)?;
            Ok(())
        }
        SessionCmd::Replay { original, session, force } => {
            let s = load_session(session)?;
            let r = replay_session(&s, read_limited(original)?, *force)?;
            report_replay(cli, session, &s, &r, out)
        }
        SessionCmd::Export { session, original, force, output } => {
            let s = load_session(session)?;
            let r = replay_session(&s, read_limited(original)?, *force)?;
            let modified = r.doc.materialize()?;
            let dest = write_protected(original, &modified, Some(output.as_path()), false)?;
            if cli.json {
                return print_json(out, &json!({
                    "output": dest.display().to_string(),
                    "len": modified.len(),
                    "sha256": r.modified_sha256,
                    "hash_match": r.hash_match,
                    "forced": r.forced,
                    "warnings": r.warnings,
                }));
            }
            writeln!(out, "exported {} bytes to {} (hash match: {})", modified.len(), dest.display(), r.hash_match)?;
            for w in &r.warnings {
                writeln!(out, "warning: {w}")?;
            }
            Ok(())
        }
        SessionCmd::Import { session } => {
            let s = load_session(session)?;
            if cli.json {
                return print_json(out, &serde_json::to_value(&s)?);
            }
            writeln!(out, "session: {} (schema v{}, {} v{})", session.display(), s.schema_version, s.app.name, s.app.version)?;
            writeln!(out, "original {} ({} bytes)", s.original.sha256, s.original.len)?;
            writeln!(out, "modified {} ({} bytes)", s.modified.sha256, s.modified.len)?;
            if let Some(seed) = s.seed {
                writeln!(out, "seed: {seed}")?;
            }
            writeln!(out, "{} ops:", s.ops.len())?;
            for (i, op) in s.ops.iter().enumerate() {
                writeln!(out, "  {i}: {:?} {}", op.kind, op.target.as_deref().unwrap_or("(bytes)"))?;
            }
            writeln!(out, "validation: {:?}", s.validation.status)?;
            for i in &s.validation.issues {
                writeln!(out, "  {}", issue_line(i))?;
            }
            Ok(())
        }
        SessionCmd::Compare { a, b, original, original_a, original_b, force } => {
            let sa = load_session(a)?;
            let sb = load_session(b)?;
            let mut oa = original_a.clone().or_else(|| original.clone());
            let mut ob = original_b.clone().or_else(|| original.clone());
            // One shared original serves both when the recorded hashes match.
            if sa.original.sha256 == sb.original.sha256 {
                if oa.is_none() {
                    oa = ob.clone();
                }
                if ob.is_none() {
                    ob = oa.clone();
                }
            }
            let ma = match &oa {
                Some(p) => Some(replay_session(&sa, read_limited(p)?, *force)?.doc.materialize()?),
                None => None,
            };
            let mb = match &ob {
                Some(p) => Some(replay_session(&sb, read_limited(p)?, *force)?.doc.materialize()?),
                None => None,
            };
            match (ma, mb) {
                (Some(x), Some(y)) => {
                    let cmp = compare_sessions(&sa, &sb, &x, &y);
                    if cli.json {
                        return print_json(out, &serde_json::to_value(&cmp)?);
                    }
                    writeln!(out, "same original: {}  same modified: {}  ops equal: {}", cmp.same_original, cmp.same_modified, cmp.ops_equal)?;
                    writeln!(out, "common prefix: {} of {} / {} ops", cmp.common_prefix_ops, cmp.a_ops, cmp.b_ops)?;
                    if let Some(i) = cmp.first_divergence {
                        writeln!(out, "first divergence at op {i}")?;
                    }
                    if cmp.byte_diff.is_empty() {
                        writeln!(out, "modified outputs are byte-identical")?;
                    } else {
                        writeln!(
                            out,
                            "byte diff: {} changed, {} inserted, {} deleted region(s)",
                            cmp.byte_diff.count(DiffKind::Changed),
                            cmp.byte_diff.count(DiffKind::Inserted),
                            cmp.byte_diff.count(DiffKind::Deleted)
                        )?;
                    }
                    Ok(())
                }
                _ => {
                    let common = sa.ops.iter().zip(sb.ops.iter()).take_while(|(x, y)| x == y).count();
                    let ops_equal = common == sa.ops.len() && common == sb.ops.len();
                    let note = "byte diff skipped: no original for one or both sessions \
                                (use --original / --original-a / --original-b)";
                    if cli.json {
                        return print_json(out, &json!({
                            "same_original": sa.original.sha256 == sb.original.sha256,
                            "same_modified": sa.modified.sha256 == sb.modified.sha256,
                            "ops_equal": ops_equal,
                            "common_prefix_ops": common,
                            "a_ops": sa.ops.len(),
                            "b_ops": sb.ops.len(),
                            "first_divergence": if ops_equal { None } else { Some(common) },
                            "byte_diff": null,
                            "note": note,
                        }));
                    }
                    writeln!(out, "same original: {}  same modified: {}  ops equal: {}",
                        sa.original.sha256 == sb.original.sha256,
                        sa.modified.sha256 == sb.modified.sha256,
                        ops_equal)?;
                    writeln!(out, "common prefix: {} of {} / {} ops", common, sa.ops.len(), sb.ops.len())?;
                    if !ops_equal {
                        writeln!(out, "first divergence at op {common}")?;
                    }
                    writeln!(out, "{note}")?;
                    Ok(())
                }
            }
        }
    }
}

pub(crate) fn preview(cli: &Cli, file: &Path, dest: &DestArgs, out: &mut dyn Write) -> CliResult<()> {
    let loaded = load(cli, file)?;
    let Some(id) = loaded.detection.chosen.as_deref() else {
        return Err("no adapter recognized the input; force one with --format <id> (see `sniff`); \
                    preview needs a format"
            .into());
    };
    let adapter = loaded
        .registry
        .get(id)
        .ok_or_else(|| format!("adapter {id} is not registered"))?;
    let editor = Editor::new(loaded.bytes.clone());
    let outcome = guarded_preview(adapter, editor.document(), &PreviewLimits::default());
    let Some(image) = &outcome.image else {
        let msg = outcome.issues.iter().map(issue_line).collect::<Vec<_>>().join("; ");
        return Err(format!("preview failed: {msg}").into());
    };
    let png = encode_png(image.width, image.height, &image.rgba)?;
    let dest_path = write_protected(file, &png, dest.output.as_deref(), dest.in_place)?;
    if cli.json {
        return print_json(out, &json!({
            "output": dest_path.display().to_string(),
            "adapter": id,
            "width": image.width,
            "height": image.height,
            "partial": outcome.partial,
            "issues": outcome.issues,
            "len": png.len(),
            "sha256": sha256_hex(&png),
        }));
    }
    writeln!(
        out,
        "preview {}x{}{} → {} ({} bytes)",
        image.width,
        image.height,
        if outcome.partial { " (partial)" } else { "" },
        dest_path.display(),
        png.len()
    )?;
    for i in &outcome.issues {
        writeln!(out, "  {}", issue_line(i))?;
    }
    Ok(())
}
