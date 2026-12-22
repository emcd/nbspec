//! Display view tests: the `status`/`instructions` split, the
//! `--include-contents` rename, and the MCP display argument
//! matrix (view/part_id/include_contents presence, legacy `full`
//! refusal).

use serde_json::{Value, json};

use super::harness::Fixture;
use super::lifecycle::{
    CHANGE_ID, nbspec, nbspec_with_notebook, stderr_of, stdout_of,
};
use super::mcp_client::McpHarness;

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
fn cli_display_instructions_prints_declared_guidance() {
    let fixture = Fixture::new();
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    let instructed = nbspec(
        &fixture,
        &["display", "instructions", CHANGE_ID, "specifications"],
    );
    assert!(instructed.status.success(), "{}", stderr_of(&instructed));
    let output = stdout_of(&instructed);
    assert!(output.contains("## specifications"), "{output}");
    assert!(
        output.contains("Write one specification note per capability"),
        "{output}"
    );

    // Status without contents omits note bodies; with contents it
    // includes the scaffolded placeholder text.
    let status = nbspec(&fixture, &["display", "status", CHANGE_ID]);
    assert!(status.status.success(), "{}", stderr_of(&status));
    assert!(
        !stdout_of(&status).contains("Draft the summary"),
        "status without contents must omit note bodies"
    );
    let full_status = nbspec(
        &fixture,
        &["display", "status", "--include-contents", CHANGE_ID],
    );
    assert!(full_status.status.success(), "{}", stderr_of(&full_status));
    assert!(
        stdout_of(&full_status).contains("Draft the summary"),
        "status --include-contents must include note bodies"
    );
}

#[test]
fn cli_display_refusals_name_the_problem() {
    let fixture = Fixture::new();
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    // No bare display form survives the split.
    let bare = nbspec(&fixture, &["display", CHANGE_ID]);
    assert!(!bare.status.success(), "bare display must refuse");

    // --full is gone with no compatibility path.
    let legacy = nbspec(&fixture, &["display", "status", "--full", CHANGE_ID]);
    assert!(!legacy.status.success(), "--full must refuse");

    // Unknown proposal part refuses naming the id.
    let unknown =
        nbspec(&fixture, &["display", "instructions", CHANGE_ID, "bogus"]);
    assert!(!unknown.status.success(), "unknown part must refuse");
    let message = format!("{}{}", stdout_of(&unknown), stderr_of(&unknown));
    assert!(message.contains("bogus"), "{message}");
}

