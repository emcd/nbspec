//! Survey tests: populated report shape, gate/work/validation
//! entries, actionable ordering, confinement refusals, inventory
//! census rows, archive outcomes, absent-notebook boundaries,
//! and the MCP survey tool.

use std::process::Command;

use super::harness::Fixture;
use super::lifecycle::{
    SPECIFICATION, nbspec, nbspec_with_notebook, stderr_of, stdout_of,
};
use super::mcp_client::McpHarness;

pub(super) fn author_change(fixture: &Fixture, id: &str) {
    let created = nbspec(fixture, &["create", id, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(id);
    let mut summary = std::fs::read_to_string(dir.join("summary.md")).unwrap();
    summary.push_str(
        "\n## Why\n\nProve the survey.\n\n## What Changes\n\nProve it.\n",
    );
    std::fs::write(dir.join("summary.md"), summary).unwrap();
    std::fs::write(dir.join("specifications/user-auth.md"), SPECIFICATION)
        .unwrap();
}

pub(super) fn change_dir(fixture: &Fixture, id: &str) -> std::path::PathBuf {
    fixture.notebook_path().join("proposals").join(id)
}

fn set_tasks(fixture: &Fixture, id: &str, body: &str) {
    std::fs::write(change_dir(fixture, id).join("tasks.todo.md"), body)
        .unwrap();
}

const TASKS_DONE: &str = "# [ ] tasks\n\n- [x] One\n- [x] Two\n";
const TASKS_OPEN: &str = "# [ ] tasks\n\n- [ ] Open\n";

fn record_verdict(fixture: &Fixture, id: &str, verdict: &str, reviewer: &str) {
    let mut args =
        vec!["review", id, "--verdict", verdict, "--reviewer", reviewer];
    if verdict == "revise" {
        args.extend(["--comment", "findings at reviews/1"]);
    }
    let judged = nbspec(fixture, &args);
    assert!(judged.status.success(), "{}", stderr_of(&judged));
}

fn edit_record(fixture: &Fixture, id: &str, from: &str, to: &str) {
    let path = change_dir(fixture, id).join("RECORD.md");
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains(from), "RECORD lacks {from:?}: {content}");
    std::fs::write(&path, content.replace(from, to)).unwrap();
}

fn set_updated_at(fixture: &Fixture, id: &str, timestamp: &str) {
    let path = change_dir(fixture, id).join("RECORD.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let marker = "\"updated_at\": \"";
    let start =
        content.find(marker).expect("updated_at marker") + marker.len();
    let end = content[start..].find('"').expect("closing quote") + start;
    let edited =
        format!("{}{}{}", &content[..start], timestamp, &content[end..]);
    std::fs::write(&path, edited).unwrap();
}

pub(super) fn survey_stdout(fixture: &Fixture) -> String {
    let surveyed = nbspec(fixture, &["survey"]);
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    stdout_of(&surveyed)
}

pub(super) fn archives_stdout(fixture: &Fixture) -> String {
    let surveyed = nbspec(fixture, &["survey", "archives"]);
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    stdout_of(&surveyed)
}

fn proposal_line<'a>(text: &'a str, id: &str) -> &'a str {
    text.lines()
        .find(|line| line.contains(&format!("◉ {id} ")))
        .unwrap_or_else(|| panic!("no proposal line for {id}:\n{text}"))
}

