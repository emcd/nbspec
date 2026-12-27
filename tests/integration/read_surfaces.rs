//! Read-surface format binding: display differences, render
//! --diff previews, and survey inventory counting bind external
//! storage parsers uniformly at the public entry points (launch
//! records, per-side arguments, preflight zero-launch, and
//! per-kind census isolation).

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use super::harness::Fixture;
use super::lifecycle::{CHANGE_ID, nbspec, stderr_of, stdout_of};
use super::mcp_client::McpHarness;

fn chmod_x(path: &std::path::Path) {
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).unwrap();
}

fn project_config_dir(fixture: &Fixture) -> PathBuf {
    fixture
        .project_root()
        .join(".auxiliary/configuration/nbspec")
}

fn write_project_config(fixture: &Fixture, body: &str) {
    let config_dir = project_config_dir(fixture);
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("general.toml"), body).unwrap();
}

fn write_project_registry(fixture: &Fixture, name: &str, body: &str) {
    let config_dir = project_config_dir(fixture);
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join(name), body).unwrap();
}

fn write_project_structure(fixture: &Fixture, name: &str, body: &str) {
    let structures = project_config_dir(fixture).join("structures");
    std::fs::create_dir_all(&structures).unwrap();
    std::fs::write(structures.join(format!("{name}.toml")), body).unwrap();
}

/// Locates the user-global settings file the spawned binary
/// resolves, mirroring the platform tier.
#[cfg(target_os = "linux")]
fn global_settings_path(fixture: &Fixture) -> Option<PathBuf> {
    let home = fixture.home_dir();
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let path = base.join("nbspec").join("general.toml");
    path.starts_with(home).then_some(path)
}

#[cfg(target_os = "macos")]
fn global_settings_path(fixture: &Fixture) -> Option<PathBuf> {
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

fn write_global_file(fixture: &Fixture, name: &str, body: &str) -> Option<()> {
    let global = global_settings_path(fixture)?;
    let directory = global.parent().unwrap();
    std::fs::create_dir_all(directory).unwrap();
    std::fs::write(directory.join(name), body).unwrap();
    Some(())
}

fn target_path(fixture: &Fixture, name: &str) -> PathBuf {
    fixture
        .project_root()
        .join(format!("documentation/specifications/{name}.md"))
}

/// A parser fixture that records every invocation (arguments plus
/// the request op) to a log file, then answers by op: delta parses
/// append `FromFixture`; target parses report two canned units.
fn write_logging_parser_script(fixture: &Fixture, log: &str) -> String {
    let script = fixture.project_root().join("parse-log.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf 'args=%s\\n' \"$*\" >> \"{log}\"\nread -r request\nprintf 'op=%s\\n' \"$request\" >> \"{log}\"\ncase \"$request\" in\n*parse_target_units*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"units\":[{{\"name\":\"Existing\",\"raw\":\"### Requirement: Existing\\n\",\"scenarios\":[],\"start_line\":1,\"end_line\":1}},{{\"name\":\"Second\",\"raw\":\"### Requirement: Second\\n\",\"scenarios\":[],\"start_line\":2,\"end_line\":2}}]}}' ;;\n*parse_delta*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"delta\":{{\"added\":[{{\"name\":\"FromFixture\",\"text\":\"Via extension.\",\"scenarios\":[],\"raw\":\"### Requirement: FromFixture\\nVia extension.\\n\",\"line\":1}}],\"modified\":[],\"removed\":[],\"renamed\":[]}}}}' ;;\nesac\n"
        ),
    )
    .unwrap();
    chmod_x(&script);
    script.to_string_lossy().into_owned()
}

fn read_parser_log(fixture: &Fixture) -> String {
    let elsewhere = fixture.project_root().join("parser-invocations.log");
    std::fs::read_to_string(elsewhere).unwrap_or_default()
}

fn parser_log_path(fixture: &Fixture) -> String {
    fixture
        .project_root()
        .join("parser-invocations.log")
        .to_string_lossy()
        .into_owned()
}

