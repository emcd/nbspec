use std::fs;
use std::path::PathBuf;

use nbspec::merging::{
    ExtensionRegistry, MergeError, RefusalReason, Succession, TargetStatus,
    merge_documents, target_status,
};
use nbspec::provenance;
use nbspec::rendering::RenderedDocument;

const TEMP_TEST_ROOT: &str = ".auxiliary/temporary/tests";

fn unique_temp_root(label: &str) -> PathBuf {
    let unique = format!(
        "{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    PathBuf::from(TEMP_TEST_ROOT).join(unique)
}

fn document(name: &str, content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: format!("specifications/{name}.md"),
        target_path: Some(format!("documentation/specifications/{name}.md")),
        source_note: format!("proposals/add-demo/specifications/{name}.md"),
        content: content.to_string(),
    }
}

fn render_only_document(content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "summary".to_string(),
        tree_path: "summary.md".to_string(),
        target_path: None,
        source_note: "proposals/add-demo/summary.md".to_string(),
        content: content.to_string(),
    }
}

const ADDED_SPEC: &str = "\
# alpha

## ADDED Requirements

### Requirement: Alpha
The system SHALL alpha.

#### Scenario: Alphas
- **WHEN** alpha
- **THEN** alpha
";

#[test]
fn provenance_round_trips_through_stamp_and_split() {
    let stamped = provenance::stamp(
        ADDED_SPEC,
        "add-demo",
        "home",
        "proposals/add-demo/x.md",
    );
    let (header, body) = provenance::split_document(&stamped);
    let header = header.unwrap();
    assert_eq!(header.proposal_id, "add-demo");
    assert_eq!(header.notebook, "home");
    assert_eq!(header.note, "proposals/add-demo/x.md");
    assert_eq!(body, ADDED_SPEC);
    assert!(provenance::body_matches(&header, body));
}

#[test]
fn split_document_passes_unmanaged_content_through() {
    let (header, body) = provenance::split_document("# plain\n\ncontent\n");
    assert!(header.is_none());
    assert_eq!(body, "# plain\n\ncontent\n");
}

