//! Block-addressed authoring verbs end-to-end: add/modify/
//! remove/rename/edit over specifications and designs, refusal
//! atomicity, aliased rendered addressing, MCP parity, and the
//! static format-pair preflight launch pins.

use serde_json::{Map, Value, json};

use super::harness::Fixture;
use super::lifecycle::{nbspec, stderr_of, stdout_of};
use super::mcp_client::McpHarness;

const SPEC_SEED: &str = "\
# widget

## Requirements

### Requirement: Existing widget
The system SHALL exist.

#### Scenario: Baseline
- **WHEN** the widget loads
- **THEN** it exists

### Requirement: Legacy widget
The system SHALL remain legacy.

#### Scenario: Baseline
- **WHEN** legacy loads
- **THEN** it remains
";

pub(super) const DESIGN_SEED: &str = "\
# living

## Context

Original context.

## Decisions

Original decisions.
";

pub(super) fn create_proposal(fixture: &Fixture, proposal_id: &str) {
    let created = nbspec(fixture, &["create", proposal_id, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
}

pub(super) fn seed_spec(fixture: &Fixture) {
    let dir = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("widget.md"), SPEC_SEED).unwrap();
}

pub(super) fn seed_design(fixture: &Fixture) {
    let dir = fixture.project_root().join("documentation/designs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("living.md"), DESIGN_SEED).unwrap();
}

pub(super) fn delta_note(
    fixture: &Fixture,
    proposal_id: &str,
    rel: &str,
) -> String {
    std::fs::read_to_string(
        fixture
            .notebook_path()
            .join("proposals")
            .join(proposal_id)
            .join(rel),
    )
    .unwrap()
}

pub(super) fn write_body(fixture: &Fixture, name: &str, body: &str) -> String {
    let path = fixture.project_root().join(name);
    std::fs::write(&path, body).unwrap();
    path.to_string_lossy().into_owned()
}

pub(super) const RETRY_BODY: &str = "\
### Requirement: Widget retries
The system SHALL retry failed operations up to three times.

#### Scenario: Transient failure recovers
- **WHEN** the first attempt fails
- **THEN** the operation succeeds on retry
";

#[test]
fn add_creates_spec_note_then_edit_updates_in_place() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "add-retries");
    seed_spec(&fixture);
    let body = write_body(&fixture, "retry.md", RETRY_BODY);
    let added = nbspec(
        &fixture,
        &[
            "add",
            "add-retries",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body-file",
            &body,
        ],
    );
    assert!(added.status.success(), "{}", stderr_of(&added));
    let note = delta_note(&fixture, "add-retries", "specifications/widget.md");
    assert!(note.contains("# widget"), "{note}");
    assert!(note.contains("## ADDED Requirements"), "{note}");
    assert!(note.contains("### Requirement: Widget retries"), "{note}");

    let differences = nbspec(
        &fixture,
        &["display", "differences", "--names-only", "add-retries"],
    );
    assert!(differences.status.success(), "{}", stderr_of(&differences));
    assert!(
        stdout_of(&differences).contains("Widget retries"),
        "{}",
        stdout_of(&differences)
    );

    let v2 = write_body(
        &fixture,
        "retry-v2.md",
        &RETRY_BODY.replace("three times", "five times"),
    );
    let edited = nbspec(
        &fixture,
        &[
            "edit",
            "add-retries",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body-file",
            &v2,
        ],
    );
    assert!(edited.status.success(), "{}", stderr_of(&edited));
    let note = delta_note(&fixture, "add-retries", "specifications/widget.md");
    assert!(note.contains("five times"), "{note}");
    assert!(note.contains("## ADDED Requirements"), "{note}");
    assert!(!note.contains("three times"), "{note}");
}

