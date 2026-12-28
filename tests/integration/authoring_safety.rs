//! Authoring verb safety regressions: bullet prose entries,
//! smuggled sections, invisible or colliding creation
//! addresses, stale operations, dirty baselines, and symlink
//! confinement.

use serde_json::json;

use super::authoring_external::write_custom;
use super::authoring_verbs::{
    DESIGN_SEED, RETRY_BODY, assert_mcp_success, create_proposal, delta_note,
    seed_spec, write_body,
};
use super::harness::Fixture;
use super::lifecycle::{nbspec, stderr_of, stdout_of};
use super::mcp_client::McpHarness;

#[tokio::test]
async fn bullet_prose_inside_a_unit_is_not_an_entry() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "bullet-widget");
    seed_spec(&fixture);
    let with_bullet = write_body(
        &fixture,
        "main.md",
        "\
### Requirement: Main unit
The system SHALL keep its prose.

#### Scenario: Prose bullet
- **WHEN** the scenario runs
- `### Requirement: Other`
Keep this text.
",
    );
    let added = nbspec(
        &fixture,
        &[
            "add",
            "bullet-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Main unit",
            "--body-file",
            &with_bullet,
        ],
    );
    assert!(added.status.success(), "{}", stderr_of(&added));

    // The bullet line was prose inside Main's scenario, not an
    // entry: adding a real Other unit (via MCP) must succeed.
    let mut harness = McpHarness::spawn(&fixture).await;
    let other_args = json!({
        "proposal_id": "bullet-widget",
        "document": "specifications/widget.md",
        "unit": "Other",
        "body": "### Requirement: Other\nThe system SHALL be other.\n\n#### Scenario: Real\n- **WHEN** x\n- **THEN** y\n",
    })
    .as_object()
    .unwrap()
    .clone();
    let added_other = harness.call_tool("add", other_args).await;
    assert_mcp_success(&added_other);

    // Editing Main to omit the bullet replaces the whole entry.
    let without_bullet = write_body(
        &fixture,
        "main-v2.md",
        "\
### Requirement: Main unit
The system SHALL keep its prose.

#### Scenario: Prose bullet
- **WHEN** the scenario runs
- **THEN** no bullet remains
",
    );
    let edited = nbspec(
        &fixture,
        &[
            "edit",
            "bullet-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Main unit",
            "--body-file",
            &without_bullet,
        ],
    );
    assert!(edited.status.success(), "{}", stderr_of(&edited));
    let note =
        delta_note(&fixture, "bullet-widget", "specifications/widget.md");
    assert!(!note.contains("- `### Requirement: Other`"), "{note}");
    assert!(!note.contains("Keep this text."), "{note}");
}

#[test]
fn purpose_injection_and_empty_operation_header_refuse() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "inject-widget");
    seed_spec(&fixture);
    let injected = nbspec(
        &fixture,
        &[
            "add",
            "inject-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            "### Requirement: Widget retries\nThe system SHALL retry.\n\n#### Scenario: Recover\n- **WHEN** x\n- **THEN** y\n\n## Purpose\n\nUnrequested purpose.\n",
        ],
    );
    assert!(!injected.status.success(), "Purpose injection must refuse");
    assert!(
        !fixture
            .notebook_path()
            .join("proposals/inject-widget/specifications/widget.md")
            .exists()
    );

    let empty_op = nbspec(
        &fixture,
        &[
            "add",
            "inject-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            "### Requirement: Widget retries\nThe system SHALL retry.\n\n#### Scenario: Recover\n- **WHEN** x\n- **THEN** y\n\n## MODIFIED Requirements\n",
        ],
    );
    assert!(
        !empty_op.status.success(),
        "trailing empty operation must refuse"
    );
    assert!(
        !fixture
            .notebook_path()
            .join("proposals/inject-widget/specifications/widget.md")
            .exists()
    );
}

#[test]
fn invisible_creation_addresses_refuse_without_writing() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "invisible-widget");
    seed_spec(&fixture);
    for document in
        ["specifications/task.todo.md", "specifications/.hidden.md"]
    {
        let refused = nbspec(
            &fixture,
            &[
                "add",
                "invisible-widget",
                "--document",
                document,
                "--unit",
                "Widget retries",
                "--body",
                RETRY_BODY,
            ],
        );
        assert!(!refused.status.success(), "{document} must refuse");
        let stem = document.rsplit('/').next().unwrap();
        assert!(
            !fixture
                .notebook_path()
                .join("proposals/invisible-widget/specifications")
                .join(stem)
                .exists(),
            "{document} must not be created"
        );
    }
}

