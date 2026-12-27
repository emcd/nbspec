//! Bulk validate tests: proposals/artifacts sweeps, bare
//! validate, continue-on-failure item reporting, and the MCP
//! validate target matrix.

use serde_json::{Value, json};

use super::harness::Fixture;
use super::lifecycle::{
    SPECIFICATION, commit_notebook, nbspec, nbspec_with_notebook, stderr_of,
    stdout_of,
};
use super::mcp_client::McpHarness;

const BROKEN_SPECIFICATION: &str = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users.
";

const GOOD_ARTIFACT: &str = "\
# user-auth

## Requirements

### Requirement: User authentication
The system SHALL authenticate users.

#### Scenario: Valid login
- **WHEN** a user submits correct credentials
- **THEN** a session begins
";

const BAD_ARTIFACT: &str = "\
# billing

## Requirements

### Requirement: Billing
The system SHALL bill monthly.
";

fn author_change(fixture: &Fixture, id: &str, specification: &str) {
    let created = nbspec(fixture, &["create", id, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let change_directory = fixture.notebook_path().join("proposals").join(id);
    let mut proposal =
        std::fs::read_to_string(change_directory.join("summary.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve the sweep.\n\n## What Changes\n\nProve the sweep.\n");
    std::fs::write(change_directory.join("summary.md"), proposal).unwrap();
    std::fs::write(
        change_directory.join("specifications/user-auth.md"),
        specification,
    )
    .unwrap();
}

fn first_text(result: &Value) -> String {
    let content = result
        .get("content")
        .and_then(Value::as_array)
        .expect("result.content array");
    let first = content.first().expect("at least one content block");
    first
        .get("text")
        .and_then(Value::as_str)
        .expect("text content block")
        .to_string()
}

fn result_of(response: &Value) -> &Value {
    response
        .get("result")
        .unwrap_or_else(|| panic!("expected result in response: {response}"))
}

fn assert_success(response: &Value) -> &Value {
    let result = result_of(response);
    assert!(
        result.get("isError").and_then(Value::as_bool) != Some(true),
        "expected success; got error result: {response}"
    );
    result
}

fn assert_tool_error(response: &Value) -> &Value {
    let result = result_of(response);
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "expected isError=true in result: {response}"
    );
    result
}

#[test]
fn proposals_sweep_continues_after_load_failure() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha", SPECIFICATION);
    author_change(&fixture, "add-middle", SPECIFICATION);
    author_change(&fixture, "add-zeta", SPECIFICATION);
    let meta = fixture
        .notebook_path()
        .join("proposals/add-middle/RECORD.md");
    std::fs::write(&meta, "not json at all\n").unwrap();

    let swept = nbspec(&fixture, &["validate", "proposals"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    let first = report.lines().next().unwrap_or("");
    assert_eq!(first, "validate: 2 passed, 1 failed (3 items)");
    assert!(report.contains("- proposal add-alpha: valid"), "{report}");
    assert!(report.contains("- proposal add-middle: error"), "{report}");
    assert!(report.contains("- proposal add-zeta: valid"), "{report}");
}

#[test]
fn proposals_sweep_reports_diagnostics() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-broken", BROKEN_SPECIFICATION);

    let swept = nbspec(&fixture, &["validate", "proposals"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report.starts_with("validate: 0 passed, 1 failed (1 items)"),
        "{report}"
    );
    assert!(
        report.contains("- proposal add-broken: invalid (1 diagnostic)"),
        "{report}"
    );
    assert!(
        report.contains("proposals/add-broken/specifications/user-auth.md"),
        "{report}"
    );
    assert!(report.contains("no #### Scenario: block"), "{report}");
}

#[test]
fn artifacts_sweep_checks_durable_documents() {
    let fixture = Fixture::new();
    let specs = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&specs).unwrap();
    std::fs::write(specs.join("good.md"), GOOD_ARTIFACT).unwrap();
    std::fs::write(specs.join("bad.md"), BAD_ARTIFACT).unwrap();
    let designs = fixture.project_root().join("documentation/designs");
    std::fs::create_dir_all(&designs).unwrap();
    std::fs::write(designs.join("empty.md"), "").unwrap();

    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report.starts_with("validate: 1 passed, 2 failed (3 items)"),
        "{report}"
    );
    assert!(
        report.contains("- artifact documentation/designs/empty.md: invalid"),
        "{report}"
    );
    assert!(
        report.contains("document has no authored content"),
        "{report}"
    );
    assert!(
        report.contains(
            "- artifact documentation/specifications/bad.md: invalid"
        ),
        "{report}"
    );
    assert!(
        report.contains("documentation/specifications/bad.md:"),
        "{report}"
    );
    assert!(report.contains("no #### Scenario: block"), "{report}");
    assert!(
        report.contains(
            "- artifact documentation/specifications/good.md: valid"
        ),
        "{report}"
    );
}

#[test]
fn bare_validate_sweeps_both_collections() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha", SPECIFICATION);
    let specs = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&specs).unwrap();
    std::fs::write(specs.join("good.md"), GOOD_ARTIFACT).unwrap();

    let swept = nbspec(&fixture, &["validate"]);
    assert!(swept.status.success(), "{}", stderr_of(&swept));
    let output = stdout_of(&swept);
    assert!(
        output.starts_with("validate: 2 passed, 0 failed (2 items)"),
        "{output}"
    );
    assert!(output.contains("- proposal add-alpha: valid"), "{output}");
    assert!(
        output.contains(
            "- artifact documentation/specifications/good.md: valid"
        ),
        "{output}"
    );
}

