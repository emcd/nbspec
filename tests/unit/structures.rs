use nbspec::structure_binding::{
    check_address_against_contract, resolve_pairing, snapshot_trust,
    substitute_placeholders,
};
use nbspec::structure_layout::{
    artifact_pair, authoring_order, layout_for, namespace_folders,
    namespace_notes,
};
use nbspec::structures::{
    PartMode, StructureError, default_structure, parse_registry,
    parse_structure, resolve_structure,
};

fn unique_temp_root(label: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(".auxiliary/temporary/tests").join(format!(
        "{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn minimal_structure_toml() -> String {
    "\
name = \"demo\"
version = 1

[[contracts]]
id = \"demo-contract\"
interpretation = \"demo\"

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
storage.location = \"documentation/specifications/{artifact-id}.md\"
contract = \"demo-contract\"

[[proposal-parts]]
class-id = \"specifications\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"demo-contract\"
"
    .to_string()
}

#[test]
fn default_structure_carries_default_artifact_set_forward() {
    use nbspec::structure_layout::ArtifactLayout;
    let structure = default_structure();
    assert_eq!(structure.name, "nbspec-default");
    let ids: Vec<&str> = structure
        .artifacts
        .iter()
        .map(|artifact| artifact.class_id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["summary", "specifications", "designs", "decisions"]
    );
    let specifications = structure
        .artifacts
        .iter()
        .find(|artifact| artifact.class_id == "specifications")
        .unwrap();
    assert_eq!(
        specifications.storage.location.as_deref(),
        Some("documentation/specifications/{artifact-id}.md")
    );
    assert!(specifications.required);
    // Pairing, layout, and namespace derive from the bindings.
    let (_, part) = artifact_pair(&structure, "specifications").unwrap();
    assert_eq!(part.class_id, "specifications");
    assert_eq!(
        layout_for(&structure, "summary"),
        Some(ArtifactLayout::Note("summary".to_string()))
    );
    assert_eq!(
        layout_for(&structure, "specifications"),
        Some(ArtifactLayout::Folder("specifications".to_string()))
    );
    assert_eq!(
        namespace_notes(&structure, "demo").unwrap(),
        vec!["summary"]
    );
    assert_eq!(
        namespace_folders(&structure, "demo").unwrap(),
        vec!["specifications", "designs", "decisions"]
    );
    let order: Vec<&str> = authoring_order(&structure)
        .iter()
        .map(|artifact| artifact.class_id.as_str())
        .collect();
    assert_eq!(
        order,
        vec!["summary", "specifications", "designs", "decisions"]
    );
}

#[test]
fn default_structure_marks_specifications_differential_mode() {
    let structure = default_structure();
    let part = structure
        .proposal_parts
        .iter()
        .find(|part| part.class_id == "specifications")
        .unwrap();
    assert_eq!(part.mode, PartMode::Differential);
    let design = structure
        .proposal_parts
        .iter()
        .find(|part| part.class_id == "designs")
        .unwrap();
    assert_eq!(design.mode, PartMode::Differential);
    // New specifications and designs are differential ADDED deltas
    // against absent targets; there is no whole-document route for
    // either. Plain notes in specifications/ or designs/ are
    // authoring errors, not whole-writes.
}

#[test]
fn minimal_structure_parses() {
    let structure = parse_structure(&minimal_structure_toml()).unwrap();
    assert_eq!(structure.name, "demo");
    assert_eq!(structure.artifacts.len(), 1);
    assert_eq!(structure.proposal_parts.len(), 1);
    assert_eq!(structure.contracts.len(), 1);
}

#[test]
fn non_kebab_case_ids_refuse() {
    let content = minimal_structure_toml()
        .replace("id = \"demo-contract\"", "id = \"Demo_Contract\"");
    assert!(matches!(
        parse_structure(&content),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn unknown_contract_reference_refuses() {
    let content = minimal_structure_toml()
        .replace("contract = \"demo-contract\"", "contract = \"phantom\"");
    assert!(matches!(
        parse_structure(&content),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn duplicate_artifact_ids_refuse() {
    let mut content = minimal_structure_toml();
    content.push_str(
        "\n[[artifacts]]\nclass-id = \"specifications\"\ncontract = \"demo-contract\"\n",
    );
    assert!(matches!(
        parse_structure(&content),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn placeholders_substitute_and_unresolved_refuse() {
    let resolved = substitute_placeholders(
        "documentation/specifications/{artifact-id}.md",
        "add-demo",
        "change-authoring",
    )
    .unwrap();
    assert_eq!(resolved, "documentation/specifications/change-authoring.md");
    let error = substitute_placeholders(
        "documentation/{unknown}.md",
        "add-demo",
        "change-authoring",
    )
    .unwrap_err();
    assert!(matches!(error, StructureError::Invalid(_)));
}

#[test]
fn escaping_resolved_location_refuses() {
    let error =
        substitute_placeholders("../{artifact-id}.md", "add-demo", "x")
            .unwrap_err();
    assert!(matches!(error, StructureError::Invalid(_)));
}

#[test]
fn shared_contract_pairs_mismatched_pairing_refuses() {
    let structure = parse_structure(&minimal_structure_toml()).unwrap();
    let (part, artifact, _contract) =
        resolve_pairing(&structure, "specifications").unwrap();
    assert_eq!(part.contract, artifact.contract);
    let mut mismatched = structure.clone();
    mismatched.artifacts[0].contract = "other-contract".to_string();
    mismatched.contracts.push(nbspec::structures::ContractDecl {
        id: "other-contract".to_string(),
        interpretation: "other".to_string(),
        validator: None,
        arguments: nbspec::structures::ContractArguments::default(),
        severity: "advisory".to_string(),
    });
    assert!(matches!(
        resolve_pairing(&mismatched, "specifications"),
        Err(StructureError::MismatchedPairing(_))
    ));
}

#[test]
fn unknown_binding_refuses_as_unresolvable() {
    let structure = parse_structure(&minimal_structure_toml()).unwrap();
    assert!(matches!(
        resolve_pairing(&structure, "phantom"),
        Err(StructureError::UnresolvableBinding(_))
    ));
}

#[test]
fn contract_allowlist_restricts_addresses() {
    let mut structure = parse_structure(&minimal_structure_toml()).unwrap();
    structure.contracts[0].arguments.accept = vec!["requirement".to_string()];
    let contract = &structure.contracts[0];
    assert!(check_address_against_contract(contract, "requirement").is_ok());
    assert!(matches!(
        check_address_against_contract(contract, "scenario"),
        Err(StructureError::DanglingAddress(_))
    ));
}

#[test]
fn empty_allowlist_accepts_any_structural_unit() {
    let structure = parse_structure(&minimal_structure_toml()).unwrap();
    let contract = &structure.contracts[0];
    assert!(check_address_against_contract(contract, "anything-here").is_ok());
}

#[test]
fn trust_snapshot_grants_only_through_user_global_allowlist() {
    use std::path::PathBuf;
    let root = PathBuf::from("/tmp/nbspec-trust-probe");
    let granted = snapshot_trust(std::slice::from_ref(&root), &root);
    assert!(granted.granted);
    let denied = snapshot_trust(&[], &root);
    assert!(!denied.granted);
}

#[test]
fn unknown_persisted_structure_name_refuses_by_name() {
    use nbspec::configuration::{Configuration, SettingsDocument};
    use std::path::PathBuf;
    let configuration = Configuration {
        schema: None,
        project_directory: PathBuf::from(
            ".auxiliary/temporary/tests/structures-missing",
        ),
        scratch_directory: None,
        archives: true,
        archive_directory: PathBuf::from("documentation/archives"),
        trusted_projects: Vec::new(),
        global_directory: None,
    };
    let _ = SettingsDocument::default();
    let error = resolve_structure(Some("phantom-structure"), &configuration)
        .unwrap_err();
    assert!(matches!(error, StructureError::NotFound(_)));
    assert!(error.to_string().contains("phantom-structure"));
}

#[test]
fn registries_list_availability_and_reject_duplicates() {
    let content = "\
[[entries]]
name = \"demo-vet\"
command = [\"demo-vet\", \"--stdio\"]
";
    let entries = parse_registry(content).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "demo-vet");
    let duplicated = "\
[[entries]]
name = \"demo-vet\"
command = [\"demo-vet\"]

[[entries]]
name = \"demo-vet\"
command = [\"demo-vet\"]
";
    assert!(matches!(
        parse_registry(duplicated),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn named_structure_resolves_through_normal_configuration() {
    // One file per structure keyed by filename: a named
    // `structures/<name>.toml` under the configured project directory
    // resolves through the normal configuration path.
    let root = unique_temp_root("structures-named");
    let project_dir = root.join(".auxiliary/configuration/nbspec");
    std::fs::create_dir_all(project_dir.join("structures")).unwrap();
    std::fs::write(
        project_dir.join("structures/custom.toml"),
        "name = \"custom\"\nversion = 1\n",
    )
    .unwrap();
    let configuration = nbspec::configuration::Configuration {
        schema: Some("custom".to_string()),
        project_directory: project_dir,
        scratch_directory: None,
        archives: true,
        archive_directory: std::path::PathBuf::from("documentation/archives"),
        trusted_projects: Vec::new(),
        global_directory: None,
    };
    let structure = resolve_structure(Some("custom"), &configuration).unwrap();
    assert_eq!(structure.name, "custom");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn structure_filename_mismatch_refuses() {
    let root = unique_temp_root("structures-mismatch");
    let project_dir = root.join(".auxiliary/configuration/nbspec");
    std::fs::create_dir_all(project_dir.join("structures")).unwrap();
    std::fs::write(
        project_dir.join("structures/custom.toml"),
        "name = \"other\"\nversion = 1\n",
    )
    .unwrap();
    let configuration = nbspec::configuration::Configuration {
        schema: None,
        project_directory: project_dir,
        scratch_directory: None,
        archives: true,
        archive_directory: std::path::PathBuf::from("documentation/archives"),
        trusted_projects: Vec::new(),
        global_directory: None,
    };
    let error = resolve_structure(Some("custom"), &configuration).unwrap_err();
    assert!(matches!(error, StructureError::Invalid(_)));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn artifact_source_defaults_to_own_id_and_validates() {
    // The pairing is declared data: an explicit source names the
    // part, an absent one defaults to the artifact's own id, and an
    // unknown source refuses at load.
    let structure = parse_structure(&minimal_structure_toml()).unwrap();
    let (_, artifact, _) =
        resolve_pairing(&structure, "specifications").unwrap();
    assert!(artifact.source.is_none());
    let renamed = minimal_structure_toml().replace(
        "[[artifacts]]\nclass-id = \"specifications\"",
        "[[artifacts]]\nclass-id = \"specs\"\nsource = \"specifications\"",
    );
    let renamed = parse_structure(&renamed).unwrap();
    let (part, _, _) = resolve_pairing(&renamed, "specs").unwrap();
    assert_eq!(part.class_id, "specifications");
    let bad = "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"demo-contract\"\ninterpretation = \"demo\"\n\n[[artifacts]]\nclass-id = \"specifications\"\nsource = \"phantom-part\"\ncontract = \"demo-contract\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"demo-contract\"\n";
    assert!(matches!(
        parse_structure(bad),
        Err(StructureError::Invalid(_))
    ));
}

fn profiled_structure_toml() -> String {
    "\
name = \"profiled\"
version = 1

[[contracts]]
id = \"doc-contract\"
interpretation = \"doc\"

[[storage-profiles]]
id = \"headings-two\"
driver = \"headings\"

[storage-profiles.arguments]
unit-anchor = \"heading\"
heading-level = \"2\"

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"specifications\"
contract = \"doc-contract\"

[artifacts.storage]
profile = \"headings-two\"
location = \"documentation/specifications/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"specifications\"
mode = \"differential\"
contract = \"doc-contract\"

[proposal-parts.storage]
profile = \"headings-two\"
location = \"specifications/{artifact-id}.md\"
"
    .to_string()
}

#[test]
fn storage_profiles_validate_names_and_references() {
    let structure = parse_structure(&profiled_structure_toml()).unwrap();
    assert_eq!(structure.storage_profiles.len(), 1);
    let profile = &structure.storage_profiles[0];
    assert_eq!(profile.driver, "headings");
    assert_eq!(
        profile.arguments.get("heading-level").map(String::as_str),
        Some("2")
    );
    // Duplicate profile ids refuse.
    let mut duplicated = profiled_structure_toml();
    duplicated.push_str(
        "\n[[storage-profiles]]\nid = \"headings-two\"\ndriver = \"other\"\n",
    );
    assert!(matches!(
        parse_structure(&duplicated),
        Err(StructureError::Invalid(_))
    ));
    // Non-kebab profile ids and drivers refuse.
    for bad in [
        "id = \"Headings\"\ndriver = \"headings\"",
        "id = \"ok\"\ndriver = \"Headings\"",
    ] {
        assert!(
            matches!(
                parse_structure(&profiled_structure_toml().replace(
                    "id = \"headings-two\"\ndriver = \"headings\"",
                    bad
                )),
                Err(StructureError::Invalid(_))
            ),
            "must refuse: {bad}"
        );
    }
    // Unknown profile references refuse on both sides.
    let mut unknown = profiled_structure_toml();
    unknown =
        unknown.replace("profile = \"headings-two\"", "profile = \"phantom\"");
    assert!(matches!(
        parse_structure(&unknown),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn resolve_side_storage_merges_profile_and_explicit_args() {
    use nbspec::structure_binding::{
        resolve_artifact_storage, resolve_part_storage,
    };
    let structure = parse_structure(&profiled_structure_toml()).unwrap();
    let (artifact, part) =
        nbspec::structure_layout::artifact_pair(&structure, "specifications")
            .unwrap();
    // Each side resolves independently: the profile supplies the
    // driver and defaults on both sides here.
    let (driver, args) =
        resolve_artifact_storage(&structure, artifact).unwrap();
    assert_eq!(driver.as_deref(), Some("headings"));
    assert_eq!(args.get("unit-anchor").map(String::as_str), Some("heading"));
    assert_eq!(args.get("heading-level").map(String::as_str), Some("2"));
    let (part_driver, part_args) =
        resolve_part_storage(&structure, part).unwrap();
    assert_eq!(part_driver.as_deref(), Some("headings"));
    assert_eq!(
        part_args.get("heading-level").map(String::as_str),
        Some("2")
    );
    // Declarations name a profile only: an unknown profile refuses.
    let mut unknown = structure.clone();
    let artifact = unknown
        .artifacts
        .iter_mut()
        .find(|artifact| artifact.class_id == "specifications")
        .unwrap();
    artifact.storage.profile = Some("phantom-profile".to_string());
    let (artifact, _) =
        nbspec::structure_layout::artifact_pair(&unknown, "specifications")
            .unwrap();
    assert!(matches!(
        resolve_artifact_storage(&unknown, artifact),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn resolve_invocation_sorts_arguments_after_base_command() {
    use std::collections::HashMap;
    let base = vec!["vet".to_string(), "--stdio".to_string()];
    assert_eq!(
        nbspec::extension::resolve_invocation(&base, &HashMap::new()),
        base
    );
    let args: HashMap<String, String> = [
        ("unit-anchor".to_string(), "heading".to_string()),
        ("heading-level".to_string(), "2".to_string()),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        nbspec::extension::resolve_invocation(&base, &args),
        vec![
            "vet".to_string(),
            "--stdio".to_string(),
            "--heading-level=2".to_string(),
            "--unit-anchor=heading".to_string(),
        ]
    );
}

#[test]
fn unpaired_delta_part_refuses_at_load() {
    let bad = "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specifications/{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"doc-contract\"\n\n[[proposal-parts]]\nclass-id = \"orphan-delta\"\nstorage.location = \"orphans/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"doc-contract\"\n";
    assert!(matches!(
        parse_structure(&bad.replace("\\n", "\n")),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn unpaired_whole_part_is_allowed() {
    let ok = "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specifications/{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"doc-contract\"\n\n[[proposal-parts]]\nclass-id = \"abstract\"\nstorage.location = \"abstract.md\"\nmode = \"integral\"\ncontract = \"doc-contract\"\n";
    let structure = parse_structure(&ok.replace("\\n", "\n")).unwrap();
    assert!(
        nbspec::structure_layout::namespace_notes(&structure, "demo")
            .unwrap()
            .contains(&"abstract".to_string())
    );
}

#[test]
fn structure_selector_with_path_characters_refuses() {
    use nbspec::configuration::Configuration;
    let configuration = Configuration {
        schema: None,
        project_directory: std::path::PathBuf::from(
            ".auxiliary/temporary/tests/structures-selector",
        ),
        scratch_directory: None,
        archives: true,
        archive_directory: std::path::PathBuf::from("documentation/archives"),
        trusted_projects: Vec::new(),
        global_directory: None,
    };
    for bad in ["../evil", "a/b", ".", "", "Has-Caps"] {
        assert!(
            matches!(
                resolve_structure(Some(bad), &configuration),
                Err(StructureError::Invalid(_))
            ),
            "selector must refuse before any read: {bad:?}"
        );
    }
}

#[test]
fn at_most_one_artifact_may_source_a_part() {
    let mut doubled = profiled_structure_toml();
    doubled.push_str(
        "\n[[artifacts]]\nclass-id = \"specifications-duplicate\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/other/{artifact-id}.md\"\n",
    );
    let error = parse_structure(&doubled).unwrap_err();
    assert!(
        error.to_string().contains("sourced by"),
        "duplicate source must be the refusal cause: {error}"
    );
}

#[test]
fn paired_delta_without_location_refuses_at_load() {
    let locationless = "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"doc-contract\"\n";
    assert!(matches!(
        parse_structure(&locationless.replace("\\n", "\n")),
        Err(StructureError::Invalid(_))
    ));
}

#[test]
fn unsupported_template_tokens_refuse_at_load() {
    for template in [
        "specifications/{artifact}.md",
        "specifications/{artifact-id",
        "specifications/{artifact-id}/{artifact-id}.md",
        "{artifact-id}.md",
        "a/{artifact-id}/x.md",
        // Literal prefixes before the placeholder would make
        // scaffold (folder), render (directory walk), and target
        // resolution (prefix strip) disagree: refuse at load so the
        // three share one directory-plus-suffix rule.
        "specifications/spec-{artifact-id}.md",
    ] {
        let content = "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specifications/{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"".to_string()
            + template
            + "\"\nmode = \"differential\"\ncontract = \"doc-contract\"\n";
        assert!(
            matches!(
                parse_structure(&content),
                Err(StructureError::Invalid(_))
            ),
            "template must refuse: {template:?}"
        );
    }
}

#[test]
fn notebook_segment_resolution_confines_paths() {
    use nbspec::structure_binding::resolve_notebook_segment;
    assert_eq!(
        resolve_notebook_segment("specifications", "add-demo").unwrap(),
        "specifications"
    );
    assert_eq!(
        resolve_notebook_segment("a/{proposal-id}/b", "add-demo").unwrap(),
        "a/add-demo/b"
    );
    assert!(resolve_notebook_segment("../escape", "add-demo").is_err());
    assert!(resolve_notebook_segment("/absolute", "add-demo").is_err());
    assert!(resolve_notebook_segment("", "add-demo").unwrap().is_empty());
}

#[test]
fn malformed_selector_refuses_before_any_read() {
    // resolve_structure validates the selector before joining or
    // reading any file: traversal and nonsense names refuse here.
    let root = unique_temp_root("structures-selector-file");
    std::fs::create_dir_all(&root).unwrap();
    let configuration = nbspec::configuration::Configuration {
        schema: None,
        project_directory: root.join(".auxiliary/configuration/nbspec"),
        scratch_directory: None,
        archives: true,
        archive_directory: std::path::PathBuf::from("documentation/archives"),
        trusted_projects: Vec::new(),
        global_directory: None,
    };
    for bad in ["../evil", "a/b", "", "Has-Caps", "has space"] {
        assert!(matches!(
            resolve_structure(Some(bad), &configuration),
            Err(StructureError::Invalid(_))
        ));
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn namespace_paths_bind_proposal_id() {
    use nbspec::structure_layout::{namespace_folders, namespace_notes};
    let structure = parse_structure(
        "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specifications/{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"changes/{proposal-id}/specs/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"doc-contract\"\n",
    )
    .unwrap();
    assert_eq!(
        namespace_folders(&structure, "add-demo").unwrap(),
        vec!["changes/add-demo/specs".to_string()]
    );
    assert_eq!(
        namespace_notes(&structure, "add-demo").unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn durable_prefix_allowed_but_notebook_prefix_refuses() {
    // Durable writes substitute without walking, so a filename
    // prefix is harmless there; notebook enumeration needs one
    // shared directory-plus-suffix rule, so the same prefix refuses
    // on the proposal side.
    let durable_ok = "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specifications/spec-{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"doc-contract\"\n";
    assert!(
        parse_structure(durable_ok).is_ok(),
        "durable filename prefixes substitute without enumeration"
    );
    let notebook_bad = durable_ok.replace(
        "storage.location = \"specifications/{artifact-id}.md\"",
        "storage.location = \"specifications/spec-{artifact-id}.md\"",
    );
    assert!(
        matches!(
            parse_structure(&notebook_bad),
            Err(StructureError::Invalid(_))
        ),
        "notebook filename prefixes must refuse at load"
    );
}

#[test]
fn namespaced_template_resolves_target_through_shared_rule() {
    use nbspec::structure_binding::resolve_artifact_target;
    let structure = parse_structure(
        "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specs/{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"changes/{proposal-id}/specs/{artifact-id}.md\"\nmode = \"integral\"\ncontract = \"doc-contract\"\n",
    )
    .unwrap();
    // Scaffold, render, and target resolution agree: the tree path
    // carries the namespaced directory plus the plain stem, and the
    // durable target substitutes that stem.
    let target = resolve_artifact_target(
        &structure,
        "specifications",
        "add-demo",
        "changes/add-demo/specs/alpha.md",
    )
    .unwrap();
    assert_eq!(target, "documentation/specs/alpha.md");
}

#[test]
fn numeric_profile_arguments_coerce_to_strings() {
    // The ideas sketch writes `heading-level = 2` numeric; string
    // maps accept it as its text form.
    let structure = parse_structure(
        "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[storage-profiles]]\nid = \"headings-two\"\ndriver = \"headings\"\n\n[storage-profiles.arguments]\nunit-anchor = \"heading\"\nheading-level = 2\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specifications/{artifact-id}.md\"\nstorage.profile = \"headings-two\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nmode = \"differential\"\ncontract = \"doc-contract\"\nstorage.location = \"specifications/{artifact-id}.md\"\nstorage.profile = \"headings-two\"\n",
    )
    .unwrap();
    let profile = &structure.storage_profiles[0];
    assert_eq!(
        profile.arguments.get("heading-level").map(String::as_str),
        Some("2")
    );
}

#[test]
fn non_kebab_template_refuses_at_load() {
    let bad = minimal_structure_toml().replace(
        "class-id = \"specifications\"\nstorage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"\ncontract = \"demo-contract\"",
        "class-id = \"specifications\"\nmode = \"differential\"\ncontract = \"demo-contract\"\ntemplate = \"Bad_Template\"\nstorage.location = \"specifications/{artifact-id}.md\"",
    );
    assert!(
        matches!(parse_structure(&bad), Err(StructureError::Invalid(_))),
        "non-kebab template must refuse"
    );
}

#[test]
fn unsupported_storage_medium_refuses_at_load() {
    let bad = minimal_structure_toml().replace(
        "storage.location = \"specifications/{artifact-id}.md\"\nmode = \"differential\"",
        "storage.location = \"specifications/{artifact-id}.md\"\nstorage.medium = \"carrier-pigeon\"\nmode = \"differential\"",
    );
    assert!(
        matches!(parse_structure(&bad), Err(StructureError::Invalid(_))),
        "unknown medium must refuse"
    );
}

#[test]
fn paired_artifact_without_instruction_refuses_at_load() {
    let content = minimal_structure_toml()
        .replace("instruction = \"Write demo guidance.\"\n", "");
    let error = parse_structure(&content).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("specifications"), "{message}");
    assert!(message.contains("instruction"), "{message}");
}

#[test]
fn paired_artifact_with_blank_instruction_refuses_at_load() {
    let content =
        minimal_structure_toml().replace("Write demo guidance.", "   ");
    assert!(matches!(
        parse_structure(&content),
        Err(StructureError::Invalid(_))
    ));
}