pub(super) fn write_durable(fixture: &Fixture, rel: &str, body: &str) {
    let path = fixture.project_root().join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

pub(super) fn spec_with_requirements(count: usize) -> String {
    let mut body = "# demo\n\n## Requirements\n".to_string();
    for index in 0..count {
        body.push_str(&format!(
            "\n### Requirement: Req {index}\nThe system SHALL do thing {index}.\n\n\
             #### Scenario: Works {index}\n- **WHEN** asked\n- **THEN** done\n"
        ));
    }
    body
}

#[test]
fn populated_survey_reports_counts_inventory_and_completed() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    author_change(&fixture, "add-beta");
    set_tasks(&fixture, "add-alpha", TASKS_DONE);
    write_durable(
        &fixture,
        "documentation/specifications/alpha-spec.md",
        &spec_with_requirements(2),
    );
    write_durable(
        &fixture,
        "documentation/specifications/beta-spec.md",
        &spec_with_requirements(1),
    );
    write_durable(
        &fixture,
        "documentation/designs/note.md",
        "# note\n\nBody.\n",
    );
    let archives = fixture.project_root().join("documentation/archives");
    std::fs::create_dir_all(&archives).unwrap();
    std::fs::write(archives.join("zzz.tar.zst"), b"x").unwrap();
    std::fs::write(archives.join("aaa.tar.zst"), b"x").unwrap();
    std::fs::write(archives.join("notes.txt"), b"x").unwrap();

    let text = survey_stdout(&fixture);
    assert!(text.contains("● 2 active proposals\n"), "{text}");
    assert!(
        !text.contains("completed"),
        "overview omits completed entirely:\n{text}"
    );
    assert!(text.contains("## artifacts"), "{text}");
    assert!(
        text.contains(
            "2 specifications (3 requirements), 1 designs (0 sections), 0 decisions"
        ),
        "{text}"
    );
    assert!(text.contains("● tasks 2 of 2 (100%)"), "{text}");
    let alpha = proposal_line(&text, "add-alpha");
    assert!(alpha.contains("2 of 2 tasks (100%)"), "{alpha}");
    assert!(alpha.contains("valid"), "{alpha}");
    assert!(alpha.contains("gate merge absent"), "{alpha}");
    assert!(
        text.find("▪ alpha-spec").unwrap() < text.find("▪ beta-spec").unwrap(),
        "specs sort by requirement count descending:\n{text}"
    );
    assert!(!text.contains("notes.txt"), "{text}");

    let archived = nbspec(&fixture, &["survey", "archives"]);
    assert!(archived.status.success(), "{}", stderr_of(&archived));
    let archives_text = stdout_of(&archived);
    assert!(
        archives_text.contains("● 2 completed proposals"),
        "{archives_text}"
    );
    assert!(
        archives_text.find("● aaa").unwrap()
            < archives_text.find("● zzz").unwrap(),
        "{archives_text}"
    );
    assert!(!archives_text.contains("## proposals"), "{archives_text}");
}

#[test]
fn gate_statuses_cover_current_stale_revise_absent_unreadable_and_priority() {
    let fixture = Fixture::new();
    for id in [
        "add-current",
        "add-stale",
        "add-revise",
        "add-absent",
        "add-unreadable",
        "add-mixed",
    ] {
        author_change(&fixture, id);
    }
    record_verdict(&fixture, "add-current", "approve", "Ada");
    record_verdict(&fixture, "add-stale", "approve", "Ada");
    let summary = change_dir(&fixture, "add-stale").join("summary.md");
    let mut body = std::fs::read_to_string(&summary).unwrap();
    body.push_str("\nEdited after the verdict.\n");
    std::fs::write(&summary, body).unwrap();
    record_verdict(&fixture, "add-revise", "revise", "Bo");
    let verdicts = change_dir(&fixture, "add-unreadable").join("verdicts");
    std::fs::create_dir_all(&verdicts).unwrap();
    std::fs::write(verdicts.join("bad.md"), "not a verdict\n").unwrap();
    record_verdict(&fixture, "add-mixed", "approve", "Ada");
    record_verdict(&fixture, "add-mixed", "revise", "Bo");

    let text = survey_stdout(&fixture);
    assert!(
        proposal_line(&text, "add-current")
            .contains("gate merge current by Ada"),
        "{text}"
    );
    assert!(
        proposal_line(&text, "add-stale").contains("gate merge stale by Ada"),
        "{text}"
    );
    assert!(
        proposal_line(&text, "add-revise")
            .contains("gate merge revise-outstanding by Bo"),
        "{text}"
    );
    assert!(
        proposal_line(&text, "add-absent").contains("gate merge absent"),
        "{text}"
    );
    let unreadable = proposal_line(&text, "add-unreadable");
    assert!(unreadable.contains("gate merge unreadable"), "{unreadable}");
    assert!(unreadable.contains("verdicts/bad.md"), "{unreadable}");
    // A current approval wins over another reviewer's revise.
    assert!(
        proposal_line(&text, "add-mixed")
            .contains("gate merge current by Ada"),
        "{text}"
    );
}