#[test]
fn empty_proposals_sweep_succeeds_with_zero_totals() {
    let fixture = Fixture::new();
    let swept = nbspec(&fixture, &["validate", "proposals"]);
    assert!(swept.status.success(), "{}", stderr_of(&swept));
    assert!(
        stdout_of(&swept)
            .starts_with("validate: 0 passed, 0 failed (0 items)"),
        "{}",
        stdout_of(&swept)
    );
}

#[test]
fn missing_notebook_proposals_sweep_is_zero_items_without_creation() {
    let fixture = Fixture::new();
    let missing = fixture
        .notebook_path()
        .parent()
        .unwrap()
        .join("no-such-notebook");
    let swept = nbspec_with_notebook(
        &fixture,
        "no-such-notebook",
        &["validate", "proposals"],
    );
    assert!(swept.status.success(), "{}", stderr_of(&swept));
    assert!(
        stdout_of(&swept)
            .starts_with("validate: 0 passed, 0 failed (0 items)"),
        "{}",
        stdout_of(&swept)
    );
    assert!(!missing.exists(), "read must not create the notebook");
}

#[test]
fn missing_notebook_bare_validate_still_sweeps_artifacts() {
    let fixture = Fixture::new();
    let specs = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&specs).unwrap();
    std::fs::write(specs.join("good.md"), GOOD_ARTIFACT).unwrap();
    let missing = fixture
        .notebook_path()
        .parent()
        .unwrap()
        .join("no-such-notebook");

    let swept =
        nbspec_with_notebook(&fixture, "no-such-notebook", &["validate"]);
    assert!(swept.status.success(), "{}", stderr_of(&swept));
    let output = stdout_of(&swept);
    assert!(
        output.starts_with("validate: 1 passed, 0 failed (1 items)"),
        "{output}"
    );
    assert!(
        output.contains(
            "- artifact documentation/specifications/good.md: valid"
        ),
        "{output}"
    );
    assert!(!missing.exists(), "read must not create the notebook");
}

