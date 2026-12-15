//! End-to-end lifecycle test: create → author → validate → render →
//! merge, driving the compiled binary against a scratch notebook and
//! a scratch project repository.
//!
//! The binary runs with its working directory inside a scratch git
//! repository (the fixture's `working_dir`), so the resolved project
//! root — and therefore every merge write — stays inside the test
//! sandbox. The scratch notebook lives in nb-api's isolated
//! [`NbTestEnv`] `NB_DIR` (see `super::harness`); the fixture root is
//! removed on drop, so the operator's real notebook list and repo are
//! never touched.

use std::process::{Command, Output};

use super::harness::Fixture;

pub(super) const CHANGE_ID: &str = "add-demo";

pub(super) const SPECIFICATION: &str = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users before granting access.

#### Scenario: Valid login
- **WHEN** a user submits correct credentials
- **THEN** a session begins
";

/// Runs the nbspec binary inside the scratch project against the
/// scratch notebook, with the fixture's environment applied (scrubs
/// `GIT_*`, sets `NB_DIR`/`HOME`/`PATH`/git identity, and `cwd` to the
/// project root).
pub(super) fn nbspec(fixture: &Fixture, arguments: &[&str]) -> Output {
    // Commit direct notebook edits first (see commit_notebook):
    // without nb's former auto-checkpoint side effect, a
    // transaction refuses a dirty baseline.
    commit_notebook(fixture);
    let mut command = Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .args(["--notebook", fixture.notebook()])
        .args(arguments)
        .output()
        .unwrap()
}

