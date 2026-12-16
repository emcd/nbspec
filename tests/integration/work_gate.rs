//! End-to-end work-completion merge gate tests: unchecked or
//! malformed work refuses before any write (force overrides
//! loudly), verified absence proceeds, and archives-disabled
//! merges gate fresh writes identically.

use super::harness::Fixture;
use super::lifecycle::{
    CHANGE_ID, SPECIFICATION, nbspec, stderr_of, stdout_of,
};

/// Creates a change, authors proposal and specification, writes
/// the given work-note content (`None` deletes the scaffolded work
/// note entirely), and records an approving verdict.
fn author_with_work(fixture: &Fixture, work: Option<&str>) {
    let created = nbspec(fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let change_directory =
        fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(change_directory.join("summary.md")).unwrap();
    proposal
        .push_str("\n## Why\n\nProve it.\n\n## What Changes\n\nProve it.\n");
    std::fs::write(change_directory.join("summary.md"), proposal).unwrap();
    std::fs::write(
        change_directory.join("specifications/user-auth.md"),
        SPECIFICATION,
    )
    .unwrap();
    match work {
        Some(content) => {
            std::fs::write(change_directory.join("tasks.todo.md"), content)
                .unwrap();
        },
        None => {
            std::fs::remove_file(change_directory.join("tasks.todo.md"))
                .unwrap();
        },
    }
    let reviewed = nbspec(
        fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
        ],
    );
    assert!(reviewed.status.success(), "{}", stderr_of(&reviewed));
}

fn namespace_retained(fixture: &Fixture) -> bool {
    fixture
        .notebook_path()
        .join("proposals")
        .join(CHANGE_ID)
        .is_dir()
}

#[test]
fn unchecked_work_refuses_and_force_overrides_loudly() {
    let fixture = Fixture::new();
    author_with_work(
        &fixture,
        Some("# [ ] tasks\n\n- [ ] Task one\n- [x] Task two\n"),
    );
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!merged.status.success(), "unchecked work must refuse");
    let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
    assert!(
        report.contains("1 of 2 work items unchecked"),
        "refusal names the count: {report}"
    );
    assert!(
        !fixture.project_root().join("documentation").exists(),
        "refused merge writes nothing"
    );
    assert!(namespace_retained(&fixture));

    let forced = nbspec(&fixture, &["merge", CHANGE_ID, "--force"]);
    assert!(forced.status.success(), "{}", stderr_of(&forced));
    assert!(
        stdout_of(&forced).contains(
            "WORK GATE OVERRIDDEN (--force): 1 of 2 work items unchecked"
        ),
        "override is announced: {}",
        stdout_of(&forced)
    );
    let materialized = fixture
        .project_root()
        .join("documentation/specifications/user-auth.md");
    assert!(materialized.is_file());
}

#[test]
fn malformed_canonical_work_title_refuses() {
    let fixture = Fixture::new();
    author_with_work(&fixture, Some("# wrong title\n\n- [ ] Task one\n"));
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!merged.status.success(), "malformed work must refuse");
    let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
    assert!(
        report.contains("has no tasks title"),
        "refusal names the malformed title: {report}"
    );
    assert!(
        !fixture.project_root().join("documentation").exists(),
        "refused merge writes nothing"
    );
    assert!(namespace_retained(&fixture));
}

#[test]
fn absent_work_note_proceeds() {
    let fixture = Fixture::new();
    author_with_work(&fixture, None);
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(
        merged.status.success(),
        "verified absence does not gate: {}",
        stderr_of(&merged)
    );
}

#[test]
fn archives_disabled_still_gates_fresh_writes() {
    let fixture = Fixture::new();
    let config_dir = fixture
        .project_root()
        .join(".auxiliary/configuration/nbspec");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("general.toml"), "archives = false\n")
        .unwrap();
    author_with_work(
        &fixture,
        Some("# [ ] tasks\n\n- [ ] Task one\n- [x] Task two\n"),
    );
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(
        !merged.status.success(),
        "archives-disabled must still gate"
    );
    let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
    assert!(
        report.contains("1 of 2 work items unchecked"),
        "refusal names the count: {report}"
    );
    assert!(
        !fixture.project_root().join("documentation").exists(),
        "refused merge writes nothing"
    );
    assert!(namespace_retained(&fixture));
}

#[test]
fn fallback_title_bytes_invalid_utf8_refuses_malformed() {
    let fixture = Fixture::new();
    author_with_work(&fixture, Some("# [ ] tasks\n\n- [x] Done\n"));
    let change_directory =
        fixture.notebook_path().join("proposals").join(CHANGE_ID);
    // No canonical file: a differently named note whose exact ASCII
    // work-title bytes precede an invalid UTF-8 byte is still a
    // recognizable work note — malformed, never verified absence.
    std::fs::remove_file(change_directory.join("tasks.todo.md")).unwrap();
    let mut bytes = b"# [ ] tasks\n\n- [ ] Task ".to_vec();
    bytes.push(0xff);
    bytes.push(b'\n');
    std::fs::write(change_directory.join("notes.todo.md"), bytes).unwrap();
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(
        !merged.status.success(),
        "recognizable malformed work must refuse"
    );
    let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
    assert!(
        report.contains("not valid UTF-8"),
        "refusal names the decode failure: {report}"
    );
    assert!(
        !fixture.project_root().join("documentation").exists(),
        "refused merge writes nothing"
    );
}