#[tokio::test]
async fn mcp_display_argument_matrix_refuses_incompatible_inputs() {
    let fixture = Fixture::new();
    let mut harness = McpHarness::spawn(&fixture).await;
    let created = harness
        .call_tool(
            "create",
            json!({"proposal_id": CHANGE_ID, "title": "Demo"})
                .as_object()
                .cloned()
                .expect("create args object"),
        )
        .await;
    assert_success(&created);

    // Happy path: instructions for a paired part.
    let instructed = harness
        .call_tool(
            "display",
            json!({
                "proposal_id": CHANGE_ID,
                "view": "instructions",
                "part_id": "specifications",
            })
            .as_object()
            .cloned()
            .expect("display args object"),
        )
        .await;
    let result = assert_success(&instructed);
    let structured = result
        .get("structuredContent")
        .expect("instructions structuredContent");
    assert_eq!(structured["part_id"], "specifications");
    assert_eq!(structured["artifact_id"], "specifications");
    assert!(
        structured["instruction"]
            .as_str()
            .expect("instruction string")
            .contains("Write one specification note per capability"),
        "{structured}"
    );

    // Missing part_id on instructions refuses.
    let missing = harness
        .call_tool(
            "display",
            json!({"proposal_id": CHANGE_ID, "view": "instructions"})
                .as_object()
                .cloned()
                .expect("display args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&missing));
    assert!(text.contains("requires part_id"), "{text}");

    // part_id on the status view refuses instead of being ignored.
    let status_part = harness
        .call_tool(
            "display",
            json!({"proposal_id": CHANGE_ID, "part_id": "specifications"})
                .as_object()
                .cloned()
                .expect("display args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&status_part));
    assert!(
        text.contains("only accepted with view instructions"),
        "{text}"
    );

    // Explicit include_contents (even false) on instructions refuses.
    let contents = harness
        .call_tool(
            "display",
            json!({
                "proposal_id": CHANGE_ID,
                "view": "instructions",
                "part_id": "specifications",
                "include_contents": false,
            })
            .as_object()
            .cloned()
            .expect("display args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&contents));
    assert!(text.contains("only accepted with view status"), "{text}");

    // Legacy full is refused at the schema boundary, not ignored.
    let legacy = harness
        .call_tool(
            "display",
            json!({"proposal_id": CHANGE_ID, "full": true})
                .as_object()
                .cloned()
                .expect("display args object"),
        )
        .await;
    let text = first_text(assert_tool_error(&legacy));
    assert!(text.contains("unknown field `full`"), "{text}");
}
/// Missing note/folder must classify as absence (ready/empty), not
/// unreadable, on both short and status display with contents.
///
/// Non-not-found → unreadable classification is locked by unit tests
/// of `classify_note_content` / `classify_folder_listing` with
/// synthetic `CommandFailed` payloads. Real-nb injection is not
/// reliable on nb 7.24.0: `nb show` can serve deleted paths from git,
/// directory-as-note can still resolve authored content, chmod is
/// ignored for show via git, and `nb ls` exits 0 with `0 items` on
/// unreadable directories.
#[test]
fn display_classifies_missing_note_and_folder_as_absence() {
    let fixture = Fixture::new();

    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    let change_directory =
        fixture.notebook_path().join("proposals").join(CHANGE_ID);

    // --- missing note: delete summary.md ---
    std::fs::remove_file(change_directory.join("summary.md")).unwrap();
    let displayed = nbspec(&fixture, &["display", "status", CHANGE_ID]);
    assert!(displayed.status.success(), "{}", stderr_of(&displayed));
    let output = stdout_of(&displayed);
    assert!(
        output.contains("- summary: ready to author"),
        "missing proposal must be ready, not unreadable: {output}"
    );
    assert!(
        !output.contains("unreadable"),
        "missing must not report unreadable: {output}"
    );

    // --- missing folder: remove specifications/ ---
    let specs = change_directory.join("specifications");
    if specs.exists() {
        std::fs::remove_dir_all(&specs).unwrap();
    }
    let full_missing = nbspec(
        &fixture,
        &["display", "status", "--include-contents", CHANGE_ID],
    );
    assert!(
        full_missing.status.success(),
        "{}",
        stderr_of(&full_missing)
    );
    let full_missing_out = stdout_of(&full_missing);
    assert!(
        full_missing_out.contains("## specifications/")
            && full_missing_out.contains("(empty)"),
        "missing folder must render (empty): {full_missing_out}"
    );
    assert!(
        !full_missing_out.contains("(unreadable:"),
        "missing folder must not be unreadable: {full_missing_out}"
    );
    assert!(
        full_missing_out.contains("(missing)")
            || full_missing_out.contains("## proposal"),
        "full display must tolerate missing proposal note: {full_missing_out}"
    );
}

#[tokio::test]
async fn mcp_display_null_arguments_refuse_as_untyped() {
    let fixture = Fixture::new();
    let mut harness = McpHarness::spawn(&fixture).await;
    let created = harness
        .call_tool(
            "create",
            json!({"proposal_id": CHANGE_ID, "title": "Demo"})
                .as_object()
                .cloned()
                .expect("create args object"),
        )
        .await;
    assert_success(&created);

    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"proposal_id": CHANGE_ID, "view": null}),
            "view must be status or instructions",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "instructions",
                "part_id": null,
            }),
            "part_id must be a string",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "instructions",
                "part_id": "specifications",
                "include_contents": null,
            }),
            "only accepted with view status",
        ),
        (
            json!({"proposal_id": CHANGE_ID, "part_id": null}),
            "only accepted with view instructions",
        ),
    ];
    for (args, fragment) in cases {
        let response = harness
            .call_tool(
                "display",
                args.as_object().cloned().expect("display args object"),
            )
            .await;
        let text = first_text(assert_tool_error(&response));
        assert!(text.contains(fragment), "{fragment} in: {text}");
    }
}

