//! Validation framework and validity modes (F004; TASK 3.5; ARCHITECTURE §6;
//! inventory C16/C18/C37/C38/C39).
//!
//! Validation status is *always* reported after parse/edit/export — never
//! silent normalization, repair, or reversal of user modifications. Whether a
//! dependent value (checksum, length, offset, count) is recalculated,
//! preserved, or set explicitly is decided by [`PolicySet`], keyed by
//! format-specific dependent classes (e.g. `png.chunk_crc`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::tree::Span;

/// Issue severity. `Error` = format requirements violated; `Warning` =
/// suspicious but tolerated; `Info` = neutral observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// One validation finding, optionally anchored to a source span / node path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    /// Stable machine-readable code, e.g. `declared_vs_actual`, `png.crc`.
    pub code: String,
    /// Source span in original coordinates, when known.
    pub span: Option<Span>,
    /// Stable node/field path, when known.
    pub target: Option<String>,
    pub message: String,
}

impl Issue {
    pub fn new(severity: Severity, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { severity, code: code.into(), span: None, target: None, message: message.into() }
    }

    pub fn at_span(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }

    pub fn at_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    pub fn with_severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }
}

/// Aggregate validation status derived from issues (TASK 3.5: always shown).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValidationStatus {
    /// No errors or warnings (info-only or empty).
    Valid,
    /// Warnings present, no errors.
    Warnings,
    /// At least one error.
    Errors,
}

/// The result of validating a parse, edit, or export.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub issues: Vec<Issue>,
}

impl ValidationReport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, issue: Issue) {
        self.issues.push(issue);
    }

    pub fn extend(&mut self, other: ValidationReport) {
        self.issues.extend(other.issues);
    }

    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }

    pub fn status(&self) -> ValidationStatus {
        let mut status = ValidationStatus::Valid;
        for issue in &self.issues {
            match issue.severity {
                Severity::Error => return ValidationStatus::Errors,
                Severity::Warning => status = ValidationStatus::Warnings,
                Severity::Info => {}
            }
        }
        status
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.issues.iter().filter(|i| i.severity == severity).count()
    }
}

/// The four validity/consistency modes (TASK 3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ValidityMode {
    /// Keep the file format-correct: dependent values are recalculated.
    Preserve,
    /// Keep the general structure but allow controlled inconsistencies:
    /// dependent values are left untouched unless explicitly requested.
    Structural,
    /// Arbitrary raw bytes: nothing is recalculated or repaired.
    #[default]
    Raw,
    /// Mixed structural/metadata/compressed/pixel edits: per-class policies.
    Combined,
}

/// What to do with one class of dependent values after an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecalcPolicy {
    /// Recompute from current content (checksums, lengths, offsets…).
    Recalculate,
    /// Leave the stored value exactly as the user/file left it.
    Preserve,
    /// Write this explicit value instead (controlled inconsistency).
    Explicit(u64),
}

/// A dependent-value class, e.g. `png.chunk_crc`, `riff.size`,
/// `tiff.strip_offsets`. Formats define their own class names.
pub type DepClass = String;

/// Per-class recalculation policies with a mode-derived default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySet {
    pub mode: ValidityMode,
    pub default: RecalcPolicy,
    pub overrides: BTreeMap<DepClass, RecalcPolicy>,
}

impl PolicySet {
    /// Mode defaults: Preserve recalculates everything; Structural/Raw never
    /// touch dependent values; Combined starts from Preserve and expects
    /// explicit per-class overrides.
    pub fn for_mode(mode: ValidityMode) -> Self {
        let default = match mode {
            ValidityMode::Preserve | ValidityMode::Combined => RecalcPolicy::Recalculate,
            ValidityMode::Structural | ValidityMode::Raw => RecalcPolicy::Preserve,
        };
        Self { mode, default, overrides: BTreeMap::new() }
    }

    pub fn set(&mut self, class: impl Into<DepClass>, policy: RecalcPolicy) {
        self.overrides.insert(class.into(), policy);
    }

    pub fn get(&self, class: &str) -> RecalcPolicy {
        self.overrides.get(class).copied().unwrap_or(self.default)
    }
}

