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
        std::fs::read_to_string(change_directory.join("summary.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve the complete diff.\n");
    std::fs::write(change_directory.join("summary.md"), proposal).unwrap();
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
        "diff --git a/proposals/add-demo/summary.md \
         b/proposals/add-demo/summary.md"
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

/// Authors a change through the CLI create verb plus direct notebook
/// edits: proposal with Why/What Changes and one specification note.
fn author_change(
    fixture: &Fixture,
    proposal_id: &str,
    spec_path: &str,
    spec: &str,
) {
    let created = nbspec(fixture, &["create", proposal_id, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let change_directory =
        fixture.notebook_path().join("proposals").join(proposal_id);
    let mut proposal =
        std::fs::read_to_string(change_directory.join("summary.md")).unwrap();
    proposal
        .push_str("\n## Why\n\nProve it.\n\n## What Changes\n\nProve it.\n");
    std::fs::write(change_directory.join("summary.md"), proposal).unwrap();
    std::fs::write(change_directory.join(spec_path), spec).unwrap();
}

#[test]
fn modified_delta_shows_applied_surgical_hunk() {
    let fixture = Fixture::new();
    // Plant a legacy-form durable target (pre-normalization corpus
    // shape) with valid provenance from a prior change, as if moved
    // in by git rename. The successor MODIFIED must refuse the
    // unsupported shape in preview and merge until the file is
    // corrected directly (heading + re-stamp), after which the same
    // delta reads that baseline and applies surgically.
    let materialized_path = fixture
        .project_root()
        .join("documentation/specifications/user-auth.md");
    std::fs::create_dir_all(materialized_path.parent().unwrap()).unwrap();
    let stamped = nbspec::provenance::stamp(
        SPECIFICATION,
        "add-first",
        fixture.notebook(),
        "proposals/add-first/specifications/user-auth.md",
    );
    std::fs::write(&materialized_path, &stamped).unwrap();

    author_change(
        &fixture,
        "add-demo-next",
        "specifications/user-auth.md",
        "\n# user-auth\n\n## MODIFIED Requirements\n\n### Requirement: User authentication\nThe system SHALL authenticate users before granting access, incrementally.\n\n#### Scenario: Valid login\n- **WHEN** a user submits correct credentials\n- **THEN** a session begins\n",
    );
    let refused_preview =
        nbspec(&fixture, &["render", "add-demo-next", "--diff"]);
    assert!(!refused_preview.status.success());
    assert!(stdout_of(&refused_preview).is_empty(), "no partial diff");
    assert!(
        stderr_of(&refused_preview).contains("unsupported target shape"),
        "{}",
        stderr_of(&refused_preview)
    );
    let reviewed = nbspec(
        &fixture,
        &[
            "review",
            "add-demo-next",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
        ],
    );
    assert!(reviewed.status.success(), "{}", stderr_of(&reviewed));
    let refused_merge = nbspec(&fixture, &["merge", "add-demo-next"]);
    assert!(!refused_merge.status.success());
    let refusal_report =
        format!("{}{}", stdout_of(&refused_merge), stderr_of(&refused_merge));
    assert!(
        refusal_report.contains("unsupported target shape"),
        "merge refuses the legacy shape: {refusal_report}"
    );
    assert_eq!(
        std::fs::read_to_string(&materialized_path).unwrap(),
        stamped,
        "refused merge writes nothing"
    );

    // Correct the data directly: normalized container heading with
    // provenance re-stamped over the corrected body (header tokens
    // preserved), exactly the supported migration for legacy files.
    let (header, body) = nbspec::provenance::split_document(&stamped);
    let header = header.expect("planted provenance");
    let corrected_body =
        body.replace("## ADDED Requirements", "## Requirements");
    let corrected = nbspec::provenance::stamp(
        &corrected_body,
        &header.proposal_id,
        &header.notebook,
        &header.note,
    );
    std::fs::write(&materialized_path, &corrected).unwrap();

    // Now the same successor previews surgically and merges clean,
    // reading the corrected baseline.
    let diffed = nbspec(&fixture, &["render", "add-demo-next", "--diff"]);
    assert!(diffed.status.success(), "{}", stderr_of(&diffed));
    let diff = stdout_of(&diffed);
    assert!(
        diff.contains(
            "-The system SHALL authenticate users before granting access."
        ),
        "old normative line removed: {diff}"
    );
    assert!(
        diff.contains(
            "+The system SHALL authenticate users before granting access, incrementally."
        ),
        "new normative line added: {diff}"
    );
    assert!(
        !diff.contains("-### Requirement: User authentication"),
        "applied hunk is surgical, not wholesale replacement: {diff}"
    );
    let merged = nbspec(&fixture, &["merge", "add-demo-next"]);
    assert!(merged.status.success(), "{}", stderr_of(&merged));
    let updated = std::fs::read_to_string(&materialized_path).unwrap();
    assert!(updated.contains("incrementally."));
    assert!(updated.contains("## Requirements\n"));
    assert!(
        !updated.contains("## ADDED Requirements"),
        "container remains normalized: {updated}"
    );
}

#[test]
fn snake_case_counterpart_refuses_twin_creation() {
    let fixture = Fixture::new();
    // Plant a provenance-carrying underscore-stem original owned by
    // another change: the derived kebab target must not twin it.
    let specs_dir =
        fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&specs_dir).unwrap();
    std::fs::write(
        specs_dir.join("my_spec.md"),
        "<!-- nbspec: change=other-change notebook=nbspec \
         note=proposals/other-change/specifications/my_spec.md \
         hash=sha256:0000000000000000000000000000000000000000000000000000000000000000 -->\n\
         # my-spec\n\n## ADDED Requirements\n\n### Requirement: X\nThe system SHALL x.\n",
    )
    .unwrap();
    author_change(
        &fixture,
        "add-demo-next",
        "specifications/my_spec.md",
        "\
# my-spec

## ADDED Requirements

### Requirement: Y
The system SHALL y.
",
    );
    let reviewed = nbspec(
        &fixture,
        &[
            "review",
            "add-demo-next",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
        ],
    );
    assert!(reviewed.status.success(), "{}", stderr_of(&reviewed));
    let merged = nbspec(&fixture, &["merge", "add-demo-next"]);
    assert!(!merged.status.success(), "counterpart merge must refuse");
    let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
    assert!(
        report.contains("my_spec.md") && report.contains("other-change"),
        "refusal names counterpart and owner: {report}"
    );
    assert!(
        !specs_dir.join("my-spec.md").exists(),
        "no twin target created"
    );
}

#[test]
fn external_parser_unbound_refuses_applied_preview() {
    let fixture = Fixture::new();
    // Custom structure selecting an external storage driver for
    // specifications on both sides with no registration and no
    // grant: binding preflight refuses the whole diff and nothing
    // launches.
    let config_dir = fixture
        .project_root()
        .join(".auxiliary/configuration/nbspec");
    std::fs::create_dir_all(config_dir.join("structures")).unwrap();
    std::fs::write(
        config_dir.join("structures/extchain.toml"),
        "\
name = \"extchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"proposal\"
arguments.require = [\"Why\"]

[[contracts]]
id = \"spec-contract\"
interpretation = \"delta\"

[[storage-profiles]]
id = \"ext-profile\"
driver = \"ext-driver\"

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"specifications\"
contract = \"spec-contract\"
required = true

[artifacts.storage]
profile = \"ext-profile\"
location = \"documentation/specifications/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specifications\"
mode = \"differential\"
contract = \"spec-contract\"

[proposal-parts.storage]
profile = \"ext-profile\"
location = \"specifications/{artifact-id}.md\"
",
    )
    .unwrap();
    std::fs::write(config_dir.join("general.toml"), "schema = \"extchain\"\n")
        .unwrap();
    author_change(
        &fixture,
        CHANGE_ID,
        "specifications/user-auth.md",
        SPECIFICATION,
    );
    let diffed = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(
        !diffed.status.success(),
        "external differential must refuse"
    );
    assert!(stdout_of(&diffed).is_empty(), "no partial diff on refusal");
    assert!(
        stderr_of(&diffed).contains("could not be bound"),
        "diagnostic names the refusal: {}",
        stderr_of(&diffed)
    );
}

#[test]
fn root_level_counterpart_refuses_twin_creation() {
    let fixture = Fixture::new();
    // Root-level derived targets are legal (location template with
    // no directory segment): a mixed delimiter/case counterpart at
    // the repository root must refuse twin creation too.
    let config_dir = fixture
        .project_root()
        .join(".auxiliary/configuration/nbspec");
    std::fs::create_dir_all(config_dir.join("structures")).unwrap();
    std::fs::write(
        config_dir.join("structures/roottwin.toml"),
        "\nname = \"roottwin\"\nversion = 1\n\n[[contracts]]\nid = \"proposal-contract\"\ninterpretation = \"proposal\"\narguments.require = [\"Why\"]\n\n[[contracts]]\nid = \"spec-contract\"\ninterpretation = \"delta\"\n\n[[artifacts]]\nclass-id = \"proposal\"\ninstruction = \"Write demo guidance.\"\nsource = \"proposal\"\ncontract = \"proposal-contract\"\nrequired = true\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"spec-contract\"\nrequired = true\nstorage.location = \"{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"proposal\"\nstorage.location = \"summary.md\"\nmode = \"integral\"\ncontract = \"proposal-contract\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"spec-contract\"\n",
    )
    .unwrap();
    std::fs::write(config_dir.join("general.toml"), "schema = \"roottwin\"\n")
        .unwrap();
    std::fs::write(
        fixture.project_root().join("My_Spec.md"),
        "<!-- nbspec: change=other-change notebook=nbspec note=proposals/other-change/specifications/my_spec.md hash=sha256:0000000000000000000000000000000000000000000000000000000000000000 -->\n# my-spec\n\n## ADDED Requirements\n\n### Requirement: X\nThe system SHALL x.\n",
    )
    .unwrap();
    author_change(
        &fixture,
        "add-demo-next",
        "specifications/my_spec.md",
        "\n# my-spec\n\n## ADDED Requirements\n\n### Requirement: Y\nThe system SHALL y.\n",
    );
    let reviewed = nbspec(
        &fixture,
        &[
            "review",
            "add-demo-next",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
        ],
    );
    assert!(reviewed.status.success(), "{}", stderr_of(&reviewed));
    let merged = nbspec(&fixture, &["merge", "add-demo-next"]);
    assert!(
        !merged.status.success(),
        "root counterpart merge must refuse"
    );
    let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
    assert!(
        report.contains("My_Spec.md") && report.contains("other-change"),
        "refusal names counterpart and owner: {report}"
    );
    assert!(
        !fixture.project_root().join("my-spec.md").exists(),
        "no twin target created at root"
    );
}

#[test]
fn legacy_shape_refuses_added_and_removed_without_effects() {
    let fixture = Fixture::new();
    // Legacy stamped target, as in the MODIFIED fixture: ADDED must
    // not twin hidden blocks and REMOVED must not silently report
    // already-removed — both refuse the unsupported shape, even
    // under --force, with no target/archive/retirement effects.
    let materialized_path = fixture
        .project_root()
        .join("documentation/specifications/user-auth.md");
    std::fs::create_dir_all(materialized_path.parent().unwrap()).unwrap();
    let stamped = nbspec::provenance::stamp(
        SPECIFICATION,
        "add-first",
        fixture.notebook(),
        "proposals/add-first/specifications/user-auth.md",
    );
    std::fs::write(&materialized_path, &stamped).unwrap();

    let cases: [(&str, &str, bool); 2] = [
        (
            "add-legacy-add",
            "# user-auth\n\n## ADDED Requirements\n\n### Requirement: Fresh\nThe system SHALL be fresh.\n",
            true,
        ),
        (
            "add-legacy-remove",
            "# user-auth\n\n## REMOVED Requirements\n\n### Requirement: User authentication\n",
            false,
        ),
    ];
    for (proposal_id, spec, force) in cases {
        author_change(
            &fixture,
            proposal_id,
            "specifications/user-auth.md",
            spec,
        );
        let preview = nbspec(&fixture, &["render", proposal_id, "--diff"]);
        assert!(
            !preview.status.success(),
            "{proposal_id} preview must refuse"
        );
        assert!(
            stdout_of(&preview).is_empty(),
            "{proposal_id} preview emits no partial diff"
        );
        assert!(
            stderr_of(&preview).contains("unsupported target shape"),
            "{proposal_id} preview names the shape: {}",
            stderr_of(&preview)
        );
        let reviewed = nbspec(
            &fixture,
            &[
                "review",
                proposal_id,
                "--verdict",
                "approve",
                "--reviewer",
                "itest",
            ],
        );
        assert!(reviewed.status.success(), "{}", stderr_of(&reviewed));
        let mut merge_args = vec!["merge", proposal_id];
        if force {
            merge_args.push("--force");
        }
        let merged = nbspec(&fixture, &merge_args);
        assert!(!merged.status.success(), "{proposal_id} merge must refuse");
        let report = format!("{}{}", stdout_of(&merged), stderr_of(&merged));
        assert!(
            report.contains("unsupported target shape"),
            "{proposal_id} merge names the shape: {report}"
        );
        assert_eq!(
            std::fs::read_to_string(&materialized_path).unwrap(),
            stamped,
            "{proposal_id} refusal writes nothing"
        );
        assert!(
            !fixture
                .project_root()
                .join(format!("documentation/archives/{proposal_id}.tar.zst"))
                .exists(),
            "{proposal_id} refusal publishes no archive"
        );
        assert!(
            fixture
                .notebook_path()
                .join("proposals")
                .join(proposal_id)
                .is_dir(),
            "{proposal_id} refusal retains the namespace"
        );
    }
}