/// Like [`nbspec`], but pipes `stdin_content` to the subprocess's
/// standard input — the transport for `--comment-file -`. Same
/// hygiene as [`nbspec`]: fixture environment applied, `NB_DIR`
/// pinned to the isolated root.
fn nbspec_with_stdin(
    fixture: &Fixture,
    arguments: &[&str],
    stdin_content: &str,
) -> Output {
    use std::io::Write as _;
    use std::process::Stdio;
    let mut command = Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    let mut child = command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .args(["--notebook", fixture.notebook()])
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin_content.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

pub(super) fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub(super) fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Commits any direct filesystem edits in the scratch notebook.
///
/// nb-api 0.4.4 removed the `nb` spawns whose auto-checkpoints used
/// to commit such edits as a side effect, so a transaction now
/// refuses a dirty baseline. Tests write notes directly (as an
/// agent's editor would); committing here mirrors what a real
/// editor must do — commit via `nb` or git — before invoking a
/// transacting verb. Skips clean trees.
pub(super) fn commit_notebook(fixture: &Fixture) {
    let notebook = fixture.notebook_path();
    let mut status = Command::new("git");
    fixture.configure_std(&mut status);
    let status = status
        .args(["-C"])
        .arg(&notebook)
        .args(["status", "--porcelain"])
        .output()
        .expect("git status must run");
    if String::from_utf8_lossy(&status.stdout).trim().is_empty() {
        return;
    }
    let mut add = Command::new("git");
    fixture.configure_std(&mut add);
    assert!(
        add.args(["-C"])
            .arg(&notebook)
            .args(["add", "-A"])
            .status()
            .expect("git add must run")
            .success(),
        "git add must succeed"
    );
    let mut commit = Command::new("git");
    fixture.configure_std(&mut commit);
    assert!(
        commit
            .args(["-C"])
            .arg(&notebook)
            .args(["commit", "-m", "test checkpoint"])
            .status()
            .expect("git commit must run")
            .success(),
        "git commit must succeed"
    );
}

#[test]
fn change_lifecycle_end_to_end() {
    let fixture = Fixture::new();

    // Create scaffolds the namespace without touching the repository.
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    assert!(stdout_of(&created).contains("Created change add-demo"));

    // A fresh change is invalid: both required artifacts unauthored.
    // Contract: exit 1, empty stdout, banner-free report on stderr.
    let invalid = nbspec(&fixture, &["validate", CHANGE_ID]);
    assert_eq!(invalid.status.code(), Some(1));
    assert_eq!(stdout_of(&invalid), "");
    let report = stderr_of(&invalid);
    assert!(!report.contains("Error:"), "unexpected banner: {report}");
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(lines[0], "change add-demo is invalid: 2 violations");
    assert!(
        lines[1].starts_with("proposals/add-demo/proposal.md: [proposal]")
    );
    assert!(
        lines[2].starts_with(
            "proposals/add-demo/specifications/: [specifications]"
        )
    );

    // Author the proposal and one delta specification directly on the
    // notebook filesystem, as an agent's editor would.
    let change_directory =
        fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(change_directory.join("proposal.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve the lifecycle.\n\n## What Changes\n\nProve the lifecycle.\n");
    std::fs::write(change_directory.join("proposal.md"), proposal).unwrap();
    let specification_note =
        change_directory.join("specifications/user-auth.md");
    std::fs::write(&specification_note, SPECIFICATION).unwrap();

    // The authored change validates: exit 0 and a one-line summary.
    let valid = nbspec(&fixture, &["validate", CHANGE_ID]);
    assert!(valid.status.success(), "{}", stderr_of(&valid));
    assert!(
        stdout_of(&valid).contains(
            "Change add-demo is valid: 2 documents checked against structure nbspec-default"
        )
    );

    // Render writes the scratch tree byte-for-byte and leaves the
    // repository untouched.
    let rendered = nbspec(&fixture, &["render", CHANGE_ID]);
    assert!(rendered.status.success(), "{}", stderr_of(&rendered));
    let scratch_document = fixture
        .project_root()
        .join(".auxiliary/temporary/renders")
        .join(fixture.notebook())
        .join(CHANGE_ID)
        .join("specifications/user-auth.md");
    assert_eq!(
        std::fs::read_to_string(&scratch_document).unwrap(),
        SPECIFICATION
    );
    assert!(!fixture.project_root().join("documentation").exists());

    // The complete diff is pure git-format output for piping,
    // opening with the target-less proposal section (full
    // coverage and scratch-preservation checks live in
    // `super::complete_diff`).
    let diffed = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(diffed.status.success(), "{}", stderr_of(&diffed));
    let diff = stdout_of(&diffed);
    assert!(diff.starts_with(
        "diff --git a/proposals/add-demo/proposal.md \
         b/proposals/add-demo/proposal.md"
    ));
    assert!(diff.contains("+### Requirement: User authentication"));

    // An unreviewed merge refuses at the review gate: an approving
    // verdict is the merge license, and none exists yet.
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "unreviewed merge must refuse");
    assert!(
        stderr_of(&refused).contains("review gate unsatisfied: no verdict"),
        "{}",
        stderr_of(&refused)
    );
    assert!(!fixture.project_root().join("documentation").exists());

    // A revise verdict without findings refuses; so does a comment
    // file that cannot be read. Findings supplied via --comment-file
    // record — and then block the merge as revise-outstanding.
    let moodless = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "revise",
            "--reviewer",
            "itest",
        ],
    );
    assert!(
        !moodless.status.success(),
        "comment-less revise must refuse"
    );
    assert!(stderr_of(&moodless).contains("requires a comment"));
    let unreadable = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "revise",
            "--reviewer",
            "itest",
            "--comment-file",
            "absent-findings.md",
        ],
    );
    assert!(
        !unreadable.status.success(),
        "unreadable comment file must refuse"
    );
    assert!(
        stderr_of(&unreadable).contains("cannot read the review comment file")
    );
    let findings_file = fixture.project_root().join("itest-findings.md");
    std::fs::write(&findings_file, "tighten the scenario wording").unwrap();
    let revised = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "revise",
            "--reviewer",
            "itest",
            "--comment-file",
            "itest-findings.md",
        ],
    );
    assert!(revised.status.success(), "{}", stderr_of(&revised));
    std::fs::remove_file(&findings_file).unwrap();
    let blocked = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!blocked.status.success(), "revise-outstanding must refuse");
    assert!(
        stderr_of(&blocked).contains("latest verdict is revise by itest"),
        "{}",
        stderr_of(&blocked)
    );

    // A newer approving verdict supersedes the revise and satisfies
    // the gate; its optional comment arrives inline and literally.
    let approved = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "supersedes after rework",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let approved_output = stdout_of(&approved);
    assert!(approved_output.contains("Recorded approve verdict by itest"));

    // The recorded verdict's `note={verdicts_folder}/{name}.md`
    // structured output MUST point at a file that actually exists
    // and whose basename equals the verdict id — the title is the
    // single source of truth for the verdict's identity, and the
    // on-disk filename is `nb`'s derivation of that title. This
    // regression-guards the `add_note(None, ...)` → `add_note(
    // Some(&name), ...)` switch in the verdict writer.
    let verdict_note_qualified = approved_output
        .lines()
        .find_map(|line| line.strip_prefix("note=").map(str::to_string))
        .expect("approved verdict output must contain `note=...` line");
    // The `note=` line is `<notebook>:<relative-path>` (per `nb`'s
    // qualified-path output). The test resolves relative to the
    // notebook root, so strip the `<notebook>:` prefix.
    let verdict_note_path = verdict_note_qualified
        .split_once(':')
        .map(|(_, rest)| rest.to_string())
        .unwrap_or(verdict_note_qualified);
    let verdict_note_filename = std::path::Path::new(&verdict_note_path)
        .file_name()
        .and_then(|name| name.to_str())
        .expect("verdict note path must have a UTF-8 basename");
    let absolute_verdict_note =
        fixture.notebook_path().join(&verdict_note_path);
    assert!(
        absolute_verdict_note.is_file(),
        "recorded verdict note path must exist on disk: {verdict_note_path} \
         (resolved: {})",
        absolute_verdict_note.display()
    );
    assert!(
        !verdict_note_filename.is_empty()
            && verdict_note_filename.ends_with(".md"),
        "verdict note filename must be a non-empty `.md` basename: {verdict_note_filename:?}"
    );
    // The basename (without `.md`) is the verdict id the gate binds to.
    let verdict_id = verdict_note_filename
        .strip_suffix(".md")
        .expect(".md suffix");
    assert!(
        !verdict_id.is_empty(),
        "verdict id (basename without `.md`) must be non-empty"
    );
    // Verdict ids: `<YYYYMMDDHHMMSS>-<pid-hex>-<6-hex>-<seq-hex>`.
    assert!(
        nbspec::reviews::is_verdict_note_id(verdict_id),
        "verdict id must match collision-resistant note-id shape, got: {verdict_id:?}"
    );
    // Body assertion per MCP Owner's [P1] regression spec:
    // - starts with `# {verdict_id}\n\n```json\n` (nb materializes
    //   the title as the leading H1, so the H1 is materializing
    //   exactly once — NOT duplicated)
    // - contains exactly one fenced JSON payload
    // - does NOT contain a second duplicate `# {verdict_id}` heading
    //   (which would be the `DuplicateTitleHeading` failure mode
    //   that the verdict writer's body change guards against)
    let body = std::fs::read_to_string(&absolute_verdict_note)
        .expect("read verdict note body");
    let expected_prefix = format!("# {verdict_id}\n\n```json\n");
    let expected_prefix_crlf = format!("# {verdict_id}\r\n\r\n```json\r\n");
    assert!(
        body.starts_with(&expected_prefix)
            || body.starts_with(&expected_prefix_crlf),
        "verdict body must start with `# {{verdict_id}}\\n\\n```json\\n` \
         (or the line-ending-normalized CRLF equivalent); body starts with: {:?}",
        body.chars().take(80).collect::<String>()
    );
    // Strip line endings for the count / containment assertions so
    // the regression is robust to either LF or CRLF terminators.
    let body_normalized = body.replace("\r\n", "\n");
    let fence_count = body_normalized.matches("```json").count();
    assert_eq!(
        fence_count, 1,
        "verdict body must contain exactly one fenced JSON payload (got {fence_count}):\n{body}"
    );
    let duplicate_h1_count = body_normalized
        .matches(&format!("# {verdict_id}\n"))
        .count();
    assert_eq!(
        duplicate_h1_count, 1,
        "verdict body must contain the title-derived H1 exactly once \
         (got {duplicate_h1_count}); body:\n{body}"
    );

    // A second reviewer's outstanding revise coexists without blocking:
    // slice-1 policy is satisfied by any single current approval, and
    // display lists every reviewer's standing position. Its findings
    // arrive on standard input via `--comment-file -`; the display
    // assertion below proves the piped content landed in the verdict.
    let dissent = nbspec_with_stdin(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "revise",
            "--reviewer",
            "qa",
            "--comment-file",
            "-",
        ],
        "prefer stronger scenario names",
    );
    assert!(dissent.status.success(), "{}", stderr_of(&dissent));
    let displayed = nbspec(&fixture, &["display", CHANGE_ID]);
    assert!(displayed.status.success(), "{}", stderr_of(&displayed));
    let display_output = stdout_of(&displayed);
    assert!(display_output.contains("## review"), "{display_output}");
    assert!(
        display_output.contains("merge: approve by itest (current,"),
        "{display_output}"
    );
    assert!(
        display_output.contains("merge: revise by qa (outstanding,"),
        "{display_output}"
    );
    assert!(display_output.contains("prefer stronger scenario names"));

    // Merge transfers the durable document with provenance and writes
    // the change archive; the missing LFS rule draws a warning.
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(merged.status.success(), "{}", stderr_of(&merged));
    let merge_output = stdout_of(&merged);
    assert!(
        merge_output
            .contains("wrote documentation/specifications/user-auth.md")
    );
    assert!(
        merge_output
            .contains("archived documentation/archives/add-demo.tar.zst")
    );
    assert!(merge_output.contains("warning: no .gitattributes rule"));
    assert!(
        merge_output.contains("retired proposals/add-demo/"),
        "merge retires the namespace: {merge_output}"
    );
    assert!(
        !fixture
            .notebook_path()
            .join("proposals")
            .join(CHANGE_ID)
            .exists(),
        "retired namespace is deleted from the notebook"
    );
    let target = fixture
        .project_root()
        .join("documentation/specifications/user-auth.md");
    let merged_content = std::fs::read_to_string(&target).unwrap();
    assert!(
        merged_content.starts_with("<!-- nbspec: change=add-demo notebook=")
    );
    assert!(
        merged_content.ends_with(
            SPECIFICATION
                .replace("## ADDED Requirements", "## Requirements")
                .as_str()
        )
    );
    assert!(
        fixture
            .project_root()
            .join("documentation/archives/add-demo.tar.zst")
            .is_file()
    );

    // The archive preserves the review trail: every verdict note
    // rides alongside meta and work (three verdicts stand: itest's
    // superseded revise, itest's approve, qa's outstanding revise).
    let archive_bytes = std::fs::read(
        fixture
            .project_root()
            .join("documentation/archives/add-demo.tar.zst"),
    )
    .unwrap();
    let decompressed = zstd::decode_all(archive_bytes.as_slice()).unwrap();
    let mut archive = tar::Archive::new(decompressed.as_slice());
    let entry_paths: Vec<String> = archive
        .entries()
        .unwrap()
        .map(|entry| entry.unwrap().path().unwrap().display().to_string())
        .collect();
    assert!(entry_paths.iter().any(|path| path == "add-demo/meta.md"));
    assert!(entry_paths.iter().any(|path| path == "add-demo/work.md"));
    assert!(
        entry_paths
            .iter()
            .any(|path| path == "add-demo/namespace/meta.md")
    );
    assert!(
        entry_paths
            .iter()
            .any(|path| path
                == "add-demo/namespace/specifications/user-auth.md")
    );
    assert_eq!(
        entry_paths
            .iter()
            .filter(|path| path.starts_with("add-demo/verdicts/"))
            .count(),
        3,
        "all three verdict notes must be archived: {entry_paths:?}"
    );
    assert!(
        !fixture
            .project_root()
            .join("documentation/verdicts")
            .exists()
            && !fixture
                .project_root()
                .join("documentation/specifications/verdicts")
                .exists(),
        "verdicts never materialize to the repository tree"
    );

    // Re-merge after retirement reports already-merged: no writes,
    // no moves, no deletions.
    let remerged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(remerged.status.success(), "{}", stderr_of(&remerged));
    let remerge_output = stdout_of(&remerged);
    assert!(
        remerge_output.contains("already merged"),
        "remerge reports already-merged: {remerge_output}"
    );
    assert!(
        remerge_output.contains("documentation/archives/add-demo.tar.zst"),
        "already-merged names the tarball: {remerge_output}"
    );

    // A retired id cannot be recreated: the on-disk tarball claims it.
    let recreated =
        nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert_eq!(recreated.status.code(), Some(1));
    assert!(
        stderr_of(&recreated).contains("add-demo.tar.zst"),
        "tarball collision names the tarball: {}",
        stderr_of(&recreated)
    );

    // A corrupt tarball fails closed: neither already-merged nor
    // overwrite, and the namespace stays absent.
    std::fs::write(
        fixture
            .project_root()
            .join("documentation/archives/add-demo.tar.zst"),
        b"not a tarball",
    )
    .unwrap();
    let corrupt = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert_eq!(corrupt.status.code(), Some(1));
    assert!(
        stderr_of(&corrupt).contains("inspection"),
        "corrupt tarball demands inspection: {}",
        stderr_of(&corrupt)
    );
}

