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
