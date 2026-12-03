//! Trust-boundary lifecycle: repository-local extension
//! registrations never run without an explicit user-global grant.
//! A validator fixture that touches a marker file proves whether
//! the extension executed; the merge outcome asserts the gate.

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
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    script.to_string_lossy().into_owned()
}

fn write_project_config(fixture: &Fixture, body: &str) {
    let config_dir = fixture
        .project_root()
        .join(".auxiliary/configuration/nbspec");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("general.toml"), body).unwrap();
}

fn prepare_change(fixture: &Fixture) {
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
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
}

fn marker_path(fixture: &Fixture) -> String {
    fixture
        .project_root()
        .join("vet-ran")
        .to_string_lossy()
        .into_owned()
}

/// A repository settings file alone cannot activate a command:
/// project-registered validators refuse before any planning, the
/// extension never executes, and nothing is written or retired.
#[test]
fn untrusted_repository_validator_never_runs() {
    let fixture = Fixture::new();
    prepare_change(&fixture);
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_config(
        &fixture,
        &format!("[[validators]]\nname = \"vet\"\ncommand = [\"{script}\"]\n"),
    );
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    let stderr = stderr_of(&refused);
    assert!(
        stderr.contains("trust_project_extensions"),
        "refusal names the missing grant: {stderr}"
    );
    assert!(
        !PathBuf::from(&marker).exists(),
        "untrusted extension never executed"
    );
    assert!(
        !fixture
            .project_root()
            .join("documentation/specifications/user-auth.md")
            .exists(),
        "refusal writes no target"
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

/// A repository cannot self-authorize: `trust_project_extensions`
/// in the project file is ignored, and the merge still refuses.
#[test]
fn project_layer_cannot_grant_its_own_trust() {
    let fixture = Fixture::new();
    prepare_change(&fixture);
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_config(
        &fixture,
        &format!(
            "trust_project_extensions = true\n[[validators]]\nname = \"vet\"\ncommand = [\"{script}\"]\n"
        ),
    );
    let refused = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(!refused.status.success(), "merge must refuse");
    assert!(
        stderr_of(&refused).contains("trust_project_extensions"),
        "grant must come from the user-global layer"
    );
    assert!(
        !PathBuf::from(&marker).exists(),
        "self-authorized extension never executed"
    );
}

/// Locates the user-global settings file the spawned binary
/// resolves, mirroring the platform tier: `XDG_CONFIG_HOME` (when
/// absolute) else `$HOME/.config` on Linux, Application Support on
/// macOS. Returns `None` when it would fall outside the fixture
/// sandbox, in which case the trusted-path test cannot run without
/// touching the operator's machine.
#[cfg(target_os = "linux")]
fn global_settings_path(fixture: &Fixture) -> Option<PathBuf> {
    let home = fixture.home_dir();
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let path = base.join("nbspec").join("general.toml");
    path.starts_with(home).then(|| path)
}

#[cfg(target_os = "macos")]
fn global_settings_path(fixture: &Fixture) -> Option<PathBuf> {
    let path = fixture
        .home_dir()
        .join("Library/Application Support/nbspec/general.toml");
    path.starts_with(fixture.home_dir()).then(|| path)
}

/// With the user-global trust grant, a repository-registered
/// validator runs: findings surface as typed diagnostics and the
/// merge applies and retires.
#[test]
fn trusted_repository_validator_runs_at_merge() {
    let fixture = Fixture::new();
    let Some(global) = global_settings_path(&fixture) else {
        eprintln!(
            "SKIP: global settings tier not sandboxable here; trusted-path coverage stays unit-level"
        );
        return;
    };
    prepare_change(&fixture);
    let marker = marker_path(&fixture);
    let script = write_vet_script(&fixture, &marker);
    write_project_config(
        &fixture,
        &format!("[[validators]]\nname = \"vet\"\ncommand = [\"{script}\"]\n"),
    );
    std::fs::create_dir_all(global.parent().unwrap()).unwrap();
    std::fs::write(&global, "trust_project_extensions = true\n").unwrap();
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
        !fixture
            .notebook_path()
            .join("proposals")
            .join(CHANGE_ID)
            .exists(),
        "namespace retired after trusted merge"
    );
}
