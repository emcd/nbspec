//! Format-seam coverage: the trait, stdio extensions, and merge
//! integration. Markdown parity is proven by the untouched
//! `delta_merge` / `merging` suites; these tests cover what is new:
//! the trait surface, the extension wire protocol over real
//! subprocesses, and validator planning semantics.
//!
//! Subprocess fixtures run shell scripts written to the scratch
//! area, so they are Unix-gated like the other process-spawning
//! tests in this tree.

#[cfg(unix)]
use std::path::PathBuf;

#[cfg(unix)]
use std::collections::HashMap;
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
#[cfg(unix)]
use std::path::Path;

#[cfg(unix)]
use nbspec::delta_apply::plan_delta_merge_with;
use nbspec::extension::ExtensionRegistry;
#[cfg(unix)]
use nbspec::extension::{ParserExtension, ValidatorExtension};
#[cfg(unix)]
use nbspec::format::{DeltaPlan, TargetUnit};
use nbspec::format::{Format, MarkdownFormat};
#[cfg(unix)]
use nbspec::merging::{MergeError, RefusalReason, merge_documents};
#[cfg(unix)]
use nbspec::provenance;
#[cfg(unix)]
use nbspec::rendering::RenderedDocument;

#[cfg(unix)]
fn unique_temp_root(label: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        "{label}-{}-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::SeqCst),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    PathBuf::from(".auxiliary/temporary/tests").join(unique)
}

/// Serializes tests that spawn real subprocesses: hermetic
/// fixtures are per-thread unique, but the spawn storm of a
/// full-suite run has tripped intermittent interpreter
/// startup flakes, so these tests never run concurrently.
/// Poison is ignored on purpose: a failed holder must not
/// cascade into unrelated tests.
#[allow(dead_code)]
fn extension_spawn_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::OnceLock;
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[test]
fn markdown_normalization_folds_case_and_whitespace() {
    let format = MarkdownFormat;
    assert_eq!(
        format.normalize_unit_name("  Hello   World "),
        "hello world"
    );
    assert_eq!(format.normalize_unit_name("Alpha"), "alpha");
}

#[test]
fn markdown_reports_nested_units_and_delta_presence() {
    let format = MarkdownFormat;
    assert!(format.supports_nested_units());
    assert!(format.has_delta_content(
        "# a\n\n## MODIFIED Requirements\n\n### Requirement: X\nY.\n"
    ));
    assert!(!format.has_delta_content("# a\n\nPlain prose.\n"));
    assert_eq!(format.format_name(), "markdown");
}

#[test]
fn markdown_document_frame_extracts_title_and_purpose() {
    let format = MarkdownFormat;
    let frame = format.document_frame(
        "# Title\n\n## Purpose\n\nWhy.\n\n## ADDED Requirements\n",
    );
    assert_eq!(frame.title.as_deref(), Some("# Title"));
    assert_eq!(frame.purpose.as_deref(), Some("Why."));
}

#[test]
fn native_registry_carries_no_extensions() {
    let registry = ExtensionRegistry::native();
    assert!(registry.validators.is_empty());
    assert!(registry.parsers.is_empty());
}

#[cfg(unix)]
fn write_fixture(root: &Path, name: &str, response: &str) -> String {
    // One-shot stdio fixture: reads the request line, echoes the
    // canned protocol response. Single-quoted: canned JSON never
    // contains single quotes.
    let path = root.join(name);
    fs::write(
        &path,
        format!("#!/bin/sh\nread -r request\nprintf '%s\\n' '{response}'\n"),
    )
    .unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).unwrap();
    path.to_string_lossy().into_owned()
}

#[cfg(unix)]
fn document(name: &str, content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: format!("specifications/{name}.md"),
        target_path: Some(format!("documentation/specifications/{name}.md")),
        source_note: format!("proposals/add-demo/specifications/{name}.md"),
        content: content.to_string(),
    }
}