const SUFFIX_STRUCTURE: &str = "\
name = \"suffixchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"summary\"

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"specs\"
contract = \"spec-contract\"
required = true
storage.location = \"documentation/specifications/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specs\"
storage.location = \"specifications/{artifact-id}.delta.md\"
mode = \"differential\"
contract = \"spec-contract\"
";

#[test]
fn custom_suffix_creation_renders_and_readdresses() {
    let fixture = Fixture::new();
    write_custom(&fixture, "suffixchain", SUFFIX_STRUCTURE);
    let created =
        nbspec(&fixture, &["create", "suffix-widget", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let body = write_body(&fixture, "retry.md", RETRY_BODY);
    let added = nbspec(
        &fixture,
        &[
            "add",
            "suffix-widget",
            "--document",
            "specifications/widget.delta.md",
            "--unit",
            "Widget retries",
            "--body-file",
            &body,
        ],
    );
    assert!(added.status.success(), "{}", stderr_of(&added));
    // The instance source note is widget.md; the rendered
    // address carries the declared suffix exactly once.
    assert!(
        fixture
            .notebook_path()
            .join("proposals/suffix-widget/specifications/widget.md")
            .exists()
    );
    let differences = nbspec(
        &fixture,
        &["display", "differences", "--names-only", "suffix-widget"],
    );
    assert!(differences.status.success(), "{}", stderr_of(&differences));
    let out = stdout_of(&differences);
    assert!(out.contains("specifications/widget.delta.md"), "{out}");
    assert!(!out.contains("widget.delta.delta.md"), "{out}");

    // Re-addressing the same rendered path edits the same note.
    let edited = nbspec(
        &fixture,
        &[
            "edit",
            "suffix-widget",
            "--document",
            "specifications/widget.delta.md",
            "--unit",
            "Widget retries",
            "--body",
            &RETRY_BODY.replace("three times", "nine times"),
        ],
    );
    assert!(edited.status.success(), "{}", stderr_of(&edited));
    let note =
        delta_note(&fixture, "suffix-widget", "specifications/widget.md");
    assert!(note.contains("nine times"), "{note}");
}

#[test]
fn stale_removal_blocks_later_add() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "stale-remove");
    seed_spec(&fixture);
    let removed = nbspec(
        &fixture,
        &[
            "remove",
            "stale-remove",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
        ],
    );
    assert!(removed.status.success(), "{}", stderr_of(&removed));
    // The durable target vanishes (moved away): the preserved
    // REMOVED entry is now stale and must block new authoring.
    std::fs::rename(
        fixture
            .project_root()
            .join("documentation/specifications/widget.md"),
        fixture
            .project_root()
            .join("documentation/specifications/widget.md.bak"),
    )
    .unwrap();
    let refused = nbspec(
        &fixture,
        &[
            "add",
            "stale-remove",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(!refused.status.success(), "stale REMOVED must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("Legacy widget"), "{stderr}");
    let note =
        delta_note(&fixture, "stale-remove", "specifications/widget.md");
    assert!(!note.contains("Widget retries"), "{note}");
}

#[test]
fn retarget_stranding_and_to_side_ambiguity_refuse() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "strand-widget");
    let spec_dir = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&spec_dir).unwrap();
    std::fs::write(
        spec_dir.join("widget.md"),
        "# widget\n\n## Requirements\n\n### Requirement: Legacy widget\nThe system SHALL be legacy.\n\n#### Scenario: Baseline\n- **WHEN** x\n- **THEN** y\n",
    )
    .unwrap();
    let dir = fixture
        .notebook_path()
        .join("proposals/strand-widget/specifications");
    std::fs::write(
        dir.join("widget.md"),
        "\
# widget

## RENAMED Requirements

FROM: ### Requirement: Legacy widget
TO: ### Requirement: Modern widget

## MODIFIED Requirements

### Requirement: Modern widget
The system SHALL be modern.

#### Scenario: New
- **WHEN** x
- **THEN** y
",
    )
    .unwrap();
    let stranded = nbspec(
        &fixture,
        &[
            "edit",
            "strand-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--to",
            "Current widget",
        ],
    );
    assert!(!stranded.status.success(), "stranding retarget must refuse");
    assert!(
        stderr_of(&stranded).contains("Modern widget"),
        "{}",
        stderr_of(&stranded)
    );

    // Addressing by the TO name sees both candidates.
    let ambiguous = nbspec(
        &fixture,
        &[
            "edit",
            "strand-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Modern widget",
            "--body",
            "### Requirement: Modern widget\nThe system SHALL change.\n\n#### Scenario: New\n- **WHEN** x\n- **THEN** y\n",
        ],
    );
    assert!(!ambiguous.status.success(), "TO-side ambiguity must refuse");
    assert!(
        stderr_of(&ambiguous).contains("ambiguous"),
        "{}",
        stderr_of(&ambiguous)
    );
}