/// Grants the fixture project and registers the logging parser in
/// the user-global layer. Returns false when the global tier is
/// not sandboxable here (the caller then skips, as elsewhere).
fn grant_and_register_parser(fixture: &Fixture, script: &str) -> bool {
    write_global_config(
        fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .is_some()
        && write_global_file(
            fixture,
            "storage-drivers.toml",
            &format!(
                "[[entries]]\nname = \"mdx\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
            ),
        )
        .is_some()
}

/// A read-surface structure: specifications select the given
/// profiles per side (`None` leaves that side native); the spec
/// contract uses the primary-unit-bearing interpretation.
fn read_surface_structure_toml(
    part_profile: Option<&str>,
    artifact_profile: Option<&str>,
    extra_profiles: &str,
    extra_artifacts: &str,
) -> String {
    let storage = |_decl: &str, profile: Option<&str>| match profile {
        Some(profile) => format!("storage.profile = \"{profile}\"\n"),
        None => String::new(),
    };
    format!(
        "\
name = \"readchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"proposal\"
arguments.require = [\"Why\"]

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

{extra_profiles}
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
storage.location = \"documentation/specifications/{{artifact-id}}.md\"
{artifact_storage}
{extra_artifacts}
[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specifications\"
storage.location = \"specifications/{{artifact-id}}.md\"
mode = \"differential\"
contract = \"spec-contract\"
{part_storage}
",
        artifact_storage = storage("artifact", artifact_profile),
        part_storage = storage("proposal-part", part_profile),
    )
}

const BOTH_SIDES_PROFILES: &str = "\
[[storage-profiles]]
id = \"delta-profile\"
driver = \"mdx\"
arguments = { side = \"delta\" }

[[storage-profiles]]
id = \"target-profile\"
driver = \"mdx\"
arguments = { side = \"target\" }

";

fn prepare_read_change(fixture: &Fixture, structure_toml: &str) {
    write_project_structure(fixture, "readchain", structure_toml);
    write_project_config(fixture, "schema = \"readchain\"\n");
    let created = nbspec(fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("summary.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve read surfaces.\n");
    std::fs::write(dir.join("summary.md"), proposal).unwrap();
    std::fs::write(
        dir.join("specifications/user-auth.md"),
        "# user-auth\n\n## ADDED Requirements\n\n### Requirement: Clean\nThe system SHALL stay clean.\n",
    )
    .unwrap();
}

fn write_incoherent_spec(fixture: &Fixture, name: &str) {
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::write(
        dir.join(format!("specifications/{name}.md")),
        "# bad\n\n## ADDED Requirements\n\n### Requirement: Ghost\nThe system SHALL haunt.\n\n## ADDED Requirements\n\n### Requirement: Ghost\nThe system SHALL haunt twice.\n",
    )
    .unwrap();
}

/// `display differences` parses the delta side through its bound
/// parser (with the delta side's arguments) and never invokes the
/// target parser or opens a target.
#[test]
fn differences_parses_delta_side_only() {
    let fixture = Fixture::new();
    let toml = read_surface_structure_toml(
        Some("delta-profile"),
        Some("target-profile"),
        BOTH_SIDES_PROFILES,
        "",
    );
    prepare_read_change(&fixture, &toml);
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let shown = nbspec(&fixture, &["display", "differences", CHANGE_ID]);
    assert!(shown.status.success(), "{}", stderr_of(&shown));
    let output = stdout_of(&shown);
    assert!(output.contains("- added: FromFixture"), "{output}");
    let pairs = parser_log_pairs(&fixture);
    assert_eq!(pairs.len(), 1, "exactly one invocation: {pairs:?}");
    assert!(pairs[0].0.contains("--side=delta"), "delta args: {pairs:?}");
    assert!(
        pairs[0].1.contains("parse_delta"),
        "delta op for delta args: {pairs:?}"
    );
}

/// `render --diff` applies external differentials through both
/// bound parsers, each with its own side's arguments.
#[test]
fn render_diff_applies_external_through_both_sides() {
    let fixture = Fixture::new();
    let toml = read_surface_structure_toml(
        Some("delta-profile"),
        Some("target-profile"),
        BOTH_SIDES_PROFILES,
        "",
    );
    prepare_read_change(&fixture, &toml);
    let target = target_path(&fixture, "user-auth");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(
        &target,
        "# user-auth\n\n## Requirements\n\n### Requirement: Existing\nThe system SHALL exist.\n",
    )
    .unwrap();
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let diffed = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(diffed.status.success(), "{}", stderr_of(&diffed));
    let output = stdout_of(&diffed);
    assert!(output.contains("+### Requirement: FromFixture"), "{output}");
    // Argument tuples correlate with the op actually invoked:
    // delta arguments ride the delta parse, target arguments the
    // target parse (swapped sides would fail here).
    let pairs = parser_log_pairs(&fixture);
    assert_eq!(pairs.len(), 2, "two invocations: {pairs:?}");
    assert!(pairs[0].0.contains("--side=delta"), "first args: {pairs:?}");
    assert!(
        pairs[0].1.contains("parse_delta"),
        "first op is the delta parse: {pairs:?}"
    );
    assert!(
        pairs[1].0.contains("--side=target"),
        "second args: {pairs:?}"
    );
    assert!(
        pairs[1].1.contains("parse_target_units"),
        "second op is the target parse: {pairs:?}"
    );
}

/// Asymmetric binding: an external delta side with a native
/// target side applies without any driver-conflict refusal.
#[test]
fn render_diff_asymmetric_delta_external_target_native() {
    let fixture = Fixture::new();
    let toml = read_surface_structure_toml(
        Some("delta-profile"),
        None,
        BOTH_SIDES_PROFILES,
        "",
    );
    prepare_read_change(&fixture, &toml);
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let diffed = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(diffed.status.success(), "{}", stderr_of(&diffed));
    let output = stdout_of(&diffed);
    assert!(output.contains("+## Requirements"), "{output}");
    assert!(output.contains("+### Requirement: FromFixture"), "{output}");
    let log = read_parser_log(&fixture);
    assert!(log.contains("parse_delta"), "delta parsed: {log}");
    assert!(
        !log.contains("parse_target_units"),
        "native target parsed in-process: {log}"
    );
}

/// Whole-operation preflight: an incoherent later document
/// refuses `display differences` before any parser launches, and
/// `--document` narrowing then succeeds on the valid document.
#[test]
fn differences_late_preflight_failure_launches_nothing() {
    let fixture = Fixture::new();
    let toml = read_surface_structure_toml(
        Some("delta-profile"),
        None,
        BOTH_SIDES_PROFILES,
        "",
    );
    prepare_read_change(&fixture, &toml);
    write_incoherent_spec(&fixture, "zzz-bad");
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let refused = nbspec(&fixture, &["display", "differences", CHANGE_ID]);
    assert!(!refused.status.success(), "late incoherence must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("specifications/zzz-bad.md"), "{stderr}");
    assert!(
        !PathBuf::from(&log).exists(),
        "preflight refusal launches nothing"
    );

    let narrowed = nbspec(
        &fixture,
        &[
            "display",
            "differences",
            "--document",
            "specifications/user-auth.md",
            CHANGE_ID,
        ],
    );
    assert!(narrowed.status.success(), "{}", stderr_of(&narrowed));
    assert!(
        stdout_of(&narrowed).contains("- added: FromFixture"),
        "{}",
        stdout_of(&narrowed)
    );
    assert!(PathBuf::from(&log).exists(), "narrowed view launches");
}

/// Whole-operation preflight: an incoherent later document
/// refuses `render --diff` before any parser launches.
#[test]
fn render_diff_late_preflight_failure_launches_nothing() {
    let fixture = Fixture::new();
    let toml = read_surface_structure_toml(
        Some("delta-profile"),
        None,
        BOTH_SIDES_PROFILES,
        "",
    );
    prepare_read_change(&fixture, &toml);
    write_incoherent_spec(&fixture, "zzz-bad");
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let refused = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(!refused.status.success(), "late incoherence must refuse");
    assert!(stdout_of(&refused).is_empty(), "no partial diff");
    let stderr = stderr_of(&refused);
    assert!(
        stderr.contains("documentation/specifications/zzz-bad.md"),
        "{stderr}"
    );
    assert!(
        !PathBuf::from(&log).exists(),
        "preflight refusal launches nothing"
    );
}

/// Survey counting binds parsers per kind: a bound external kind
/// counts while an unregistered kind errors without failing the
/// survey; a sibling read error nulls only the kind total; empty
/// bound kinds report zero while empty unbound kinds report null.
#[test]
fn survey_counts_external_kinds_with_per_kind_isolation() {
    let fixture = Fixture::new();
    let extra_artifacts = "\
[[artifacts]]
class-id = \"policies\"
instruction = \"Write demo guidance.\"
source = \"policies\"
contract = \"spec-contract\"
storage.location = \"documentation/policies/{artifact-id}.md\"
storage.profile = \"ghost-profile\"

";
    let extra_profiles = "\
[[storage-profiles]]
id = \"ext-profile\"
driver = \"mdx\"

[[storage-profiles]]
id = \"ghost-profile\"
driver = \"ghost\"

";
    let extra_parts = "\
[[proposal-parts]]
class-id = \"policies\"
storage.location = \"policies/{artifact-id}.md\"
mode = \"integral\"
contract = \"spec-contract\"
";
    let toml = read_surface_structure_toml(
        None,
        Some("ext-profile"),
        extra_profiles,
        extra_artifacts,
    );
    let toml = format!("{toml}{extra_parts}");
    write_project_structure(&fixture, "readchain", &toml);
    write_project_config(&fixture, "schema = \"readchain\"\n");
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let specs_dir =
        fixture.project_root().join("documentation/specifications");
    let policies_dir = fixture.project_root().join("documentation/policies");
    std::fs::create_dir_all(&specs_dir).unwrap();
    std::fs::create_dir_all(&policies_dir).unwrap();
    std::fs::write(specs_dir.join("good.md"), "# good\n\nBody.\n").unwrap();
    std::fs::write(policies_dir.join("rule.md"), "# rule\n\nBody.\n").unwrap();

    let surveyed = nbspec(&fixture, &["survey"]);
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    let text = stdout_of(&surveyed);
    assert!(
        text.contains("1 specifications (2 requirements)"),
        "bound kind counts: {text}"
    );
    assert!(text.contains("0 policies"), "unbound kind listed: {text}");
    assert!(
        !text.contains("policies ("),
        "unbound kind total is null: {text}"
    );
    assert!(
        read_parser_log(&fixture).contains("parse_target_units"),
        "bound kind parser launched"
    );

    // A sibling read error keeps the successful row's count but
    // nulls the kind total.
    std::fs::write(specs_dir.join("badutf.md"), [0xff, 0xfe]).unwrap();
    let surveyed = nbspec(&fixture, &["survey"]);
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    let text = stdout_of(&surveyed);
    assert!(text.contains("▪ good — 2 requirements"), "{text}");
    assert!(
        !text.contains("specifications (2 requirements)"),
        "incomplete census kind total is null: {text}"
    );

    // Empty bound kind reports zero; empty unbound kind null.
    std::fs::remove_file(specs_dir.join("good.md")).unwrap();
    std::fs::remove_file(specs_dir.join("badutf.md")).unwrap();
    std::fs::remove_file(policies_dir.join("rule.md")).unwrap();
    let surveyed = nbspec(&fixture, &["survey"]);
    assert!(surveyed.status.success(), "{}", stderr_of(&surveyed));
    let text = stdout_of(&surveyed);
    assert!(
        text.contains("0 specifications (0 requirements), 0 policies"),
        "empty-kind totals: {text}"
    );
}

/// Correlates each logged invocation's arguments with the op in
/// its request, in launch order.
fn parser_log_pairs(fixture: &Fixture) -> Vec<(String, String)> {
    let log = read_parser_log(fixture);
    let mut pairs = Vec::new();
    let mut pending: Option<String> = None;
    for line in log.lines() {
        if let Some(args) = line.strip_prefix("args=") {
            pending = Some(args.to_string());
        } else if let Some(op) = line.strip_prefix("op=") {
            pairs.push((pending.take().unwrap_or_default(), op.to_string()));
        }
    }
    pairs
}

const INCOHERENT_DELTA: &str = "\
# bad

## ADDED Requirements

### Requirement: Ghost
The system SHALL haunt.

## ADDED Requirements

### Requirement: Ghost
The system SHALL haunt twice.
";

const COHERENT_DELTA: &str = "\
# ok

## ADDED Requirements

### Requirement: Clean
The system SHALL stay clean.
";

/// A two-kind structure (alpha/beta specifications) with
/// selectable per-side profiles, for ordering and isolation pins.
fn two_kind_structure_toml(
    alpha_part: Option<&str>,
    alpha_artifact: Option<&str>,
    beta_part: Option<&str>,
    beta_artifact: Option<&str>,
    extra_profiles: &str,
) -> String {
    let storage = |profile: Option<&str>| match profile {
        Some(profile) => format!("storage.profile = \"{profile}\"\n"),
        None => String::new(),
    };
    format!(
        "\
name = \"twochain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"proposal\"
arguments.require = [\"Why\"]

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[contracts]]
id = \"spec2-contract\"
interpretation = \"openspec-specification\"

{extra_profiles}
[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"alpha\"
instruction = \"Write demo guidance.\"
source = \"alpha-parts\"
contract = \"spec-contract\"
storage.location = \"documentation/alpha/{{artifact-id}}.md\"
{alpha_artifact}
[[artifacts]]
class-id = \"beta\"
instruction = \"Write demo guidance.\"
source = \"beta-parts\"
contract = \"spec2-contract\"
storage.location = \"documentation/beta/{{artifact-id}}.md\"
{beta_artifact}
[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"alpha-parts\"
storage.location = \"alpha-parts/{{artifact-id}}.md\"
mode = \"differential\"
contract = \"spec-contract\"
{alpha_part}
[[proposal-parts]]
class-id = \"beta-parts\"
storage.location = \"beta-parts/{{artifact-id}}.md\"
mode = \"differential\"
contract = \"spec2-contract\"
{beta_part}
",
        alpha_artifact = storage(alpha_artifact),
        beta_artifact = storage(beta_artifact),
        alpha_part = storage(alpha_part),
        beta_part = storage(beta_part),
    )
}

fn prepare_two_kind_change(fixture: &Fixture, structure_toml: &str) {
    write_project_structure(fixture, "twochain", structure_toml);
    write_project_config(fixture, "schema = \"twochain\"\n");
    let created = nbspec(fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("summary.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve ordering.\n");
    std::fs::write(dir.join("summary.md"), proposal).unwrap();
}

fn write_change_doc(fixture: &Fixture, relative: &str, content: &str) {
    let path = fixture
        .notebook_path()
        .join("proposals")
        .join(CHANGE_ID)
        .join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

const CONFLICT_PROFILES: &str = "\
[[storage-profiles]]
id = \"delta-x\"
driver = \"mdx\"

[[storage-profiles]]
id = \"target-y\"
driver = \"other\"

";

const EXT_PROFILE: &str = "\
[[storage-profiles]]
id = \"ext\"
driver = \"mdx\"

";

/// Static preflight order: an incoherent alpha document refuses
/// before a later beta document's driver conflict is reported.
#[test]
fn render_static_order_names_earlier_incoherent_document() {
    let fixture = Fixture::new();
    let toml = two_kind_structure_toml(
        None,
        None,
        Some("delta-x"),
        Some("target-y"),
        CONFLICT_PROFILES,
    );
    prepare_two_kind_change(&fixture, &toml);
    write_change_doc(&fixture, "alpha-parts/one.md", INCOHERENT_DELTA);
    write_change_doc(&fixture, "beta-parts/two.md", COHERENT_DELTA);
    let refused = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(!refused.status.success(), "must refuse");
    assert!(stdout_of(&refused).is_empty(), "no partial diff");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("documentation/alpha/one.md"), "{stderr}");
    assert!(stderr.contains("duplicate"), "{stderr}");
    assert!(
        !stderr.contains("different storage drivers"),
        "earlier static failure wins: {stderr}"
    );
}

/// A malformed registry attributes to the first participating
/// document that needs it (beta), never to an earlier native one.
#[test]
fn render_malformed_registry_names_first_external_document() {
    let fixture = Fixture::new();
    let toml = two_kind_structure_toml(
        None,
        None,
        Some("ext"),
        Some("ext"),
        EXT_PROFILE,
    );
    prepare_two_kind_change(&fixture, &toml);
    write_change_doc(&fixture, "alpha-parts/one.md", COHERENT_DELTA);
    write_change_doc(&fixture, "beta-parts/two.md", COHERENT_DELTA);
    write_project_registry(
        &fixture,
        "storage-drivers.toml",
        "[[entries]\nname = \"mdx\"\n",
    );
    let refused = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(!refused.status.success(), "must refuse");
    assert!(stdout_of(&refused).is_empty(), "no partial diff");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("documentation/beta/two.md"), "{stderr}");
    assert!(
        stderr.contains("cannot load extension registry"),
        "{stderr}"
    );
}

/// Differences ordering: an incoherent native alpha document
/// refuses before the malformed registry is ever consulted.
#[test]
fn differences_earlier_incoherence_beats_malformed_registry() {
    let fixture = Fixture::new();
    let toml =
        two_kind_structure_toml(None, None, Some("ext"), None, EXT_PROFILE);
    prepare_two_kind_change(&fixture, &toml);
    write_change_doc(&fixture, "alpha-parts/one.md", INCOHERENT_DELTA);
    write_change_doc(&fixture, "beta-parts/two.md", COHERENT_DELTA);
    write_project_registry(
        &fixture,
        "storage-drivers.toml",
        "[[entries]\nname = \"mdx\"\n",
    );
    let refused = nbspec(&fixture, &["display", "differences", CHANGE_ID]);
    assert!(!refused.status.success(), "must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("alpha-parts/one.md"), "{stderr}");
    assert!(stderr.contains("duplicate"), "{stderr}");
    assert!(
        !stderr.contains("cannot load extension registry"),
        "registry never consulted: {stderr}"
    );
}

/// Differences registry failure: with a coherent native alpha
/// document first, the refusal names the external beta document
/// that actually requires the registry.
#[test]
fn differences_malformed_registry_names_external_document() {
    let fixture = Fixture::new();
    let toml =
        two_kind_structure_toml(None, None, Some("ext"), None, EXT_PROFILE);
    prepare_two_kind_change(&fixture, &toml);
    write_change_doc(&fixture, "alpha-parts/one.md", COHERENT_DELTA);
    write_change_doc(&fixture, "beta-parts/two.md", COHERENT_DELTA);
    write_project_registry(
        &fixture,
        "storage-drivers.toml",
        "[[entries]\nname = \"mdx\"\n",
    );
    let refused = nbspec(&fixture, &["display", "differences", CHANGE_ID]);
    assert!(!refused.status.success(), "must refuse");
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("beta-parts/two.md"), "{stderr}");
    assert!(
        stderr.contains("cannot load extension registry"),
        "{stderr}"
    );
}

/// The other asymmetric direction: native delta side, external
/// target side — only the target parser launches.
#[test]
fn render_diff_asymmetric_native_delta_external_target() {
    let fixture = Fixture::new();
    let toml = read_surface_structure_toml(
        None,
        Some("target-profile"),
        BOTH_SIDES_PROFILES,
        "",
    );
    prepare_read_change(&fixture, &toml);
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::write(
        dir.join("specifications/user-auth.md"),
        "# user-auth\n\n## MODIFIED Requirements\n\n### Requirement: Existing\nThe system SHALL exist differently.\n\n#### Scenario: Existing works\n- **WHEN** existing\n- **THEN** existing done\n",
    )
    .unwrap();
    let target = target_path(&fixture, "user-auth");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(
        &target,
        "# user-auth\n\n## Requirements\n\n### Requirement: Existing\nThe system SHALL exist.\n",
    )
    .unwrap();
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let diffed = nbspec(&fixture, &["render", CHANGE_ID, "--diff"]);
    assert!(diffed.status.success(), "{}", stderr_of(&diffed));
    let output = stdout_of(&diffed);
    assert!(output.contains("exist differently"), "{output}");
    let pairs = parser_log_pairs(&fixture);
    assert_eq!(pairs.len(), 1, "exactly one invocation: {pairs:?}");
    assert!(
        pairs[0].0.contains("--side=target"),
        "target args: {pairs:?}"
    );
    assert!(
        pairs[0].1.contains("parse_target_units"),
        "target op: {pairs:?}"
    );
}

/// Delta-only binding ignores a cross-side driver conflict: the
/// artifact side selects an unregistered driver and its target
/// path is occupied by a directory, yet differences succeeds by
/// parsing the delta side alone.
#[test]
fn differences_ignores_conflicting_artifact_driver() {
    let fixture = Fixture::new();
    let ghost_profiles = "\
[[storage-profiles]]
id = \"delta-profile\"
driver = \"mdx\"
arguments = { side = \"delta\" }

[[storage-profiles]]
id = \"ghost-profile\"
driver = \"ghost\"

";
    let toml = read_surface_structure_toml(
        Some("delta-profile"),
        Some("ghost-profile"),
        ghost_profiles,
        "",
    );
    prepare_read_change(&fixture, &toml);
    let target = target_path(&fixture, "user-auth");
    std::fs::create_dir_all(&target).unwrap();
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let shown = nbspec(&fixture, &["display", "differences", CHANGE_ID]);
    assert!(shown.status.success(), "{}", stderr_of(&shown));
    assert!(
        stdout_of(&shown).contains("- added: FromFixture"),
        "{}",
        stdout_of(&shown)
    );
    assert!(target.is_dir(), "target occupant never opened or removed");
    let pairs = parser_log_pairs(&fixture);
    assert_eq!(pairs.len(), 1, "exactly one invocation: {pairs:?}");
    assert!(
        pairs[0].1.contains("parse_delta"),
        "delta op only: {pairs:?}"
    );
}

/// An ambiguous durable file matched by two unit-bearing
/// bindings nulls BOTH kinds' totals (one visible error row),
/// and neither kind's parser launches for the dropped file.
#[tokio::test]
async fn survey_ambiguous_match_nulls_all_affected_kinds() {
    let fixture = Fixture::new();
    let toml = "\
name = \"ambichain\"
version = 1

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[storage-profiles]]
id = \"ext\"
driver = \"mdx\"

[[artifacts]]
class-id = \"alpha\"
instruction = \"Write demo guidance.\"
source = \"alpha-parts\"
contract = \"spec-contract\"
storage.location = \"documentation/shared/{artifact-id}.md\"
storage.profile = \"ext\"

[[artifacts]]
class-id = \"beta\"
instruction = \"Write demo guidance.\"
source = \"beta-parts\"
contract = \"spec-contract\"
storage.location = \"documentation/shared/{artifact-id}.md\"
storage.profile = \"ext\"

[[proposal-parts]]
class-id = \"alpha-parts\"
storage.location = \"alpha-parts/{artifact-id}.md\"
mode = \"integral\"
contract = \"spec-contract\"

[[proposal-parts]]
class-id = \"beta-parts\"
storage.location = \"beta-parts/{artifact-id}.md\"
mode = \"integral\"
contract = \"spec-contract\"
";
    write_project_structure(&fixture, "ambichain", toml);
    write_project_config(&fixture, "schema = \"ambichain\"\n");
    let shared = fixture.project_root().join("documentation/shared");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("shared-one.md"), "# shared\n\nBody.\n")
        .unwrap();
    let log = parser_log_path(&fixture);
    let script = write_logging_parser_script(&fixture, &log);
    if !grant_and_register_parser(&fixture, &script) {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    }
    let mut harness = McpHarness::spawn(&fixture).await;
    let response = harness.call_tool("survey", serde_json::Map::new()).await;
    let structured = &response["result"]["structuredContent"];
    let kinds = structured["artifact_kinds"].as_array().expect("kinds");
    for class_id in ["alpha", "beta"] {
        let kind = kinds
            .iter()
            .find(|kind| kind["class_id"] == class_id)
            .expect("kind present");
        assert_eq!(kind["documents"], 0, "{class_id} documents: {kind}");
        assert_eq!(
            kind["units"],
            serde_json::Value::Null,
            "{class_id} census incomplete: {kind}"
        );
        assert_eq!(kind["unit_name"], "requirement", "{kind}");
    }
    let errors: Vec<&serde_json::Value> = structured["inventory"]
        .as_array()
        .expect("inventory")
        .iter()
        .filter(|entry| !entry["error"].is_null())
        .collect();
    assert_eq!(errors.len(), 1, "single visible error row: {errors:?}");
    assert!(
        errors[0]["error"]
            .as_str()
            .unwrap_or_default()
            .contains("matched by multiple artifact bindings"),
        "{errors:?}"
    );
    assert!(
        !PathBuf::from(&log).exists(),
        "ambiguous file launches no parser"
    );
}
