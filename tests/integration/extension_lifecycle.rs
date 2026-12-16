//! Trust-boundary lifecycle: repository registry entries never
//! run without an explicit user-global grant, and a project cannot
//! authorize itself. A validator fixture that touches a marker file
//! proves whether the extension executed; the merge outcome asserts
//! the gate.
//!
//! Validators and parsers register through flat registry files
//! (`validators.toml`, `storage-drivers.toml`); structure bindings
//! select them, and the canonical user-global grant authorizes the
//! project before any launch.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use super::harness::Fixture;
use super::lifecycle::{CHANGE_ID, nbspec, stderr_of, stdout_of};

/// A validator fixture that records its own execution with a
/// marker file, then answers one canned finding.
fn write_vet_script(fixture: &Fixture, marker: &str) -> String {
    let script = fixture.project_root().join("vet.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ntouch \"{marker}\"\nread -r request\nprintf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"findings\":[{{\"code\":\"VET\",\"message\":\"vet flags Clean\",\"requirement\":\"Clean\"}}]}}'\n"
        ),
    )
    .unwrap();
    chmod_x(&script);
    script.to_string_lossy().into_owned()
}

/// A parser fixture: answers any parse request with a delta that
/// appends `FromFixture`, proving the subprocess drove planning.
fn write_parser_script(fixture: &Fixture) -> String {
    let script = fixture.project_root().join("parse.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"delta\":{\"added\":[{\"name\":\"FromFixture\",\"text\":null,\"scenarios\":[],\"raw\":\"### Requirement: FromFixture\\nVia extension.\\n\",\"line\":1}],\"modified\":[],\"removed\":[],\"renamed\":[]}}'\n",
    )
    .unwrap();
    chmod_x(&script);
    script.to_string_lossy().into_owned()
}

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

