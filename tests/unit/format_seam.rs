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
        validators: vec![ValidatorExtension {
            name: "vet".to_string(),
            command: vec![command.to_string()],
        }],
    }
}

#[test]
#[cfg(unix)]
fn parser_extension_round_trips_units_over_stdio() {
    let root = unique_temp_root("format-parser-units");
    fs::create_dir_all(&root).unwrap();
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "units": [{"name": "Alpha", "raw": "### Requirement: Alpha\nBody.\n", "scenarios": [], "start_line": 5, "end_line": 7}]}).to_string();
    let script = write_fixture(&root, "parser.sh", &response);
    let extension = ParserExtension {
        name: "fixture".to_string(),
        command: vec![script],
    };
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
    let extension = ParserExtension {
        name: "fixture".to_string(),
        command: vec![script],
    };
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

    fn parse_target_units(&self, _content: &str) -> Vec<TargetUnit> {
        self.units.clone()
    }

    fn parse_delta(&self, _content: &str) -> DeltaPlan {
        self.delta.clone()
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        MarkdownFormat.check_delta_coherence(content)
    }

    fn has_delta_content(&self, content: &str) -> bool {
        MarkdownFormat.has_delta_content(content)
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
    let units_parser = ParserExtension {
        name: "fixture-units".to_string(),
        command: vec![units_script],
    };
    let delta_response = serde_json::json!({"protocol": "nbspec-ext/1", "delta": {"added": [{"name": "Gamma", "text": null, "scenarios": [], "raw": "### Requirement: Gamma\nNew.\n", "line": 5}], "modified": [], "removed": [], "renamed": []}}).to_string();
    let delta_script = write_fixture(&root, "delta.sh", &delta_response);
    let delta_parser = ParserExtension {
        name: "fixture-delta".to_string(),
        command: vec![delta_script],
    };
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
        matches!(refusals[0].reason, RefusalReason::ExtensionFailed { .. }),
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
    let extension = ParserExtension {
        name: "stale".to_string(),
        command: vec![script],
    };
    let error = extension.parse_target_units("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Protocol(_)),
        "old protocol refuses: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}
