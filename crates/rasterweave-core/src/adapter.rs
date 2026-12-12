//! Format adapter contract and sniffing registry (F011; TASK 3.3/3.12;
//! ARCHITECTURE §4; inventory C01/C02).
//!
//! Core defines the trait and the generic registry mechanism; it holds no
//! format knowledge. Concrete adapters and the populated registry live in
//! `rasterweave-formats` (ARCHITECTURE §2 boundary rule).
//!
//! Contract highlights:
//! - `parse` is **total**: any input yields a tree plus issues; malformed or
//!   unrecognized regions become `Malformed`/`Opaque` nodes with verbatim
//!   spans — never dropped, never a panic (TASK 3.12).
//! - Sniffing uses magic + structural plausibility. File extension is never
//!   authoritative: the registry API does not even accept a file name;
//!   [`AdapterRegistry::extension_hint`] is a display/ordering hint only.
//! - Conflicting interpretations (several adapters equally confident) are
//!   reported explicitly; the user may force any adapter (C02).
//! - Editing always flows through the [`Editor`] op-log. Adapter `apply`
//!   handles format-aware ops and returns `None` to fall back to the generic
//!   engine (D016); `serialize` defaults to pure materialization — policy
//!   fixups only when requested, never silent normalization (TASK 3.5).

use serde::{Deserialize, Serialize};

use crate::document::{DocError, Document};
use crate::limits::Limits;
use crate::ops::{Editor, MutationError, MutationOp, OpOutcome};
use crate::preview::{PreviewLimits, PreviewOutcome};
use crate::tree::StructureTree;
use crate::validation::{Issue, Severity, ValidationStatus};

/// Adapter identity, `"name@version"` (e.g. `"png@1"`). Versioned so sessions
/// can record which interpretation produced them.
pub type AdapterId = String;

/// How strongly an adapter's sniffer believes the input is its format.
/// Ordered: `None < Possible < Probable < Certain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Confidence {
    /// Does not match at all.
    None,
    /// Weak/plausibility-only match.
    Possible,
    /// Magic matches and basic structure is plausible.
    Probable,
    /// Magic plus structural checks fully agree.
    Certain,
}

/// One sniffer's verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sniff {
    pub confidence: Confidence,
    pub notes: Vec<String>,
}

impl Sniff {
    pub fn none() -> Self {
        Self { confidence: Confidence::None, notes: Vec::new() }
    }

    pub fn new(confidence: Confidence, note: impl Into<String>) -> Self {
        Self { confidence, notes: vec![note.into()] }
    }

    pub fn matches(&self) -> bool {
        self.confidence > Confidence::None
    }
}

/// Total parse result: a structure tree plus validation issues. Malformed
/// input produces `Malformed`/`Opaque` nodes and issues, not errors or
/// panics; parsing never requires successful decoding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParseOutcome {
    pub tree: StructureTree,
    pub issues: Vec<Issue>,
}