#[cfg(unix)]
fn seed_target(root: &Path, name: &str, body: &str) {
    let path = root.join(format!("documentation/specifications/{name}.md"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        provenance::stamp(
            body,
            "add-prior",
            "home",
            "proposals/add-prior/x.md",
        ),
    )
    .unwrap();
}

#[cfg(unix)]
fn validator_registry(command: &str) -> ExtensionRegistry {
    ExtensionRegistry {
        parsers: HashMap::new(),
        validators: vec![ValidatorExtension::new(
            "vet".to_string(),
            vec![command.to_string()],
        )],
        default_format: None,
    }
}

#[test]
#[cfg(unix)]
fn parser_extension_round_trips_units_over_stdio() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-parser-units");
    fs::create_dir_all(&root).unwrap();
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "units": [{"name": "Alpha", "raw": "### Requirement: Alpha\nBody.\n", "scenarios": [], "start_line": 5, "end_line": 7}]}).to_string();
    let script = write_fixture(&root, "parser.sh", &response);
    let extension = ParserExtension::new("fixture".to_string(), vec![script]);
    let units = extension
        .parse_target_units("# alpha\n\nBody.\n")
        .expect("fixture parses units");
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].name, "Alpha");
    assert_eq!(units[0].start_line, 5);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn parser_extension_round_trips_delta_over_stdio() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-parser-delta");
    fs::create_dir_all(&root).unwrap();
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "delta": {"added": [{"name": "Gamma", "text": null, "scenarios": [], "raw": "### Requirement: Gamma\nNew.\n", "line": 5}], "modified": [], "removed": [], "renamed": []}}).to_string();
    let script = write_fixture(&root, "parser.sh", &response);
    let extension = ParserExtension::new("fixture".to_string(), vec![script]);
    let delta = extension
        .parse_delta("# alpha\n")
        .expect("fixture parses delta");
    assert_eq!(delta.added.len(), 1);
    assert_eq!(delta.added[0].name, "Gamma");
    assert!(delta.has_delta_content);
    fs::remove_dir_all(&root).unwrap();
}

/// A format that parses through an out-of-process fixture for
/// units and deltas, delegating Markdown-stable concerns
/// (normalization, coherence, framing, masking) to the native
/// implementation. Proves planning uses fixture-parsed units.
#[cfg(unix)]
struct FixtureFormat {
    units: Vec<TargetUnit>,
    delta: DeltaPlan,
}

#[cfg(unix)]
impl Format for FixtureFormat {
    fn format_name(&self) -> &'static str {
        "fixture"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        MarkdownFormat.normalize_unit_name(name)
    }

    fn parse_target_units(
        &self,
        _content: &str,
    ) -> Result<Vec<TargetUnit>, nbspec::extension::NamedFailure> {
        Ok(self.units.clone())
    }

    fn parse_delta(
        &self,
        _content: &str,
    ) -> Result<DeltaPlan, nbspec::extension::NamedFailure> {
        Ok(self.delta.clone())
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        MarkdownFormat.check_delta_coherence(content)
    }

    fn has_delta_content(&self, content: &str) -> bool {
        MarkdownFormat.has_delta_content(content)
    }

    fn reheader_unit(&self, name: &str, current_header: &str) -> String {
        MarkdownFormat.reheader_unit(name, current_header)
    }

    fn supports_nested_units(&self) -> bool {
        false
    }

    fn document_frame(&self, content: &str) -> nbspec::format::DocumentFrame {
        MarkdownFormat.document_frame(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        MarkdownFormat.structural_mask(lines)
    }
}

