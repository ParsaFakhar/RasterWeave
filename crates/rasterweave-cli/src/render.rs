//! Text rendering helpers shared by the commands (hex, values, issues,
//! detection, tree). JSON output serializes the core types directly.

use std::fmt::Write as _;
use std::io::Write;

use rasterweave_core::adapter::Detection;
use rasterweave_core::tree::{FieldValue, NodeFlags, Span, StructureTree};
use rasterweave_core::validation::{Issue, Severity};

use crate::CliResult;

/// Lowercase contiguous hex encoding.
pub(crate) fn hex_string(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Compact human-readable field value (long bytes/arrays are capped with an
/// explicit total — never silently truncated).
pub(crate) fn show_value(v: &FieldValue) -> String {
    match v {
        FieldValue::U8(x) => x.to_string(),
        FieldValue::U16(x) => x.to_string(),
        FieldValue::U32(x) => x.to_string(),
        FieldValue::U64(x) => x.to_string(),
        FieldValue::I64(x) => x.to_string(),
        FieldValue::F32(x) => x.to_string(),
        FieldValue::F64(x) => x.to_string(),
        FieldValue::Bytes(b) => {
            const CAP: usize = 32;
            let shown = hex_string(b.get(..CAP).unwrap_or(b));
            if b.len() > CAP {
                format!("{shown}… ({} bytes)", b.len())
            } else {
                shown
            }
        }
        FieldValue::Text(t) => format!("{t:?}"),
        FieldValue::Enum { raw, name } => match name {
            Some(n) => format!("{n} ({raw})"),
            None => format!("enum({raw})"),
        },
        FieldValue::Bits { raw, width } => {
            format!("{raw:0w$b} ({width} bits)", w = usize::from(*width))
        }
        FieldValue::Array(items) => {
            const CAP: usize = 8;
            let parts: Vec<String> = items.iter().take(CAP).map(show_value).collect();
            if items.len() > CAP {
                format!("[{}, … {} items]", parts.join(", "), items.len())
            } else {
                format!("[{}]", parts.join(", "))
            }
        }
    }
}

/// `@start+len` source-span notation (original coordinates).
pub(crate) fn span_str(span: &Span) -> String {
    format!("@{}+{}", span.start, span.len)
}

/// Preservation flags, empty when none are set.
pub(crate) fn flags_str(flags: &NodeFlags) -> String {
    let mut v = Vec::new();
    if flags.unknown {
        v.push("unknown");
    }
    if flags.malformed {
        v.push("malformed");
    }
    if flags.trailing {
        v.push("trailing");
    }
    if flags.reserved {
        v.push("reserved");
    }
    if v.is_empty() {
        String::new()
    } else {
        format!(" [{}]", v.join(","))
    }
}

/// One validation issue as `[severity] code anchor: message`.
pub(crate) fn issue_line(i: &Issue) -> String {
    let sev = match i.severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Error => "error",
    };
    let anchor = match (&i.target, &i.span) {
        (Some(t), Some(s)) => format!(" {t} {}", span_str(s)),
        (Some(t), None) => format!(" {t}"),
        (None, Some(s)) => format!(" {}", span_str(s)),
        (None, None) => String::new(),
    };
    format!("[{sev}] {}{anchor}: {}", i.code, i.message)
}

/// Detection verdict: chosen format, the full confidence ladder, conflicts
/// and explicit findings (forced overrides, unknown input).
pub(crate) fn detection_lines(det: &Detection, out: &mut dyn Write) -> CliResult<()> {
    match &det.chosen {
        Some(id) => {
            let conf = det
                .matches
                .iter()
                .find(|m| &m.adapter == id)
                .map(|m| format!("{:?}", m.confidence))
                .unwrap_or_else(|| "forced".to_string());
            let forced = if det.forced { " [forced]" } else { "" };
            writeln!(out, "format: {id} ({conf}){forced}")?;
        }
        None => writeln!(out, "format: unknown (no adapter matched)")?,
    }
    if !det.matches.is_empty() {
        writeln!(out, "matches:")?;
        for m in &det.matches {
            writeln!(out, "  {}  {:?}  {}", m.adapter, m.confidence, m.notes.join("; "))?;
        }
    }
    if !det.conflicts.is_empty() {
        writeln!(out, "conflicts: {}", det.conflicts.join(", "))?;
    }
    for i in &det.issues {
        writeln!(out, "  {}", issue_line(i))?;
    }
    Ok(())
}

/// Preorder tree dump: one line per node (stable path, kind, span, flags),
/// then its interpreted fields.
pub(crate) fn tree_lines(tree: &StructureTree, out: &mut dyn Write) -> CliResult<()> {
    for id in tree.walk() {
        let Some(n) = tree.node(id) else { continue };
        let path = tree.node_path(id).unwrap_or_else(|| format!("#{id}"));
        let indent = "  ".repeat(n.depth as usize);
        writeln!(out, "{indent}{path}  {:?}  {}{}", n.kind, span_str(&n.span), flags_str(&n.flags))?;
        for f in &n.fields {
            writeln!(out, "{indent}  {} = {}  {}", f.name, show_value(&f.value), span_str(&f.span))?;
        }
    }
    Ok(())
}

/// Classic hex dump: 8-digit offset, 16 bytes per row (gap after 8), ASCII.
pub(crate) fn hexdump(bytes: &[u8], base: u64, out: &mut dyn Write) -> CliResult<()> {
    for (row, chunk) in bytes.chunks(16).enumerate() {
        let off = base + (row as u64) * 16;
        let mut hex = String::with_capacity(49);
        for (i, b) in chunk.iter().enumerate() {
            if i == 8 {
                hex.push(' ');
            }
            let _ = write!(hex, "{b:02x} ");
        }
        let ascii: String = chunk
            .iter()
            .map(|&b| if (0x20..=0x7e).contains(&b) { char::from(b) } else { '.' })
            .collect();
        writeln!(out, "{off:08x}  {hex:<49} |{ascii}|")?;
    }
    Ok(())
}