fn nbspec_raw(fixture: &Fixture, arguments: &[&str]) -> std::process::Output {
    // Like the lifecycle helper but WITHOUT the auto-commit of
    // direct notebook edits, so dirty-baseline refusals can be
    // pinned deterministically.
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .args(["--notebook", fixture.notebook()])
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn dirty_notebook_baseline_is_a_typed_refusal() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "dirty-widget");
    seed_spec(&fixture);
    // Uncommitted direct notebook edit: dirty baseline.
    let summary = fixture
        .notebook_path()
        .join("proposals/dirty-widget/summary.md");
    let mut text = std::fs::read_to_string(&summary).unwrap();
    text.push_str("\nuncommitted change\n");
    std::fs::write(&summary, &text).unwrap();

    let refused = nbspec_raw(
        &fixture,
        &[
            "add",
            "dirty-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(!refused.status.success(), "dirty baseline must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("dirty"), "{stderr}");
    assert!(
        !fixture
            .notebook_path()
            .join("proposals/dirty-widget/specifications/widget.md")
            .exists(),
        "nothing written on dirty refusal"
    );
}

#[test]
fn colliding_rendered_paths_refuse_without_writing() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "collide-widget");
    seed_spec(&fixture);
    let dir = fixture
        .notebook_path()
        .join("proposals/collide-widget/specifications");
    let lower = "# widget\n\n## ADDED Requirements\n\n### Requirement: Lower\nThe system SHALL lower.\n\n#### Scenario: L\n- **WHEN** x\n- **THEN** y\n";
    let upper = "# widget\n\n## ADDED Requirements\n\n### Requirement: Upper\nThe system SHALL upper.\n\n#### Scenario: U\n- **WHEN** x\n- **THEN** y\n";
    std::fs::write(dir.join("widget.md"), lower).unwrap();
    std::fs::write(dir.join("Widget.md"), upper).unwrap();
    let refused = nbspec(
        &fixture,
        &[
            "add",
            "collide-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(!refused.status.success(), "rendered collision must refuse");
    assert_eq!(
        std::fs::read_to_string(dir.join("widget.md")).unwrap(),
        lower
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("Widget.md")).unwrap(),
        upper
    );
}

#[test]
fn symlinked_target_ancestor_refuses() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "link-widget");
    let outside = fixture.project_root().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("living.md"), DESIGN_SEED).unwrap();
    let docs = fixture.project_root().join("documentation");
    std::fs::create_dir_all(&docs).unwrap();
    std::os::unix::fs::symlink(&outside, docs.join("designs")).unwrap();
    let body = write_body(&fixture, "ctx.md", "## Context\n\nNew context.\n");
    let refused = nbspec(
        &fixture,
        &[
            "modify",
            "link-widget",
            "--document",
            "designs/living.md",
            "--unit",
            "Context",
            "--body-file",
            &body,
        ],
    );
    assert!(!refused.status.success(), "symlink ancestor must refuse");
    assert_eq!(
        std::fs::read_to_string(outside.join("living.md")).unwrap(),
        DESIGN_SEED,
        "aliased target untouched"
    );
}

#[test]
fn edit_by_to_name_refuses_with_from_guidance() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "to-addressing");
    seed_spec(&fixture);
    let renamed = nbspec(
        &fixture,
        &[
            "rename",
            "to-addressing",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Legacy widget",
            "--to",
            "Modern widget",
        ],
    );
    assert!(renamed.status.success(), "{}", stderr_of(&renamed));
    let before =
        delta_note(&fixture, "to-addressing", "specifications/widget.md");
    let refused = nbspec(
        &fixture,
        &[
            "edit",
            "to-addressing",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Modern widget",
            "--to",
            "Current widget",
        ],
    );
    assert!(!refused.status.success(), "TO-only addressing must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("FROM"), "{stderr}");
    assert!(stderr.contains("Legacy widget"), "{stderr}");
    assert_eq!(
        delta_note(&fixture, "to-addressing", "specifications/widget.md"),
        before,
        "refused TO edit leaves bytes unchanged"
    );
}

const PROPOSAL_SUFFIX_STRUCTURE: &str = "\
name = \"proposalsuffix\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"summary\"

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"specs\"
contract = \"spec-contract\"
required = true
storage.location = \"documentation/specifications/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specs\"
storage.location = \"specifications/{artifact-id}.{proposal-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"
";