#[test]
fn ordering_is_actionable_first_with_terminal_last() {
    let fixture = Fixture::new();
    for id in [
        "add-revise",
        "add-stale",
        "add-ready",
        "add-await",
        "add-await-old",
        "add-draft",
        "add-old",
        "add-alpha",
        "add-zeta",
    ] {
        author_change(&fixture, id);
    }
    record_verdict(&fixture, "add-revise", "revise", "Bo");
    record_verdict(&fixture, "add-stale", "approve", "Ada");
    let summary = change_dir(&fixture, "add-stale").join("summary.md");
    let mut body = std::fs::read_to_string(&summary).unwrap();
    body.push_str("\nEdited.\n");
    std::fs::write(&summary, body).unwrap();
    record_verdict(&fixture, "add-ready", "approve", "Ada");
    set_tasks(&fixture, "add-ready", TASKS_DONE);
    set_tasks(&fixture, "add-await", TASKS_DONE);
    set_tasks(&fixture, "add-await-old", TASKS_DONE);
    set_updated_at(&fixture, "add-await-old", "2026-01-01T00:00:00Z");
    set_tasks(&fixture, "add-draft", TASKS_OPEN);
    // Same-second ordering keeps subsecond precision: the older
    // .100Z row precedes the .900Z row despite id order.
    set_tasks(&fixture, "add-alpha", TASKS_DONE);
    set_tasks(&fixture, "add-zeta", TASKS_DONE);
    set_updated_at(&fixture, "add-alpha", "2026-01-01T00:00:00.900Z");
    set_updated_at(&fixture, "add-zeta", "2026-01-01T00:00:00.100Z");
    record_verdict(&fixture, "add-old", "revise", "Bo");
    set_tasks(&fixture, "add-old", TASKS_DONE);
    edit_record(
        &fixture,
        "add-old",
        "\"status\": \"draft\"",
        "\"status\": \"superseded\"",
    );

    let text = survey_stdout(&fixture);
    let at = |id: &str| text.find(&format!("◉ {id} ")).expect(id);
    assert!(at("add-revise") < at("add-stale"), "{text}");
    assert!(at("add-stale") < at("add-ready"), "{text}");
    assert!(at("add-ready") < at("add-await-old"), "{text}");
    assert!(at("add-await-old") < at("add-await"), "{text}");
    assert!(at("add-await") < at("add-draft"), "{text}");
    assert!(
        at("add-draft") < at("add-old"),
        "terminal sorts last:\n{text}"
    );
    assert!(
        at("add-zeta") < at("add-alpha"),
        "full timestamp precision:\n{text}"
    );
    assert!(
        text.contains("● 8 active proposals"),
        "terminal excluded:\n{text}"
    );
    assert!(
        proposal_line(&text, "add-await-old").contains("age "),
        "{text}"
    );
}

#[test]
fn work_states_distinguish_missing_empty_counted_and_malformed() {
    let fixture = Fixture::new();
    for id in [
        "add-counted",
        "add-missing",
        "add-empty",
        "add-malformed",
        "add-ready-missing",
        "add-blocked",
    ] {
        author_change(&fixture, id);
    }
    set_tasks(
        &fixture,
        "add-counted",
        "# [ ] tasks\n\n- [x] One\n- [x] Two\n- [ ] Three\n",
    );
    std::fs::remove_file(
        change_dir(&fixture, "add-missing").join("tasks.todo.md"),
    )
    .unwrap();
    set_tasks(&fixture, "add-empty", "# [ ] tasks\n");
    set_tasks(&fixture, "add-malformed", "# [ ] bogus\n\n- [ ] Open\n");
    std::fs::remove_file(
        change_dir(&fixture, "add-ready-missing").join("tasks.todo.md"),
    )
    .unwrap();
    record_verdict(&fixture, "add-ready-missing", "approve", "Ada");
    record_verdict(&fixture, "add-blocked", "approve", "Ada");
    set_tasks(&fixture, "add-blocked", TASKS_OPEN);

    let text = survey_stdout(&fixture);
    assert!(
        proposal_line(&text, "add-counted").contains("2 of 3 tasks (66%)"),
        "{text}"
    );
    assert!(
        proposal_line(&text, "add-missing").contains("no tasks note"),
        "{text}"
    );
    assert!(
        proposal_line(&text, "add-empty").contains("0 of 0 tasks (0%)"),
        "{text}"
    );
    let malformed = proposal_line(&text, "add-malformed");
    assert!(malformed.contains("tasks unreadable"), "{malformed}");
    assert!(malformed.contains("no tasks title"), "{malformed}");
    // Verified absence is work-clear (ready tier); an unchecked
    // counted checklist is not, even with a current approval.
    let at = |id: &str| text.find(&format!("◉ {id} ")).expect(id);
    assert!(at("add-ready-missing") < at("add-blocked"), "{text}");
}

