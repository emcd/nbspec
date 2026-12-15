//! Bound-validator merge integration: validators run only when a
//! structure contract names them, under the preflight-snapped
//! user-global grant. Covers advisory findings and identity, strict
//! promotion, fail-closed execution, unbound-registration silence,
//! refusal-severity contracts, preflight launch ordering, and
//! validator arguments reaching the subprocess.
//!
//! Generated fixture scripts run mediated through the installed
//! interpreter (`/bin/sh` with the script path as data), so a
//! just-written script inode never meets execve. Subprocess fixtures
//! run shell scripts written to the scratch area, so they are
//! Unix-gated like the other process-spawning tests in this tree.

//! Every item in this module is Unix-only; the whole module is
//! gated so Windows builds never see the shell fixtures.
#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use nbspec::extension::{ExtensionRegistry, ValidatorExtension};
use nbspec::merging::{
    MergeError, MergeReport, RefusalReason, merge_documents_with_structure,
};
use nbspec::provenance;
use nbspec::rendering::RenderedDocument;

fn unique_temp_root(label: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        "{label}-{}-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::SeqCst),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    PathBuf::from(".auxiliary/temporary/tests").join(unique)
}

/// Serializes tests that spawn real subprocesses: hermetic
/// fixtures are per-thread unique, but the spawn storm of a
/// full-suite run has tripped intermittent interpreter
/// startup flakes, so these tests never run concurrently.
/// Poison is ignored on purpose: a failed holder must not
/// cascade into unrelated tests.
#[allow(dead_code)]
fn extension_spawn_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::OnceLock;
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(unix)]
fn write_fixture(root: &Path, name: &str, response: &str) -> String {
    // One-shot stdio fixture: reads the request line, echoes the
    // canned protocol response. Single-quoted: canned JSON never
    // contains single quotes.
    let path = root.join(name);
    fs::write(
        &path,
        format!("#!/bin/sh\nread -r request\nprintf '%s\\n' '{response}'\n"),
    )
    .unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).unwrap();
    path.to_string_lossy().into_owned()
}

/// Runs a generated fixture script mediated through the
/// installed interpreter: the script travels as data, never as
/// the exec target, so a just-written inode can never meet
/// execve (the ETXTBSY trigger class).
#[cfg(unix)]
fn shell_command(script: &str) -> Vec<String> {
    vec!["/bin/sh".to_string(), script.to_string()]
}

#[cfg(unix)]
fn document(name: &str, content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: format!("specifications/{name}.md"),
        target_path: Some(format!("documentation/specifications/{name}.md")),
        source_note: format!("proposals/add-demo/specifications/{name}.md"),
        content: content.to_string(),
    }
}