impl ParseOutcome {
    pub fn new(tree: StructureTree, issues: Vec<Issue>) -> Self {
        Self { tree, issues }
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
}

/// Serialization failures (materialization or requested policy fixups).
#[derive(Debug, thiserror::Error)]
pub enum SerializeError {
    #[error(transparent)]
    Doc(#[from] DocError),
    #[error(transparent)]
    Mutation(#[from] MutationError),
    /// A requested policy fixup could not be applied; bytes are never
    /// silently normalized instead.
    #[error("policy fixup failed: {message}")]
    Policy { message: String },
}

/// The format-adapter interface (ARCHITECTURE §4, adjusted per D016).
///
/// Implementors must be thread-safe so registries can be shared; `parse`
/// must be total for any byte slice within `limits`.
pub trait FormatAdapter: Send + Sync {
    /// Stable identity `"name@version"`.
    fn id(&self) -> AdapterId;

    /// File extensions associated with the format — display hints only,
    /// never authoritative for detection.
    fn extensions(&self) -> &[&'static str] {
        &[]
    }

    /// Magic + plausibility verdict on the leading bytes.
    fn sniff(&self, head: &[u8]) -> Sniff;

    /// Total structural parse. Unknown/malformed/trailing regions are kept
    /// verbatim as nodes; problems are reported as issues.
    fn parse(&self, bytes: &[u8], limits: &Limits) -> ParseOutcome;

    /// Export current bytes. Default: pure materialization (raw mode touches
    /// nothing). Adapters override to apply *requested* policy fixups
    /// (CRC/length/offset recalculation) — never silent repair.
    fn serialize(&self, editor: &Editor) -> Result<Vec<u8>, SerializeError> {
        Ok(editor.materialize()?)
    }

    /// Format-aware op handling. `Ok(None)` means "not adapter-specific":
    /// the caller applies the op through the generic [`Editor`] engine.
    /// `Ok(Some(outcome))` means the adapter handled it (still via the
    /// editor's log, so history/replay stay authoritative).
    fn apply(
        &self,
        editor: &mut Editor,
        op: &MutationOp,
    ) -> Result<Option<OpOutcome>, MutationError> {
        let _ = (editor, op);
        Ok(None)
    }

    /// Best-effort decoded preview. Default: unavailable (structural editing
    /// never depends on decoding). Decoders are added per format feature.
    fn preview(&self, doc: &Document, lim: &PreviewLimits) -> PreviewOutcome {
        let _ = (doc, lim);
        PreviewOutcome::failed(vec![Issue::new(
            Severity::Info,
            "preview.unavailable",
            format!("adapter {} has no decoder yet; inspection/editing unaffected", self.id()),
        )])
    }
}

/// Bytes handed to sniffers: enough for magic plus shallow structure.
pub const SNIFF_HEAD_LEN: usize = 4096;

/// Leading bytes used for sniffing.
pub fn sniff_head(bytes: &[u8]) -> &[u8] {
    let n = bytes.len().min(SNIFF_HEAD_LEN);
    bytes.get(..n).unwrap_or(bytes)
}

/// Registry errors.
#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("unknown adapter id {id}")]
    UnknownAdapter { id: String },
    #[error("adapter id {id} already registered")]
    DuplicateAdapter { id: String },
}

/// One adapter's sniff verdict in a detection run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SniffMatch {
    pub adapter: AdapterId,
    pub confidence: Confidence,
    pub notes: Vec<String>,
}

/// Detection result: every plausible interpretation, the chosen adapter,
/// explicit conflict reporting, and whether a forced override was used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    /// All matching adapters (confidence > None), in registration order.
    pub matches: Vec<SniffMatch>,
    /// Best-confidence match (registration order breaks ties), or the
    /// forced adapter. `None` when nothing matched and nothing was forced.
    pub chosen: Option<AdapterId>,
    /// Other equally-best interpretations (category S "multiple
    /// interpretations"). Empty unless there is a genuine tie.
    pub conflicts: Vec<AdapterId>,
    pub forced: bool,
    /// Explicit findings: conflicts, forced overrides, unknown input.
    pub issues: Vec<Issue>,
}

/// Ordered sniffer registry with conflict reporting and forced override.
/// Registration order is the tie-break order and is preserved.
pub struct AdapterRegistry {
    adapters: Vec<Box<dyn FormatAdapter>>,
}

impl Default for AdapterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AdapterRegistry {
    pub fn new() -> Self {
        Self { adapters: Vec::new() }
    }

    /// Register an adapter; duplicate ids are rejected.
    pub fn register(&mut self, adapter: Box<dyn FormatAdapter>) -> Result<(), RegistryError> {
        let id = adapter.id();
        if self.adapters.iter().any(|a| a.id() == id) {
            return Err(RegistryError::DuplicateAdapter { id });
        }
        self.adapters.push(adapter);
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.adapters.len()
    }

    pub fn is_empty(&self) -> bool {
        self.adapters.is_empty()
    }

    /// Registered ids in registration order.
    pub fn ids(&self) -> Vec<AdapterId> {
        self.adapters.iter().map(|a| a.id()).collect()
    }