#[test]
#[cfg(unix)]
fn planning_uses_fixture_parsed_units_through_the_trait() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-fixture-plan");
    fs::create_dir_all(&root).unwrap();
    let units_response = serde_json::json!({"protocol": "nbspec-ext/1", "units": [{"name": "Alpha", "raw": "### Requirement: Alpha\nOld.\n", "scenarios": [], "start_line": 5, "end_line": 7}]}).to_string();
    let units_script = write_fixture(&root, "units.sh", &units_response);
    let units_parser =
        ParserExtension::new("fixture-units".to_string(), vec![units_script]);
    let delta_response = serde_json::json!({"protocol": "nbspec-ext/1", "delta": {"added": [{"name": "Gamma", "text": null, "scenarios": [], "raw": "### Requirement: Gamma\nNew.\n", "line": 5}], "modified": [], "removed": [], "renamed": []}}).to_string();
    let delta_script = write_fixture(&root, "delta.sh", &delta_response);
    let delta_parser =
        ParserExtension::new("fixture-delta".to_string(), vec![delta_script]);
    let format = FixtureFormat {
        units: units_parser
            .parse_target_units("ignored")
            .expect("units over stdio"),
        delta: delta_parser
            .parse_delta("ignored")
            .expect("delta over stdio"),
    };
    let applied = plan_delta_merge_with(
        &format,
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Gamma\nNew.\n",
        Some("# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOld.\n"),
        "alpha",
        false,
    )
    .expect("fixture-parsed delta plans");
    assert!(
        applied.body.contains("### Requirement: Gamma"),
        "planned from fixture units: {}",
        applied.body
    );
    assert!(
        applied.body.contains("### Requirement: Alpha"),
        "target units preserved: {}",
        applied.body
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn validator_findings_are_advisory_with_identity() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-advisory");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## ADDED Requirements\n");
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "findings": [{"code": "VET", "message": "vet flags Alpha", "requirement": "Alpha"}]}).to_string();
    let script = write_fixture(&root, "vet.sh", &response);
    let report = merge_documents(
        &[document("alpha", "# alpha\n\n## ADDED Requirements\n")],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &validator_registry(&script),
    )
    .expect("validator findings are advisory");
    assert_eq!(report.written.len(), 1, "advisory still merges");
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == "VET")
        .expect("validator diagnostic reported");
    assert_eq!(
        diagnostic.target.as_deref(),
        Some("documentation/specifications/alpha.md")
    );
    assert_eq!(diagnostic.requirement.as_deref(), Some("Alpha"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn validator_findings_promote_under_strict() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-strict");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## ADDED Requirements\n");
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "findings": [{"code": "VET", "message": "vet flags this", "requirement": null, "scenario": null}]}).to_string();
    let script = write_fixture(&root, "vet.sh", &response);
    let error = merge_documents(
        &[document("alpha", "# alpha\n\n## ADDED Requirements\n")],
        &root,
        "add-demo",
        "home",
        None,
        false,
        true,
        &validator_registry(&script),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected strict refusal");
    };
    let RefusalReason::StrictDiagnostics(diagnostics) = &refusals[0].reason
    else {
        panic!("expected StrictDiagnostics, got {:?}", refusals[0].reason);
    };
    assert!(
        diagnostics.iter().any(|d| d.code == "VET"),
        "validator finding promotes under strict"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn validator_execution_failure_refuses_fail_closed() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-failclosed");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## ADDED Requirements\n");
    // Unstartable program and force mode: still refuses.
    let error = merge_documents(
        &[document("alpha", "# alpha\n\n## ADDED Requirements\n")],
        &root,
        "add-demo",
        "home",
        None,
        true,
        false,
        &validator_registry("/nonexistent-vet-prog"),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected fail-closed refusal");
    };
    assert!(
        matches!(refusals[0].reason, RefusalReason::ValidatorFailed { .. }),
        "execution failure refuses: {:?}",
        refusals[0].reason
    );
    let display = refusals[0].reason.to_string();
    assert!(
        display.contains("vet") && display.contains("never passes"),
        "refusal names the extension and the rule: {display}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_protocol_mismatch_refuses() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-protocol-mismatch");
    fs::create_dir_all(&root).unwrap();
    let response =
        serde_json::json!({"protocol": "nbspec-ext/0", "units": []})
            .to_string();
    let script = write_fixture(&root, "parser.sh", &response);
    let extension = ParserExtension::new("stale".to_string(), vec![script]);
    let error = extension.parse_target_units("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Protocol(_)),
        "old protocol refuses: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn coarse_format_replaces_whole_unit_without_scenario_accounting() {
    // A format reporting no sub-units applies whole-block
    // replacement: dropping scenario text the format never
    // reported is the declared granularity, not a diagnostic.
    let format = FixtureFormat {
        units: vec![TargetUnit {
            name: "Alpha".to_string(),
            raw: "### Requirement: Alpha\nOld text.\n\n#### Scenario: Old\n- **WHEN** x\n- **THEN** y\n"
                .to_string(),
            scenarios: vec![],
            start_line: 5,
            end_line: 10,
        }],
        delta: DeltaPlan {
            added: vec![],
            modified: vec![nbspec::grammar::Requirement {
                name: "Alpha".to_string(),
                text: Some("The system SHALL alpha.".to_string()),
                scenarios: vec![],
                raw: "### Requirement: Alpha\nThe system SHALL alpha.\n"
                    .to_string(),
                line: 5,
            }],
            removed: vec![],
            renamed: vec![],
            has_delta_content: true,
        },
    };
    assert!(!format.supports_nested_units());
    let applied = plan_delta_merge_with(
        &format,
        "# alpha\n\n## MODIFIED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        Some("# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOld text.\n\n#### Scenario: Old\n- **WHEN** x\n- **THEN** y\n"),
        "alpha",
        false,
    )
    .expect("coarse modify applies");
    assert!(
        applied.diagnostics.is_empty(),
        "no ScenarioDropped for unreported sub-structure: {:?}",
        applied.diagnostics
    );
    assert!(
        !applied.body.contains("#### Scenario: Old"),
        "whole-unit replacement drops the text: {}",
        applied.body
    );
    assert!(applied.body.contains("SHALL alpha."), "new text applied");
}