const DEMO_STRUCTURE_TOML: &str = "\
name = \"demo\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"proposal\"

[[artifacts]]
class-id = \"proposal\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true
instruction = \"Write the demo proposal.\"

[[artifacts]]
class-id = \"specifications\"
source = \"spec-parts\"
contract = \"proposal-contract\"
storage.location = \"documentation/specifications/{artifact-id}.md\"
instruction = \"\"\"
    indented code line

Write demo specifications.
\"\"\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"spec-parts\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"notes\"
storage.location = \"notes.md\"
mode = \"integral\"
contract = \"proposal-contract\"
";

#[tokio::test]
async fn custom_structure_instructions_payloads_are_exact() {
    let fixture = Fixture::new();
    let config_dir = fixture.configuration_directory();
    let structures = config_dir.join("structures");
    std::fs::create_dir_all(&structures).unwrap();
    std::fs::write(structures.join("demo.toml"), DEMO_STRUCTURE_TOML).unwrap();
    let general = config_dir.join("general.toml");
    let body = std::fs::read_to_string(&general).unwrap();
    std::fs::write(&general, body.replace("\"nbspec-default\"", "\"demo\""))
        .unwrap();

    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    // Instruction text returns verbatim, leading indentation kept.
    let instructed = nbspec(
        &fixture,
        &["display", "instructions", CHANGE_ID, "spec-parts"],
    );
    assert!(instructed.status.success(), "{}", stderr_of(&instructed));
    let output = stdout_of(&instructed);
    assert!(output.contains("    indented code line"), "{output:?}");

    let mut harness = McpHarness::spawn(&fixture).await;
    let response = harness
        .call_tool(
            "display",
            json!({
                "proposal_id": CHANGE_ID,
                "view": "instructions",
                "part_id": "spec-parts",
            })
            .as_object()
            .cloned()
            .expect("display args object"),
        )
        .await;
    let result = assert_success(&response);
    let structured = result
        .get("structuredContent")
        .expect("instructions structuredContent");
    assert_eq!(structured["part_id"], "spec-parts");
    assert_eq!(structured["artifact_id"], "specifications");
    assert!(structured["description"].is_null(), "{structured}");
    assert_eq!(
        structured["instruction"],
        "    indented code line\n\nWrite demo specifications.\n"
    );
    assert_eq!(structured["requires"], json!([]));

    // Unpaired part: exact null/empty payload.
    let response = harness
        .call_tool(
            "display",
            json!({
                "proposal_id": CHANGE_ID,
                "view": "instructions",
                "part_id": "notes",
            })
            .as_object()
            .cloned()
            .expect("display args object"),
        )
        .await;
    let result = assert_success(&response);
    let structured = result
        .get("structuredContent")
        .expect("instructions structuredContent");
    assert_eq!(structured["part_id"], "notes");
    assert!(structured["artifact_id"].is_null(), "{structured}");
    assert!(structured["description"].is_null(), "{structured}");
    assert!(structured["instruction"].is_null(), "{structured}");
    assert_eq!(structured["requires"], json!([]));
}

#[test]
fn display_missing_notebook_reports_proposal_not_found_without_creation() {
    let fixture = Fixture::new();
    let missing = fixture
        .notebook_path()
        .parent()
        .unwrap()
        .join("no-such-notebook");
    for arguments in [
        &["display", "status", "add-sample"][..],
        &["display", "instructions", "add-sample", "summary"][..],
    ] {
        let shown =
            nbspec_with_notebook(&fixture, "no-such-notebook", arguments);
        assert!(!shown.status.success(), "{}", stdout_of(&shown));
        let combined = format!("{}{}", stdout_of(&shown), stderr_of(&shown));
        assert!(
            combined.contains(
                "proposal not found in notebook no-such-notebook: add-sample"
            ),
            "{combined}"
        );
        assert!(
            !missing.exists(),
            "display read must not create the notebook"
        );
    }
}