#[test]
fn merge_writes_new_documents_with_provenance() {
    let root = unique_temp_root("merging-new");
    fs::create_dir_all(&root).unwrap();
    let documents = vec![
        render_only_document("# proposal\n"),
        document("alpha", ADDED_SPEC),
    ];
    let report = merge_documents(
        &documents,
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert_eq!(
        report.written,
        vec!["documentation/specifications/alpha.md".to_string()]
    );
    let written =
        fs::read_to_string(root.join("documentation/specifications/alpha.md"))
            .unwrap();
    let (header, body) = provenance::split_document(&written);
    assert_eq!(header.unwrap().proposal_id, "add-demo");
    assert_eq!(
        body,
        ADDED_SPEC.replace("## ADDED Requirements", "## Requirements")
    );
    assert!(!root.join("proposal.md").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn remerge_of_identical_content_is_unchanged() {
    let root = unique_temp_root("merging-idempotent");
    fs::create_dir_all(&root).unwrap();
    let documents = vec![document("alpha", ADDED_SPEC)];
    merge_documents(
        &documents,
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    let first =
        fs::read_to_string(root.join("documentation/specifications/alpha.md"))
            .unwrap();
    let report = merge_documents(
        &documents,
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert!(report.written.is_empty());
    assert_eq!(
        report.unchanged,
        vec!["documentation/specifications/alpha.md".to_string()]
    );
    let second =
        fs::read_to_string(root.join("documentation/specifications/alpha.md"))
            .unwrap();
    assert_eq!(first, second);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn hand_edited_target_refuses_and_writes_nothing() {
    let root = unique_temp_root("merging-drift");
    fs::create_dir_all(&root).unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    merge_documents(
        std::slice::from_ref(&alpha),
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    let target = root.join("documentation/specifications/alpha.md");
    let edited = fs::read_to_string(&target)
        .unwrap()
        .replace("alpha", "omega");
    fs::write(&target, &edited).unwrap();

    let beta = document("beta", ADDED_SPEC);
    let updated_alpha =
        document("alpha", "# alpha\n\n## ADDED Requirements\n\nrevised\n");
    let error = merge_documents(
        &[updated_alpha, beta],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected refusal");
    };
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].reason, RefusalReason::Drifted);
    assert_eq!(fs::read_to_string(&target).unwrap(), edited);
    assert!(!root.join("documentation/specifications/beta.md").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn force_overwrites_drift_with_fresh_provenance() {
    let root = unique_temp_root("merging-force");
    fs::create_dir_all(&root).unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    merge_documents(
        std::slice::from_ref(&alpha),
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    let target = root.join("documentation/specifications/alpha.md");
    let drifted = fs::read_to_string(&target)
        .unwrap()
        .replace("SHALL alpha.", "SHALL omega.");
    fs::write(&target, drifted).unwrap();

    let report = merge_documents(
        std::slice::from_ref(&alpha),
        &root,
        "add-demo",
        "home",
        None,
        true,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert_eq!(report.written.len(), 1);
    let restored = fs::read_to_string(&target).unwrap();
    let (header, body) = provenance::split_document(&restored);
    assert_eq!(
        body,
        ADDED_SPEC.replace("## ADDED Requirements", "## Requirements")
    );
    assert!(provenance::body_matches(&header.unwrap(), body));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn unmanaged_target_refuses_without_force() {
    let root = unique_temp_root("merging-unmanaged");
    let target_dir = root.join("documentation/specifications");
    fs::create_dir_all(&target_dir).unwrap();
    fs::write(target_dir.join("alpha.md"), "# hand-authored document\n")
        .unwrap();
    let error = merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected refusal");
    };
    assert_eq!(refusals[0].reason, RefusalReason::Unmanaged);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn directory_at_target_refuses_and_writes_nothing() {
    let root = unique_temp_root("merging-non-file");
    fs::create_dir_all(root.join("documentation/specifications/beta.md"))
        .unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    let beta = document("beta", ADDED_SPEC);
    let error = merge_documents(
        &[alpha, beta],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected refusal");
    };
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].reason, RefusalReason::NonFileTarget);
    assert!(!root.join("documentation/specifications/alpha.md").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn directory_at_target_refuses_even_with_force() {
    let root = unique_temp_root("merging-non-file-force");
    fs::create_dir_all(root.join("documentation/specifications/alpha.md"))
        .unwrap();
    let error = merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-demo",
        "home",
        None,
        true,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected refusal");
    };
    assert_eq!(refusals[0].reason, RefusalReason::NonFileTarget);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn directory_at_target_reports_non_file_status() {
    let root = unique_temp_root("merging-non-file-status");
    fs::create_dir_all(root.join("documentation/specifications/alpha.md"))
        .unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    assert_eq!(
        target_status(&alpha, &root, "add-demo").unwrap(),
        TargetStatus::NonFile
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn clean_succession_proceeds_without_force() {
    let root = unique_temp_root("merging-succession");
    fs::create_dir_all(&root).unwrap();
    merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-first",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    // The successor's content differs from the inherited body; what
    // must be intact is the PREVIOUS owner's materialization.
    let successor = document(
        "alpha",
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n\n#### Scenario: Alphas\n- **WHEN** alpha\n- **THEN** alpha\n\n### Requirement: Gamma\nThe system SHALL gamma.\n",
    );
    let report = merge_documents(
        std::slice::from_ref(&successor),
        &root,
        "add-second",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert_eq!(report.written, vec![successor.target_path.clone().unwrap()]);
    assert_eq!(
        report.successions,
        vec![Succession {
            target: successor.target_path.clone().unwrap(),
            previous_owner: "add-first".to_string(),
        }],
        "succession must be recorded so merge output can announce it"
    );
    // Ownership transferred: the successor now owns the target.
    assert_eq!(
        target_status(&successor, &root, "add-second").unwrap(),
        TargetStatus::Current
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn foreign_drifted_takeover_refuses_without_force() {
    let root = unique_temp_root("merging-foreign-drift");
    fs::create_dir_all(&root).unwrap();
    merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-first",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    let target = root.join("documentation/specifications/alpha.md");
    let edited = fs::read_to_string(&target).unwrap() + "\nhand edit\n";
    fs::write(&target, edited).unwrap();
    let error = merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-second",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    let message = error.to_string();
    let MergeError::Refused { refusals } = error else {
        panic!("expected refusal");
    };
    assert_eq!(
        refusals[0].reason,
        RefusalReason::ForeignDrifted("add-first".to_string())
    );
    assert!(
        message.contains("drifted from its recorded provenance"),
        "{message}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn foreign_drifted_takeover_yields_to_force() {
    let root = unique_temp_root("merging-foreign-drift-force");
    fs::create_dir_all(&root).unwrap();
    merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-first",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    let target = root.join("documentation/specifications/alpha.md");
    let edited = fs::read_to_string(&target).unwrap() + "\nhand edit\n";
    fs::write(&target, edited).unwrap();
    let report = merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-second",
        "home",
        None,
        true,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert_eq!(report.written.len(), 1);
    assert!(
        report.successions.is_empty(),
        "a forced drifted takeover is not a clean succession"
    );
    assert_eq!(
        report.drift_overrides,
        vec![Succession {
            target: "documentation/specifications/alpha.md".to_string(),
            previous_owner: "add-first".to_string(),
        }],
        "the forced override must be recorded so merge output can state it"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn succession_does_not_bypass_review_gate() {
    let root = unique_temp_root("merging-succession-gate");
    fs::create_dir_all(&root).unwrap();
    merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-first",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    let error = merge_documents(
        &[document("alpha", ADDED_SPEC)],
        &root,
        "add-second",
        "home",
        Some("no verdict recorded for gate merge"),
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    let MergeError::Refused { refusals } = error else {
        panic!("expected refusal");
    };
    assert!(
        matches!(refusals[0].reason, RefusalReason::ReviewGate(_)),
        "clean-succession recognition must never satisfy the review gate"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn incoherent_delta_refuses_even_with_force() {
    let root = unique_temp_root("merging-incoherent");
    fs::create_dir_all(&root).unwrap();
    let delta = "\
# alpha

## ADDED Requirements

### Requirement: Alpha
The system SHALL alpha.

## REMOVED Requirements

### Requirement: Alpha
";
    let error = merge_documents(
        &[document("alpha", delta)],
        &root,
        "add-demo",
        "home",
        None,
        true,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    let message = error.to_string();
    let MergeError::Refused { refusals } = error else {
        panic!("expected refusal");
    };
    assert!(
        matches!(refusals[0].reason, RefusalReason::IncoherentDelta(_)),
        "remove-and-define must refuse as incoherent: {message}"
    );
    assert!(message.contains("--force does not override"));
    assert!(!root.join("documentation/specifications/alpha.md").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn target_status_reflects_lifecycle() {
    let root = unique_temp_root("merging-status");
    fs::create_dir_all(&root).unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    assert_eq!(
        target_status(&alpha, &root, "add-demo").unwrap(),
        TargetStatus::NotMerged
    );
    merge_documents(
        std::slice::from_ref(&alpha),
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert_eq!(
        target_status(&alpha, &root, "add-demo").unwrap(),
        TargetStatus::Current
    );
    let revised = document(
        "alpha",
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Gamma\nThe system SHALL gamma.\n",
    );
    assert_eq!(
        target_status(&revised, &root, "add-demo").unwrap(),
        TargetStatus::UpdatePending
    );
    let target = root.join("documentation/specifications/alpha.md");
    let edited = fs::read_to_string(&target).unwrap() + "\nhand edit\n";
    fs::write(&target, edited).unwrap();
    assert_eq!(
        target_status(&alpha, &root, "add-demo").unwrap(),
        TargetStatus::Drifted
    );
    // A drifted target viewed by a foreign change is ForeignDrifted:
    // the drift belongs to the target, whoever is asking.
    assert_eq!(
        target_status(&alpha, &root, "add-other").unwrap(),
        TargetStatus::ForeignDrifted("add-demo".to_string())
    );
    // Restore the intact body: the foreign view becomes clean
    // succession.
    let restored = fs::read_to_string(&target)
        .unwrap()
        .replace("\nhand edit\n", "");
    fs::write(&target, restored).unwrap();
    assert_eq!(
        target_status(&alpha, &root, "add-other").unwrap(),
        TargetStatus::OwnedByOtherChange("add-demo".to_string())
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn render_only_documents_report_not_merged() {
    let root = unique_temp_root("merging-render-only");
    fs::create_dir_all(&root).unwrap();
    let proposal = render_only_document("# proposal\n");
    assert_eq!(
        target_status(&proposal, &root, "add-demo").unwrap(),
        TargetStatus::NotMerged
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn review_gate_state_refuses_without_force() {
    let root = unique_temp_root("merging-review-gate");
    fs::create_dir_all(&root).unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    let error = merge_documents(
        std::slice::from_ref(&alpha),
        &root,
        "add-demo",
        "home",
        Some("no verdict recorded for the merge gate"),
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap_err();
    match error {
        MergeError::Refused { refusals } => {
            assert_eq!(refusals.len(), 1);
            assert_eq!(refusals[0].target, "add-demo");
            assert!(matches!(
                &refusals[0].reason,
                RefusalReason::ReviewGate(state) if state.contains("no verdict")
            ));
        },
        other => panic!("expected Refused, got {other}"),
    }
    assert!(
        !root.join("documentation/specifications/alpha.md").exists(),
        "a refused merge writes nothing"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn review_gate_force_override_is_recorded() {
    let root = unique_temp_root("merging-review-gate-force");
    fs::create_dir_all(&root).unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    let report = merge_documents(
        std::slice::from_ref(&alpha),
        &root,
        "add-demo",
        "home",
        Some("latest verdict is revise by owner"),
        true,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert_eq!(
        report.review_gate_overridden.as_deref(),
        Some("latest verdict is revise by owner"),
        "force must record the override for loud reporting"
    );
    assert_eq!(report.written.len(), 1);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn satisfied_review_gate_leaves_no_override_marker() {
    let root = unique_temp_root("merging-review-gate-satisfied");
    fs::create_dir_all(&root).unwrap();
    let alpha = document("alpha", ADDED_SPEC);
    let report = merge_documents(
        std::slice::from_ref(&alpha),
        &root,
        "add-demo",
        "home",
        None,
        true,
        false,
        &ExtensionRegistry::native(),
    )
    .unwrap();
    assert_eq!(report.review_gate_overridden, None);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn preview_declines_extension_bindings_without_launching() {
    // Status previews never spawn extensions: a document whose
    // binding selects a non-native driver reports explicitly that
    // merge planning decides, instead of sniffing content or
    // launching a parser.
    use nbspec::merge_targets::target_status_with_structure;
    let root = unique_temp_root("merging-preview-extension");
    fs::create_dir_all(&root).unwrap();
    let mut structure = nbspec::structures::default_structure();
    structure
        .storage_profiles
        .push(nbspec::structures::StorageProfileDecl {
            id: "fixture-profile".to_string(),
            driver: "fixture".to_string(),
            arguments: std::collections::HashMap::new(),
        });
    let artifact = structure
        .artifacts
        .iter_mut()
        .find(|artifact| artifact.class_id == "specifications")
        .unwrap();
    artifact.storage.profile = Some("fixture-profile".to_string());
    let document = document("alpha", "# alpha\n\n## ADDED Requirements\n");
    let status =
        target_status_with_structure(&document, &root, "add-demo", &structure)
            .unwrap();
    assert!(
        matches!(status, TargetStatus::Unmergeable(_)),
        "extension preview defers to merge: {status:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn preview_reports_plain_native_differential_as_unmergeable() {
    // Shared native declaration gate: preview agrees with merge —
    // a native differential without declarations previews as
    // Unmergeable with the same reason, without launching anything.
    use nbspec::merge_targets::target_status_with_structure;
    let root = unique_temp_root("merging-preview-plain");
    fs::create_dir_all(&root).unwrap();
    let structure = nbspec::structures::default_structure();
    let document =
        document("alpha", "# alpha\n\nJust prose, no operations.\n");
    let status =
        target_status_with_structure(&document, &root, "add-demo", &structure)
            .unwrap();
    match status {
        TargetStatus::Unmergeable(message) => {
            assert!(
                message.contains("declares no operations"),
                "preview shares the native diagnostic: {message}"
            );
        },
        other => panic!(
            "plain native differential must preview unmergeable, got {other:?}"
        ),
    }
    fs::remove_dir_all(&root).unwrap();
}