#[cfg(unix)]
fn seed_target(root: &Path, name: &str, body: &str) {
    let path = root.join(format!("documentation/specifications/{name}.md"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        provenance::stamp(
            body,
            "add-prior",
            "home",
            &format!("proposals/add-prior/{name}.md"),
        ),
    )
    .unwrap();
}

#[cfg(unix)]
fn validator_registry(command: &str) -> ExtensionRegistry {
    ExtensionRegistry {
        parsers: HashMap::new(),
        validators: vec![ValidatorExtension::new(
            "vet".to_string(),
            shell_command(command),
        )],
    }
}

/// Structure binding the specifications artifact to the `vet`
/// contract: validators run only when a contract names them, under
/// the canonical user-global grant. The default structure leaves
/// every contract structural-only, so these tests declare the
/// binding explicitly.
#[cfg(unix)]
fn vet_structure() -> nbspec::structures::Structure {
    let mut structure = nbspec::structures::default_structure();
    let contract = structure
        .contracts
        .iter_mut()
        .find(|contract| contract.id == "spec-contract")
        .expect("default structure carries a spec contract");
    contract.validator = Some("vet".to_string());
    structure
}

/// Canonical user-global grant for the fixture project root:
/// preflight snapshots this once before any launch.
#[cfg(unix)]
fn granted_trust(root: &Path) -> nbspec::structure_binding::TrustSnapshot {
    let allowed = vec![root.to_path_buf()];
    nbspec::structure_binding::snapshot_trust(&allowed, root)
}

/// Merges through the structure-bound production path with the
/// `vet` contract and a granted trust snapshot.
#[cfg(unix)]
fn merge_with_vet(
    documents: &[RenderedDocument],
    root: &Path,
    force: bool,
    strict: bool,
    extensions: &ExtensionRegistry,
) -> Result<MergeReport, MergeError> {
    let structure = vet_structure();
    let trust = granted_trust(root);
    merge_documents_with_structure(
        documents, root, "add-demo", "home", None, None, force, strict,
        extensions, &structure, &trust,
    )
}

#[test]
#[cfg(unix)]
fn validator_findings_are_advisory_with_identity() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-advisory");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## Requirements\n");
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "findings": [{"code": "VET", "message": "vet flags Alpha", "requirement": "Alpha"}]}).to_string();
    let script = write_fixture(&root, "vet.sh", &response);
    // Only the bound contract's validator runs, under the
    // preflight-snapped grant; findings stay advisory here.
    let report = merge_with_vet(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        )],
        &root,
        false,
        false,
        &validator_registry(&script),
    )
    .expect("validator findings are advisory");
    assert_eq!(report.written.len(), 1, "advisory still merges");
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == "VET")
        .expect("validator diagnostic reported");
    assert_eq!(
        diagnostic.target.as_deref(),
        Some("documentation/specifications/alpha.md")
    );
    assert_eq!(diagnostic.requirement.as_deref(), Some("Alpha"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn validator_findings_promote_under_strict() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-strict");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## Requirements\n");
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "findings": [{"code": "VET", "message": "vet flags this", "requirement": null, "scenario": null}]}).to_string();
    let script = write_fixture(&root, "vet.sh", &response);
    let error = merge_with_vet(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        )],
        &root,
        false,
        true,
        &validator_registry(&script),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected strict refusal");
    };
    let RefusalReason::StrictDiagnostics(diagnostics) = &refusals[0].reason
    else {
        panic!("expected StrictDiagnostics, got {:?}", refusals[0].reason);
    };
    assert!(
        diagnostics.iter().any(|d| d.code == "VET"),
        "validator finding promotes under strict"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn validator_execution_failure_refuses_fail_closed() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-failclosed");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## Requirements\n");
    // Unstartable program and force mode: still refuses. The
    // contract binds vet and the grant holds, so the failure is the
    // execution itself, fail-closed.
    let error = merge_with_vet(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        )],
        &root,
        true,
        false,
        &validator_registry("/nonexistent-vet-prog"),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected fail-closed refusal");
    };
    assert!(
        matches!(refusals[0].reason, RefusalReason::ValidatorFailed { .. }),
        "execution failure refuses: {:?}",
        refusals[0].reason
    );
    let display = refusals[0].reason.to_string();
    assert!(
        display.contains("vet") && display.contains("never passes"),
        "refusal names the extension and the rule: {display}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn validator_arguments_reach_subprocess() {
    // The contract's validator arguments cross into the subprocess
    // as documented invocation arguments under the preflight grant.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-args");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## Requirements\n");
    let marker = root.join("vet-argv");
    let script_path = root.join("vet.sh");
    fs::write(
        &script_path,
        format!(
            "#!/bin/sh\nread -r request\necho \"$@\" > '{}'\nprintf '%s\\n' '{{\"protocol\": \"nbspec-ext/1\", \"findings\": []}}'\n",
            marker.display(),
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions =
            fs::metadata(&script_path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script_path, permissions).unwrap();
    }
    let script = script_path.to_string_lossy().into_owned();
    let mut structure = vet_structure();
    let contract = structure
        .contracts
        .iter_mut()
        .find(|contract| contract.id == "spec-contract")
        .expect("vet structure carries a spec contract");
    contract
        .arguments
        .extra
        .insert("strictness".to_string(), "high".to_string());
    let report = merge_documents_with_structure(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        None,
        false,
        false,
        &validator_registry(&script),
        &structure,
        &granted_trust(&root),
    )
    .expect("validator with arguments merges");
    assert_eq!(report.written.len(), 1);
    assert_eq!(
        fs::read_to_string(&marker).unwrap().trim(),
        "--strictness=high"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn unbound_registered_validator_never_runs() {
    // Only the bound validator runs: `vet` is registered and the
    // grant holds, but every default contract is structural-only, so
    // the validator never launches and its findings never appear.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-unbound");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## Requirements\n");
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "findings": [{"code": "VET", "message": "vet flags Alpha", "requirement": "Alpha"}]}).to_string();
    let script = write_fixture(&root, "vet.sh", &response);
    let structure = nbspec::structures::default_structure();
    let trust = granted_trust(&root);
    let report = merge_documents_with_structure(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        None,
        false,
        false,
        &validator_registry(&script),
        &structure,
        &trust,
    )
    .expect("structural-only merge succeeds");
    assert_eq!(report.written.len(), 1);
    assert!(
        report.diagnostics.iter().all(|d| d.code != "VET"),
        "unbound validator ran: {:?}",
        report.diagnostics
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn contract_refusal_severity_refuses_without_strict() {
    // A refusal-severity contract refuses on findings with no strict
    // flag; advisory findings under the same flag would only report.
    // Severity promotes one way only and is never demoted.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-validator-severity");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## Requirements\n");
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "findings": [{"code": "VET", "message": "vet flags Alpha", "requirement": "Alpha"}]}).to_string();
    let script = write_fixture(&root, "vet.sh", &response);
    let mut structure = vet_structure();
    let contract = structure
        .contracts
        .iter_mut()
        .find(|contract| contract.id == "spec-contract")
        .expect("vet structure carries a spec contract");
    contract.severity = "refusal".to_string();
    let trust = granted_trust(&root);
    let error = merge_documents_with_structure(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        None,
        false,
        false,
        &validator_registry(&script),
        &structure,
        &trust,
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected contract refusal");
    };
    let RefusalReason::ContractFindings {
        contract,
        diagnostics,
    } = &refusals[0].reason
    else {
        panic!("expected ContractFindings, got {:?}", refusals[0].reason);
    };
    assert_eq!(contract, "spec-contract");
    assert!(diagnostics.iter().any(|d| d.code == "VET"));
    // The seeded target is untouched: refusal precedes effects.
    let body =
        fs::read_to_string(root.join("documentation/specifications/alpha.md"))
            .unwrap();
    assert!(body.contains("## Requirements"), "nothing written");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn later_denied_binding_means_zero_launches_and_zero_writes() {
    // Preflight resolves every binding before the first launch: the
    // first document selects an authorized validator, but the second
    // document's binding is unresolvable, so the whole change refuses
    // with zero extension launches and zero target writes. (Archive
    // publication and namespace retirement in the merge operation run
    // only after materialization succeeds, so a planning refusal
    // reaches neither.)
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-preflight-order");
    fs::create_dir_all(&root).unwrap();
    let marker = root.join("vet-launched");
    let script_path = root.join("vet.sh");
    fs::write(
        &script_path,
        format!(
            "#!/bin/sh\nread -r request\ntouch '{}'\nprintf '%s\\n' '{{\"protocol\": \"nbspec-ext/1\", \"findings\": []}}'\n",
            marker.display(),
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions =
            fs::metadata(&script_path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script_path, permissions).unwrap();
    }
    let script = script_path.to_string_lossy().into_owned();
    let valid = document(
        "alpha",
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n\n#### Scenario: Alphas\n- **WHEN** alpha\n- **THEN** alpha\n",
    );
    let orphan = RenderedDocument {
        artifact_id: "phantom-artifact".to_string(),
        tree_path: "phantom-artifact/orphan.md".to_string(),
        target_path: Some("documentation/phantom/orphan.md".to_string()),
        source_note: "proposals/add-demo/phantom-artifact/orphan.md"
            .to_string(),
        content: "# orphan\n".to_string(),
    };
    let structure = vet_structure();
    let trust = granted_trust(&root);
    let error = merge_documents_with_structure(
        &[valid, orphan],
        &root,
        "add-demo",
        "home",
        None,
        None,
        false,
        false,
        &validator_registry(&script),
        &structure,
        &trust,
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected preflight refusal");
    };
    assert!(
        refusals.iter().any(|r| matches!(
            r.reason,
            RefusalReason::UnresolvableBinding(_)
        )),
        "late binding refuses: {refusals:?}"
    );
    assert!(
        !marker.exists(),
        "preflight failure launched the authorized validator"
    );
    assert!(
        !root.join("documentation/specifications/alpha.md").exists(),
        "planning refusal wrote the valid target"
    );
    fs::remove_dir_all(&root).unwrap();
}
