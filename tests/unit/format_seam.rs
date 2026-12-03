//! Format-seam coverage: the trait, stdio extensions, and merge
//! integration. Markdown parity is proven by the untouched
//! `delta_merge` / `merging` suites; these tests cover what is new:
//! the trait surface, the extension wire protocol over real
//! subprocesses, and validator planning semantics.
//!
//! Subprocess fixtures run shell scripts written to the scratch
//! area, so they are Unix-gated like the other process-spawning
//! tests in this tree.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use nbspec::delta_apply::plan_delta_merge_with;
use nbspec::extension::{
    ExtensionRegistry, ParserExtension, ValidatorExtension,
};
use nbspec::format::{DeltaPlan, Format, MarkdownFormat, TargetUnit};
use nbspec::merging::{MergeError, RefusalReason, merge_documents};
use nbspec::provenance;
use nbspec::rendering::RenderedDocument;

fn unique_temp_root(label: &str) -> PathBuf {
    let unique = format!(
        "{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    PathBuf::from(".auxiliary/temporary/tests").join(unique)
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

/// An in-process nested format for the seam's scoped-addressing
/// proof: groups (`## `) contain items (`### `), addressed by
/// path (`Group/Item`). Deltas reuse Markdown delta sections with
/// path names, so no new syntax is involved; the nesting lives
/// entirely in unit identity and spans.
#[cfg(unix)]
struct NestedFixtureFormat;

#[cfg(unix)]
impl NestedFixtureFormat {
    fn parse(content: &str) -> Vec<TargetUnit> {
        let lines: Vec<&str> = content.lines().collect();
        let header = |line: &str, marker: &str| {
            line.strip_prefix(marker)
                .filter(|rest| {
                    !rest.starts_with('#') && !rest.trim().is_empty()
                })
                .map(|rest| rest.trim().to_string())
        };
        // Collect headers first: (line_index_1based, level, name).
        let mut headers: Vec<(usize, u8, String)> = vec![];
        for (index, line) in lines.iter().enumerate() {
            if let Some(name) = header(line, "### ") {
                headers.push((index + 1, 3, name));
            } else if let Some(name) = header(line, "## ") {
                headers.push((index + 1, 2, name));
            }
        }
        // A unit runs to the start of the next header at its own
        // level or higher, minus trailing blanks — so a parent
        // span covers its children and siblings stay disjoint.
        // This mirrors target block spans, which run to the next
        // requirement header rather than the next nested line.
        let mut units: Vec<TargetUnit> = vec![];
        let mut stack: Vec<(u8, String, usize)> = vec![];
        for (position, (start, level, name)) in headers.iter().enumerate() {
            while stack.last().is_some_and(|(parent, _, _)| parent >= level) {
                stack.pop();
            }
            let path = match stack.last() {
                Some((_, parent, _)) => format!("{parent}/{name}"),
                None => name.clone(),
            };
            let mut end = lines.len();
            for (next, next_level, _) in headers.iter().skip(position + 1) {
                if *next > *start && *next_level <= *level {
                    end = next - 1;
                    break;
                }
            }
            while end > *start && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            let raw = lines[start - 1..end].join("\n");
            let prefix = if stack.is_empty() {
                name.clone()
            } else {
                format!("{}/", stack.last().unwrap().1)
            };
            let _ = prefix;
            stack.push((*level, path.clone(), *start));
            units.push(TargetUnit {
                name: path,
                raw: raw + "\n",
                scenarios: vec![],
                start_line: *start,
                end_line: end,
            });
        }
        // Children lists: every unit names its direct children.
        let names: Vec<String> =
            units.iter().map(|unit| unit.name.clone()).collect();
        for unit in units.iter_mut() {
            let prefix = format!("{}/", unit.name);
            unit.scenarios = names
                .iter()
                .filter(|name| {
                    name.starts_with(&prefix)
                        && !name[prefix.len()..].contains('/')
                })
                .map(|name| name[prefix.len()..].to_string())
                .collect();
        }
        units
    }
}

#[cfg(unix)]
impl Format for NestedFixtureFormat {
    fn format_name(&self) -> &'static str {
        "nested-fixture"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        MarkdownFormat.normalize_unit_name(name)
    }

    fn parse_target_units(
        &self,
        content: &str,
    ) -> Result<Vec<TargetUnit>, nbspec::extension::NamedFailure> {
        Ok(Self::parse(content))
    }

    fn parse_delta(
        &self,
        content: &str,
    ) -> Result<DeltaPlan, nbspec::extension::NamedFailure> {
        MarkdownFormat.parse_delta(content)
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        MarkdownFormat.check_delta_coherence(content)
    }

    fn has_delta_content(&self, content: &str) -> bool {
        MarkdownFormat.has_delta_content(content)
    }

    fn reheader_unit(&self, name: &str, current_header: &str) -> String {
        let marker = current_header.split_whitespace().next().unwrap_or("###");
        let leaf = name.rsplit('/').next().unwrap_or(name);
        format!("{marker} {leaf}")
    }

    fn supports_nested_units(&self) -> bool {
        true
    }

    fn document_frame(&self, content: &str) -> nbspec::format::DocumentFrame {
        MarkdownFormat.document_frame(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        MarkdownFormat.structural_mask(lines)
    }
}

#[cfg(unix)]
const NESTED_TARGET: &str = "\
# doc

## Group North
### Item one
body one.
### Item two
body two.

## Group Beta
### Item one
body three.
";

#[test]
#[cfg(unix)]
fn nested_rename_preserves_slot_body_and_sibling_scope() {
    // Rename the first of two siblings in one scope while another
    // scope holds a same-named unit: the renamed unit keeps its
    // slot, body, and nested content; the sibling and the
    // same-named unit elsewhere are byte-identical afterwards.
    let format = NestedFixtureFormat;
    let applied = plan_delta_merge_with(
        &format,
        "# doc\n\n## RENAMED Requirements\n\n- FROM: `### Requirement: Group North/Item one`\n- TO: `### Requirement: Group North/Item uno`\n",
        Some(NESTED_TARGET),
        "doc",
        false,
    )
    .expect("nested rename applies");
    assert!(
        applied.diagnostics.is_empty(),
        "rename is silent: {:?}",
        applied.diagnostics
    );
    let body = applied.body;
    let renamed_at = body.find("### Item uno").expect("renamed header");
    let sibling_at = body.find("### Item two").expect("sibling");
    assert!(
        renamed_at < sibling_at,
        "renamed unit keeps its slot: {body}"
    );
    assert!(body.contains("body one."), "body intact: {body}");
    assert!(
        body.find("### Item one").unwrap() > sibling_at,
        "same-named unit in the other scope untouched: {body}"
    );
    assert_eq!(
        body.matches("### Item one").count(),
        1,
        "exactly one survivor: {body}"
    );
}

#[test]
#[cfg(unix)]
fn nested_scenario_drop_warns_with_parent_identity() {
    let format = NestedFixtureFormat;
    let applied = plan_delta_merge_with(
        &format,
        "# doc\n\n## MODIFIED Requirements\n\n### Requirement: Group North\nBody.\n",
        Some(NESTED_TARGET),
        "doc",
        false,
    )
    .expect("nested drop applies");
    assert_eq!(applied.diagnostics.len(), 2, "one per dropped child");
    for diagnostic in &applied.diagnostics {
        assert_eq!(diagnostic.code, "ScenarioDropped");
        assert_eq!(diagnostic.requirement.as_deref(), Some("Group North"));
    }
    let mut scenarios: Vec<&str> = applied
        .diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.scenario.as_deref())
        .collect();
    scenarios.sort_unstable();
    assert_eq!(scenarios, vec!["Item one", "Item two"]);
    assert!(
        !applied.body.contains("### Item two"),
        "dropped children gone: {}",
        applied.body
    );
    assert!(
        applied.body.contains("Group Beta"),
        "other scope untouched: {}",
        applied.body
    );
}

#[test]
fn adjacent_units_with_blank_seam_and_unterminated_tail_merge_cleanly() {
    // The reviewer's exact adjacency case: the first unit ends on
    // a blank line and the second runs to EOF without a trailing
    // newline. Removing both must complete without indexing past
    // the rebuilt body, whatever the seam blank does.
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
    // grandchild keeps stdout open: the second frame never
    // arrives, so the unified deadline — not the grandchild —
    // decides, and cleanup leaves no worker behind.
    let root = unique_temp_root("format-descendant-pipe");
    fs::create_dir_all(&root).unwrap();
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\n( sleep 30 ) &\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 0\n",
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
    fs::remove_dir_all(&root).unwrap();
}