/// A two-artifact structure binding the specifications contract to
/// the `vet` validator: the bound validator runs under the grant,
/// structural-only routes need nothing.
fn vet_structure_toml() -> String {
    "\
name = \"vetchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"proposal\"
arguments.require = [\"Why\"]

[[contracts]]
id = \"spec-contract\"
interpretation = \"delta\"
validator = \"vet\"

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
storage.location = \"documentation/specifications/{artifact-id}.md\"
required = true

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"proposal.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specifications\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"
"
    .to_string()
}

/// A two-artifact structure selecting the `mdx` storage driver for
/// specifications on both sides of the binding (via a named profile,
/// per the ideas note: declarations name a profile, never a driver
/// directly).
fn parser_structure_toml() -> String {
    "\
name = \"mdxchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"proposal\"
arguments.require = [\"Why\"]

[[contracts]]
id = \"spec-contract\"
interpretation = \"delta\"

[[storage-profiles]]
id = \"mdx-profile\"
driver = \"mdx\"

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
profile = \"mdx-profile\"
location = \"documentation/specifications/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"proposal\"
mode = \"integral\"
contract = \"proposal-contract\"

storage.location = \"proposal.md\"

[[proposal-parts]]
class-id = \"specifications\"
mode = \"differential\"
contract = \"spec-contract\"

[proposal-parts.storage]
profile = \"mdx-profile\"
location = \"specifications/{artifact-id}.md\"
"
    .to_string()
}

fn prepare_change(fixture: &Fixture, structure: Option<&str>) {
    if let Some(name) = structure {
        let body = if name == "vetchain" {
            vet_structure_toml()
        } else {
            parser_structure_toml()
        };
        write_project_structure(fixture, name, &body);
        write_project_config(fixture, &format!("schema = \"{name}\"\n"));
    }
    let created = nbspec(fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("proposal.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve extension trust.\n");
    std::fs::write(dir.join("proposal.md"), proposal).unwrap();
    std::fs::write(
        dir.join("specifications/user-auth.md"),
        "# user-auth\n\n## ADDED Requirements\n\n### Requirement: Clean\nThe system SHALL stay clean.\n",
    )
    .unwrap();
    let approved = nbspec(
        fixture,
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
}

/// Writes a second delta note whose sections are incoherent
/// (duplicated `## ADDED Requirements`): planning refuses the whole
/// change before any write, archive, or retirement.
fn write_incoherent_delta(fixture: &Fixture) {
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::write(
        dir.join("specifications/bad.md"),
        "# bad\n\n## ADDED Requirements\n\n### Requirement: Ghost\nThe system SHALL haunt.\n\n## ADDED Requirements\n\n### Requirement: Ghost\nThe system SHALL haunt twice.\n",
    )
    .unwrap();
}

fn marker_path(fixture: &Fixture) -> String {
    fixture
        .project_root()
        .join("vet-ran")
        .to_string_lossy()
        .into_owned()
}

fn target_path(fixture: &Fixture, name: &str) -> PathBuf {
    fixture
        .project_root()
        .join(format!("documentation/specifications/{name}.md"))
}

fn tarball_path(fixture: &Fixture) -> PathBuf {
    fixture
        .project_root()
        .join(format!("documentation/archives/{CHANGE_ID}.tar.zst"))
}

fn namespace_path(fixture: &Fixture) -> PathBuf {
    fixture.notebook_path().join("proposals").join(CHANGE_ID)
}

/// Locates the user-global settings file the spawned binary
/// resolves, mirroring the platform tier: `XDG_CONFIG_HOME` (when
/// absolute) else `$HOME/.config` on Linux, Application Support on
/// macOS. Returns `None` when it would fall outside the fixture
/// sandbox, in which case trusted-path tests cannot run without
/// touching the operator's machine.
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

/// A repository registry file without a grant refuses before any
/// planning: the project-registered validator never executes, and
/// nothing is written, published, or retired.
#[test]
fn untrusted_repository_validator_never_runs() {
    let fixture = Fixture::new();
    prepare_change(&fixture, None);
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_registry(
        &fixture,
        "validators.toml",
        &format!(
            "[[entries]]\nname = \"vet\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    );
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    let stderr = stderr_of(&refused);
    assert!(
        stderr.contains("trusted_projects"),
        "refusal names the missing grant: {stderr}"
    );
    assert!(
        !PathBuf::from(&marker).exists(),
        "untrusted extension never executed"
    );
    assert!(
        !target_path(&fixture, "user-auth").exists(),
        "refusal writes no target"
    );
    assert!(
        !tarball_path(&fixture).exists(),
        "refusal publishes no archive"
    );
    assert!(
        namespace_path(&fixture).exists(),
        "refusal retires no namespace"
    );
}

/// A repository cannot self-authorize, even by naming itself: a
/// project-layer `trusted_projects` entry is ignored, and the
/// merge still refuses.
#[test]
fn project_layer_cannot_grant_its_own_trust() {
    let fixture = Fixture::new();
    prepare_change(&fixture, None);
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_registry(
        &fixture,
        "validators.toml",
        &format!(
            "[[entries]]\nname = \"vet\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    );
    write_project_config(
        &fixture,
        &format!(
            "schema = \"nbspec-default\"\ntrusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    );
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    assert!(
        stderr_of(&refused).contains("trusted_projects"),
        "grant must come from the user-global layer"
    );
    assert!(
        !PathBuf::from(&marker).exists(),
        "self-authorized extension never executed"
    );
}

/// With the user-global trust grant naming this project and a
/// structure binding the `vet` validator through its contract, the
/// validator runs: findings surface as typed diagnostics and the
/// merge applies, archives, and retires.
#[test]
fn trusted_repository_validator_runs_at_merge() {
    let fixture = Fixture::new();
    prepare_change(&fixture, Some("vetchain"));
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_registry(
        &fixture,
        "validators.toml",
        &format!(
            "[[entries]]\nname = \"vet\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    );
    if write_global_config(
        &fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .is_none()
    {
        eprintln!(
            "SKIP: global settings tier not sandboxable here; trusted-path coverage stays unit-level"
        );
        return;
    }
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(merged.status.success(), "{}", stderr_of(&merged));
    let output = stdout_of(&merged);
    assert!(
        output.contains("[VET]"),
        "validator finding named by code: {output}"
    );
    assert!(
        PathBuf::from(&marker).exists(),
        "trusted extension executed"
    );
    assert!(
        output.contains("wrote documentation/specifications/user-auth.md"),
        "advisory findings still merge: {output}"
    );
    assert!(
        tarball_path(&fixture).exists(),
        "trusted merge publishes its archive"
    );
    assert!(
        !namespace_path(&fixture).exists(),
        "namespace retired after trusted merge"
    );
}

/// An untrusted project cannot route planning through a parser
/// either: a project storage-driver registration without a grant
/// refuses before any subprocess runs.
#[test]
fn untrusted_project_parser_selection_refuses() {
    let fixture = Fixture::new();
    prepare_change(&fixture, Some("mdxchain"));
    let script = write_parser_script(&fixture);
    write_project_registry(
        &fixture,
        "storage-drivers.toml",
        &format!(
            "[[entries]]\nname = \"mdx\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    );
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    assert!(
        stderr_of(&refused).contains("trusted_projects"),
        "refusal names the missing grant"
    );
    assert!(
        !target_path(&fixture, "user-auth").exists(),
        "refusal writes no target"
    );
}

/// A trusted project may select a user-registered storage driver
/// through its structure binding: the subprocess drives planning,
/// proven by content only the fixture could have produced.
#[test]
fn trusted_project_parser_selection_runs_parser() {
    let fixture = Fixture::new();
    prepare_change(&fixture, Some("mdxchain"));
    let script = write_parser_script(&fixture);
    if write_global_config(
        &fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .is_none()
    {
        eprintln!(
            "SKIP: global settings tier not sandboxable here; trusted-path coverage stays unit-level"
        );
        return;
    }
    if write_global_file(
        &fixture,
        "storage-drivers.toml",
        &format!(
            "[[entries]]\nname = \"mdx\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    )
    .is_none()
    {
        eprintln!(
            "SKIP: global settings tier not sandboxable here; trusted-path coverage stays unit-level"
        );
        return;
    }
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(merged.status.success(), "{}", stderr_of(&merged));
    let target =
        std::fs::read_to_string(target_path(&fixture, "user-auth")).unwrap();
    assert!(
        target.contains("FromFixture"),
        "subprocess parser drove planning: {target}"
    );
}

/// An incoherent later delta refuses the whole change: the earlier
/// valid plan writes no target, publishes no archive, and retires no
/// namespace.
#[test]
fn incoherent_later_delta_refuses_whole_change() {
    let fixture = Fixture::new();
    prepare_change(&fixture, None);
    write_incoherent_delta(&fixture);
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    assert!(
        stderr_of(&refused).contains("incoherent"),
        "refusal names the authoring error"
    );
    assert!(
        !target_path(&fixture, "user-auth").exists(),
        "valid plan writes no target"
    );
    assert!(
        !target_path(&fixture, "bad").exists(),
        "invalid plan writes no target"
    );
    assert!(
        !tarball_path(&fixture).exists(),
        "refusal publishes no archive"
    );
    assert!(
        namespace_path(&fixture).exists(),
        "refusal retires no namespace"
    );
}

/// A whole-change preflight refusal launches nothing: with a bound,
/// granted validator on the valid document and an incoherent later
/// delta, coherence fails in preflight — the launch marker stays
/// absent and no target, archive, or retirement effects occur.
#[test]
fn preflight_refusal_launches_nothing() {
    let fixture = Fixture::new();
    prepare_change(&fixture, Some("vetchain"));
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_registry(
        &fixture,
        "validators.toml",
        &format!(
            "[[entries]]\nname = \"vet\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    );
    if write_global_config(
        &fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .is_none()
    {
        eprintln!(
            "SKIP: global settings tier not sandboxable here; trusted-path coverage stays unit-level"
        );
        return;
    }
    write_incoherent_delta(&fixture);
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    assert!(
        !PathBuf::from(&marker).exists(),
        "preflight refusal launches no extension"
    );
    assert!(
        !target_path(&fixture, "user-auth").exists(),
        "refusal writes no target"
    );
    assert!(
        !tarball_path(&fixture).exists(),
        "refusal publishes no archive"
    );
    assert!(
        namespace_path(&fixture).exists(),
        "refusal retires no namespace"
    );
}

/// A two-artifact structure where the first artifact binds a valid
/// `vet` validator and the later artifact binds an unlaunchable
/// `bad` validator: preflight must refuse the later invocation
/// before any launch.
fn two_validator_structure_toml() -> String {
    "\
name = \"twochain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"proposal\"
arguments.require = [\"Why\"]

[[contracts]]
id = \"spec-contract\"
interpretation = \"delta\"
validator = \"vet\"

[[contracts]]
id = \"extra-contract\"
interpretation = \"doc\"
validator = \"bad\"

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
storage.location = \"documentation/specifications/{artifact-id}.md\"
required = true

[[artifacts]]
class-id = \"extra\"
instruction = \"Write demo guidance.\"
source = \"extra\"
contract = \"extra-contract\"
storage.location = \"documentation/extra/{artifact-id}.md\"
required = true

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"proposal.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specifications\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"

[[proposal-parts]]
class-id = \"extra\"
storage.location = \"extra/{artifact-id}.md\"
mode = \"integral\"
contract = \"extra-contract\"
"
    .to_string()
}

/// Phase-two atomicity: a coherent later differential whose application
/// fails (MODIFIED against an absent target) refuses the whole
/// change after the earlier valid plan. Coherence passes for both
/// notes — the refusal names the later application failure, not an
/// authoring error — and the earlier valid target still writes
/// nothing: no target, archive, or retirement effects. The later note
/// sorts after the valid fixture (`zz-later` after `user-auth`), so
/// rendering and planning reach the valid plan first; a bound
/// validator marker scoped to the valid document proves it.
#[test]
fn coherent_later_application_failure_refuses_atomically() {
    let fixture = Fixture::new();
    prepare_change(&fixture, Some("vetchain"));
    // Later differential: coherent single MODIFIED section, but its
    // target is absent, so application — not coherence — refuses.
    // Named to sort after the valid `user-auth.md` fixture.
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    std::fs::write(
        dir.join("specifications/zz-later.md"),
        "# zz-later\n\n## MODIFIED Requirements\n\n### Requirement: Late\nThe system SHALL arrive late.\n\n#### Scenario: Late arrival\n- **WHEN** late\n- **THEN** late\n",
    )
    .unwrap();
    // Re-approve after adding the later note so the review gate
    // binds the current content hash: the intended refusal is the
    // phase-two application failure, not a stale gate (which would
    // return before phase two ever runs).
    let reapproved = nbspec(
        &fixture,
        &[
            "review",
            CHANGE_ID,
            "--verdict",
            "approve",
            "--reviewer",
            "itest",
            "--comment",
            "ok-after-later",
        ],
    );
    assert!(reapproved.status.success(), "{}", stderr_of(&reapproved));
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_registry(
        &fixture,
        "validators.toml",
        &format!(
            "[[entries]]\nname = \"vet\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    );
    if write_global_config(
        &fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .is_none()
    {
        eprintln!(
            "SKIP: global settings tier not sandboxable here; trusted-path coverage stays unit-level"
        );
        return;
    }
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    let stderr = stderr_of(&refused);
    assert!(
        stderr.contains("delta operation cannot apply"),
        "refusal names the phase-two application failure: {stderr}"
    );
    assert!(
        stderr.contains("only ADDED"),
        "refusal is the absent-target application rule: {stderr}"
    );
    assert!(
        !stderr.contains("incoherent"),
        "both notes are coherent; failure is post-preflight: {stderr}"
    );
    assert!(
        stderr.contains("zz-later"),
        "refusal names the later failing target: {stderr}"
    );
    assert!(
        PathBuf::from(&marker).exists(),
        "earlier valid plan reached its bound validator before the later refusal"
    );
    assert!(
        !target_path(&fixture, "user-auth").exists(),
        "earlier valid plan writes no target"
    );
    assert!(
        !target_path(&fixture, "zz-later").exists(),
        "failing plan writes no target"
    );
    assert!(
        !tarball_path(&fixture).exists(),
        "refusal publishes no archive"
    );
    assert!(
        namespace_path(&fixture).exists(),
        "refusal retires no namespace"
    );
}

/// Later invalid invocation launches nothing: with a bound, granted
/// `vet` validator on the earlier valid document and an
/// unlaunchable `bad` validator on a later document, preflight
/// refuses the later invocation — the intended diagnostic names it,
/// the earlier launch marker stays absent, and no target, archive,
/// or retirement effects occur.
#[test]
fn later_invalid_invocation_launches_nothing() {
    let fixture = Fixture::new();
    write_project_structure(
        &fixture,
        "twochain",
        &two_validator_structure_toml(),
    );
    write_project_config(&fixture, "schema = \"twochain\"\n");
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("proposal.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve invalid-invocation preflight.\n");
    std::fs::write(dir.join("proposal.md"), proposal).unwrap();
    std::fs::write(
        dir.join("specifications/user-auth.md"),
        "# user-auth\n\n## ADDED Requirements\n\n### Requirement: Clean\nThe system SHALL stay clean.\n",
    )
    .unwrap();
    std::fs::write(dir.join("extra/bad.md"), "# bad\n\nCarried.\n").unwrap();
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
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_registry(
        &fixture,
        "validators.toml",
        &format!(
            "[[entries]]\nname = \"vet\"\ncommand = [\"/bin/sh\", \"{script}\"]\n\n[[entries]]\nname = \"bad\"\ncommand = [\"--bad-flag\"]\n"
        ),
    );
    if write_global_config(
        &fixture,
        &format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .is_none()
    {
        eprintln!(
            "SKIP: global settings tier not sandboxable here; trusted-path coverage stays unit-level"
        );
        return;
    }
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    let stderr = stderr_of(&refused);
    assert!(
        stderr.contains("unlaunchable invocation"),
        "refusal names the intended invalid-invocation reason: {stderr}"
    );
    assert!(
        stderr.contains("bad"),
        "refusal names the later invalid binding: {stderr}"
    );
    assert!(
        !PathBuf::from(&marker).exists(),
        "preflight refusal launches no extension"
    );
    assert!(
        !target_path(&fixture, "user-auth").exists(),
        "earlier valid binding writes no target"
    );
    assert!(
        !fixture
            .project_root()
            .join("documentation/extra/bad.md")
            .exists(),
        "later invalid binding writes no target"
    );
    assert!(
        !tarball_path(&fixture).exists(),
        "refusal publishes no archive"
    );
    assert!(
        namespace_path(&fixture).exists(),
        "refusal retires no namespace"
    );
}