#[test]
fn canonical_directory_occupant_is_hard_error() {
    let fixture = Fixture::new();
    author_with_work(&fixture, Some("# [ ] tasks\n\n- [ ] Task one\n"));
    let change_directory =
        fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::remove_file(change_directory.join("tasks.todo.md")).unwrap();
    std::fs::create_dir(change_directory.join("tasks.todo.md")).unwrap();
    for force in [false, true] {
        let mut args = vec!["merge", CHANGE_ID];
        if force {
            args.push("--force");
        }
        let merged = nbspec(&fixture, &args);
        assert!(!merged.status.success(), "force={force} must hard-fail");
        let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
        assert!(
            report.contains("not a regular file"),
            "hard error names the occupant: {report}"
        );
    }
    assert!(
        !fixture.project_root().join("documentation").exists(),
        "hard error writes nothing"
    );
}

fn copy_dir_recursive(
    source: &std::path::Path,
    destination: &std::path::Path,
) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn restore_namespace_from_tarball(fixture: &Fixture, proposal_id: &str) {
    let tarball = fixture
        .project_root()
        .join("documentation/archives")
        .join(format!("{proposal_id}.tar.zst"));
    let bytes = std::fs::read(&tarball).unwrap();
    let scratch = fixture.project_root().join("restore-scratch");
    nbspec::archives::extract_archive(
        &bytes,
        &scratch,
        Some(&format!("{proposal_id}/namespace/")),
    )
    .unwrap();
    let destination =
        fixture.notebook_path().join("proposals").join(proposal_id);
    copy_dir_recursive(&scratch, &destination);
    std::fs::remove_dir_all(&scratch).ok();
}

#[test]
fn forced_publication_override_visible_and_resume_skips_gate() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    author_with_work(
        &fixture,
        Some("# [ ] tasks\n\n- [ ] Task one\n- [x] Task two\n"),
    );
    let proposals_dir = fixture.notebook_path().join("proposals");
    let tarball = fixture
        .project_root()
        .join("documentation/archives/add-demo.tar.zst");
    // Interrupt retirement after publication by making the
    // proposals directory read-only for the deletion step.
    std::fs::set_permissions(
        &proposals_dir,
        std::fs::Permissions::from_mode(0o555),
    )
    .unwrap();
    let forced = nbspec(&fixture, &["merge", CHANGE_ID, "--force"]);
    std::fs::set_permissions(
        &proposals_dir,
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert!(!forced.status.success(), "interrupted retirement must fail");
    let report = format!("{}{}", stdout_of(&forced), stderr_of(&forced));
    assert!(
        report.contains(
            "WORK GATE OVERRIDDEN (--force): 1 of 2 work items unchecked"
        ),
        "override stays visible through interrupted retirement: {report}"
    );
    assert!(tarball.is_file(), "archive was published");
    assert!(namespace_retained(&fixture));

    // Resume without force: byte-identical archive skips re-gating
    // even though the same unchecked work remains.
    let resumed = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(resumed.status.success(), "{}", stderr_of(&resumed));
    assert!(stdout_of(&resumed).contains("already archived"));
    assert!(!namespace_retained(&fixture));

    // Editing the work note after publication breaks byte identity:
    // retirement refuses even under force, preserving both sides.
    restore_namespace_from_tarball(&fixture, CHANGE_ID);
    let tarball_before = std::fs::read(&tarball).unwrap();
    let work_path = fixture
        .notebook_path()
        .join("proposals")
        .join(CHANGE_ID)
        .join("tasks.todo.md");
    let mut edited = std::fs::read(&work_path).unwrap();
    edited.extend_from_slice(b"- [ ] Sneaky post-publication item\n");
    std::fs::write(&work_path, edited).unwrap();
    super::lifecycle::commit_notebook(&fixture);
    let refused = nbspec(&fixture, &["merge", CHANGE_ID, "--force"]);
    assert!(
        !refused.status.success(),
        "edited work must refuse retirement"
    );
    let report = format!("{}{}", stdout_of(&refused), stderr_of(&refused));
    assert!(
        report.contains("diverges from the published tarball"),
        "refusal names the divergence: {report}"
    );
    assert_eq!(std::fs::read(&tarball).unwrap(), tarball_before);
    assert!(namespace_retained(&fixture));
}

#[tokio::test]
async fn mcp_merge_reports_structured_work_override() {
    use super::mcp_client::McpHarness;
    use serde_json::json;
    let fixture = Fixture::new();
    author_with_work(
        &fixture,
        Some("# [ ] tasks\n\n- [ ] Task one\n- [x] Task two\n"),
    );
    let mut harness = McpHarness::spawn(&fixture).await;
    let merged = harness
        .call_tool(
            "merge",
            json!({"proposal_id": CHANGE_ID, "force": true})
                .as_object()
                .cloned()
                .expect("merge args object"),
        )
        .await;
    let result = merged
        .get("result")
        .unwrap_or_else(|| panic!("expected result in response: {merged}"));
    assert!(
        result.get("isError").and_then(serde_json::Value::as_bool)
            != Some(true),
        "expected success; got: {merged}"
    );
    let structured = result
        .get("structuredContent")
        .expect("merge structuredContent");
    assert_eq!(
        structured["tasks_gate_overridden"],
        json!("1 of 2 work items unchecked")
    );
}