/// Generic declared-vs-actual audit (inventory C16/C18): lengths, counts,
/// sizes. Returns an `Error` issue on mismatch; the caller may downgrade the
/// severity when the inconsistency is deliberate (Structural mode).
pub fn audit_u64(
    code: impl Into<String>,
    name: &str,
    declared: u64,
    actual: u64,
    span: Span,
) -> Option<Issue> {
    if declared == actual {
        return None;
    }
    Some(
        Issue::new(
            Severity::Error,
            code,
            format!("{name}: declared {declared} but actual {actual}"),
        )
        .at_span(span),
    )
}

/// Audit that a declared range fits inside the file, with checked arithmetic.
/// Overflow is reported as an error, never clamped (TASK 3.12).
pub fn audit_bounds(name: &str, start: u64, len: u64, file_len: u64, span: Span) -> Option<Issue> {
    match start.checked_add(len) {
        None => Some(
            Issue::new(
                Severity::Error,
                "range_overflow",
                format!("{name}: start {start} + len {len} overflows u64"),
            )
            .at_span(span),
        ),
        Some(end) if end > file_len => Some(
            Issue::new(
                Severity::Error,
                "range_out_of_bounds",
                format!("{name}: range {start}..{end} exceeds file length {file_len}"),
            )
            .at_span(span),
        ),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_aggregation() {
        let mut r = ValidationReport::new();
        assert_eq!(r.status(), ValidationStatus::Valid);
        r.push(Issue::new(Severity::Info, "x", "note"));
        assert_eq!(r.status(), ValidationStatus::Valid);
        r.push(Issue::new(Severity::Warning, "y", "suspect"));
        assert_eq!(r.status(), ValidationStatus::Warnings);
        r.push(Issue::new(Severity::Error, "z", "broken"));
        assert_eq!(r.status(), ValidationStatus::Errors);
        assert_eq!(r.count(Severity::Warning), 1);
        assert_eq!(r.count(Severity::Error), 1);
        let mut r2 = ValidationReport::new();
        r2.push(Issue::new(Severity::Info, "a", "other"));
        r.extend(r2);
        assert_eq!(r.issues.len(), 4);
    }

    #[test]
    fn issue_anchors() {
        let i = Issue::new(Severity::Warning, "png.crc", "mismatch")
            .at_span(Span::new(10, 4))
            .at_target("png/IHDR[0]")
            .with_severity(Severity::Error);
        assert_eq!(i.severity, Severity::Error);
        assert_eq!(i.span, Some(Span::new(10, 4)));
        assert_eq!(i.target.as_deref(), Some("png/IHDR[0]"));
    }

    #[test]
    fn mode_default_policies() {
        let p = PolicySet::for_mode(ValidityMode::Preserve);
        assert_eq!(p.get("png.chunk_crc"), RecalcPolicy::Recalculate);
        let s = PolicySet::for_mode(ValidityMode::Structural);
        assert_eq!(s.get("png.chunk_crc"), RecalcPolicy::Preserve);
        let r = PolicySet::for_mode(ValidityMode::Raw);
        assert_eq!(r.get("anything"), RecalcPolicy::Preserve);
        let mut c = PolicySet::for_mode(ValidityMode::Combined);
        c.set("png.chunk_crc", RecalcPolicy::Explicit(0xDEAD_BEEF));
        c.set("png.chunk_length", RecalcPolicy::Preserve);
        assert_eq!(c.get("png.chunk_crc"), RecalcPolicy::Explicit(0xDEAD_BEEF));
        assert_eq!(c.get("png.chunk_length"), RecalcPolicy::Preserve);
        assert_eq!(c.get("png.other"), RecalcPolicy::Recalculate);
        assert_eq!(ValidityMode::default(), ValidityMode::Raw);
    }

    #[test]
    fn audits() {
        let span = Span::new(4, 4);
        assert!(audit_u64("len", "chunk length", 13, 13, span).is_none());
        let issue = audit_u64("len", "chunk length", 13, 14, span).expect("mismatch");
        assert_eq!(issue.severity, Severity::Error);
        assert_eq!(issue.span, Some(span));
        assert!(issue.message.contains("declared 13"));
        assert!(audit_bounds("data", 10, 5, 20, span).is_none());
        let oob = audit_bounds("data", 10, 11, 20, span).expect("oob");
        assert_eq!(oob.code, "range_out_of_bounds");
        let ovf = audit_bounds("data", u64::MAX - 1, 2, 20, span).expect("overflow");
        assert_eq!(ovf.code, "range_overflow");
    }
}