/// Regression for issues/1 + issues/8: `display` constructed nb
/// selectors using filename stems (e.g. `proposal`) instead of full
/// filenames (`proposal.md`). When a proposal note's H1 diverged from
/// the literal stem, `nb` could not resolve the selector, and
/// `artifact_has_content` swallowed the error as "no content" —
/// reporting an authored proposal as "ready to author".
#[test]
fn display_reports_authored_when_h1_diverges_from_selector_stem() {
    let fixture = Fixture::new();

    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    // Author the proposal with an H1 that does NOT match the note
    // filename stem ("proposal"). Before the fix, this caused nb to
    // fail selector resolution, and display reported "ready to author".
    let change_directory =
        fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::write(
        change_directory.join("proposal.md"),
        "# A Human-Readable Title\n\n## Why\n\nBody text that counts as authored.\n",
    )
    .unwrap();

    let displayed = nbspec(&fixture, &["display", CHANGE_ID]);
    assert!(displayed.status.success(), "{}", stderr_of(&displayed));
    let output = stdout_of(&displayed);
    assert!(
        output.contains("- proposal: authored"),
        "expected authored state, got: {output}"
    );

    // display --full must also succeed (reads the note via show_note).
    let full_displayed = nbspec(&fixture, &["display", "--full", CHANGE_ID]);
    assert!(
        full_displayed.status.success(),
        "{}",
        stderr_of(&full_displayed)
    );
    let full_output = stdout_of(&full_displayed);
    assert!(
        full_output.contains("A Human-Readable Title"),
        "expected proposal content in --full output: {full_output}"
    );
}
/// Missing note/folder must classify as absence (ready/empty), not
/// unreadable, on both short and `--full` display.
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

    // --- missing note: delete proposal.md ---
    std::fs::remove_file(change_directory.join("proposal.md")).unwrap();
    let displayed = nbspec(&fixture, &["display", CHANGE_ID]);
    assert!(displayed.status.success(), "{}", stderr_of(&displayed));
    let output = stdout_of(&displayed);
    assert!(
        output.contains("- proposal: ready to author"),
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
    let full_missing = nbspec(&fixture, &["display", "--full", CHANGE_ID]);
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

/// Inspection faults other than absence must surface as `unreadable`,
/// never as `(empty)`: when a folder target is occupied by a regular
/// file, directory inspection fails with a non-`NotFound` I/O error
/// and display must report it instead of masking it as empty.
/// (P2 follow-up: the first `dir_has_notes` cut collapsed every
/// inspection fault into `false`.)
#[test]
fn display_reports_unreadable_when_folder_target_is_not_a_directory() {
    let fixture = Fixture::new();

    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    // Occupy the specifications/ target with a regular file.
    let specs = fixture
        .notebook_path()
        .join("proposals")
        .join(CHANGE_ID)
        .join("specifications");
    std::fs::remove_dir_all(&specs).unwrap();
    std::fs::write(&specs, "not a directory\n").unwrap();

    let displayed = nbspec(&fixture, &["display", "--full", CHANGE_ID]);
    assert!(displayed.status.success(), "{}", stderr_of(&displayed));
    let output = stdout_of(&displayed);
    let section = output.split("## specifications/").nth(1).unwrap_or("");
    assert!(
        section.contains("(unreadable:"),
        "non-directory folder target must be unreadable: {output}"
    );
    assert!(
        !section
            .split("## ")
            .next()
            .unwrap_or("")
            .contains("(empty)"),
        "non-directory folder target must not be reported empty: {output}"
    );
}

/// Regression for reviews/8: the FIRST review on a change must report
/// the authoritative QUALIFIED note path (`<notebook>:<folder>/<file>`)
/// in both text and structured output. Before the fix, `review` found
/// the note op via `outcome.ops.first()`; when the `verdicts/` folder
/// was created in the same transaction (first review), op zero was the
/// folder op with no selector, so the reported `note=` fell back to an
/// unqualified `verdicts/<name>.md`.
#[test]
fn first_review_reports_qualified_note_path() {
    let fixture = Fixture::new();

    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    // First review on the change: the `verdicts/` folder does not
    // exist yet, so it is created inside the same transaction.
    let reviewed = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "first review",
        ],
    );
    assert!(reviewed.status.success(), "{}", stderr_of(&reviewed));
    let output = stdout_of(&reviewed);

    // The text `note=` MUST be the qualified `<notebook>:<path>`
    // selector, never a bare `verdicts/<name>.md`.
    let note_line = output
        .lines()
        .find_map(|line| line.strip_prefix("note=").map(str::to_string))
        .expect("review output must contain `note=...` line");
    let qualified_prefix =
        format!("{}:proposals/{CHANGE_ID}/verdicts/", fixture.notebook());
    assert!(
        note_line.starts_with(&qualified_prefix),
        "first-review note= must be qualified as \
         `<notebook>:proposals/<change>/verdicts/<name>.md`, got: {note_line:?}"
    );

    // The resolved on-disk file must exist under the notebook.
    let relative_path = note_line
        .split_once(':')
        .map(|(_, rest)| rest)
        .unwrap_or(&note_line);
    assert!(
        fixture.notebook_path().join(relative_path).is_file(),
        "recorded verdict note must exist on disk: {relative_path}"
    );
}