    pub fn get(&self, id: &str) -> Option<&dyn FormatAdapter> {
        self.adapters.iter().find(|a| a.id() == id).map(|a| a.as_ref())
    }

    /// Every adapter whose sniffer matches, in registration order.
    pub fn sniff_all(&self, head: &[u8]) -> Vec<SniffMatch> {
        let mut out = Vec::new();
        for a in &self.adapters {
            let s = a.sniff(head);
            if s.matches() {
                out.push(SniffMatch { adapter: a.id(), confidence: s.confidence, notes: s.notes });
            }
        }
        out
    }

    /// Detect without forcing. Ties at the best confidence are reported as
    /// conflicts; the first registered wins `chosen` (deterministic).
    pub fn detect(&self, head: &[u8]) -> Detection {
        let matches = self.sniff_all(head);
        let mut issues = Vec::new();
        let best = matches.iter().map(|m| m.confidence).max();
        let chosen = best.and_then(|b| matches.iter().find(|m| m.confidence == b)).map(|m| m.adapter.clone());
        let conflicts: Vec<AdapterId> = match (&chosen, best) {
            (Some(c), Some(b)) => matches
                .iter()
                .filter(|m| m.confidence == b && &m.adapter != c)
                .map(|m| m.adapter.clone())
                .collect(),
            _ => Vec::new(),
        };
        if !conflicts.is_empty() {
            let mut all = vec![chosen.clone().unwrap_or_default()];
            all.extend(conflicts.iter().cloned());
            issues.push(Issue::new(
                Severity::Warning,
                "sniff.conflict",
                format!("multiple equally-confident interpretations: {}; chose {} (registration order); force another adapter to override", all.join(", "), chosen.clone().unwrap_or_default()),
            ));
        }
        if chosen.is_none() {
            issues.push(Issue::new(
                Severity::Info,
                "sniff.unknown",
                "no registered adapter recognized the input; raw binary editing remains available",
            ));
        }
        Detection { matches, chosen, conflicts, forced: false, issues }
    }

    /// Detect with an optional forced adapter id (C02). Forcing an adapter
    /// whose sniffer disagrees (or does not match at all) is allowed but
    /// always warned — never silent.
    pub fn detect_forced(
        &self,
        head: &[u8],
        forced: Option<&str>,
    ) -> Result<Detection, RegistryError> {
        let Some(id) = forced else {
            return Ok(self.detect(head));
        };
        if self.get(id).is_none() {
            return Err(RegistryError::UnknownAdapter { id: id.into() });
        }
        let mut det = self.detect(head);
        let forced_conf = det.matches.iter().find(|m| m.adapter == id).map(|m| m.confidence);
        match forced_conf {
            None => det.issues.push(Issue::new(
                Severity::Warning,
                "sniff.forced_unrecognized",
                format!("adapter {id} forced but its sniffer does not match the input"),
            )),
            Some(c) => {
                if let Some(best) = det.matches.iter().map(|m| m.confidence).max() {
                    if c < best {
                        det.issues.push(Issue::new(
                            Severity::Warning,
                            "sniff.forced_override",
                            format!("adapter {id} forced at {c:?} confidence over a better {best:?} match"),
                        ));
                    }
                }
            }
        }
        det.chosen = Some(id.into());
        det.forced = true;
        Ok(det)
    }

    /// Extension-based *hint* only (never authoritative): ids of adapters
    /// listing this extension (case-insensitive, without the dot). Detection
    /// itself never consults file names.
    pub fn extension_hint(&self, ext: &str) -> Vec<AdapterId> {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        self.adapters
            .iter()
            .filter(|a| a.extensions().iter().any(|e| e.eq_ignore_ascii_case(&ext)))
            .map(|a| a.id())
            .collect()
    }