#[test]
fn existence_refusals_write_nothing() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "add-existing");
    seed_spec(&fixture);
    let body = write_body(&fixture, "existing.md", RETRY_BODY);
    let refused = nbspec(
        &fixture,
        &[
            "add",
            "add-existing",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Existing widget",
            "--body-file",
            &body,
        ],
    );
    assert!(!refused.status.success(), "existing unit must refuse add");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("already exists"), "{stderr}");
    assert!(
        !fixture
            .notebook_path()
            .join("proposals/add-existing/specifications/widget.md")
            .exists(),
        "refusal must not create the note"
    );

    // A second verb on an already-deltaed unit refuses naming edit.
    let added = nbspec(
        &fixture,
        &[
            "add",
            "add-existing",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body-file",
            &body,
        ],
    );
    assert!(added.status.success(), "{}", stderr_of(&added));
    let before =
        delta_note(&fixture, "add-existing", "specifications/widget.md");
    let second = nbspec(
        &fixture,
        &[
            "modify",
            "add-existing",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body-file",
            &body,
        ],
    );
    assert!(!second.status.success());
    assert!(
        stderr_of(&second).contains("edit"),
        "{}",
        stderr_of(&second)
    );
    assert_eq!(
        delta_note(&fixture, "add-existing", "specifications/widget.md"),
        before,
        "refused verb leaves note bytes unchanged"
    );
}

#[test]
fn modify_design_section_encodes_nested_shift() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "revise-design");
    seed_design(&fixture);
    let body = write_body(
        &fixture,
        "decisions.md",
        "\
## Decisions

Revised decisions.

### Trade-off note

Because reasons.
",
    );
    let modified = nbspec(
        &fixture,
        &[
            "modify",
            "revise-design",
            "--document",
            "designs/living.md",
            "--unit",
            "Decisions",
            "--body-file",
            &body,
        ],
    );
    assert!(modified.status.success(), "{}", stderr_of(&modified));
    let note = delta_note(&fixture, "revise-design", "designs/living.md");
    assert!(note.contains("## MODIFIED Sections"), "{note}");
    assert!(note.contains("#### Decisions"), "{note}");
    assert!(note.contains("##### Trade-off note"), "{note}");

    let preview = nbspec(&fixture, &["render", "revise-design", "--diff"]);
    assert!(preview.status.success(), "{}", stderr_of(&preview));
    let out = stdout_of(&preview);
    assert!(out.contains("### Trade-off note"), "{out}");
    assert!(out.contains("Revised decisions."), "{out}");
}

#[test]
fn remove_rationale_smuggling_refuses_then_fenced_lookalike_passes() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "remove-legacy");
    seed_spec(&fixture);
    let smuggled = nbspec(
        &fixture,
        &[
            "remove",
            "remove-legacy",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--body",
            "Superseded.\n\n### Requirement: Existing widget",
        ],
    );
    assert!(!smuggled.status.success(), "smuggled removal must refuse");
    assert!(
        !fixture
            .notebook_path()
            .join("proposals/remove-legacy/specifications/widget.md")
            .exists(),
        "refusal creates no note"
    );

    let fenced = nbspec(
        &fixture,
        &[
            "remove",
            "remove-legacy",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--body",
            "Superseded. Example of the old shape:\n\n```\n### Requirement: Existing widget\n```\n",
        ],
    );
    assert!(fenced.status.success(), "{}", stderr_of(&fenced));
    let note =
        delta_note(&fixture, "remove-legacy", "specifications/widget.md");
    assert!(note.contains("## REMOVED Requirements"), "{note}");
    assert!(note.contains("### Requirement: Legacy widget"), "{note}");
    assert!(
        note.contains("```\n### Requirement: Existing widget\n```"),
        "{note}"
    );
}

#[test]
fn rename_then_edit_destination_and_occupied_refusal() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "rename-widget");
    seed_spec(&fixture);
    let occupied = nbspec(
        &fixture,
        &[
            "rename",
            "rename-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--to",
            "Existing widget",
        ],
    );
    assert!(!occupied.status.success(), "occupied destination refuses");
    assert!(
        !fixture
            .notebook_path()
            .join("proposals/rename-widget/specifications/widget.md")
            .exists()
    );

    let renamed = nbspec(
        &fixture,
        &[
            "rename",
            "rename-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--to",
            "Modern widget",
        ],
    );
    assert!(renamed.status.success(), "{}", stderr_of(&renamed));
    let retargeted = nbspec(
        &fixture,
        &[
            "edit",
            "rename-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--to",
            "Current widget",
        ],
    );
    assert!(retargeted.status.success(), "{}", stderr_of(&retargeted));
    let note =
        delta_note(&fixture, "rename-widget", "specifications/widget.md");
    assert!(
        note.contains("FROM: ### Requirement: Legacy widget"),
        "{note}"
    );
    assert!(
        note.contains("TO: ### Requirement: Current widget"),
        "{note}"
    );
    assert!(!note.contains("Modern widget"), "{note}");
}

