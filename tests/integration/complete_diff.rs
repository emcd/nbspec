//! End-to-end complete-change diff test: `render --diff` covers
//! the proposal, specification delta, and synthesized tasks in one
//! output, and writes no scratch tree (repo-local scratch renders
//! are preserved byte-for-byte).

use super::harness::Fixture;
use super::lifecycle::{
    CHANGE_ID, SPECIFICATION, nbspec, stderr_of, stdout_of,
};

#[test]
fn complete_diff_covers_change_and_writes_no_scratch() {
    let fixture = Fixture::new();

    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    // Author the proposal and one delta specification directly on
    // the notebook filesystem, as an agent's editor would.
    let change_directory =
        fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(change_directory.join("proposal.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve the complete diff.\n");
    std::fs::write(change_directory.join("proposal.md"), proposal).unwrap();
    std::fs::write(
        change_directory.join("specifications/user-auth.md"),
        SPECIFICATION,
    )
    .unwrap();

    // Ordinary rendering writes the repo-local scratch tree.
    let rendered = nbspec(&fixture, &["render", CHANGE_ID]);
    assert!(rendered.status.success(), "{}", stderr_of(&rendered));
    let scratch_render = fixture
        .project_root()
        .join(".auxiliary/temporary/renders")
        .join(fixture.notebook())
        .join(CHANGE_ID);
    let scratch_document = scratch_render.join("specifications/user-auth.md");
    assert_eq!(
        std::fs::read_to_string(&scratch_document).unwrap(),
        SPECIFICATION
    );

    // Plant drift in the scratch render: a modified document and a
    // stale file ordinary rendering would replace wholesale.
    std::fs::write(&scratch_document, "modified\n").unwrap();
    std::fs::write(scratch_render.join("stale.txt"), "sentinel\n").unwrap();

    // The complete diff covers proposal, spec delta, and tasks in
    // rendered order with tasks last — and touches no scratch.
    let diffed = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(diffed.status.success(), "{}", stderr_of(&diffed));
    let diff = stdout_of(&diffed);
    assert!(diff.starts_with(
        "diff --git a/proposals/add-demo/proposal.md \
         b/proposals/add-demo/proposal.md"
    ));
    assert!(diff.contains(
        "diff --git a/documentation/specifications/user-auth.md \
         b/documentation/specifications/user-auth.md"
    ));
    assert!(diff.contains("+### Requirement: User authentication"));
    assert!(diff.contains(
        "diff --git a/proposals/add-demo/tasks.md \
         b/proposals/add-demo/tasks.md"
    ));
    let spec_at = diff
        .find("a/documentation/specifications/user-auth.md")
        .unwrap();
    let tasks_at = diff.find("a/proposals/add-demo/tasks.md").unwrap();
    assert!(spec_at < tasks_at, "tasks section is emitted last");
    assert_eq!(
        std::fs::read_to_string(scratch_render.join("stale.txt")).unwrap(),
        "sentinel\n"
    );
    assert_eq!(
        std::fs::read_to_string(&scratch_document).unwrap(),
        "modified\n"
    );
    assert!(!fixture.project_root().join("documentation").exists());
}
