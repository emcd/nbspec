//! Extension lifecycle: a user-registered validator from project
//! configuration runs against planned output during merge and its
//! findings surface as typed diagnostics.

use std::os::unix::fs::PermissionsExt as _;

use super::harness::Fixture;
use super::lifecycle::{CHANGE_ID, nbspec, stderr_of, stdout_of};

/// A config-registered stdio validator runs at merge time: its
/// findings appear as typed diagnostics and the merge applies.
#[test]
fn config_registered_validator_runs_at_merge() {
    let fixture = Fixture::new();
    let created = nbspec(&fixture, &["create", CHANGE_ID, "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    let dir = fixture.notebook_path().join("proposals").join(CHANGE_ID);
    let mut proposal =
        std::fs::read_to_string(dir.join("proposal.md")).unwrap();
    proposal.push_str("\n## Why\n\nProve extension validators.\n");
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
    // Validator fixture: reads the request, echoes one finding.
    let script = fixture.project_root().join("vet.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[{\"code\":\"VET\",\"message\":\"vet flags Clean\",\"requirement\":\"Clean\"}]}'\n",
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let config_dir = fixture
        .project_root()
        .join(".auxiliary/configuration/nbspec");
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(
        config_dir.join("general.toml"),
        format!(
            "[[validators]]\nname = \"vet\"\ncommand = [\"{}\"]\n",
            script.display()
        ),
    )
    .unwrap();
    let merged = nbspec(&fixture, &["merge", CHANGE_ID]);
    assert!(merged.status.success(), "{}", stderr_of(&merged));
    let output = stdout_of(&merged);
    assert!(
        output.contains("[VET]"),
        "validator finding named by code: {output}"
    );
    assert!(
        output.contains("Clean"),
        "validator finding names the requirement: {output}"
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
        "namespace retired after advisory merge"
    );
}