#[test]
fn ambiguous_hand_authored_overlap_refuses_edit() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "overlap-widget");
    seed_spec(&fixture);
    let dir = fixture
        .notebook_path()
        .join("proposals/overlap-widget/specifications");
    std::fs::write(
        dir.join("widget.md"),
        "\
# widget

## RENAMED Requirements

FROM: ### Requirement: Legacy widget
TO: ### Requirement: Modern widget

## ADDED Requirements

### Requirement: Legacy widget
The system SHALL be reborn.

#### Scenario: Rebirth
- **WHEN** it returns
- **THEN** it lives
",
    )
    .unwrap();
    let before = std::fs::read(dir.join("widget.md")).unwrap();
    let refused = nbspec(
        &fixture,
        &[
            "edit",
            "overlap-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--body",
            "### Requirement: Legacy widget\nThe system SHALL change.\n\n#### Scenario: Rebirth\n- **WHEN** it returns\n- **THEN** it lives\n",
        ],
    );
    assert!(!refused.status.success(), "ambiguous edit must refuse");
    assert!(
        stderr_of(&refused).contains("ambiguous"),
        "{}",
        stderr_of(&refused)
    );
    assert_eq!(std::fs::read(dir.join("widget.md")).unwrap(), before);
}

#[test]
fn missing_proposal_and_integral_document_refuse() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "present-one");
    let missing = nbspec(
        &fixture,
        &[
            "add",
            "no-such-proposal",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(!missing.status.success());
    assert!(
        stderr_of(&missing).contains("no-such-proposal"),
        "{}",
        stderr_of(&missing)
    );
    assert!(
        !fixture
            .notebook_path()
            .join("proposals/no-such-proposal")
            .exists(),
        "missing proposal must not be created"
    );

    let integral = nbspec(
        &fixture,
        &[
            "add",
            "present-one",
            "--document",
            "summary.md",
            "--unit",
            "Why",
            "--body",
            "text",
        ],
    );
    assert!(!integral.status.success());
    assert!(
        stderr_of(&integral).contains("integral"),
        "{}",
        stderr_of(&integral)
    );
}

#[test]
fn aliased_source_resolves_by_rendered_path() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "alias-widget");
    seed_spec(&fixture);
    let dir = fixture
        .notebook_path()
        .join("proposals/alias-widget/specifications");
    std::fs::write(
        dir.join("my_widget.md"),
        "\
# my_widget

## ADDED Requirements

### Requirement: Aliased unit
The system SHALL alias.

#### Scenario: Alias
- **WHEN** addressed
- **THEN** it resolves
",
    )
    .unwrap();
    let edited = nbspec(
        &fixture,
        &[
            "edit",
            "alias-widget",
            "--document",
            "specifications/my-widget.md",
            "--unit",
            "Aliased unit",
            "--body",
            "### Requirement: Aliased unit\nThe system SHALL alias harder.\n\n#### Scenario: Alias\n- **WHEN** addressed\n- **THEN** it resolves\n",
        ],
    );
    assert!(edited.status.success(), "{}", stderr_of(&edited));
    let note = std::fs::read_to_string(dir.join("my_widget.md")).unwrap();
    assert!(note.contains("alias harder"), "{note}");
}