#[tokio::test]
async fn mcp_validate_target_matrix_and_sweep_payload() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha", SPECIFICATION);
    commit_notebook(&fixture);
    let mut harness = McpHarness::spawn(&fixture).await;

    // Sweep payload shape.
    let response = harness
        .call_tool(
            "validate",
            json!({"target": "proposals"})
                .as_object()
                .cloned()
                .expect("validate args object"),
        )
        .await;
    let result = assert_success(&response);
    let structured = result
        .get("structuredContent")
        .expect("sweep structuredContent");
    assert_eq!(structured["valid"], true);
    assert_eq!(structured["scope"], "proposals");
    assert_eq!(structured["total"], 1);
    assert_eq!(structured["passed"], 1);
    assert_eq!(structured["failed"], 0);
    assert_eq!(structured["results"][0]["kind"], "proposal");
    assert_eq!(structured["results"][0]["id"], "add-alpha");
    assert_eq!(structured["results"][0]["valid"], true);

    // Bare proposal_id without target refuses (migration required).
    let response = harness
        .call_tool(
            "validate",
            json!({"proposal_id": "add-alpha"})
                .as_object()
                .cloned()
                .expect("validate args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&response));
    assert!(text.contains("requires target proposal"), "{text}");

    // Proposal target without proposal_id refuses.
    let response = harness
        .call_tool(
            "validate",
            json!({"target": "proposal"})
                .as_object()
                .cloned()
                .expect("validate args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&response));
    assert!(text.contains("requires proposal_id"), "{text}");

    // proposal_id with a sweep target refuses.
    let response = harness
        .call_tool(
            "validate",
            json!({"target": "artifacts", "proposal_id": "add-alpha"})
                .as_object()
                .cloned()
                .expect("validate args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&response));
    assert!(
        text.contains("only accepted with target proposal"),
        "{text}"
    );

    // Explicit null target refuses as untyped.
    let response = harness
        .call_tool(
            "validate",
            json!({"target": null})
                .as_object()
                .cloned()
                .expect("validate args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&response));
    assert!(
        text.contains("must be proposal, proposals, or artifacts"),
        "{text}"
    );

    // Single proposal payload is unchanged.
    let response = harness
        .call_tool(
            "validate",
            json!({"target": "proposal", "proposal_id": "add-alpha"})
                .as_object()
                .cloned()
                .expect("validate args object"),
        )
        .await;
    let result = assert_success(&response);
    let structured = result
        .get("structuredContent")
        .expect("single structuredContent");
    assert_eq!(structured["valid"], true);
    assert_eq!(structured["proposal_id"], "add-alpha");
    assert_eq!(structured["documents_checked"], 2);
    assert_eq!(structured["structure"], "nbspec-default");
}

fn write_custom_structure(fixture: &Fixture, name: &str, body: &str) {
    let config_dir = fixture.configuration_directory();
    let structures = config_dir.join("structures");
    std::fs::create_dir_all(&structures).unwrap();
    std::fs::write(structures.join(format!("{name}.toml")), body).unwrap();
    let general = config_dir.join("general.toml");
    let current = std::fs::read_to_string(&general).unwrap();
    std::fs::write(
        &general,
        current.replace("\"nbspec-default\"", &format!("\"{name}\"")),
    )
    .unwrap();
}

#[test]
fn failed_artifact_inventory_retains_proposal_results_in_bare_mode() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha", SPECIFICATION);
    // A regular file occupies the specifications storage directory:
    // enumeration must fail closed, not report a silent zero.
    let docs = fixture.project_root().join("documentation");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("specifications"), "not a directory\n").unwrap();

    let swept = nbspec(&fixture, &["validate"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report.starts_with("validate: 1 passed, 1 failed (2 items)"),
        "{report}"
    );
    assert!(report.contains("- proposal add-alpha: valid"), "{report}");
    assert!(
        report.contains(
            "- artifact documentation/specifications/{artifact-id}.md: error"
        ),
        "{report}"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_storage_directory_fails_closed_not_zero() {
    // Escaping symlink: points at a directory outside the project
    // that even contains a matching document.
    let fixture = Fixture::new();
    let outside = fixture.home_dir().join("outside-specs");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("good.md"), GOOD_ARTIFACT).unwrap();
    let docs = fixture.project_root().join("documentation");
    std::fs::create_dir_all(&docs).unwrap();
    std::os::unix::fs::symlink(&outside, docs.join("specifications")).unwrap();

    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report.contains(
            "- artifact documentation/specifications/{artifact-id}.md: error"
        ),
        "{report}"
    );

    // Dangling symlink: same fail-closed outcome, never zero items.
    let fixture = Fixture::new();
    let docs = fixture.project_root().join("documentation");
    std::fs::create_dir_all(&docs).unwrap();
    std::os::unix::fs::symlink(
        docs.join("does-not-exist"),
        docs.join("specifications"),
    )
    .unwrap();
    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report.contains(
            "- artifact documentation/specifications/{artifact-id}.md: error"
        ),
        "{report}"
    );
}

#[test]
fn unsupported_template_and_overlap_fail_closed() {
    let fixture = Fixture::new();
    write_custom_structure(
        &fixture,
        "demo2",
        "\
name = \"demo2\"
version = 1

[[contracts]]
id = \"doc-contract\"
interpretation = \"proposal\"

[[artifacts]]
class-id = \"specifications\"
source = \"spec-parts\"
contract = \"doc-contract\"
storage.location = \"documentation/spec-parts/{proposal-id}/{artifact-id}.md\"
instruction = \"Write demo guidance.\"

[[artifacts]]
class-id = \"alpha\"
source = \"alpha\"
contract = \"doc-contract\"
storage.location = \"documentation/shared/{artifact-id}.md\"
instruction = \"Write demo guidance.\"

[[artifacts]]
class-id = \"beta\"
source = \"beta\"
contract = \"doc-contract\"
storage.location = \"documentation/shared/{artifact-id}.md\"
instruction = \"Write demo guidance.\"

[[proposal-parts]]
class-id = \"spec-parts\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"doc-contract\"

[[proposal-parts]]
class-id = \"alpha\"
storage.location = \"alpha/{artifact-id}.md\"
mode = \"integral\"
contract = \"doc-contract\"

[[proposal-parts]]
class-id = \"beta\"
storage.location = \"beta/{artifact-id}.md\"
mode = \"integral\"
contract = \"doc-contract\"
",
    );
    let shared = fixture.project_root().join("documentation/shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("x.md"), "authored content\n").unwrap();

    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report.contains("{proposal-id}"),
        "unsupported template must fail enumeration: {report}"
    );
    assert!(
        report.contains("- artifact documentation/shared/x.md: error"),
        "{report}"
    );
    assert!(report.contains("multiple artifact bindings"), "{report}");
}

#[test]
fn external_parser_and_validator_artifacts_fail_without_execution() {
    let fixture = Fixture::new();
    write_custom_structure(
        &fixture,
        "demo3",
        "\
name = \"demo3\"
version = 1

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[contracts]]
id = \"design-contract\"
interpretation = \"openspec-design\"
validator = \"vet\"

[[storage-profiles]]
id = \"ext\"
driver = \"mdx\"

[[artifacts]]
class-id = \"specifications\"
source = \"spec-parts\"
contract = \"spec-contract\"
storage.location = \"documentation/specifications/{artifact-id}.md\"
storage.profile = \"ext\"
instruction = \"Write demo guidance.\"

[[artifacts]]
class-id = \"designs\"
source = \"designs\"
contract = \"design-contract\"
storage.location = \"documentation/designs/{artifact-id}.md\"
instruction = \"Write demo guidance.\"

[[proposal-parts]]
class-id = \"spec-parts\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"

[[proposal-parts]]
class-id = \"designs\"
storage.location = \"designs/{artifact-id}.md\"
mode = \"integral\"
contract = \"design-contract\"
",
    );
    let specs = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&specs).unwrap();
    std::fs::write(specs.join("good.md"), GOOD_ARTIFACT).unwrap();
    let designs = fixture.project_root().join("documentation/designs");
    std::fs::create_dir_all(&designs).unwrap();
    std::fs::write(designs.join("note.md"), "# design\n\nContent.\n").unwrap();

    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report.starts_with("validate: 0 passed, 2 failed (2 items)"),
        "{report}"
    );
    assert!(report.contains("does not launch"), "{report}");
    assert!(report.contains("does not invoke"), "{report}");
}

#[test]
fn invalid_utf8_artifact_is_an_error_item() {
    let fixture = Fixture::new();
    let specs = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&specs).unwrap();
    std::fs::write(specs.join("bad.md"), [0xff, 0xfe, 0x00]).unwrap();

    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report
            .contains("- artifact documentation/specifications/bad.md: error"),
        "{report}"
    );
    assert!(report.contains("cannot read artifact document"), "{report}");
}