#[test]
fn malformed_record_is_an_error_entry_and_absent_proposals_dir_is_none() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-good");
    author_change(&fixture, "add-bad");
    std::fs::write(
        change_dir(&fixture, "add-bad").join("RECORD.md"),
        "not json\n",
    )
    .unwrap();

    let text = survey_stdout(&fixture);
    assert!(proposal_line(&text, "add-bad").contains("error:"), "{text}");
    assert!(proposal_line(&text, "add-good").contains("valid"), "{text}");
    assert!(text.contains("● 1 active proposal\n"), "{text}");

    let fixture = Fixture::new();
    let proposals = fixture.notebook_path().join("proposals");
    std::fs::create_dir_all(&proposals).unwrap();
    std::fs::remove_dir_all(&proposals).unwrap();
    let text = survey_stdout(&fixture);
    assert!(text.contains("## proposals\n(none)"), "{text}");
    assert!(text.contains("● 0 active proposals"), "{text}");
}

/// Runs the binary against the fixture without the notebook
/// commit checkpoint (a FIFO occupant cannot be git-added) and
/// fails the test if the survey does not finish promptly.
#[cfg(unix)]
fn run_survey_bounded(fixture: &Fixture) -> std::process::Output {
    use std::io::Read;
    use std::process::{Output, Stdio};
    use std::time::{Duration, Instant};
    let mut command = Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .args(["--notebook", fixture.notebook()])
        .arg("survey")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn nbspec survey");
    // Drain both pipes on threads so output collection never
    // requires the child to exit first (past the pipe buffer a
    // polling parent that never reads would deadlock the child).
    let mut stdout_pipe = child.stdout.take().expect("stdout pipe");
    let mut stderr_pipe = child.stderr.take().expect("stderr pipe");
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match child.try_wait().expect("poll survey") {
            Some(status) => {
                let stdout = stdout_thread.join().unwrap();
                let stderr = stderr_thread.join().unwrap();
                return Output {
                    status,
                    stdout,
                    stderr,
                };
            },
            None if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            },
            None => {
                // Kill and reap before surfacing the timeout, so
                // a stalled child never leaks (store-parity shape).
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                panic!("survey stalled on a non-regular fixed note");
            },
        }
    }
}

#[cfg(unix)]
#[test]
fn fifo_fixed_note_is_error_row_without_stalling_survey() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    author_change(&fixture, "add-beta");
    let summary = change_dir(&fixture, "add-alpha").join("summary.md");
    std::fs::remove_file(&summary).unwrap();
    let made = Command::new("mkfifo")
        .arg(&summary)
        .status()
        .expect("mkfifo");
    assert!(made.success(), "mkfifo must succeed");

    let surveyed = run_survey_bounded(&fixture);
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    let text = stdout_of(&surveyed);
    let line = proposal_line(&text, "add-alpha");
    assert!(line.contains("error:"), "{line}");
    assert!(line.contains("not a regular file"), "{line}");
    assert!(proposal_line(&text, "add-beta").contains("valid"), "{text}");
    assert!(text.contains("● 1 active proposal\n"), "{text}");
}

#[test]
fn inventory_census_counts_missing_containers_and_malformed_blocks() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    write_durable(
        &fixture,
        "documentation/specifications/no-container.md",
        "# x\n\nAuthored prose.\n",
    );
    write_durable(
        &fixture,
        "documentation/specifications/empty-container.md",
        "# x\n\n## Requirements\n",
    );
    write_durable(
        &fixture,
        "documentation/specifications/countable-bad.md",
        "# x\n\n## Requirements\n\n### Requirement: Bad\nThe system SHALL fail.\n",
    );
    write_durable(&fixture, "documentation/designs/empty.md", "");
    let specs = fixture.project_root().join("documentation/specifications");
    std::fs::write(specs.join("unreadable.md"), [0xff, 0xfe]).unwrap();

    let text = survey_stdout(&fixture);
    // The unreadable sibling makes the kind census incomplete:
    // successful rows keep their counts, the kind total is null.
    assert!(text.contains("3 specifications, 1 designs"), "{text}");
    assert!(!text.contains("(1 requirement)"), "{text}");
    assert!(text.contains("▪ countable-bad — 1 requirement — documentation/specifications/countable-bad.md"), "{text}");
    assert!(
        text.contains("▪ empty-container — 0 requirements"),
        "{text}"
    );
    assert!(text.contains("▪ no-container — 0 requirements"), "{text}");
    assert!(
        text.contains("▪ empty — 0 sections — documentation/designs/empty.md"),
        "{text}"
    );
    assert!(
        text.contains("documentation/specifications/unreadable.md — error:"),
        "{text}"
    );
    assert!(text.contains("cannot read artifact document"), "{text}");
    assert!(
        text.find("▪ countable-bad").unwrap()
            < text.find("▪ empty-container").unwrap(),
        "countable rows sort ahead of zero rows:\n{text}"
    );

    // Validate keeps its own invalid outcomes over the same files.
    let swept = nbspec(&fixture, &["validate", "artifacts"]);
    assert_eq!(swept.status.code(), Some(1));
    let report = stderr_of(&swept);
    assert!(report.contains("countable-bad.md: invalid"), "{report}");
    assert!(report.contains("no #### Scenario: block"), "{report}");
}

