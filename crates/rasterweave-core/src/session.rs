//! Session schema v1: save/load, content hashes (F008; TASK 3.8;
//! ARCHITECTURE §5; D007; inventory C19/C40/C41). Replay/compare: F009.
//!
//! Sessions are human-readable JSON carrying `schema_version`, SHA-256
//! identities of the original and modified bytes, the adapter id, the seed
//! (when variations were generated), the ordered applied op list with exact
//! before/after bytes, and a validation summary. Because ops record bytes
//! (not format logic), replay is deterministic and adapter-independent.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::document::DocError;
use crate::log::{LogError, RecordedOp};
use crate::ops::Editor;
use crate::validation::{Issue, ValidationReport, ValidationStatus};

/// The only schema version this build reads/writes.
pub const SESSION_SCHEMA_VERSION: u32 = 1;

/// Errors from session handling.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("session JSON invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported session schema version {found} (supported: {SESSION_SCHEMA_VERSION})")]
    UnsupportedSchema { found: u32 },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Doc(#[from] DocError),
    #[error(transparent)]
    Log(#[from] LogError),
    #[error("original hash mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error(transparent)]
    Mutation(#[from] crate::ops::MutationError),
}

/// Application identity stamped into sessions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
}

impl Default for AppInfo {
    fn default() -> Self {
        Self { name: "rasterweave".into(), version: env!("CARGO_PKG_VERSION").into() }
    }
}

/// Content identity: SHA-256 hex + byte length (+ adapter for the original).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentId {
    pub sha256: String,
    pub len: u64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub adapter: Option<String>,
}

/// Validation summary stored with the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationSummary {
    pub status: ValidationStatus,
    pub issues: Vec<Issue>,
}

impl From<&ValidationReport> for ValidationSummary {
    fn from(report: &ValidationReport) -> Self {
        Self { status: report.status(), issues: report.issues.clone() }
    }
}

/// A complete mutation session (schema v1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionFile {
    pub schema_version: u32,
    pub app: AppInfo,
    pub original: ContentId,
    pub modified: ContentId,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub seed: Option<u64>,
    /// Applied ops in order (the log prefix); replaying them reproduces
    /// `modified` from `original`.
    pub ops: Vec<RecordedOp>,
    pub validation: ValidationSummary,
}

/// SHA-256 of bytes, lowercase hex (C19).
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let out = hasher.finalize();
    let mut s = String::with_capacity(out.len() * 2);
    for b in out.iter() {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

impl SessionFile {
    /// Capture the current state of an editor as a session.
    pub fn capture(
        editor: &Editor,
        adapter: Option<String>,
        seed: Option<u64>,
        report: &ValidationReport,
    ) -> Result<Self, SessionError> {
        let modified = editor.materialize()?;
        Ok(Self {
            schema_version: SESSION_SCHEMA_VERSION,
            app: AppInfo::default(),
            original: ContentId {
                sha256: sha256_hex(editor.document().original()),
                len: editor.document().original_len(),
                adapter,
            },
            modified: ContentId { sha256: sha256_hex(&modified), len: modified.len() as u64, adapter: None },
            seed,
            ops: editor.log().applied().to_vec(),
            validation: ValidationSummary::from(report),
        })
    }

    /// Pretty JSON (human-inspectable, D007).
    pub fn to_json(&self) -> Result<String, SessionError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Parse and schema-check a session.
    pub fn from_json(text: &str) -> Result<Self, SessionError> {
        let session: Self = serde_json::from_str(text)?;
        if session.schema_version != SESSION_SCHEMA_VERSION {
            return Err(SessionError::UnsupportedSchema { found: session.schema_version });
        }
        Ok(session)
    }

    /// Save to a file (never overwrites the input image; sessions are their
    /// own files — TASK 3.8 / C52 enforced by callers).
    pub fn save(&self, path: &Path) -> Result<(), SessionError> {
        std::fs::write(path, self.to_json()?)?;
        Ok(())
    }

    /// Load from a file with schema check.
    pub fn load(path: &Path) -> Result<Self, SessionError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text)
    }
}

