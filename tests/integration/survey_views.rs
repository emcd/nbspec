//! Survey views tests: archives view context and failures, the
//! MCP survey view matrix, registry-gated unit counting, and
//! proposals-enumeration continuation. Split from `survey` for
//! the line budget; shared helpers live there.

use std::process::Command;

use serde_json::json;

use super::harness::Fixture;
use super::lifecycle::{nbspec, stderr_of, stdout_of};
use super::mcp_client::McpHarness;
use super::survey::{
    archives_stdout, author_change, change_dir, spec_with_requirements,
    survey_stdout, write_custom_structure, write_durable,
};

#[cfg(unix)]
#[test]
fn archive_runtime_escape_and_symlinked_occupants_are_completed_error() {
    // Runtime escape: lexically valid configured directory replaced
    // on disk by a symlink out of the project.
    let fixture = Fixture::new();
    let outside = fixture.home_dir().join("outside-archives");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret-change.tar.zst"), b"x").unwrap();
    let docs = fixture.project_root().join("documentation");
    std::fs::create_dir_all(&docs).unwrap();
    std::os::unix::fs::symlink(&outside, docs.join("archives")).unwrap();
    // The overview never inspects the archive directory at runtime.
    let overview = survey_stdout(&fixture);
    assert!(overview.contains("## artifacts"), "{overview}");
    let text = archives_stdout(&fixture);
    assert!(
        text.contains("(unavailable: cannot list archive directory"),
        "{text}"
    );
    assert!(!text.contains("secret-change"), "{text}");

    // Symlinked occupants: excluded, named ascending, others listed.
    let fixture = Fixture::new();
    let archives = fixture.project_root().join("documentation/archives");
    std::fs::create_dir_all(&archives).unwrap();
    std::fs::write(archives.join("real.tar.zst"), b"x").unwrap();
    std::os::unix::fs::symlink(
        archives.join("real.tar.zst"),
        archives.join("zzz.tar.zst"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        archives.join("real.tar.zst"),
        archives.join("aaa.tar.zst"),
    )
    .unwrap();
    let text = archives_stdout(&fixture);
    assert!(
        text.contains("symlinked archive entries: aaa.tar.zst, zzz.tar.zst"),
        "{text}"
    );
    assert!(text.contains("● real"), "{text}");
}

#[test]
fn lexically_escaping_archive_directory_is_a_configuration_failure() {
    let fixture = Fixture::new();
    let general = fixture.configuration_directory().join("general.toml");
    let current = std::fs::read_to_string(&general).unwrap();
    std::fs::write(
        &general,
        current.replace("documentation/archives", "../outside-archives"),
    )
    .unwrap();
    let surveyed = nbspec(&fixture, &["survey"]);
    assert!(!surveyed.status.success(), "lexical escape must refuse");
    let report = format!("{}{}", stdout_of(&surveyed), stderr_of(&surveyed));
    assert!(report.contains("archive_directory"), "{report}");
    assert!(!stdout_of(&surveyed).contains("Survey of"), "{report}");
    let archived = nbspec(&fixture, &["survey", "archives"]);
    assert!(
        !archived.status.success(),
        "lexical escape must refuse the archives view too"
    );
    assert!(
        stderr_of(&archived).contains("archive_directory"),
        "{}",
        stderr_of(&archived)
    );
}

#[test]
fn mcp_missing_notebook_startup_refuses_before_any_tool() {
    let fixture = Fixture::new();
    let mut command = Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .args(["serve", "mcp", "--notebook", "no-such-notebook"]);
    let output = command.output().expect("run server");
    assert!(
        !output.status.success(),
        "missing notebook must refuse startup"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not configured in nb"), "{stderr}");
}

#[tokio::test]
async fn mcp_survey_tool_reports_structured_and_refuses_unknown_args() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    author_change(&fixture, "add-missing");
    std::fs::remove_file(
        change_dir(&fixture, "add-missing").join("tasks.todo.md"),
    )
    .unwrap();
    write_durable(
        &fixture,
        "documentation/specifications/good.md",
        &spec_with_requirements(1),
    );
    write_durable(&fixture, "documentation/archives/done.tar.zst", "x");
    let mut harness = McpHarness::spawn(&fixture).await;

    let response = harness.call_tool("survey", serde_json::Map::new()).await;
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("expected result: {response}"));
    assert_ne!(
        result.get("isError").and_then(serde_json::Value::as_bool),
        Some(true),
        "{response}"
    );
    let structured = result
        .get("structuredContent")
        .expect("survey structuredContent");
    assert_eq!(structured["notebook"], json!(fixture.notebook()));
    assert_eq!(structured["counts"]["active_proposals"], 2);
    let by_id = |id: &str| {
        structured["proposals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["proposal_id"] == id)
            .unwrap()
            .clone()
    };
    // Overview payload carries no completed data in any form.
    assert!(structured.get("completed").is_none(), "{structured}");
    assert!(structured.get("completed_error").is_none(), "{structured}");
    assert!(
        structured["counts"].get("completed_changes").is_none(),
        "{structured}"
    );
    let kinds = structured["artifact_kinds"].as_array().unwrap();
    let specs = kinds
        .iter()
        .find(|kind| kind["class_id"] == "specifications")
        .expect("specifications kind");
    assert_eq!(specs["documents"], 1);
    assert_eq!(specs["units"], 1);
    assert_eq!(specs["unit_name"], "requirement");
    let designs = kinds
        .iter()
        .find(|kind| kind["class_id"] == "designs")
        .expect("designs kind");
    assert_eq!(designs["units"], serde_json::Value::Null);
    assert_eq!(designs["unit_name"], serde_json::Value::Null);
    assert_eq!(by_id("add-alpha")["valid"], true);
    // Missing work keeps percent: 0 alongside the missing flag.
    assert_eq!(
        by_id("add-missing")["work"],
        json!({"complete": 0, "total": 0, "percent": 0, "missing": true})
    );
    assert!(structured["inventory"].is_array());

    // Explicit overview equals the omitted-view overview.
    let response = harness
        .call_tool(
            "survey",
            json!({"view": "overview"}).as_object().unwrap().clone(),
        )
        .await;
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("expected result: {response}"));
    assert_ne!(
        result.get("isError").and_then(serde_json::Value::as_bool),
        Some(true),
        "{response}"
    );
    assert_eq!(result["structuredContent"]["counts"]["active_proposals"], 2);

    // Archives view: repository listing only, no proposal sections.
    let response = harness
        .call_tool(
            "survey",
            json!({"view": "archives"}).as_object().unwrap().clone(),
        )
        .await;
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("expected result: {response}"));
    assert_ne!(
        result.get("isError").and_then(serde_json::Value::as_bool),
        Some(true),
        "{response}"
    );
    let archives = &result["structuredContent"];
    assert_eq!(archives["notebook"], json!(fixture.notebook()));
    assert_eq!(archives["completed"], json!(["done"]));
    assert_eq!(archives["completed_error"], serde_json::Value::Null);
    assert!(archives.get("proposals").is_none(), "{archives}");
    assert!(archives.get("inventory").is_none(), "{archives}");

    // Unknown view values and explicit null refuse.
    for bad in [json!({"view": "bogus"}), json!({"view": null})] {
        let response = harness
            .call_tool("survey", bad.as_object().unwrap().clone())
            .await;
        let failed = response
            .get("result")
            .and_then(|result| result.get("isError"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
            || response.get("error").is_some();
        assert!(failed, "bad survey view must refuse: {response}");
    }

    // Unknown arguments refuse (empty deny-unknown-fields struct).
    let response = harness
        .call_tool(
            "survey",
            json!({"bogus": true}).as_object().unwrap().clone(),
        )
        .await;
    let failed = response
        .get("result")
        .and_then(|result| result.get("isError"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
        || response.get("error").is_some();
    assert!(failed, "unknown survey argument must refuse: {response}");

    // A started server whose proposals directory disappears still
    // reports successfully with zero proposals.
    std::fs::remove_dir_all(fixture.notebook_path().join("proposals"))
        .unwrap();
    let response = harness.call_tool("survey", serde_json::Map::new()).await;
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("expected result: {response}"));
    assert_ne!(
        result.get("isError").and_then(serde_json::Value::as_bool),
        Some(true),
        "{response}"
    );
    let structured =
        result.get("structuredContent").expect("structuredContent");
    assert_eq!(structured["proposals"], json!([]));

    // The notebook itself then disappears under the running
    // server: still a successful zero-proposal report, durable
    // sections retained, and nothing recreates the notebook.
    std::fs::remove_dir_all(fixture.notebook_path()).unwrap();
    let response = harness.call_tool("survey", serde_json::Map::new()).await;
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("expected result: {response}"));
    assert_ne!(
        result.get("isError").and_then(serde_json::Value::as_bool),
        Some(true),
        "{response}"
    );
    let structured =
        result.get("structuredContent").expect("structuredContent");
    assert_eq!(structured["proposals"], json!([]));
    assert_eq!(structured["counts"]["active_proposals"], 0);
    assert!(structured.get("completed").is_none(), "{structured}");
    let specs = structured["artifact_kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kind| kind["class_id"] == "specifications")
        .expect("specifications kind");
    assert_eq!(specs["documents"], 1);
    assert!(
        !fixture.notebook_path().exists(),
        "survey must not recreate the notebook"
    );
    // Archives needs no notebook at all: still lists completions.
    let response = harness
        .call_tool(
            "survey",
            json!({"view": "archives"}).as_object().unwrap().clone(),
        )
        .await;
    let result = response
        .get("result")
        .unwrap_or_else(|| panic!("expected result: {response}"));
    assert_ne!(
        result.get("isError").and_then(serde_json::Value::as_bool),
        Some(true),
        "{response}"
    );
    assert_eq!(result["structuredContent"]["completed"], json!(["done"]));
}

#[test]
fn archives_view_needs_no_notebook_name_or_valid_structure() {
    // Broken configured structure: archives still lists (it loads
    // configuration only); the overview fails pre-report.
    let fixture = Fixture::new();
    write_custom_structure(
        &fixture,
        "broken1",
        "this is not = valid toml [\n",
    );
    write_durable(&fixture, "documentation/archives/done.tar.zst", "x");
    let text = archives_stdout(&fixture);
    assert!(text.contains("● done"), "{text}");
    let overview = nbspec(&fixture, &["survey"]);
    assert!(
        !overview.status.success(),
        "overview must fail on a broken configured structure"
    );

    // Unavailable notebook name: run outside any Git repository
    // with no --notebook flag. Archives succeeds with a null
    // label; the overview fails name resolution.
    let fixture = Fixture::new();
    let home_archives = fixture.home_dir().join("documentation/archives");
    std::fs::create_dir_all(&home_archives).unwrap();
    std::fs::write(home_archives.join("done.tar.zst"), b"x").unwrap();
    let run = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nbspec"));
        fixture.configure_std(&mut command);
        command
            .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
            .current_dir(fixture.home_dir())
            .args(args);
        command.output().expect("run nbspec")
    };
    let archived = run(&["survey", "archives"]);
    assert!(archived.status.success(), "{}", stderr_of(&archived));
    let text = stdout_of(&archived);
    assert!(text.starts_with("Survey archives\n"), "{text}");
    assert!(text.contains("● done"), "{text}");
    let overview = run(&["survey"]);
    assert!(
        !overview.status.success(),
        "overview must fail without a derivable notebook name"
    );
}

#[test]
fn registry_gate_counts_only_declared_interpretations() {
    let fixture = Fixture::new();
    write_custom_structure(
        &fixture,
        "reggate",
        "\
name = \"reggate\"
version = 1

[[contracts]]
id = \"spec-contract\"
interpretation = \"delta-specification\"

[[contracts]]
id = \"plain-contract\"
interpretation = \"plain-notes\"

[[artifacts]]
class-id = \"specifications\"
source = \"spec-parts\"
contract = \"spec-contract\"
storage.location = \"documentation/specifications/{artifact-id}.md\"
instruction = \"Write demo guidance.\"

[[artifacts]]
class-id = \"notes\"
source = \"notes\"
contract = \"plain-contract\"
storage.location = \"documentation/notes/{artifact-id}.md\"
instruction = \"Write demo guidance.\"

[[proposal-parts]]
class-id = \"spec-parts\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"

[[proposal-parts]]
class-id = \"notes\"
storage.location = \"notes/{artifact-id}.md\"
mode = \"integral\"
contract = \"plain-contract\"
",
    );
    write_durable(
        &fixture,
        "documentation/specifications/counted.md",
        &spec_with_requirements(2),
    );
    // A requirements container under an interpretation that
    // declares no primary units still counts null.
    write_durable(
        &fixture,
        "documentation/notes/plain.md",
        &spec_with_requirements(3),
    );

    let text = survey_stdout(&fixture);
    assert!(
        text.contains("1 specifications (2 requirements), 1 notes"),
        "{text}"
    );
    assert!(text.contains("▪ counted — 2 requirements"), "{text}");
    assert!(
        text.contains("▪ plain — documentation/notes/plain.md"),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn unlistable_proposals_directory_is_an_error_row() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    let proposals = fixture.notebook_path().join("proposals");
    std::fs::set_permissions(
        &proposals,
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    let surveyed = nbspec(&fixture, &["survey"]);
    std::fs::set_permissions(
        &proposals,
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    let text = stdout_of(&surveyed);
    assert!(text.contains("◉ proposals — error:"), "{text}");
    assert!(text.contains("## artifacts"), "{text}");
}

#[tokio::test]
async fn native_unit_bearing_kind_with_no_documents_retains_zero() {
    let fixture = Fixture::new();
    let mut harness = McpHarness::spawn(&fixture).await;
    let response = harness.call_tool("survey", serde_json::Map::new()).await;
    let structured = &response["result"]["structuredContent"];
    let specs = structured["artifact_kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|kind| kind["class_id"] == "specifications")
        .expect("specifications kind");
    assert_eq!(specs["documents"], 0);
    assert_eq!(specs["units"], 0);
    assert_eq!(specs["unit_name"], "requirement");
}

#[cfg(unix)]
fn clear_scratch_config(fixture: &Fixture) {
    let general = fixture.configuration_directory().join("general.toml");
    let text = std::fs::read_to_string(&general).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.contains("scratch_directory"))
        .collect();
    std::fs::write(&general, kept.join("\n") + "\n").unwrap();
}

#[cfg(unix)]
fn render_with_tmpdir(
    fixture: &Fixture,
    tmpdir: &std::path::Path,
) -> std::process::Output {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .env("TMPDIR", tmpdir)
        .args(["--notebook", fixture.notebook(), "render", "add-alpha"]);
    command.output().expect("run render")
}

#[cfg(unix)]
fn mode_of(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).unwrap().mode() & 0o777
}

#[cfg(unix)]
#[test]
fn render_scratch_uses_private_anchor_and_safe_fallbacks() {
    use std::os::unix::fs::PermissionsExt;

    // Created anchor: owner-only, deterministic tail inside it.
    let fixture = Fixture::new();
    let created =
        nbspec(&fixture, &["create", "add-alpha", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    clear_scratch_config(&fixture);
    let tmpdir = fixture.project_root().join("tmp-created");
    std::fs::create_dir_all(&tmpdir).unwrap();
    let rendered = render_with_tmpdir(&fixture, &tmpdir);
    assert!(rendered.status.success(), "{}", stderr_of(&rendered));
    let anchor = tmpdir.join("nbspec");
    assert_eq!(mode_of(&anchor), 0o700, "created anchor is owner-only");
    let tree = anchor
        .join("renders")
        .join(fixture.notebook())
        .join("add-alpha")
        .join("summary.md");
    assert!(tree.is_file(), "render tree under anchor: {tree:?}");
    // Tail components are created owner-only too, and stay so
    // across the writer's replace-wholesale rerender.
    let renders = anchor.join("renders");
    let notebook_dir = renders.join(fixture.notebook());
    let proposal_dir = notebook_dir.join("add-alpha");
    assert_eq!(mode_of(&renders), 0o700);
    assert_eq!(mode_of(&notebook_dir), 0o700);
    assert_eq!(mode_of(&proposal_dir), 0o700);
    let rerendered = render_with_tmpdir(&fixture, &tmpdir);
    assert!(rerendered.status.success(), "{}", stderr_of(&rerendered));
    assert_eq!(mode_of(&anchor), 0o700);
    assert_eq!(mode_of(&renders), 0o700);
    assert_eq!(mode_of(&proposal_dir), 0o700);

    // Symlink anchor: local fallback, target untouched.
    let fixture = Fixture::new();
    let created =
        nbspec(&fixture, &["create", "add-alpha", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    clear_scratch_config(&fixture);
    let tmpdir = fixture.project_root().join("tmp-symlink");
    std::fs::create_dir_all(&tmpdir).unwrap();
    let sentinel_dir = fixture.project_root().join("sentinel-target");
    std::fs::create_dir_all(&sentinel_dir).unwrap();
    std::fs::write(sentinel_dir.join("keep.txt"), "keep\n").unwrap();
    std::os::unix::fs::symlink(&sentinel_dir, tmpdir.join("nbspec")).unwrap();
    let rendered = render_with_tmpdir(&fixture, &tmpdir);
    assert!(rendered.status.success(), "{}", stderr_of(&rendered));
    let local_tree = fixture
        .project_root()
        .join(".auxiliary/temporary/nbspec/renders")
        .join(fixture.notebook())
        .join("add-alpha")
        .join("summary.md");
    assert!(local_tree.is_file(), "local fallback tree: {local_tree:?}");
    assert_eq!(
        std::fs::read_to_string(sentinel_dir.join("keep.txt")).unwrap(),
        "keep\n"
    );
    assert!(!sentinel_dir.join("renders").exists());

    // Wider anchor with a symlinked descendant: no repair into
    // trust, local fallback, sentinel byte-identical.
    let fixture = Fixture::new();
    let created =
        nbspec(&fixture, &["create", "add-alpha", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    clear_scratch_config(&fixture);
    let tmpdir = fixture.project_root().join("tmp-wide");
    let anchor = tmpdir.join("nbspec");
    let deep = anchor.join("renders").join(fixture.notebook());
    std::fs::create_dir_all(&deep).unwrap();
    let sentinel = fixture.project_root().join("sentinel-file.txt");
    std::fs::write(&sentinel, "sentinel-bytes\n").unwrap();
    std::os::unix::fs::symlink(&sentinel, deep.join("add-alpha")).unwrap();
    std::fs::set_permissions(&anchor, std::fs::Permissions::from_mode(0o755))
        .unwrap();
    let rendered = render_with_tmpdir(&fixture, &tmpdir);
    assert!(rendered.status.success(), "{}", stderr_of(&rendered));
    let local_tree = fixture
        .project_root()
        .join(".auxiliary/temporary/nbspec/renders")
        .join(fixture.notebook())
        .join("add-alpha")
        .join("summary.md");
    assert!(local_tree.is_file(), "local fallback tree: {local_tree:?}");
    assert_eq!(mode_of(&anchor), 0o755, "wider anchor is not repaired");
    assert_eq!(
        std::fs::read_to_string(&sentinel).unwrap(),
        "sentinel-bytes\n"
    );

    // Unsafe real parent: nonsticky other-writable TMPDIR refuses.
    let fixture = Fixture::new();
    let created =
        nbspec(&fixture, &["create", "add-alpha", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    clear_scratch_config(&fixture);
    let tmpdir = fixture.project_root().join("tmp-untrusted");
    std::fs::create_dir_all(&tmpdir).unwrap();
    std::fs::set_permissions(&tmpdir, std::fs::Permissions::from_mode(0o777))
        .unwrap();
    let rendered = render_with_tmpdir(&fixture, &tmpdir);
    assert!(rendered.status.success(), "{}", stderr_of(&rendered));
    assert!(
        !tmpdir.join("nbspec").exists(),
        "nothing created under the untrusted parent"
    );
    let local_tree = fixture
        .project_root()
        .join(".auxiliary/temporary/nbspec/renders")
        .join(fixture.notebook())
        .join("add-alpha")
        .join("summary.md");
    assert!(local_tree.is_file(), "local fallback tree: {local_tree:?}");
}
