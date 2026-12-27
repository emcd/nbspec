//! Structure-bound merge integration through the public planning
//! path: surgical application, empty-plan handling, whole-mode
//! carry-through, binding refusal, and per-side storage selection.
//! Uses real temporary project roots without touching the operator
//! notebook.

use std::path::PathBuf;

use nbspec::merging::{MergeError, merge_documents};
use nbspec::rendering::RenderedDocument;
use nbspec::structure_binding::snapshot_trust;
use nbspec::structures::{default_structure, parse_structure};

/// Builds a specifications document for the default structure's
/// delta path.
fn specification_document(name: &str, content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: format!("specifications/{name}.md"),
        target_path: Some(format!("documentation/specifications/{name}.md")),
        source_note: format!("proposals/add-demo/specifications/{name}.md"),
        content: content.to_string(),
    }
}

fn empty_extensions() -> nbspec::merging::ExtensionRegistry {
    nbspec::merging::ExtensionRegistry::native()
}

fn unique_temp_root(label: &str) -> std::path::PathBuf {
    PathBuf::from(".auxiliary/temporary/tests").join(format!(
        "{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn proving_surgical_added_through_normal_merge_path() {
    let root = unique_temp_root("structures-added");
    std::fs::create_dir_all(&root).unwrap();
    let target = root.join("documentation/specifications/alpha.md");
    // Absent target: ADDED builds a new document. Pre-creating an
    // unmanaged file would correctly refuse as Unmanaged.
    // Bounded fixture: surgical ADDED under the structural-only
    // default contract, no validator, no trust grant needed.
    let delta = "\
# alpha

## ADDED Requirements

### Requirement: Alpha
The system SHALL alpha.

#### Scenario: Alphas
- **WHEN** alpha
- **THEN** alpha
";
    let documents = vec![specification_document("alpha", delta)];
    let report = merge_documents(
        &documents,
        &root,
        "add-demo",
        "nbspec",
        None,
        false,
        false,
        &empty_extensions(),
    )
    .unwrap();
    assert_eq!(report.written.len(), 1);
    let body = std::fs::read_to_string(&target).unwrap();
    assert!(body.contains("### Requirement: Alpha"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn proving_surgical_modified_through_normal_merge_path() {
    let root = unique_temp_root("structures-modified");
    std::fs::create_dir_all(&root).unwrap();
    let target = root.join("documentation/specifications/beta.md");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    let stamped = nbspec::provenance::stamp(
        "# beta\n\n## Requirements\n\n### Requirement: Beta\nThe system SHALL beta.\n\n#### Scenario: Betas\n- **WHEN** beta\n- **THEN** beta\n",
        "add-demo",
        "nbspec",
        "proposals/add-demo/specifications/beta.md",
    );
    std::fs::write(&target, &stamped).unwrap();
    let delta = "\
# beta

## MODIFIED Requirements

### Requirement: Beta
The system SHALL beta boldly.

#### Scenario: Betas
- **WHEN** beta
- **THEN** beta boldly
";
    let documents = vec![specification_document("beta", delta)];
    let report = merge_documents(
        &documents,
        &root,
        "add-demo",
        "nbspec",
        None,
        false,
        false,
        &empty_extensions(),
    )
    .unwrap();
    assert_eq!(report.written.len(), 1);
    let body = std::fs::read_to_string(&target).unwrap();
    assert!(body.contains("beta boldly"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn plain_content_in_differential_mode_refuses() {
    // Declared mode governs; a native differential carrying no
    // operation declaration is an authoring error and refuses.
    // Genuinely declared differentials with no effective operations
    // stay on the warn-and-skip path below.
    let root = unique_temp_root("structures-plain-doc");
    std::fs::create_dir_all(&root).unwrap();
    let document = specification_document(
        "gamma",
        "# gamma\n\nJust a paragraph, no differential sections.\n",
    );
    let result = merge_documents(
        &[document],
        &root,
        "add-demo",
        "nbspec",
        None,
        false,
        false,
        &empty_extensions(),
    );
    match result {
        Err(MergeError::Refused { refusals }) => {
            assert!(
                refusals.iter().any(|refusal| matches!(
                    refusal.reason,
                    nbspec::merging::RefusalReason::IncoherentDelta(_)
                )),
                "plain native differential refuses as authoring error: {refusals:?}"
            );
            assert!(
                refusals.iter().any(|refusal| refusal
                    .reason
                    .to_string()
                    .contains("declares no operations")),
                "refusal names the missing declaration: {refusals:?}"
            );
        },
        Err(MergeError::Io { .. }) => {
            panic!("plain differential must refuse, not IO-fail")
        },
        Ok(_) => panic!("plain native differential must refuse"),
    }
    assert!(
        !root.join("documentation/specifications/gamma.md").exists(),
        "no target created"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn vacuous_delta_warns_and_writes_nothing() {
    // An actual empty plan — delta sections with no effective
    // operations — warns and writes nothing, never falling back to
    // whole-write.
    let root = unique_temp_root("structures-vacuous");
    std::fs::create_dir_all(&root).unwrap();
    let removed_only = "\
# gamma

## REMOVED Requirements

### Requirement: Ghost
";
    let document = specification_document("gamma", removed_only);
    let report = merge_documents(
        &[document],
        &root,
        "add-demo",
        "nbspec",
        None,
        false,
        false,
        &empty_extensions(),
    )
    .unwrap();
    assert!(report.written.is_empty(), "vacuous plan writes nothing");
    assert!(!report.warnings.is_empty(), "vacuous plan warns");
    assert!(
        !root.join("documentation/specifications/gamma.md").exists(),
        "no target created"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn whole_mode_materializes_even_with_delta_sections() {
    let root = unique_temp_root("structures-whole-mode");
    std::fs::create_dir_all(&root).unwrap();
    let content = "\
# gamma

## ADDED Requirements

### Requirement: Gamma
The system SHALL gamma.

#### Scenario: Gammas
- **WHEN** gamma
- **THEN** gamma
";
    let document = RenderedDocument {
        artifact_id: "decisions".to_string(),
        tree_path: "decisions/gamma.md".to_string(),
        target_path: Some("documentation/decisions/gamma.md".to_string()),
        source_note: "proposals/add-demo/decisions/gamma.md".to_string(),
        content: content.to_string(),
    };
    let report = merge_documents(
        &[document],
        &root,
        "add-demo",
        "nbspec",
        None,
        false,
        false,
        &empty_extensions(),
    )
    .unwrap();
    assert_eq!(report.written.len(), 1);
    let body =
        std::fs::read_to_string(root.join("documentation/decisions/gamma.md"))
            .unwrap();
    assert!(body.contains("## ADDED Requirements"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn invalid_late_binding_refuses_change_wide() {
    let root = unique_temp_root("structures-late-binding");
    std::fs::create_dir_all(&root).unwrap();
    // A document whose artifact id has no binding in the default
    // structure: planning cannot resolve it, so the whole change
    // refuses with no writes.
    let orphan = RenderedDocument {
        artifact_id: "phantom-artifact".to_string(),
        tree_path: "phantom-artifact/orphan.md".to_string(),
        target_path: Some("documentation/phantom/orphan.md".to_string()),
        source_note: "proposals/add-demo/phantom-artifact/orphan.md"
            .to_string(),
        content: "# orphan\n".to_string(),
    };
    let result = merge_documents(
        &[orphan],
        &root,
        "add-demo",
        "nbspec",
        None,
        false,
        false,
        &empty_extensions(),
    );
    match result {
        Err(MergeError::Refused { refusals }) => {
            assert_eq!(refusals.len(), 1);
            assert!(matches!(
                refusals[0].reason,
                nbspec::merging::RefusalReason::UnresolvableBinding(_)
            ));
        },
        Err(MergeError::Io { .. }) => {
            panic!("orphan binding must refuse, not IO-fail")
        },
        Ok(_) => panic!("orphan binding must refuse"),
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn binding_target_mismatch_refuses_change_wide() {
    // Single binding site: when the rendered target disagrees with
    // the resolved artifact-location, the plan refuses rather than
    // writing through two inconsistent sources.
    let root = unique_temp_root("structures-target-mismatch");
    std::fs::create_dir_all(&root).unwrap();
    let document = RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: "specifications/alpha.md".to_string(),
        target_path: Some("documentation/elsewhere/alpha.md".to_string()),
        source_note: "proposals/add-demo/specifications/alpha.md".to_string(),
        content: "# alpha\n\n## ADDED Requirements\n".to_string(),
    };
    let result = merge_documents(
        &[document],
        &root,
        "add-demo",
        "nbspec",
        None,
        false,
        false,
        &empty_extensions(),
    );
    match result {
        Err(MergeError::Refused { refusals }) => {
            assert!(matches!(
                refusals[0].reason,
                nbspec::merging::RefusalReason::UnresolvableBinding(_)
            ));
        },
        Err(MergeError::Io { .. }) => {
            panic!("target mismatch must refuse, not IO-fail")
        },
        Ok(_) => panic!("target mismatch must refuse"),
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn differing_side_drivers_refuse_before_any_launch() {
    // Dual-format planning is follow-up scope: when artifact and part
    // select different storage drivers via profiles, planning refuses
    // fail-closed rather than parsing one side with the other's
    // rules.
    let mut structure = default_structure();
    structure
        .storage_profiles
        .push(nbspec::structures::StorageProfileDecl {
            id: "alpha-profile".to_string(),
            driver: "alpha-drv".to_string(),
            arguments: std::collections::HashMap::new(),
        });
    structure
        .storage_profiles
        .push(nbspec::structures::StorageProfileDecl {
            id: "beta-profile".to_string(),
            driver: "beta-drv".to_string(),
            arguments: std::collections::HashMap::new(),
        });
    let artifact = structure
        .artifacts
        .iter_mut()
        .find(|artifact| artifact.class_id == "specifications")
        .unwrap();
    artifact.storage.profile = Some("alpha-profile".to_string());
    let part = structure
        .proposal_parts
        .iter_mut()
        .find(|part| part.class_id == "specifications")
        .unwrap();
    part.storage.profile = Some("beta-profile".to_string());
    let root = unique_temp_root("structures-dual-format");
    std::fs::create_dir_all(&root).unwrap();
    let trust = snapshot_trust(&[], &root);
    let result = nbspec::merging::merge_documents_with_structure(
        &[specification_document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        )],
        &root,
        "add-demo",
        "nbspec",
        None,
        None,
        false,
        false,
        &empty_extensions(),
        &structure,
        &trust,
    );
    match result {
        Err(MergeError::Refused { refusals }) => {
            assert!(
                refusals.iter().any(|refusal| matches!(
                    refusal.reason,
                    nbspec::merging::RefusalReason::UnresolvableBinding(_)
                )),
                "driver conflict refuses fail-closed: {refusals:?}"
            );
        },
        Err(MergeError::Io { .. }) => {
            panic!("driver conflict must refuse, not IO-fail")
        },
        Ok(_) => panic!("differing drivers must refuse"),
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn unpaired_whole_part_renders_archive_only() {
    // Whole parts with no paired artifact render through their own
    // template with no durable target; the merge loop skips them
    // before any planning, so they archive without validation.
    let structure = parse_structure(&unpaired_whole_toml()).unwrap();
    let root = unique_temp_root("structures-unpaired-render");
    let change = root.join("notebook/proposals/add-demo");
    std::fs::create_dir_all(change.join("specifications")).unwrap();
    std::fs::create_dir_all(change.join("summaries")).unwrap();
    std::fs::write(change.join("proposal.md"), "# proposal\n").unwrap();
    std::fs::write(
        change.join("specifications/alpha.md"),
        "# alpha\n\n## ADDED Requirements\n",
    )
    .unwrap();
    std::fs::write(change.join("summaries/note.md"), "# note\n\nCarried.\n")
        .unwrap();
    let documents = nbspec::rendering::render_documents(
        &change,
        "proposals/add-demo",
        &structure,
    )
    .unwrap();
    let carried = documents
        .iter()
        .find(|document| document.tree_path == "summaries/note.md")
        .expect("unpaired whole part renders");
    assert_eq!(carried.target_path, None);
    assert_eq!(carried.artifact_id, "summary");
    std::fs::remove_dir_all(&root).unwrap();
}

fn unpaired_whole_toml() -> String {
    "\
name = \"demo\"
version = 1

[[contracts]]
id = \"doc-contract\"
interpretation = \"doc\"

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"doc-contract\"
required = true

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"specifications\"
contract = \"doc-contract\"
storage.location = \"documentation/specifications/{artifact-id}.md\"
required = true

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"proposal.md\"
mode = \"integral\"
contract = \"doc-contract\"

[[proposal-parts]]
class-id = \"specifications\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"doc-contract\"

[[proposal-parts]]
class-id = \"summary\"
storage.location = \"summaries/{artifact-id}.md\"
mode = \"integral\"
contract = \"doc-contract\"
"
    .to_string()
}