/// Result of replaying a session onto original bytes (F009; C42).
#[derive(Debug)]
pub struct ReplayOutcome {
    /// The reconstructed document (piece table derived from the op prefix).
    pub doc: crate::document::Document,
    /// SHA-256 of the replayed modified bytes.
    pub modified_sha256: String,
    /// Whether the replayed bytes match the session's recorded modified hash.
    pub hash_match: bool,
    /// Whether replay proceeded despite an original-hash mismatch.
    pub forced: bool,
    /// Explicit warnings (never silent; TASK 3.8).
    pub warnings: Vec<String>,
}

/// Replay a session: verify the original hash (or force with an explicit
/// warning), re-apply ops in order, compare the resulting modified hash.
pub fn replay(
    session: &SessionFile,
    original: std::sync::Arc<[u8]>,
    force: bool,
) -> Result<ReplayOutcome, SessionError> {
    let mut warnings = Vec::new();
    let actual = sha256_hex(&original);
    let mut forced = false;
    if actual != session.original.sha256 {
        if !force {
            return Err(SessionError::HashMismatch { expected: session.original.sha256.clone(), actual });
        }
        forced = true;
        warnings.push(format!(
            "original hash mismatch (expected {}, got {}); replay forced — results may differ",
            session.original.sha256, actual
        ));
    }
    let doc = crate::log::rebuild_from_log(original, &session.ops)?;
    let modified = doc.materialize()?;
    let modified_sha256 = sha256_hex(&modified);
    let hash_match = modified_sha256 == session.modified.sha256;
    if !hash_match {
        warnings.push(format!(
            "replayed modified hash {} differs from session record {}",
            modified_sha256, session.modified.sha256
        ));
    }
    Ok(ReplayOutcome { doc, modified_sha256, hash_match, forced, warnings })
}

/// Op-list + byte comparison of two sessions (F009; C43).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionCompare {
    pub same_original: bool,
    pub same_modified: bool,
    pub ops_equal: bool,
    /// Number of leading ops that are identical.
    pub common_prefix_ops: usize,
    pub a_ops: usize,
    pub b_ops: usize,
    /// Index of the first differing op, if any.
    pub first_divergence: Option<usize>,
    /// Coarse byte diff of the two modified outputs.
    pub byte_diff: crate::diff::ByteDiff,
}