#[test]
fn crlf_note_without_final_newline_preserves_bytes() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "crlf-widget");
    seed_spec(&fixture);
    let dir = fixture
        .notebook_path()
        .join("proposals/crlf-widget/specifications");
    let original = "# widget\r\n\r\n## ADDED Requirements\r\n\r\n### Requirement: Widget retries\r\nThe system SHALL retry.\r\n\r\n#### Scenario: Recover\r\n- **WHEN** first fails\r\n- **THEN** retry wins";
    std::fs::write(dir.join("widget.md"), original).unwrap();
    // Commit the hand-written notebook bytes via any CLI verb.
    let committed = nbspec(&fixture, &["display", "status", "crlf-widget"]);
    assert!(committed.status.success(), "{}", stderr_of(&committed));

    let edited = nbspec(
        &fixture,
        &[
            "edit",
            "crlf-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            "### Requirement: Widget retries\nThe system SHALL retry twice.\n\n#### Scenario: Recover\n- **WHEN** first fails\n- **THEN** retry wins\n",
        ],
    );
    assert!(edited.status.success(), "{}", stderr_of(&edited));
    let after = std::fs::read(dir.join("widget.md")).unwrap();
    let text = String::from_utf8_lossy(&after);
    assert!(text.contains("retry twice"), "{text}");
    assert!(text.contains("\r\n"), "CRLF preserved: {text:?}");
    assert!(!text.ends_with('\n'), "no final newline added: {text:?}");
    assert!(text.starts_with("# widget\r\n"), "{text:?}");
}

#[test]
fn body_file_sources_agree_and_conflict_refuses() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "sources-widget");
    seed_spec(&fixture);
    let stdin_run = run_with_stdin(
        &fixture,
        &[
            "add",
            "sources-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body-file",
            "-",
        ],
        RETRY_BODY,
    );
    assert!(stdin_run.status.success(), "{}", stderr_of(&stdin_run));

    let conflict = nbspec(
        &fixture,
        &[
            "add",
            "sources-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Another unit",
            "--body",
            RETRY_BODY,
            "--body-file",
            "-",
        ],
    );
    assert!(
        !conflict.status.success(),
        "body sources conflict must refuse"
    );
}

fn run_with_stdin(
    fixture: &Fixture,
    arguments: &[&str],
    stdin: &str,
) -> std::process::Output {
    use std::io::Write as _;
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .args(["--notebook", fixture.notebook()])
        .args(arguments)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn result_of(response: &Value) -> &Value {
    response
        .get("result")
        .unwrap_or_else(|| panic!("expected result in response: {response}"))
}

pub(super) fn assert_mcp_success(response: &Value) -> &Value {
    let result = result_of(response);
    assert!(
        result.get("isError").and_then(Value::as_bool) != Some(true),
        "expected success; got error result: {response}"
    );
    result
}

fn assert_mcp_error(response: &Value) {
    let result = result_of(response);
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "expected isError=true in result: {response}"
    );
}

#[tokio::test]
async fn mcp_authoring_tools_round_trip() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "add-mcp-authoring");
    seed_spec(&fixture);
    let mut harness = McpHarness::spawn(&fixture).await;

    let add_args = json!({
        "proposal_id": "add-mcp-authoring",
        "document": "specifications/widget.md",
        "unit": "Widget retries",
        "body": RETRY_BODY,
    })
    .as_object()
    .unwrap()
    .clone();
    let added = harness.call_tool("add", add_args).await;
    assert_mcp_success(&added);

    // Second verb on the deltaed unit refuses (edit is the path).
    let modify_args = json!({
        "proposal_id": "add-mcp-authoring",
        "document": "specifications/widget.md",
        "unit": "Widget retries",
        "body": RETRY_BODY,
    })
    .as_object()
    .unwrap()
    .clone();
    let refused = harness.call_tool("modify", modify_args).await;
    assert_mcp_error(&refused);

    // Explicit null body refuses as untyped.
    let mut null_args: Map<String, Value> = json!({
        "proposal_id": "add-mcp-authoring",
        "document": "specifications/widget.md",
        "unit": "Widget timeouts",
    })
    .as_object()
    .unwrap()
    .clone();
    null_args.insert("body".to_string(), Value::Null);
    let nulled = harness.call_tool("add", null_args).await;
    assert_mcp_error(&nulled);

    // Edit replaces in place over MCP too.
    let edit_args = json!({
        "proposal_id": "add-mcp-authoring",
        "document": "specifications/widget.md",
        "unit": "Widget retries",
        "body": RETRY_BODY.replace("three times", "seven times"),
    })
    .as_object()
    .unwrap()
    .clone();
    let edited = harness.call_tool("edit", edit_args).await;
    assert_mcp_success(&edited);
    let note =
        delta_note(&fixture, "add-mcp-authoring", "specifications/widget.md");
    assert!(note.contains("seven times"), "{note}");
}