#[test]
fn filename_template_match_requires_real_artifact_id() {
    // Broad binding `{artifact-id}.md` plus narrow binding
    // `spec-{artifact-id}-draft.md`: `spec-draft.md` matches only
    // the broad binding (the narrow one's fixed prefix/suffix
    // would have to overlap), while `spec-x-draft.md` truly
    // matches both and is reported ambiguous exactly once.
    let fixture = Fixture::new();
    write_custom_structure(
        &fixture,
        "demo4",
        "\
name = \"demo4\"
version = 1

[[contracts]]
id = \"doc-contract\"
interpretation = \"proposal\"

[[artifacts]]
class-id = \"alpha\"
source = \"alpha\"
contract = \"doc-contract\"
storage.location = \"documentation/shared/{artifact-id}.md\"
instruction = \"Write demo guidance.\"

[[artifacts]]
class-id = \"beta\"
source = \"beta\"
contract = \"doc-contract\"
storage.location = \"documentation/shared/spec-{artifact-id}-draft.md\"
instruction = \"Write demo guidance.\"

[[proposal-parts]]
class-id = \"alpha\"
storage.location = \"alpha/{artifact-id}.md\"
mode = \"integral\"
contract = \"doc-contract\"

[[proposal-parts]]
class-id = \"beta\"
storage.location = \"beta/{artifact-id}.md\"
mode = \"integral\"
contract = \"doc-contract\"
",
    );
    let shared = fixture.project_root().join("documentation/shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("spec-draft.md"), "authored content\n")
        .unwrap();
    std::fs::write(shared.join("spec-x-draft.md"), "authored content\n")
        .unwrap();

    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(
        report
            .contains("- artifact documentation/shared/spec-draft.md: valid"),
        "overlap filename must stay a valid single (broad) match: {report}"
    );
    assert!(
        report.contains(
            "- artifact documentation/shared/spec-x-draft.md: error"
        ),
        "{report}"
    );
    assert!(report.contains("multiple artifact bindings"), "{report}");
    assert_eq!(
        report.matches("spec-x-draft.md").count(),
        1,
        "ambiguous file must be reported exactly once: {report}"
    );
}

#[test]
fn mixed_layout_namespace_refuses_at_load() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha", SPECIFICATION);
    let ns = fixture.notebook_path().join("proposals/add-alpha");
    // Old-layout control-plane file beside RECORD.md: mixed.
    std::fs::write(ns.join("meta.md"), "{}\n").unwrap();
    let shown = nbspec(&fixture, &["display", "status", "add-alpha"]);
    assert!(!shown.status.success(), "mixed layout must refuse");
    let report = format!("{}{}", stdout_of(&shown), stderr_of(&shown));
    assert!(report.contains("mixed notebook layout"), "{report}");
    assert!(report.contains("meta.md"), "{report}");
    std::fs::remove_file(ns.join("meta.md")).unwrap();

    // Old-title fallback todo beside RECORD.md: also mixed, so an
    // unchecked old checklist can never read as verified absence.
    std::fs::write(ns.join("notes.todo.md"), "# [x] work\n\n- [x] Done\n")
        .unwrap();
    let shown = nbspec(&fixture, &["display", "status", "add-alpha"]);
    assert!(!shown.status.success(), "mixed fallback must refuse");
    let report = format!("{}{}", stdout_of(&shown), stderr_of(&shown));
    assert!(report.contains("mixed notebook layout"), "{report}");
    assert!(report.contains("notes.todo.md"), "{report}");
    std::fs::remove_file(ns.join("notes.todo.md")).unwrap();

    // Preamble before the old title line: byte-level detection
    // anywhere in the file, not only the first line.
    std::fs::write(
        ns.join("preamble.todo.md"),
        "some preamble\n# [ ] work\n\n- [ ] Task\n",
    )
    .unwrap();
    let shown = display_alpha(&fixture);
    assert!(shown.contains("preamble.todo.md"), "{shown}");
    std::fs::remove_file(ns.join("preamble.todo.md")).unwrap();

    // Work title at the future canonical basename: still old
    // fallback evidence, never canonical tasks content.
    let tasks_path = ns.join("tasks.todo.md");
    let original_tasks = std::fs::read(&tasks_path).unwrap();
    std::fs::write(&tasks_path, b"# [ ] work\n\n- [ ] Task\n").unwrap();
    let shown = display_alpha(&fixture);
    assert!(shown.contains("tasks.todo.md"), "{shown}");
    std::fs::write(&tasks_path, &original_tasks).unwrap();

    // Invalid UTF-8 body with an ASCII work-title line: still
    // recognizable at the byte level, never verified absence.
    let mut bytes = b"# [ ] work\n\n- [ ] Task ".to_vec();
    bytes.push(0xff);
    bytes.push(b'\n');
    std::fs::write(ns.join("bad.todo.md"), bytes).unwrap();
    let shown = display_alpha(&fixture);
    assert!(shown.contains("bad.todo.md"), "{shown}");
}

fn display_alpha(fixture: &Fixture) -> String {
    let shown = nbspec(fixture, &["display", "status", "add-alpha"]);
    assert!(!shown.status.success(), "mixed layout must refuse");
    format!("{}{}", stdout_of(&shown), stderr_of(&shown))
}