    /// Parse with a specific adapter id.
    pub fn parse(
        &self,
        id: &str,
        bytes: &[u8],
        limits: &Limits,
    ) -> Result<ParseOutcome, RegistryError> {
        let a = self.get(id).ok_or_else(|| RegistryError::UnknownAdapter { id: id.into() })?;
        Ok(a.parse(bytes, limits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{NodeFlags, NodeKind, Span, TreeBuilder};
    use std::sync::Arc;

    /// Stub adapter: magic-prefix sniffer, total parse (malformed node when
    /// the magic is absent). No format knowledge — tests the mechanism.
    struct Stub {
        id: &'static str,
        magic: &'static [u8],
        confidence: Confidence,
        exts: &'static [&'static str],
    }

    impl FormatAdapter for Stub {
        fn id(&self) -> AdapterId {
            self.id.into()
        }
        fn extensions(&self) -> &[&'static str] {
            self.exts
        }
        fn sniff(&self, head: &[u8]) -> Sniff {
            if head.starts_with(self.magic) {
                Sniff::new(self.confidence, "magic match")
            } else {
                Sniff::none()
            }
        }
        fn parse(&self, bytes: &[u8], _limits: &Limits) -> ParseOutcome {
            let len = bytes.len() as u64;
            let mut b = TreeBuilder::new("stub", Span::new(0, len)).expect("valid root label");
            let root = b.root_id();
            let ok = bytes.starts_with(self.magic);
            let kind = if ok { NodeKind::Structure } else { NodeKind::Malformed };
            let flags = NodeFlags { malformed: !ok, ..NodeFlags::default() };
            let n = b.add_node(root, kind, "body", Span::new(0, len), flags).expect("valid node");
            let _ = n;
            let issues = if ok {
                Vec::new()
            } else {
                vec![Issue::new(Severity::Error, "stub.bad_magic", "magic missing").at_span(Span::new(0, len.min(4)))]
            };
            ParseOutcome::new(b.build().expect("integrity"), issues)
        }
    }

    fn stub(id: &'static str, magic: &'static [u8], confidence: Confidence) -> Box<dyn FormatAdapter> {
        Box::new(Stub { id, magic, confidence, exts: &[] })
    }

    fn registry() -> AdapterRegistry {
        let mut r = AdapterRegistry::new();
        r.register(stub("a@1", b"AAAA", Confidence::Certain)).unwrap();
        r.register(stub("b@1", b"AAAA", Confidence::Probable)).unwrap();
        r.register(stub("c@1", b"CCCC", Confidence::Certain)).unwrap();
        r
    }

    #[test]
    fn detect_best_confidence_registration_tiebreak() {
        let r = registry();
        let d = r.detect(b"AAAA....");
        assert_eq!(d.chosen.as_deref(), Some("a@1"));
        assert_eq!(d.matches.len(), 2);
        assert!(d.conflicts.is_empty()); // Probable < Certain: no tie
        assert!(!d.forced);
        assert!(d.issues.is_empty());
    }

    #[test]
    fn equal_confidence_conflicts_reported() {
        let mut r = registry();
        r.register(stub("d@1", b"AAAA", Confidence::Certain)).unwrap();
        let d = r.detect(b"AAAA....");
        assert_eq!(d.chosen.as_deref(), Some("a@1"));
        assert_eq!(d.conflicts, vec!["d@1".to_string()]);
        assert!(d.issues.iter().any(|i| i.code == "sniff.conflict" && i.severity == Severity::Warning));
    }

    #[test]
    fn unknown_input_reports_info_not_error() {
        let r = registry();
        let d = r.detect(b"ZZZZ");
        assert!(d.chosen.is_none());
        assert!(d.matches.is_empty());
        assert!(d.issues.iter().any(|i| i.code == "sniff.unknown" && i.severity == Severity::Info));
    }

    #[test]
    fn forced_override_warns_but_complies() {
        let r = registry();
        // Force the weaker match over the Certain one.
        let d = r.detect_forced(b"AAAA....", Some("b@1")).unwrap();
        assert_eq!(d.chosen.as_deref(), Some("b@1"));
        assert!(d.forced);
        assert!(d.issues.iter().any(|i| i.code == "sniff.forced_override"));
        // Force an adapter that does not match at all.
        let d2 = r.detect_forced(b"AAAA....", Some("c@1")).unwrap();
        assert_eq!(d2.chosen.as_deref(), Some("c@1"));
        assert!(d2.issues.iter().any(|i| i.code == "sniff.forced_unrecognized"));
        // Unknown id is an error.
        assert!(matches!(
            r.detect_forced(b"AAAA", Some("nope@9")),
            Err(RegistryError::UnknownAdapter { .. })
        ));
        // No forcing behaves like detect.
        let d3 = r.detect_forced(b"AAAA....", None).unwrap();
        assert_eq!(d3.chosen.as_deref(), Some("a@1"));
        assert!(!d3.forced);
    }

    #[test]
    fn extension_is_hint_only() {
        let mut r = AdapterRegistry::new();
        r.register(Box::new(Stub { id: "a@1", magic: b"AAAA", confidence: Confidence::Certain, exts: &["aaa"] })).unwrap();
        r.register(Box::new(Stub { id: "c@1", magic: b"CCCC", confidence: Confidence::Certain, exts: &["ccc"] })).unwrap();
        assert_eq!(r.extension_hint(".AAA"), vec!["a@1".to_string()]);
        // Bytes say C even if the name hint says A: detection ignores names.
        let d = r.detect(b"CCCC....");
        assert_eq!(d.chosen.as_deref(), Some("c@1"));
    }

    #[test]
    fn duplicate_id_rejected_and_order_preserved() {
        let mut r = registry();
        assert!(matches!(
            r.register(stub("a@1", b"XXXX", Confidence::Certain)),
            Err(RegistryError::DuplicateAdapter { .. })
        ));
        assert_eq!(r.ids(), vec!["a@1".to_string(), "b@1".to_string(), "c@1".to_string()]);
        assert_eq!(r.len(), 3);
        assert!(r.get("b@1").is_some() && r.get("zz").is_none());
    }

    #[test]
    fn parse_is_total_on_garbage() {
        let r = registry();
        for input in [&b""[..], b"\x00", b"garbage garbage garbage", b"AAAA"] {
            let out = r.parse("a@1", input, &Limits::default()).unwrap();
            assert!(out.tree.node_count() >= 1);
            if !input.starts_with(b"AAAA") {
                assert_eq!(out.status(), ValidationStatus::Errors);
                let root = out.tree.root();
                let body = out.tree.node(out.tree.node(root).unwrap().children[0]).unwrap();
                assert_eq!(body.kind, NodeKind::Malformed);
                assert!(body.flags.malformed);
                assert_eq!(body.span.len, input.len() as u64); // verbatim span kept
            }
        }
        assert!(matches!(r.parse("nope", b"", &Limits::default()), Err(RegistryError::UnknownAdapter { .. })));
    }

    #[test]
    fn default_serialize_is_materialize() {
        let r = registry();
        let a = r.get("a@1").unwrap();
        let mut ed = Editor::new(Arc::from(b"AAAA1234".to_vec()));
        ed.apply(&MutationOp::RawInsert { at: 8, bytes: vec![0xFF] }).unwrap();
        assert_eq!(a.serialize(&ed).unwrap(), ed.materialize().unwrap());
    }

    #[test]
    fn default_apply_falls_back_and_preview_unavailable() {
        let r = registry();
        let a = r.get("a@1").unwrap();
        let mut ed = Editor::new(Arc::from(b"AAAA1234".to_vec()));
        let out = a.apply(&mut ed, &MutationOp::RawInsert { at: 0, bytes: vec![1] }).unwrap();
        assert!(out.is_none()); // generic engine handles it
        let pv = a.preview(ed.document(), &PreviewLimits::default());
        assert!(!pv.succeeded());
        assert!(pv.issues.iter().any(|i| i.code == "preview.unavailable"));
    }

    #[test]
    fn sniff_head_caps_length() {
        let big = vec![7u8; SNIFF_HEAD_LEN + 100];
        assert_eq!(sniff_head(&big).len(), SNIFF_HEAD_LEN);
        assert_eq!(sniff_head(b"AB"), b"AB");
        assert_eq!(sniff_head(b"").len(), 0);
    }
}