pub(super) fn write_custom_structure(
    fixture: &Fixture,
    name: &str,
    body: &str,
) {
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

#[tokio::test]
async fn external_inventory_unbound_documents_are_error_entries() {
    let fixture = Fixture::new();
    write_custom_structure(
        &fixture,
        "extsurvey",
        "\
name = \"extsurvey\"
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
    write_durable(
        &fixture,
        "documentation/specifications/good.md",
        &spec_with_requirements(1),
    );
    write_durable(
        &fixture,
        "documentation/designs/note.md",
        "# design\n\nContent.\n",
    );

    let text = survey_stdout(&fixture);
    // The spec kind's parser is unregistered: binding fails per
    // document and nothing launches. The design kind binds only a
    // validator: presence counting needs no representation, so
    // its row succeeds and no validator is invoked.
    assert!(text.contains("could not be bound"), "{text}");
    assert!(text.contains("0 specifications"), "{text}");
    assert!(text.contains("1 designs"), "{text}");
    assert!(
        !text.contains("(0 requirements)"),
        "external kind reports no numeric total:\n{text}"
    );

    // Structured pin: the external unit-bearing kind summary is
    // null (no counting capability), beside the per-document
    // error entry with null units — never a numeric zero.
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
    assert_eq!(specs["units"], serde_json::Value::Null);
    assert_eq!(specs["unit_name"], "requirement");
    let entry = structured["inventory"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == "documentation/specifications/good.md")
        .expect("good.md entry");
    assert_eq!(entry["units"], serde_json::Value::Null);
    assert!(
        entry["error"]
            .as_str()
            .unwrap_or_default()
            .contains("could not be bound"),
        "{entry}"
    );
    let design_entry = structured["inventory"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == "documentation/designs/note.md")
        .expect("note.md entry");
    assert_eq!(design_entry["units"], 0);
    assert_eq!(design_entry["unit_name"], "section");
    assert_eq!(design_entry["error"], serde_json::Value::Null);
}

#[cfg(unix)]
#[test]
fn symlinked_proposals_root_is_refused_without_external_bytes() {
    let fixture = Fixture::new();
    let outside = fixture.home_dir().join("outside-proposals");
    std::fs::create_dir_all(outside.join("add-fake")).unwrap();
    std::fs::write(
        outside.join("add-fake/RECORD.md"),
        "{\"record_version\":1,\"proposal_id\":\"add-fake\",\"title\":\"SECRET-TITLE\",\"status\":\"draft\",\"structure\":\"nbspec-default\",\"notebook\":\"x\",\"created_at\":\"2026-01-01T00:00:00Z\",\"updated_at\":\"2026-01-01T00:00:00Z\"}\n",
    )
    .unwrap();
    let proposals = fixture.notebook_path().join("proposals");
    std::fs::create_dir_all(&proposals).unwrap();
    std::fs::rename(
        &proposals,
        fixture.notebook_path().join("proposals-real"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, &proposals).unwrap();

    let text = survey_stdout(&fixture);
    assert!(text.contains("◉ proposals — error:"), "{text}");
    assert!(text.contains("is a symlink; refusing to follow"), "{text}");
    assert!(!text.contains("SECRET-TITLE"), "{text}");
    assert!(!text.contains("add-fake"), "{text}");
}

#[cfg(unix)]
#[test]
fn symlinked_record_is_refused_without_external_bytes() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    let record = change_dir(&fixture, "add-alpha").join("RECORD.md");
    let original = std::fs::read_to_string(&record).unwrap();
    let outside_file = fixture.home_dir().join("outside-record.json");
    std::fs::write(
        &outside_file,
        original.replace("\"title\": \"Demo\"", "\"title\": \"SECRETRECORD\""),
    )
    .unwrap();
    std::fs::remove_file(&record).unwrap();
    std::os::unix::fs::symlink(&outside_file, &record).unwrap();

    let text = survey_stdout(&fixture);
    let line = proposal_line(&text, "add-alpha");
    assert!(line.contains("error:"), "{line}");
    assert!(line.contains("RECORD note"), "{line}");
    assert!(!text.contains("SECRETRECORD"), "{text}");
    assert!(text.contains("● 0 active proposals"), "{text}");
}

const EXTERNAL_VERDICT: &str = "\
```json
{\"reviewer\":\"ExternalReviewer\",\"gate\":\"merge\",\"verdict\":\"approve\",\"aggregate_hash\":\"abc\",\"timestamp\":\"2026-01-01T00:00:00Z\"}
```
";

#[cfg(unix)]
#[test]
fn symlinked_verdict_paths_are_unreadable_without_external_reviewer() {
    // Linked verdicts directory.
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    let outside = fixture.home_dir().join("outside-verdicts");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("linked.md"), EXTERNAL_VERDICT).unwrap();
    std::os::unix::fs::symlink(
        &outside,
        change_dir(&fixture, "add-alpha").join("verdicts"),
    )
    .unwrap();
    let text = survey_stdout(&fixture);
    let line = proposal_line(&text, "add-alpha");
    assert!(line.contains("gate merge unreadable"), "{line}");
    assert!(!text.contains("ExternalReviewer"), "{text}");

    // Linked verdict note inside a real directory.
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    let outside_file = fixture.home_dir().join("outside-verdict.md");
    std::fs::write(&outside_file, EXTERNAL_VERDICT).unwrap();
    let verdicts = change_dir(&fixture, "add-alpha").join("verdicts");
    std::fs::create_dir_all(&verdicts).unwrap();
    std::os::unix::fs::symlink(&outside_file, verdicts.join("linked.md"))
        .unwrap();
    let text = survey_stdout(&fixture);
    let line = proposal_line(&text, "add-alpha");
    assert!(line.contains("gate merge unreadable"), "{line}");
    assert!(!text.contains("ExternalReviewer"), "{text}");

    // Non-regular verdict occupant (a directory named like a note).
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    let verdicts = change_dir(&fixture, "add-alpha").join("verdicts");
    std::fs::create_dir_all(verdicts.join("dir.md")).unwrap();
    let text = survey_stdout(&fixture);
    let line = proposal_line(&text, "add-alpha");
    assert!(line.contains("gate merge unreadable"), "{line}");
    assert!(line.contains("not a regular file"), "{line}");
}

#[cfg(unix)]
#[test]
fn symlinked_candidate_directory_is_refused_without_external_bytes() {
    let fixture = Fixture::new();
    author_change(&fixture, "add-alpha");
    let record = change_dir(&fixture, "add-alpha").join("RECORD.md");
    let original = std::fs::read_to_string(&record).unwrap();
    let outside = fixture.home_dir().join("outside-alpha");
    std::fs::rename(change_dir(&fixture, "add-alpha"), &outside).unwrap();
    std::fs::write(
        outside.join("RECORD.md"),
        original
            .replace("\"title\": \"Demo\"", "\"title\": \"SECRETCANDIDATE\""),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, change_dir(&fixture, "add-alpha"))
        .unwrap();

    let text = survey_stdout(&fixture);
    let line = proposal_line(&text, "add-alpha");
    assert!(line.contains("error:"), "{line}");
    assert!(line.contains("symlink"), "{line}");
    assert!(!text.contains("SECRETCANDIDATE"), "{text}");
    assert!(text.contains("● 0 active proposals"), "{text}");
}

#[test]
fn absent_notebook_cli_succeeds_without_creation() {
    let fixture = Fixture::new();
    write_durable(
        &fixture,
        "documentation/specifications/good.md",
        &spec_with_requirements(1),
    );
    let missing = fixture
        .notebook_path()
        .parent()
        .unwrap()
        .join("no-such-notebook");
    let surveyed =
        nbspec_with_notebook(&fixture, "no-such-notebook", &["survey"]);
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    let text = stdout_of(&surveyed);
    assert!(text.contains("● 0 active proposals"), "{text}");
    assert!(text.contains("## proposals\n(none)"), "{text}");
    assert!(text.contains("▪ good — 1 requirement"), "{text}");
    assert!(!missing.exists(), "survey must not create the notebook");
}