/// Surgical delta merge across two changes: the first merges a
/// full ADDED spec, the second applies REMOVED + ADDED against the
/// existing target, warns on the already-absent name, and remerges
/// idempotently.
#[test]
fn surgical_delta_merge_end_to_end() {
    const SECOND_ID: &str = "add-demo2";
    const LEGACY_SPEC: &str = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users.

#### Scenario: Valid login
- **WHEN** valid credentials arrive
- **THEN** a session begins

### Requirement: Legacy login
The system SHALL keep legacy login.

#### Scenario: Legacy path
- **WHEN** legacy credentials arrive
- **THEN** a session begins
";
    const DELTA_SPEC: &str = "\
# user-auth

## ADDED Requirements

### Requirement: Session refresh
The system SHALL refresh sessions.

#### Scenario: Refresh
- **WHEN** expiry nears
- **THEN** the session refreshes

## REMOVED Requirements

### Requirement: Legacy login

### Requirement: Ghost
";
    let fixture = Fixture::new();
    for (id, spec) in [(CHANGE_ID, LEGACY_SPEC), (SECOND_ID, DELTA_SPEC)] {
        let created = nbspec(&fixture, &["create", id, "--title", "Demo"]);
        assert!(created.status.success(), "{}", stderr_of(&created));
        let dir = fixture.notebook_path().join("proposals").join(id);
        let mut proposal =
            std::fs::read_to_string(dir.join("proposal.md")).unwrap();
        proposal.push_str("\n## Why\n\nProve surgical merge.\n\n## What Changes\n\nProve surgical merge.\n");
        std::fs::write(dir.join("proposal.md"), proposal).unwrap();
        std::fs::write(dir.join("specifications/user-auth.md"), spec).unwrap();
        let valid = nbspec(&fixture, &["validate", id]);
        assert!(valid.status.success(), "{}", stderr_of(&valid));
        let approved = nbspec(
            &fixture,
            &[
                "review",
                id,
                "--verdict",
                "approve",
                "--reviewer",
                "itest",
                "--comment",
                "ok",
            ],
        );
        assert!(approved.status.success(), "{}", stderr_of(&approved));
    }
    let first = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(first.status.success(), "{}", stderr_of(&first));
    let second = nbspec(&fixture, &["merge", SECOND_ID]);
    assert!(second.status.success(), "{}", stderr_of(&second));
    let output = stdout_of(&second);
    assert!(
        output.contains("wrote documentation/specifications/user-auth.md"),
        "surgical merge writes: {output}"
    );
    assert!(
        output.contains("warning:"),
        "already-absent removal warns: {output}"
    );
    assert!(
        output.contains("Ghost"),
        "warning names the requirement: {output}"
    );
    let target = fixture
        .project_root()
        .join("documentation/specifications/user-auth.md");
    let merged = std::fs::read_to_string(&target).unwrap();
    let (_, body) = merged.split_once('\n').expect("provenance header");
    assert!(
        body.contains("### Requirement: User authentication"),
        "kept: {body}"
    );
    assert!(
        body.contains("### Requirement: Session refresh"),
        "added: {body}"
    );
    assert!(!body.contains("Legacy login"), "removed: {body}");
    // Already-merged remerge: the namespace is retired, so no
    // writes, no warnings, no drift — just the tarball record.
    let again = nbspec(&fixture, &["merge", SECOND_ID]);
    assert!(again.status.success(), "{}", stderr_of(&again));
    let again_output = stdout_of(&again);
    assert!(
        again_output.contains("already merged"),
        "remerge reports already-merged: {again_output}"
    );
}