#[test]
fn status_with_contents_lists_folders_and_files_together() {
    let fixture = Fixture::new();
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let namespace = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    // Designs scope holds only a subfolder: the listing must
    // render the folder entry, not (empty).
    let nested = namespace.join("designs/nested");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("notes.md"), "# Nested design\n").unwrap();
    // Specifications scope mixes files and a subfolder.
    let specs = namespace.join("specifications");
    std::fs::write(specs.join("aaa.md"), "# Aaa\n").unwrap();
    std::fs::write(specs.join("mmm.md"), "# Mmm\n").unwrap();
    let inner = specs.join("zzz-dir");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(inner.join("inner.md"), "# Inner\n").unwrap();

    let shown = nbspec(
        &fixture,
        &["display", "status", "--include-contents", CHANGE_ID],
    );
    assert!(shown.status.success(), "{}", stderr_of(&shown));
    let output = stdout_of(&shown);
    let designs_at = output.find("## designs/").unwrap_or_else(|| {
        panic!("designs listing section missing: {output}")
    });
    let designs_end = output[designs_at + 1..]
        .find("\n## ")
        .map(|offset| designs_at + 1 + offset)
        .unwrap_or(output.len());
    let designs_section = &output[designs_at..designs_end];
    assert!(
        designs_section.contains("designs/nested"),
        "folders-only scope must list the folder entry: {output}"
    );
    assert!(
        !designs_section.contains("(empty)"),
        "folders-only scope must not render (empty): {output}"
    );
    let aaa = output
        .find("specifications/aaa.md")
        .unwrap_or_else(|| panic!("aaa entry missing: {output}"));
    let mmm = output
        .find("specifications/mmm.md")
        .unwrap_or_else(|| panic!("mmm entry missing: {output}"));
    let zzz = output
        .find("specifications/zzz-dir")
        .unwrap_or_else(|| panic!("zzz-dir entry missing: {output}"));
    assert!(
        aaa < mmm && mmm < zzz,
        "mixed entries must interleave in lexical path order: {output}"
    );
}

const DIFFERENCES_SPEC: &str = "\
# alpha

## ADDED Requirements

### Requirement: Alpha Feature
The system SHALL alpha.

#### Scenario: Alpha works
- **WHEN** alpha
- **THEN** alpha done

## MODIFIED Requirements

### Requirement: Beta Feature
The system SHALL beta differently.

#### Scenario: Beta works
- **WHEN** beta
- **THEN** beta done

## REMOVED Requirements

### Requirement: Gamma Feature

## RENAMED Requirements

- FROM: `### Requirement: Old Name`
- TO: `### Requirement: New Name`
";