#[test]
fn proposal_id_suffix_creation_renders_and_readdresses() {
    let fixture = Fixture::new();
    write_custom(&fixture, "proposalsuffix", PROPOSAL_SUFFIX_STRUCTURE);
    let created =
        nbspec(&fixture, &["create", "want-suffix", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let added = nbspec(
        &fixture,
        &[
            "add",
            "want-suffix",
            "--document",
            "specifications/widget.want-suffix.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(added.status.success(), "{}", stderr_of(&added));
    assert!(
        fixture
            .notebook_path()
            .join("proposals/want-suffix/specifications/widget.md")
            .exists(),
        "instance source note is widget.md"
    );
    let differences = nbspec(
        &fixture,
        &["display", "differences", "--names-only", "want-suffix"],
    );
    assert!(differences.status.success(), "{}", stderr_of(&differences));
    assert!(
        stdout_of(&differences)
            .contains("specifications/widget.want-suffix.md"),
        "{}",
        stdout_of(&differences)
    );
    let edited = nbspec(
        &fixture,
        &[
            "edit",
            "want-suffix",
            "--document",
            "specifications/widget.want-suffix.md",
            "--unit",
            "Widget retries",
            "--body",
            &RETRY_BODY.replace("three times", "eleven times"),
        ],
    );
    assert!(edited.status.success(), "{}", stderr_of(&edited));
    let note = delta_note(&fixture, "want-suffix", "specifications/widget.md");
    assert!(note.contains("eleven times"), "{note}");
}

#[test]
fn rename_chain_fixpoint_applies_in_reverse_declaration_order() {
    let fixture = Fixture::new();
    create_proposal(&fixture, "chain-widget");
    let spec_dir = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&spec_dir).unwrap();
    std::fs::write(
        spec_dir.join("widget.md"),
        "# widget\n\n## Requirements\n\n### Requirement: Alpha\nThe system SHALL be alpha.\n\n#### Scenario: Baseline\n- **WHEN** x\n- **THEN** y\n",
    )
    .unwrap();
    let dir = fixture
        .notebook_path()
        .join("proposals/chain-widget/specifications");
    // Reverse declaration order: B->C before A->B, with only A
    // in the target. The fixpoint supplies B from A->B.
    std::fs::write(
        dir.join("widget.md"),
        "\
# widget

## RENAMED Requirements

FROM: ### Requirement: Beta
TO: ### Requirement: Gamma

FROM: ### Requirement: Alpha
TO: ### Requirement: Beta
",
    )
    .unwrap();
    let added = nbspec(
        &fixture,
        &[
            "add",
            "chain-widget",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(added.status.success(), "{}", stderr_of(&added));

    // Section grammar: same chain shape over design sections.
    create_proposal(&fixture, "chain-design");
    let design_dir = fixture.project_root().join("documentation/designs");
    std::fs::create_dir_all(&design_dir).unwrap();
    std::fs::write(
        design_dir.join("living.md"),
        "# living\n\n## Alpha\n\nAlpha text.\n",
    )
    .unwrap();
    let ddir = fixture
        .notebook_path()
        .join("proposals/chain-design/designs");
    std::fs::write(
        ddir.join("living.md"),
        "\
# living

## RENAMED Sections

FROM: #### Beta
TO: #### Gamma

FROM: #### Alpha
TO: #### Beta
",
    )
    .unwrap();
    let added_section = nbspec(
        &fixture,
        &[
            "add",
            "chain-design",
            "--document",
            "designs/living.md",
            "--unit",
            "Delta",
            "--body",
            "## Delta\n\nDelta text.\n",
        ],
    );
    assert!(
        added_section.status.success(),
        "{}",
        stderr_of(&added_section)
    );

    // Destination occupied with no vacating rename refuses.
    create_proposal(&fixture, "chain-occupied");
    std::fs::write(
        spec_dir.join("widget.md"),
        "# widget\n\n## Requirements\n\n### Requirement: Alpha\nThe system SHALL be alpha.\n\n#### Scenario: Baseline\n- **WHEN** x\n- **THEN** y\n\n### Requirement: Beta\nThe system SHALL be beta.\n\n#### Scenario: Baseline\n- **WHEN** x\n- **THEN** y\n",
    )
    .unwrap();
    let odir = fixture
        .notebook_path()
        .join("proposals/chain-occupied/specifications");
    std::fs::write(
        odir.join("widget.md"),
        "# widget\n\n## RENAMED Requirements\n\nFROM: ### Requirement: Alpha\nTO: ### Requirement: Beta\n",
    )
    .unwrap();
    let refused = nbspec(
        &fixture,
        &[
            "add",
            "chain-occupied",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(
        !refused.status.success(),
        "occupied destination must refuse"
    );
    assert!(
        stderr_of(&refused).contains("RENAMED"),
        "{}",
        stderr_of(&refused)
    );
}