/// Native plain differential refuses: a specifications note with no
/// operation declaration is an authoring error under the declared
/// differential mode. Merge reports the native diagnostic and
/// writes no target, publishes no archive, and retires no namespace.
#[test]
fn plain_native_differential_refuses_at_merge() {
    let fixture = Fixture::new();
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("proposal.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve plain refusal.\n");
    std::fs::write(dir.join("proposal.md"), proposal).unwrap();
    std::fs::write(
        dir.join("specifications/plain.md"),
        "# plain\n\nJust prose, no operations declared.\n",
    )
    .unwrap();
    let approved = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    let stderr = stderr_of(&refused);
    assert!(
        stderr.contains("declares no operations"),
        "refusal names the missing declaration: {stderr}"
    );
    assert!(
        !fixture
            .project_root()
            .join("documentation/specifications/plain.md")
            .exists(),
        "refusal writes no target"
    );
    assert!(
        !fixture
            .project_root()
            .join(format!("documentation/archives/{CHANGE_ID}.tar.zst"))
            .exists(),
        "refusal publishes no archive"
    );
    assert!(
        fixture
            .notebook_path()
            .join("proposals")
            .join(CHANGE_ID)
            .exists(),
        "refusal retires no namespace"
    );
}

/// Genuine empty differential still warns and skips: a declared
/// ADDED section with no effective operations writes nothing but
/// does not refuse the change.
#[test]
fn genuine_empty_differential_warns_and_skips() {
    let fixture = Fixture::new();
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("proposal.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve empty skip.\n");
    std::fs::write(dir.join("proposal.md"), proposal).unwrap();
    std::fs::write(dir.join("specifications/user-auth.md"), SPECIFICATION)
        .unwrap();
    std::fs::write(
        dir.join("specifications/empty.md"),
        "# empty\n\n## ADDED Requirements\n",
    )
    .unwrap();
    let approved = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(merged.status.success(), "{}", stderr_of(&merged));
    let output = stdout_of(&merged);
    assert!(
        output.contains("wrote documentation/specifications/user-auth.md"),
        "surgical merge writes: {output}"
    );
    assert!(
        output.contains("no effective operation")
            || output.contains("empty plan"),
        "empty differential warns: {output}"
    );
    assert!(
        !fixture
            .project_root()
            .join("documentation/specifications/empty.md")
            .exists(),
        "empty differential writes no target"
    );
}