fn author_differences_change(fixture: &Fixture) {
    let created = nbspec(fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("summary.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve differences.\n");
    std::fs::write(dir.join("summary.md"), proposal).unwrap();
    std::fs::write(dir.join("specifications/alpha.md"), DIFFERENCES_SPEC)
        .unwrap();
    std::fs::write(
        dir.join("designs/note.md"),
        "# note\n\n## ADDED Requirements\n\n### Requirement: Not A Delta\nThe system SHALL not appear.\n",
    )
    .unwrap();
}

#[test]
fn cli_differences_lists_operations_per_document() {
    let fixture = Fixture::new();
    author_differences_change(&fixture);

    let listed = nbspec(&fixture, &["display", "differences", CHANGE_ID]);
    assert!(listed.status.success(), "{}", stderr_of(&listed));
    let output = stdout_of(&listed);
    assert!(output.contains("(4)"), "{output}");
    assert!(
        output.contains(
            "## specifications/alpha.md -> \
             documentation/specifications/alpha.md"
        ),
        "{output}"
    );
    assert!(output.contains("- added: Alpha Feature"), "{output}");
    assert!(output.contains("- modified: Beta Feature"), "{output}");
    assert!(output.contains("- removed: Gamma Feature"), "{output}");
    assert!(
        output.contains("- renamed: Old Name -> New Name"),
        "{output}"
    );
    assert!(output.contains("The system SHALL alpha."), "{output}");
    assert!(
        !output.contains("Not A Delta"),
        "integral parts never appear: {output}"
    );

    // Names-only lists operations and names without bodies.
    let names = nbspec(
        &fixture,
        &["display", "differences", "--names-only", CHANGE_ID],
    );
    assert!(names.status.success(), "{}", stderr_of(&names));
    let names_out = stdout_of(&names);
    assert!(names_out.contains("- added: Alpha Feature"), "{names_out}");
    assert!(
        !names_out.contains("The system SHALL alpha"),
        "names-only omits bodies: {names_out}"
    );
    assert!(
        !names_out.contains("Alpha works"),
        "names-only omits nested detail: {names_out}"
    );
}

#[test]
fn cli_differences_unit_selection_and_refusals() {
    let fixture = Fixture::new();
    author_differences_change(&fixture);

    let one = nbspec(
        &fixture,
        &[
            "display",
            "differences",
            "--unit",
            "Alpha Feature",
            CHANGE_ID,
        ],
    );
    assert!(one.status.success(), "{}", stderr_of(&one));
    let one_out = stdout_of(&one);
    assert!(one_out.contains("(1)"), "{one_out}");
    assert!(one_out.contains("- added: Alpha Feature"), "{one_out}");
    assert!(!one_out.contains("Beta Feature"), "{one_out}");

    // Renamed entries select by either side.
    let renamed = nbspec(
        &fixture,
        &["display", "differences", "--unit", "New Name", CHANGE_ID],
    );
    assert!(renamed.status.success(), "{}", stderr_of(&renamed));
    assert!(
        stdout_of(&renamed).contains("- renamed: Old Name -> New Name"),
        "{}",
        stdout_of(&renamed)
    );

    // Unknown unit and unknown document refuse naming the value.
    let unknown_unit = nbspec(
        &fixture,
        &["display", "differences", "--unit", "Nope", CHANGE_ID],
    );
    assert!(!unknown_unit.status.success(), "unknown unit must refuse");
    let message =
        format!("{}{}", stdout_of(&unknown_unit), stderr_of(&unknown_unit));
    assert!(message.contains("Nope"), "{message}");

    let unknown_doc = nbspec(
        &fixture,
        &[
            "display",
            "differences",
            "--document",
            "specifications/ghost.md",
            CHANGE_ID,
        ],
    );
    assert!(
        !unknown_doc.status.success(),
        "unknown document must refuse"
    );
    let message =
        format!("{}{}", stdout_of(&unknown_doc), stderr_of(&unknown_doc));
    assert!(message.contains("specifications/ghost.md"), "{message}");
    assert!(message.contains("specifications/alpha.md"), "{message}");

    // A second document carrying the same unit name makes the
    // unscoped selection ambiguous; --document disambiguates.
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::write(
        dir.join("specifications/other.md"),
        "# other\n\n## ADDED Requirements\n\n### Requirement: Alpha Feature\nThe system SHALL also alpha.\n",
    )
    .unwrap();
    let ambiguous = nbspec(
        &fixture,
        &[
            "display",
            "differences",
            "--unit",
            "Alpha Feature",
            CHANGE_ID,
        ],
    );
    assert!(!ambiguous.status.success(), "ambiguous unit must refuse");
    let message =
        format!("{}{}", stdout_of(&ambiguous), stderr_of(&ambiguous));
    assert!(message.contains("specifications/alpha.md"), "{message}");
    assert!(message.contains("specifications/other.md"), "{message}");

    let narrowed = nbspec(
        &fixture,
        &[
            "display",
            "differences",
            "--document",
            "specifications/other.md",
            "--unit",
            "Alpha Feature",
            CHANGE_ID,
        ],
    );
    assert!(narrowed.status.success(), "{}", stderr_of(&narrowed));
    let narrowed_out = stdout_of(&narrowed);
    assert!(narrowed_out.contains("(1)"), "{narrowed_out}");
    assert!(
        narrowed_out.contains("## specifications/other.md"),
        "{narrowed_out}"
    );
}

#[test]
fn cli_differences_empty_proposal_succeeds() {
    let fixture = Fixture::new();
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let listed = nbspec(&fixture, &["display", "differences", CHANGE_ID]);
    assert!(listed.status.success(), "{}", stderr_of(&listed));
    let output = stdout_of(&listed);
    assert!(output.contains("(0)"), "{output}");
    assert!(output.contains("(no differences)"), "{output}");
}

#[tokio::test]
async fn mcp_differences_payload_and_argument_matrix() {
    let fixture = Fixture::new();
    let mut harness = McpHarness::spawn(&fixture).await;
    let created = harness
        .call_tool(
            "create",
            json!({"proposal_id": CHANGE_ID, "title": "Demo"})
                .as_object()
                .cloned()
                .expect("create args object"),
        )
        .await;
    assert_success(&created);
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::write(dir.join("specifications/alpha.md"), DIFFERENCES_SPEC)
        .unwrap();

    // Discovery advertises the differences parameters on display.
    let tools = harness.list_tools().await;
    let display_tool = tools["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .find(|tool| tool["name"] == "display")
        .expect("display tool");
    let properties = display_tool["inputSchema"]["properties"]
        .as_object()
        .expect("display properties");
    for field in ["document", "unit", "names_only"] {
        assert!(properties.contains_key(field), "display schema: {field}");
    }
    assert!(
        display_tool["description"]
            .as_str()
            .unwrap_or_default()
            .contains("differences"),
        "display description names the view"
    );

    // Happy path: full structured breakdown.
    let listed = harness
        .call_tool(
            "display",
            json!({"proposal_id": CHANGE_ID, "view": "differences"})
                .as_object()
                .cloned()
                .expect("display args object"),
        )
        .await;
    let result = assert_success(&listed);
    let structured = result
        .get("structuredContent")
        .expect("differences structuredContent");
    assert_eq!(structured["difference_count"], 4);
    let differences = structured["differences"].as_array().expect("entries");
    assert_eq!(differences[0]["operation"], "added");
    assert_eq!(differences[0]["unit_name"], "Alpha Feature");
    assert_eq!(
        differences[0]["target"],
        "documentation/specifications/alpha.md"
    );
    assert_eq!(differences[0]["nested_units"][0]["name"], "Alpha works");
    assert_eq!(differences[2]["operation"], "removed");
    assert!(differences[2].get("raw").is_none(), "{differences:?}");
    assert_eq!(differences[3]["operation"], "renamed");
    assert_eq!(differences[3]["from"], "Old Name");
    assert_eq!(differences[3]["to"], "New Name");

    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"proposal_id": CHANGE_ID, "unit": "Alpha Feature"}),
            "only accepted with view differences",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "status",
                "names_only": false,
            }),
            "only accepted with view differences",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "instructions",
                "part_id": "specifications",
                "document": "specifications/alpha.md",
            }),
            "only accepted with view differences",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "differences",
                "include_contents": false,
            }),
            "only accepted with view status",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "differences",
                "part_id": null,
            }),
            "only accepted with view instructions",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "differences",
                "document": null,
            }),
            "document must be a string",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "differences",
                "unit": null,
            }),
            "unit must be a string",
        ),
        (
            json!({
                "proposal_id": CHANGE_ID,
                "view": "differences",
                "names_only": null,
            }),
            "names_only must be a boolean",
        ),
    ];
    for (args, fragment) in cases {
        let response = harness
            .call_tool(
                "display",
                args.as_object().cloned().expect("display args object"),
            )
            .await;
        let text = first_text(assert_tool_error(&response));
        assert!(text.contains(fragment), "{fragment} in: {text}");
    }
}
