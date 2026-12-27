//! Designs grammar end-to-end: fresh design documents built
//! from ADDED sections, successor proposals editing living
//! design documents surgically, and whole-output required
//! section refusals before any write.

use super::harness::Fixture;
use super::lifecycle::{nbspec, stderr_of, stdout_of};

fn author(fixture: &Fixture, proposal_id: &str, design_delta: &str) {
    let created = nbspec(fixture, &["create", proposal_id, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(proposal_id);
    let mut proposal =
        std::fs::read_to_string(dir.join("summary.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve designs grammar.\n");
    std::fs::write(dir.join("summary.md"), proposal).unwrap();
    std::fs::write(dir.join("designs/living.md"), design_delta).unwrap();
}

fn approve_and_merge(fixture: &Fixture, proposal_id: &str) {
    let approved = nbspec(
        fixture,
        &[
            "review",
            proposal_id,
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let merged = nbspec(fixture, &["merge", proposal_id]);
    assert!(merged.status.success(), "{}", stderr_of(&merged));
}

fn durable_design(fixture: &Fixture) -> String {
    std::fs::read_to_string(
        fixture
            .project_root()
            .join("documentation/designs/living.md"),
    )
    .unwrap()
}

const FRESH_DESIGN: &str = "\
# living

## ADDED Sections

#### Context

Original context.

#### Decisions

Original decisions.
";

#[test]
fn successor_proposal_edits_living_design_surgically() {
    let fixture = Fixture::new();
    author(&fixture, "add-living", FRESH_DESIGN);
    approve_and_merge(&fixture, "add-living");
    let built = durable_design(&fixture);
    assert!(built.contains("## Context\n\nOriginal context."));
    assert!(built.contains("## Decisions\n\nOriginal decisions."));

    author(
        &fixture,
        "revise-living",
        "\
# living

## MODIFIED Sections

#### Decisions

Revised decisions.

##### Tradeoff note

Because reasons.

## ADDED Sections

#### Risks / Trade-offs

New risk section.
",
    );
    // Applied preview shows the successor result before merge.
    let preview = nbspec(&fixture, &["render", "revise-living", "--diff"]);
    assert!(preview.status.success(), "{}", stderr_of(&preview));
    let preview_out = stdout_of(&preview);
    assert!(preview_out.contains("Revised decisions."), "{preview_out}");
    assert!(
        preview_out.contains("### Tradeoff note"),
        "nested level restored in preview: {preview_out}"
    );

    approve_and_merge(&fixture, "revise-living");
    let merged = durable_design(&fixture);
    assert!(
        merged.contains("## Context\n\nOriginal context."),
        "untouched section preserved: {merged}"
    );
    assert!(merged.contains("## Decisions\n\nRevised decisions."));
    assert!(merged.contains("### Tradeoff note"));
    assert!(merged.contains("## Risks / Trade-offs\n\nNew risk section."));
    assert!(!merged.contains("Original decisions."));
    assert!(
        merged.find("## Context").unwrap()
            < merged.find("## Decisions").unwrap()
            && merged.find("## Decisions").unwrap()
                < merged.find("## Risks / Trade-offs").unwrap(),
        "order preserved with append last: {merged}"
    );
}

#[test]
fn creation_missing_required_context_refuses_before_write() {
    let fixture = Fixture::new();
    author(
        &fixture,
        "add-incomplete",
        "\
# living

## ADDED Sections

#### Decisions

Decisions without context.
",
    );
    let approved = nbspec(
        &fixture,
        &[
            "review",
            "add-incomplete",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let refused = nbspec(&fixture, &["merge", "add-incomplete"]);
    assert!(!refused.status.success(), "missing Context must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("missing-required-section"), "{stderr}");
    assert!(stderr.contains("Context"), "{stderr}");
    assert!(
        !fixture
            .project_root()
            .join("documentation/designs/living.md")
            .exists(),
        "nothing written on refusal"
    );
    assert!(
        fixture
            .notebook_path()
            .join("proposals/add-incomplete")
            .exists(),
        "namespace not retired on refusal"
    );
}

#[test]
fn succession_emptying_decisions_refuses_before_write() {
    let fixture = Fixture::new();
    author(&fixture, "add-living", FRESH_DESIGN);
    approve_and_merge(&fixture, "add-living");
    let before = durable_design(&fixture);

    author(
        &fixture,
        "empty-decisions",
        "\
# living

## MODIFIED Sections

#### Decisions
",
    );
    let approved = nbspec(
        &fixture,
        &[
            "review",
            "empty-decisions",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let refused = nbspec(&fixture, &["merge", "empty-decisions"]);
    assert!(!refused.status.success(), "emptying Decisions must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("Decisions"), "{stderr}");
    assert_eq!(durable_design(&fixture), before, "target untouched");
    assert!(
        fixture
            .notebook_path()
            .join("proposals/empty-decisions")
            .exists(),
        "namespace not retired on refusal"
    );
}

#[test]
fn plain_integral_design_note_is_an_authoring_error_now() {
    let fixture = Fixture::new();
    author(
        &fixture,
        "add-plain",
        "# living\n\nWhole prose with no delta sections at all.\n",
    );
    let validated = nbspec(&fixture, &["validate", "proposal", "add-plain"]);
    assert!(!validated.status.success(), "plain note must diagnose");
    let report = stderr_of(&validated);
    assert!(report.contains("no delta sections"), "{report}");
    assert!(report.contains("Sections"), "{report}");
}

fn write_custom(
    fixture: &Fixture,
    name: &str,
    structure_toml: &str,
    schema: &str,
) {
    let config_dir = fixture.configuration_directory();
    let structures = config_dir.join("structures");
    std::fs::create_dir_all(&structures).unwrap();
    std::fs::write(structures.join(format!("{name}.toml")), structure_toml)
        .unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(
        config_dir.join("general.toml"),
        format!("schema = \"{schema}\"\n"),
    )
    .unwrap();
}

const RETIRED_STRUCTURE: &str = "\
name = \"oldchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"summary\"

[[contracts]]
id = \"spec-contract\"
interpretation = \"delta-specification\"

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
storage.location = \"documentation/specifications/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specifications\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"
";

/// Retired interpretation names route to no shipped grammar:
/// validation applies no requirement grammar, and merge refuses
/// naming the interpretation instead of planning against it.
#[test]
fn retired_interpretation_has_no_shipped_grammar() {
    let fixture = Fixture::new();
    write_custom(&fixture, "oldchain", RETIRED_STRUCTURE, "oldchain");
    let created = nbspec(&fixture, &["create", "add-old", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals/add-old");
    let mut summary = std::fs::read_to_string(dir.join("summary.md")).unwrap();
    summary.push_str("\n## Why\n\nProve retired routing.\n");
    std::fs::write(dir.join("summary.md"), summary).unwrap();
    std::fs::write(
        dir.join("specifications/user-auth.md"),
        "# user-auth\n\n## ADDED Requirements\n\n### Requirement: Clean\nThe system SHALL stay clean.\n\n#### Scenario: Clean works\n- **WHEN** clean\n- **THEN** clean\n",
    )
    .unwrap();

    let validated = nbspec(&fixture, &["validate", "proposal", "add-old"]);
    assert!(
        validated.status.success(),
        "no requirement grammar routes for retired names: {}",
        stderr_of(&validated)
    );

    let approved = nbspec(
        &fixture,
        &[
            "review",
            "add-old",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let refused = nbspec(&fixture, &["merge", "add-old"]);
    assert!(!refused.status.success(), "retired grammar must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("no shipped grammar"), "{stderr}");
    assert!(stderr.contains("delta-specification"), "{stderr}");
    assert!(
        !fixture
            .project_root()
            .join("documentation/specifications/user-auth.md")
            .exists(),
        "nothing written"
    );
}

#[cfg(target_os = "linux")]
fn global_settings_path(fixture: &Fixture) -> Option<std::path::PathBuf> {
    let home = fixture.home_dir();
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let path = base.join("nbspec").join("general.toml");
    path.starts_with(home).then_some(path)
}

#[cfg(target_os = "macos")]
fn global_settings_path(fixture: &Fixture) -> Option<std::path::PathBuf> {
    let path = fixture
        .home_dir()
        .join("Library/Application Support/nbspec/general.toml");
    path.starts_with(fixture.home_dir()).then(|| path)
}

fn write_global_config(fixture: &Fixture, body: &str) -> Option<()> {
    let global = global_settings_path(fixture)?;
    std::fs::create_dir_all(global.parent().unwrap()).unwrap();
    std::fs::write(&global, body).unwrap();
    Some(())
}

/// A native section delta against external target storage is an
/// unsupported combination: merge refuses before any write and
/// the target parser is never launched.
#[test]
fn mixed_native_delta_external_target_refuses_combo() {
    let fixture = Fixture::new();
    let structure = "\
name = \"mixchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"summary\"

[[contracts]]
id = \"design-contract\"
interpretation = \"openspec-design\"
arguments.require = [\"Context\", \"Decisions\"]

[[storage-profiles]]
id = \"ext\"
driver = \"mdx\"

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"designs\"
instruction = \"Write demo guidance.\"
source = \"designs\"
contract = \"design-contract\"
required = true
storage.location = \"documentation/designs/{artifact-id}.md\"
storage.profile = \"ext\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"designs\"
storage.location = \"designs/{artifact-id}.md\"
mode = \"differential\"
contract = \"design-contract\"
";
    write_custom(&fixture, "mixchain", structure, "mixchain");
    // Logging parser proves whether the target side ever launches.
    let log = fixture.project_root().join("parser.log");
    let script = fixture.project_root().join("parse.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"{}\"\nread -r request\nprintf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"units\":[]}}'\n",
            log.to_string_lossy()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions =
            std::fs::metadata(&script).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&script, permissions).unwrap();
    }
    let config_dir = fixture.configuration_directory();
    std::fs::write(
        config_dir.join("storage-drivers.toml"),
        format!(
            "[[entries]]\nname = \"mdx\"\ncommand = [\"/bin/sh\", \"{}\"]\n",
            script.to_string_lossy()
        ),
    )
    .unwrap();
    if write_global_config(
        &fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .is_none()
    {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    author(
        &fixture,
        "add-mixed",
        "\
# living

## ADDED Sections

#### Context

Ctx.

#### Decisions

Dec.
",
    );
    let approved = nbspec(
        &fixture,
        &[
            "review",
            "add-mixed",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let refused = nbspec(&fixture, &["merge", "add-mixed"]);
    assert!(!refused.status.success(), "mixed combo must refuse");
    let combined = format!("{}{}", stdout_of(&refused), stderr_of(&refused));
    assert!(combined.contains("unsupported"), "{combined}");
    assert!(combined.contains("matching grammars"), "{combined}");
    assert!(!log.exists(), "target parser never launched");
    assert!(
        !durable_design_exists(&fixture),
        "nothing written on combo refusal"
    );
}

fn durable_design_exists(fixture: &Fixture) -> bool {
    fixture
        .project_root()
        .join("documentation/designs/living.md")
        .exists()
}

/// Drift preview routes through the resolved (section) format:
/// a successor design delta previews against the living target
/// instead of reporting a Requirements-container refusal.
#[test]
fn display_status_previews_design_successor_without_requirements_claim() {
    let fixture = Fixture::new();
    author(&fixture, "add-living", FRESH_DESIGN);
    approve_and_merge(&fixture, "add-living");
    author(
        &fixture,
        "revise-living",
        "\
# living

## MODIFIED Sections

#### Decisions

Revised decisions.
",
    );
    let status = nbspec(&fixture, &["display", "status", "revise-living"]);
    assert!(status.status.success(), "{}", stderr_of(&status));
    let output = stdout_of(&status);
    assert!(
        output.contains("documentation/designs/living.md:"),
        "drift line names the design target: {output}"
    );
    assert!(
        !output.contains("## Requirements"),
        "no requirement-container claim for designs: {output}"
    );
    assert!(!output.contains("unmergeable"), "{output}");
}

fn write_global_file(fixture: &Fixture, name: &str, body: &str) -> Option<()> {
    let global = global_settings_path(fixture)?;
    let directory = global.parent().unwrap();
    std::fs::create_dir_all(directory).unwrap();
    std::fs::write(directory.join(name), body).unwrap();
    Some(())
}

fn write_logging_parser(fixture: &Fixture, log: &std::path::Path) -> String {
    let script = fixture.project_root().join("parse-pair.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf 'args=%s\\n' \"$*\" >> \"{}\"\nread -r request\nprintf 'op=%s\\n' \"$request\" >> \"{}\"\ncase \"$request\" in\n*parse_target_units*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"units\":[{{\"name\":\"Existing\",\"raw\":\"### Requirement: Existing\\n\",\"scenarios\":[],\"start_line\":1,\"end_line\":1}}]}}' ;;\n*parse_delta*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"delta\":{{\"added\":[{{\"name\":\"FromFixture\",\"text\":null,\"scenarios\":[],\"raw\":\"### Requirement: FromFixture\\n\",\"line\":1}}],\"modified\":[],\"removed\":[],\"renamed\":[]}}}}' ;;\nesac\n",
            log.to_string_lossy(),
            log.to_string_lossy()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions =
            std::fs::metadata(&script).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&script, permissions).unwrap();
    }
    script.to_string_lossy().into_owned()
}

const PAIR_STRUCTURE: &str = "\
name = \"pairchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"summary\"

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[contracts]]
id = \"old-contract\"
interpretation = \"delta-specification\"

[[storage-profiles]]
id = \"delta-profile\"
driver = \"mdx\"
arguments = { side = \"delta\" }

[[storage-profiles]]
id = \"target-profile\"
driver = \"mdx\"
arguments = { side = \"target\" }

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"spec-parts\"
contract = \"spec-contract\"
required = true
storage.location = \"documentation/specifications/{artifact-id}.md\"
storage.profile = \"target-profile\"

[[artifacts]]
class-id = \"oldspecs\"
instruction = \"Write demo guidance.\"
source = \"old-parts\"
contract = \"old-contract\"
required = true
storage.location = \"documentation/oldspecs/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"spec-parts\"
storage.location = \"spec-parts/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"
storage.profile = \"delta-profile\"

[[proposal-parts]]
class-id = \"old-parts\"
storage.location = \"old-parts/{artifact-id}.md\"
mode = \"differential\"
contract = \"old-contract\"
storage.profile = \"delta-profile\"
";

/// Prepares the two-document pair: a valid external specs doc
/// first, a retired-interpretation doc second. Returns the log
/// path, or None when the global tier is not sandboxable.
fn prepare_pair_fixture(fixture: &Fixture) -> Option<std::path::PathBuf> {
    write_custom(fixture, "pairchain", PAIR_STRUCTURE, "pairchain");
    let log = fixture.project_root().join("pair-parser.log");
    let script = write_logging_parser(fixture, &log);
    write_global_config(
        fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )?;
    write_global_file(
        fixture,
        "storage-drivers.toml",
        &format!(
            "[[entries]]\nname = \"mdx\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    )?;
    let created = nbspec(fixture, &["create", "add-pair", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals/add-pair");
    std::fs::write(
        dir.join("spec-parts/a-spec.md"),
        "# a-spec\n\n## ADDED Requirements\n\n### Requirement: Clean\nThe system SHALL stay clean.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("old-parts/z-old.md"),
        "# z-old\n\n## ADDED Requirements\n\n### Requirement: Old\nThe system SHALL be old.\n",
    )
    .unwrap();
    Some(log)
}

/// Phase-one availability covers BOTH sides: a later retired
/// document with external delta and native target refuses merge
/// before the earlier valid document's parsers ever launch.
#[test]
fn merge_retired_second_document_refuses_with_empty_launch_log() {
    let fixture = Fixture::new();
    let Some(log) = prepare_pair_fixture(&fixture) else {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    };
    let approved = nbspec(
        &fixture,
        &[
            "review",
            "add-pair",
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok",
        ],
    );
    assert!(approved.status.success(), "{}", stderr_of(&approved));
    let refused = nbspec(&fixture, &["merge", "add-pair"]);
    assert!(!refused.status.success(), "retired grammar must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("no shipped grammar"), "{stderr}");
    assert!(stderr.contains("delta-specification"), "{stderr}");
    assert!(
        stderr.contains("oldspecs/z-old.md")
            || stderr.contains("documentation/oldspecs/z-old.md"),
        "{stderr}"
    );
    assert!(!log.exists(), "no parser launched before phase-one refusal");
}

/// The same phase-one availability refusal holds for the applied
/// preview, with no partial diff and an empty launch log.
#[test]
fn render_retired_second_document_refuses_with_empty_launch_log() {
    let fixture = Fixture::new();
    let Some(log) = prepare_pair_fixture(&fixture) else {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    };
    let refused = nbspec(&fixture, &["render", "add-pair", "--diff"]);
    assert!(!refused.status.success(), "retired grammar must refuse");
    assert!(stdout_of(&refused).is_empty(), "no partial diff");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("no shipped grammar"), "{stderr}");
    assert!(stderr.contains("delta-specification"), "{stderr}");
    assert!(!log.exists(), "no parser launched before phase-one refusal");
}