/// Compare two sessions and their modified byte outputs.
pub fn compare_sessions(
    a: &SessionFile,
    b: &SessionFile,
    a_modified: &[u8],
    b_modified: &[u8],
) -> SessionCompare {
    let common = a.ops.iter().zip(b.ops.iter()).take_while(|(x, y)| x == y).count();
    let ops_equal = common == a.ops.len() && common == b.ops.len();
    SessionCompare {
        same_original: a.original.sha256 == b.original.sha256,
        same_modified: a.modified.sha256 == b.modified.sha256,
        ops_equal,
        common_prefix_ops: common,
        a_ops: a.ops.len(),
        b_ops: b.ops.len(),
        first_divergence: if ops_equal { None } else { Some(common) },
        byte_diff: crate::diff::diff_bytes(a_modified, b_modified),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::MutationOp;
    use crate::tree::{Field, FieldValue, NodeFlags, NodeKind, Span, TreeBuilder};
    use crate::validation::ValidationReport;
    use std::sync::Arc;

    fn editor_with_edit() -> Result<Editor, crate::ops::MutationError> {
        let mut b = TreeBuilder::new("file", Span::new(0, 8))?;
        let root = b.root_id();
        let h = b.add_node(root, NodeKind::Structure, "hdr", Span::new(0, 8), NodeFlags::default())?;
        b.add_field(h, Field::new("v", Span::new(0, 4), FieldValue::U32(1)).with_endian(crate::tree::Endian::Big))?;
        let mut ed = Editor::new(Arc::from(vec![0u8; 8])).with_tree(b.build()?);
        ed.apply(&MutationOp::SetField { target: "file/hdr/v".into(), value: FieldValue::U32(0x0102_0304) })?;
        ed.apply(&MutationOp::RawInsert { at: 8, bytes: vec![0xFF, 0xFE] })?;
        Ok(ed)
    }

    #[test]
    fn replay_reproduces_bytes() -> Result<(), SessionError> {
        let ed = editor_with_edit()?;
        let expected = ed.materialize()?;
        let session = SessionFile::capture(&ed, None, None, &ValidationReport::new())?;
        let out = replay(&session, ed.document().original_arc(), false)?;
        assert!(out.hash_match);
        assert!(!out.forced);
        assert!(out.warnings.is_empty());
        assert_eq!(out.doc.materialize()?, expected);
        Ok(())
    }

    #[test]
    fn replay_wrong_original() -> Result<(), SessionError> {
        let ed = editor_with_edit()?;
        let session = SessionFile::capture(&ed, None, None, &ValidationReport::new())?;
        let wrong: Arc<[u8]> = Arc::from(vec![7u8; 8]);
        assert!(matches!(replay(&session, wrong.clone(), false), Err(SessionError::HashMismatch { .. })));
        let out = replay(&session, wrong, true)?;
        assert!(out.forced);
        assert!(!out.warnings.is_empty());
        assert!(!out.hash_match); // ops reference different content
        Ok(())
    }

    #[test]
    fn replay_tampered_ops_warns() -> Result<(), SessionError> {
        let ed = editor_with_edit()?;
        let mut session = SessionFile::capture(&ed, None, None, &ValidationReport::new())?;
        if let Some(op) = session.ops.get_mut(1) {
            op.after = vec![0x00];
            op.range.len = 1;
        }
        let out = replay(&session, ed.document().original_arc(), false)?;
        assert!(!out.hash_match);
        assert!(out.warnings.iter().any(|w| w.contains("differs from session record")));
        Ok(())
    }

    #[test]
    fn compare_sessions_op_and_byte_diff() -> Result<(), SessionError> {
        let ed = editor_with_edit()?;
        let a = SessionFile::capture(&ed, None, None, &ValidationReport::new())?;
        let a_bytes = ed.materialize()?;
        let same = compare_sessions(&a, &a, &a_bytes, &a_bytes);
        assert!(same.ops_equal && same.same_original && same.same_modified);
        assert_eq!(same.first_divergence, None);
        assert!(same.byte_diff.is_empty());
        // Divergent session: one extra op.
        let mut ed2 = editor_with_edit()?;
        ed2.apply(&MutationOp::RawInsert { at: 0, bytes: vec![1] })?;
        let b = SessionFile::capture(&ed2, None, None, &ValidationReport::new())?;
        let b_bytes = ed2.materialize()?;
        let cmp = compare_sessions(&a, &b, &a_bytes, &b_bytes);
        assert!(!cmp.ops_equal);
        assert_eq!(cmp.common_prefix_ops, 2);
        assert_eq!(cmp.first_divergence, Some(2));
        assert!(!cmp.byte_diff.is_empty());
        Ok(())
    }

    #[test]
    fn sha256_known_vector() {
        // FIPS-180 "abc" test vector.
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(sha256_hex(b"").len(), 64);
    }

    #[test]
    fn capture_roundtrip() -> Result<(), SessionError> {
        let ed = editor_with_edit()?;
        let report = ValidationReport::new();
        let session = SessionFile::capture(&ed, Some("test@1".into()), Some(42), &report)?;
        assert_eq!(session.schema_version, 1);
        assert_eq!(session.ops.len(), 2);
        assert_eq!(session.original.len, 8);
        assert_eq!(session.modified.len, 10);
        assert_eq!(session.seed, Some(42));
        assert_eq!(session.original.adapter.as_deref(), Some("test@1"));
        let json = session.to_json()?;
        let back = SessionFile::from_json(&json)?;
        assert_eq!(session, back);
        Ok(())
    }

    #[test]
    fn schema_rejected() {
        let text = r#"{"schema_version":99,"app":{"name":"x","version":"0"},"original":{"sha256":"a","len":0},"modified":{"sha256":"b","len":0},"ops":[],"validation":{"status":"Valid","issues":[]}}"#;
        assert!(matches!(SessionFile::from_json(text), Err(SessionError::UnsupportedSchema { found: 99 })));
        assert!(SessionFile::from_json("not json").is_err());
    }

    #[test]
    fn file_save_load() -> Result<(), SessionError> {
        let ed = editor_with_edit()?;
        let session = SessionFile::capture(&ed, None, None, &ValidationReport::new())?;
        let dir = std::env::temp_dir().join(format!("rw-session-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("s.rwsession.json");
        session.save(&path)?;
        let back = SessionFile::load(&path)?;
        assert_eq!(session, back);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