#[test]
#[cfg(unix)]
fn rename_preserves_slot_body_and_sibling_scope() {
    // Rename in one document keeps its slot, body, and nested
    // content; a same-named unit in another document is untouched.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-rename-scoping");
    fs::create_dir_all(&root).unwrap();
    let doc1 = "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nBody one.\n\n#### Scenario: Keeps\n- **WHEN** x\n- **THEN** y\n\n### Requirement: Beta\nBody two.\n";
    let doc2 = "# beta\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOther body.\n";
    seed_target(&root, "alpha", doc1);
    seed_target(&root, "beta", doc2);
    let renaming = "# alpha\n\n## RENAMED Requirements\n\n- FROM: `### Requirement: Alpha`\n- TO: `### Requirement: Alpha2`\n";
    let noop_beta = "# beta\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOther body.\n";
    let report = merge_documents(
        &[document("alpha", renaming), document("beta", noop_beta)],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .expect("rename applies");
    assert_eq!(
        report.written.len(),
        2,
        "rename writes; beta re-stamps under clean succession"
    );
    let target_of = |name: &str| {
        root.join(format!("documentation/specifications/{name}.md"))
    };
    let merged = fs::read_to_string(target_of("alpha")).unwrap();
    let renamed_at = merged.find("### Requirement: Alpha2").expect("renamed");
    let beta_at = merged.find("### Requirement: Beta").expect("sibling");
    assert!(
        renamed_at < beta_at,
        "renamed unit keeps its slot: {merged}"
    );
    assert!(merged.contains("Body one."), "body intact: {merged}");
    assert!(
        merged.contains("#### Scenario: Keeps"),
        "nested content intact: {merged}"
    );
    assert!(
        !merged.contains("### Requirement: Alpha\n"),
        "old header gone: {merged}"
    );
    let other = fs::read_to_string(target_of("beta")).unwrap();
    assert!(
        other.contains("### Requirement: Alpha\nOther body."),
        "same-named unit in the other document untouched: {other}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_nonzero_exit_refuses_despite_valid_json() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-exit-status");
    fs::create_dir_all(&root).unwrap();
    // Well-formed findings followed by a failed exit: no status
    // contract exists, so the response cannot be trusted.
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 3\n",
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![script.to_string_lossy().into_owned()],
    );
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Exit(_)),
        "non-zero exit refuses: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_missing_payload_refuses_as_malformed() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-missing-payload");
    fs::create_dir_all(&root).unwrap();
    // Version-only response answers no operation.
    let script =
        write_fixture(&root, "vet.sh", r##"{"protocol":"nbspec-ext/1"}"##);
    let extension = ValidatorExtension::new("vet".to_string(), vec![script]);
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Malformed(_)),
        "missing findings refuse: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_timeout_is_enforced() {
    use std::time::Duration;
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-timeout");
    fs::create_dir_all(&root).unwrap();
    let script = write_fixture(
        &root,
        "hang.sh",
        r##"{"protocol": "nbspec-ext/1", "units": []}"##,
    );
    // Fixture that sleeps instead of responding: rewrite to hang.
    std::fs::write(&script, "#!/bin/sh\nread -r request\nsleep 30\n").unwrap();
    let mut extension = ParserExtension::new("hang".to_string(), vec![script]);
    extension.timeout = Duration::from_millis(200);
    let error = extension.parse_target_units("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "stalled subprocess times out: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_trailing_output_refuses() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-trailing");
    fs::create_dir_all(&root).unwrap();
    // Well-formed frame followed by a second line: the protocol is
    // one frame per invocation.
    let script = root.join("trail.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let extension = ValidatorExtension::new(
        "trail".to_string(),
        vec![script.to_string_lossy().into_owned()],
    );
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Malformed(_)),
        "trailing frames refuse: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn external_plan_incoherence_refuses_before_application() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-plan-coherence");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## ADDED Requirements\n");
    // Fixture returns the same requirement under ADDED and
    // MODIFIED: cross-section conflict the native gate would
    // refuse, and the external plan must face the same bar.
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "delta": {"added": [{"name": "X", "raw": "### Requirement: X\nA.\n", "scenarios": [], "line": 5}], "modified": [{"name": "X", "raw": "### Requirement: X\nM.\n", "scenarios": [], "line": 6}], "removed": [], "renamed": []}}).to_string();
    let script = write_fixture(&root, "delta.sh", &response);
    let parser = ParserExtension::new("fixture".to_string(), vec![script]);
    let error = merge_documents(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: X\nA.\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry {
            parsers: [("fixture".to_string(), parser)].into_iter().collect(),
            validators: vec![],
            default_format: Some("fixture".to_string()),
        },
    )
    .unwrap_err();
    assert!(
        matches!(error, nbspec::merging::MergeError::Refused { .. }),
        "incoherent external plan refuses: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn overlapping_spans_refuse_before_application() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-overlap");
    fs::create_dir_all(&root).unwrap();
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "units": [{"name": "A", "raw": "### Requirement: A\nOne.\n", "scenarios": [], "start_line": 5, "end_line": 8}, {"name": "B", "raw": "### Requirement: B\nTwo.\n", "scenarios": [], "start_line": 7, "end_line": 9}]}).to_string();
    let script = write_fixture(&root, "units.sh", &response);
    let parser = ParserExtension::new("fixture".to_string(), vec![script]);
    seed_target(&root, "alpha", "# alpha\n\n## ADDED Requirements\n");
    let error = merge_documents(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Gamma\nNew.\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry {
            parsers: [("fixture".to_string(), parser)]
                .into_iter()
                .collect(),
            validators: vec![],
            default_format: Some("fixture".to_string()),
        },
    )
    .unwrap_err();
    assert!(
        matches!(error, nbspec::merging::MergeError::Refused { .. }),
        "overlapping spans refuse: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn adjacent_units_with_blank_seam_and_unterminated_tail_merge_cleanly() {
    // The reviewer's exact adjacency case: the first unit ends on
    // a blank line and the second runs to EOF without a trailing
    // newline. Removing both must complete without indexing past
    // the rebuilt body, whatever the seam blank does.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-adjacent-seams");
    fs::create_dir_all(&root).unwrap();
    seed_target(
        &root,
        "alpha",
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Gone\nOld.\n\n### Requirement: AlsoGone\nOld too.",
    );
    let report = merge_documents(
        &[document(
            "alpha",
            "# alpha\n\n## REMOVED Requirements\n\n### Requirement: Gone\n\n### Requirement: AlsoGone\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .expect("adjacent removals merge");
    assert_eq!(report.written.len(), 1);
    let body =
        fs::read_to_string(root.join("documentation/specifications/alpha.md"))
            .unwrap();
    assert!(!body.contains("Gone"), "both units removed: {body}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn descendant_holding_the_pipe_does_not_wedge_merge() {
    // The direct child answers and exits, but a backgrounded
    // grandchild keeps stdout open: the frame is complete but no
    // EOF arrives, so the unified deadline decides, not the
    // descendant. The verdict must arrive promptly rather than
    // waiting for it.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-descendant-pipe");
    fs::create_dir_all(&root).unwrap();
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\n( sleep 2 ) &\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 0\n",
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![script.to_string_lossy().into_owned()],
    );
    extension.timeout = std::time::Duration::from_millis(300);
    let started = std::time::Instant::now();
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "open pipe after the frame times out: {error:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "the verdict never waits for the descendant"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(target_os = "linux")]
fn descendant_pipe_holders_die_with_the_request() {
    // Process-scope cleanup, proved with a lock: the grandchild
    // holds an exclusive flock while sleeping. A prompt Timeout
    // followed by an acquirable lock proves the group kill
    // reclaimed the pipe holder instead of stranding it. Requires
    // flock(1); skips honestly without it.
    if std::process::Command::new("flock")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: flock(1) unavailable; cannot prove holder death");
        return;
    }
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-descendant-kill");
    fs::create_dir_all(&root).unwrap();
    let lock = root.join("pipe.lock");
    let started_path = root.join("holder-started");
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nread -r request\n( flock \"{lock}\" -c \"touch \"{started}\" ; sleep 30\" ) &\nprintf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}}'\nexit 0\n",
            lock = lock.display(),
            started = started_path.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![script.to_string_lossy().into_owned()],
    );
    extension.timeout = std::time::Duration::from_millis(300);
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "open pipe after the frame times out: {error:?}"
    );
    // The holder must have started (it is the only remaining pipe
    // writer), and then it must die with the request's scope.
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !started_path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "pipe holder never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let probe = std::process::Command::new("flock")
            .arg("-n")
            .arg(&lock)
            .arg("true")
            .status();
        if probe.map(|status| status.success()).unwrap_or(false) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "descendant survived the group kill"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(target_os = "linux")]
fn silent_holder_dies_on_no_reply_timeout() {
    // No-reply cleanup, proved with a lock: the grandchild holds
    // an exclusive flock while the direct child hangs without
    // ever answering. A prompt Timeout followed by an acquirable
    // lock proves the scope kill reclaimed the silent holder —
    // the no-output sibling of the descendant-pipe kill test.
    // Requires flock(1); skips honestly without it.
    if std::process::Command::new("flock")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: flock(1) unavailable; cannot prove holder death");
        return;
    }
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-no-reply-kill");
    fs::create_dir_all(&root).unwrap();
    let lock = root.join("silent.lock");
    let started_path = root.join("holder-started");
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nread -r request\n( flock \"{lock}\" -c \"touch \"{started}\" ; sleep 30\" ) &\nsleep 30\n",
            lock = lock.display(),
            started = started_path.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![script.to_string_lossy().into_owned()],
    );
    extension.timeout = std::time::Duration::from_millis(300);
    let started = std::time::Instant::now();
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "silent hang times out: {error:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the verdict never waits for the silent holder"
    );
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !started_path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "silent holder never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let probe = std::process::Command::new("flock")
            .arg("-n")
            .arg(&lock)
            .arg("true")
            .status();
        if probe.map(|status| status.success()).unwrap_or(false) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "silent holder survived the scope kill"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn registered_parser_adjacent_spans_merge_cleanly() {
    // The reviewer's exact case through a registered parser: the
    // first unit ends on the separator blank and the second runs
    // to EOF without a trailing newline. External spans flow
    // through planning into the same guarded recompose, so the
    // double removal applies instead of panicking — and writes.
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("format-fixture-adjacent");
    fs::create_dir_all(&root).unwrap();
    seed_target(
        &root,
        "alpha",
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Gone\nOld.\n\n### Requirement: AlsoGone\nOld too.",
    );
    let script = root.join("parse.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\ncase \"$request\" in\n*parse_target_units*) printf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"units\":[{\"name\":\"Gone\",\"raw\":\"### Requirement: Gone\\nOld.\\n\",\"scenarios\":[],\"start_line\":5,\"end_line\":7},{\"name\":\"AlsoGone\",\"raw\":\"### Requirement: AlsoGone\\nOld too.\",\"scenarios\":[],\"start_line\":8,\"end_line\":9}]}' ;;\n*parse_delta*) printf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"delta\":{\"added\":[],\"modified\":[],\"removed\":[\"Gone\",\"AlsoGone\"],\"renamed\":[]}}' ;;\nesac\n",
    )
    .unwrap();
    fn chmod_x(path: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions = std::fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions).unwrap();
    }
    chmod_x(&script);
    let parser = ParserExtension::new(
        "adj".to_string(),
        vec![script.to_string_lossy().into_owned()],
    );
    let mut parsers = HashMap::new();
    parsers.insert("adj".to_string(), parser);
    let report = merge_documents(
        &[document(
            "alpha",
            "# alpha\n\n## REMOVED Requirements\n\n### Requirement: Gone\n\n### Requirement: AlsoGone\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry {
            parsers,
            validators: vec![],
            default_format: Some("adj".to_string()),
        },
    )
    .expect("adjacent external spans merge");
    assert_eq!(report.written.len(), 1);
    let target = root.join("documentation/specifications/alpha.md");
    let body = std::fs::read_to_string(target).unwrap();
    assert!(
        !body.contains("Gone") && !body.contains("AlsoGone"),
        "both units removed: {body}"
    );
    fs::remove_dir_all(&root).unwrap();
}
