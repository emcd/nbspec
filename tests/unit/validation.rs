use nbspec::rendering::RenderedDocument;
use nbspec::structures::default_structure;
use nbspec::validation::{
    Diagnostic, DiagnosticCode, ValidationFailure, validate_change,
    validate_target_document,
};

const CHANGE_FOLDER: &str = "proposals/add-demo";

const VALID_SPECIFICATION: &str = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users before granting access.

#### Scenario: Valid login
- **WHEN** a user submits correct credentials
- **THEN** a session begins
";

fn proposal_document() -> RenderedDocument {
    RenderedDocument {
        artifact_id: "summary".to_string(),
        tree_path: "summary.md".to_string(),
        target_path: None,
        source_note: format!("{CHANGE_FOLDER}/summary.md"),
        content: "# proposal\n\n## Why\n\nReasons.\n\n## What Changes\n\nA change.\n"
            .to_string(),
    }
}

fn specification_document(name: &str, content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: format!("specifications/{name}.md"),
        target_path: Some(format!("documentation/specifications/{name}.md")),
        source_note: format!("{CHANGE_FOLDER}/specifications/{name}.md"),
        content: content.to_string(),
    }
}

fn design_document(content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "designs".to_string(),
        tree_path: "designs/notes.md".to_string(),
        target_path: Some("documentation/designs/notes.md".to_string()),
        source_note: format!("{CHANGE_FOLDER}/designs/notes.md"),
        content: content.to_string(),
    }
}

const COMPLETE_DECISION: &str = "\
# Use json payloads

## Status

Accepted.

## Context

Payloads cross process boundaries.

## Decision

All extension payloads are JSON.

## Alternatives Considered

TOON was rejected for tooling support.

## Consequences

Reviewers gain a single wire shape.
";

fn decision_document(content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "decisions".to_string(),
        tree_path: "decisions/json-payloads.md".to_string(),
        target_path: Some(
            "documentation/decisions/json-payloads.md".to_string(),
        ),
        source_note: format!("{CHANGE_FOLDER}/decisions/json-payloads.md"),
        content: content.to_string(),
    }
}

fn validate(documents: &[RenderedDocument]) -> Vec<Diagnostic> {
    validate_change(documents, &default_structure(), CHANGE_FOLDER)
}

#[test]
fn well_formed_change_yields_no_diagnostics() {
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    assert_eq!(validate(&documents), Vec::new());
}

#[test]
fn missing_required_artifacts_are_reported_in_schema_order() {
    let diagnostics = validate(&[]);
    let summary: Vec<(&str, &str)> = diagnostics
        .iter()
        .map(|diagnostic| {
            (diagnostic.artifact_id.as_str(), diagnostic.note.as_str())
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("summary", "proposals/add-demo/summary.md"),
            ("specifications", "proposals/add-demo/specifications/"),
        ]
    );
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic.line.is_none())
    );
}

#[test]
fn scaffolded_placeholder_proposal_counts_as_unauthored() {
    let mut proposal = proposal_document();
    proposal.content =
        "# proposal\n\n<!-- Draft the proposal here. -->\n".to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].artifact_id, "summary");
    assert_eq!(
        diagnostics[0].message,
        "required artifact has no authored content"
    );
    assert!(
        diagnostics.iter().all(|diagnostic| {
            diagnostic.code == DiagnosticCode::InvalidContentInterpretation
                && diagnostic.detail == "required-artifact-empty"
        }),
        "required-artifact producer pins umbrella+detail: {diagnostics:?}"
    );
}

#[test]
fn requirement_without_scenario_is_reported_with_line() {
    let content = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users.
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].note,
        "proposals/add-demo/specifications/user-auth.md"
    );
    assert_eq!(diagnostics[0].line, Some(5));
    assert!(diagnostics[0].message.contains("no #### Scenario: block"));
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
    assert_eq!(diagnostics[0].detail, "missing-scenario");
}

#[test]
fn requirement_without_normative_text_is_reported() {
    let content = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication

#### Scenario: Valid login
- **WHEN** a user submits correct credentials
- **THEN** a session begins
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].line, Some(5));
    assert!(diagnostics[0].message.contains("no normative text"));
    assert_eq!(diagnostics[0].detail, "missing-normative-text");
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
}

#[test]
fn duplicate_requirement_names_are_reported_at_the_duplicate() {
    let content = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users.

#### Scenario: Valid login
- **WHEN** correct credentials
- **THEN** session begins

### Requirement: User authentication
The system SHALL authenticate users again.

#### Scenario: Repeat login
- **WHEN** correct credentials
- **THEN** session begins
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].line, Some(12));
    assert!(
        diagnostics[0]
            .message
            .contains("duplicate requirement name")
    );
    assert_eq!(diagnostics[0].detail, "duplicate-requirement");
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
}

#[test]
fn empty_delta_sections_are_reported() {
    let content = "\
# user-auth

## ADDED Requirements

## MODIFIED Requirements

## REMOVED Requirements

## RENAMED Requirements
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let messages: Vec<String> = validate(&documents)
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();
    assert_eq!(
        messages,
        vec![
            "ADDED Requirements section declares no requirements",
            "MODIFIED Requirements section declares no requirements",
            "REMOVED Requirements section names no requirements",
            "RENAMED Requirements section contains no FROM:/TO: pairs",
        ]
    );
    let diagnostics = validate(&documents);
    assert!(
        diagnostics.iter().all(|diagnostic| {
            diagnostic.code == DiagnosticCode::InvalidContentInterpretation
                && diagnostic.detail == "empty-section"
        }),
        "all four empty-section variants carry umbrella+detail: {diagnostics:?}"
    );
}

#[test]
fn specification_without_delta_sections_is_reported() {
    let content = "\
# user-auth

Some prose that forgot the delta structure entirely.
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].message.contains("no delta sections"));
    assert_eq!(diagnostics[0].detail, "no-delta-sections");
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
}

#[test]
fn scenario_without_content_is_reported() {
    let content = "\
# user-auth

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users.

#### Scenario: Valid login
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].line, Some(8));
    assert!(diagnostics[0].message.contains("no WHEN/THEN content"));
    assert_eq!(diagnostics[0].detail, "empty-scenario");
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
}

#[test]
fn section_delta_designs_validate_clean() {
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", VALID_SPECIFICATION),
        design_document(
            "# notes\n\n## ADDED Sections\n\n#### Context\n\nProse.\n\n#### Decisions\n\nChosen.\n",
        ),
    ];
    assert_eq!(validate(&documents), Vec::new());
}

#[test]
fn removed_and_renamed_sections_validate_without_scenarios() {
    let content = "\
# user-auth

## REMOVED Requirements

### Requirement: Legacy login

## RENAMED Requirements

- FROM: `### Requirement: Sign in`
- TO: `### Requirement: User authentication`
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    assert_eq!(validate(&documents), Vec::new());
}

#[test]
fn conformance_delta_fixtures_pass_native_validation() {
    let entries =
        std::fs::read_dir("tests/fixtures/conformance/deltas").unwrap();
    let mut checked = 0;
    for entry in entries {
        let path = entry.unwrap().path();
        let content = std::fs::read_to_string(&path).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let documents =
            vec![proposal_document(), specification_document(&name, &content)];
        assert_eq!(validate(&documents), Vec::new(), "fixture {name}");
        checked += 1;
    }
    assert!(checked >= 3);
}

#[test]
fn diagnostic_display_includes_note_line_and_artifact() {
    let with_line = Diagnostic {
        note: "proposals/add-demo/specifications/user-auth.md".to_string(),
        artifact_id: "specifications".to_string(),
        line: Some(5),
        message: "requirement User authentication has no #### Scenario: block"
            .to_string(),
        code: DiagnosticCode::InvalidContentInterpretation,
        detail: "missing-scenario".to_string(),
    };
    assert_eq!(
        with_line.to_string(),
        "proposals/add-demo/specifications/user-auth.md:5: [specifications] \
         requirement User authentication has no #### Scenario: block"
    );
    let without_line = Diagnostic {
        note: "proposals/add-demo/summary.md".to_string(),
        artifact_id: "summary".to_string(),
        line: None,
        message: "required artifact has no authored content".to_string(),
        code: DiagnosticCode::InvalidContentInterpretation,
        detail: "required-artifact-empty".to_string(),
    };
    assert_eq!(
        without_line.to_string(),
        "proposals/add-demo/summary.md: [summary] required artifact has no authored content"
    );
}

#[test]
fn failure_display_lists_one_diagnostic_per_line() {
    let failure = ValidationFailure {
        proposal_id: "add-demo".to_string(),
        diagnostics: validate(&[]),
    };
    let rendered = failure.to_string();
    let lines: Vec<&str> = rendered.lines().collect();
    assert_eq!(lines[0], "proposal add-demo is invalid: 2 violations");
    assert_eq!(lines.len(), 3);
    assert!(lines[1].starts_with("proposals/add-demo/summary.md: "));
}

#[test]
fn proposal_missing_why_section_is_reported() {
    let mut proposal = proposal_document();
    proposal.content =
        "# proposal\n\n## What Changes\n\nSome change.\n".to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].artifact_id, "summary");
    assert!(
        diagnostics[0]
            .message
            .contains("missing required ## Why section")
    );
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
    assert_eq!(diagnostics[0].detail, "missing-required-section");
}

#[test]
fn complete_decision_record_passes_proposal_validation() {
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", VALID_SPECIFICATION),
        decision_document(COMPLETE_DECISION),
    ];
    assert_eq!(validate(&documents), Vec::new());
}

#[test]
fn decision_missing_alternatives_section_is_reported() {
    let mut decision = decision_document(COMPLETE_DECISION);
    decision.content = decision.content.replace(
        "## Alternatives Considered\n\nTOON was rejected for tooling support.\n\n",
        "",
    );
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", VALID_SPECIFICATION),
        decision,
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].artifact_id, "decisions");
    assert!(
        diagnostics[0]
            .message
            .contains("missing required ## Alternatives Considered section")
    );
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
    assert_eq!(diagnostics[0].detail, "missing-required-section");
}

#[test]
fn decision_with_empty_consequences_section_is_reported() {
    let mut decision = decision_document(COMPLETE_DECISION);
    decision.content = decision.content.replace(
        "## Consequences\n\nReviewers gain a single wire shape.\n",
        "## Consequences\n",
    );
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", VALID_SPECIFICATION),
        decision,
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].artifact_id, "decisions");
    assert!(
        diagnostics[0]
            .message
            .contains("required ## Consequences section is empty")
    );
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
    assert_eq!(diagnostics[0].detail, "empty-required-section");
}

#[test]
fn default_decision_contract_and_instruction_enable_authoring() {
    let structure = default_structure();
    let contract = structure
        .contracts
        .iter()
        .find(|contract| contract.id == "decision-contract")
        .expect("default structure declares decision-contract");
    assert_eq!(
        contract.arguments.require,
        vec![
            "Status",
            "Context",
            "Decision",
            "Alternatives Considered",
            "Consequences",
        ]
    );
    let artifact = structure
        .artifacts
        .iter()
        .find(|artifact| artifact.class_id == "decisions")
        .expect("default structure declares decisions artifact");
    let instruction = artifact.instruction.as_deref().unwrap_or_default();
    assert!(instruction.contains("decisions/<name>.md"));
    assert!(instruction.contains("H1"));
    for heading in [
        "## Status",
        "## Context",
        "## Decision",
        "## Alternatives Considered",
        "## Consequences",
    ] {
        assert!(
            instruction.contains(heading),
            "instruction names required heading {heading}"
        );
    }
    assert!(!instruction.to_lowercase().contains("do not author"));
    assert!(!instruction.contains("Reserved namespace"));
    assert!(
        !artifact
            .description
            .as_deref()
            .unwrap_or_default()
            .contains("reserved")
    );
}

#[test]
fn authored_document_without_h1_is_reported() {
    let content = "\
Some prose with no H1 heading.

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users.

#### Scenario: Valid login
- **WHEN** correct credentials
- **THEN** session begins
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].artifact_id, "specifications");
    assert!(diagnostics[0].message.contains("no H1 heading"));
    assert_eq!(diagnostics[0].code, DiagnosticCode::InvalidStorageFormat);
    assert_eq!(diagnostics[0].detail, "missing-h1-heading");
}

#[test]
fn required_sections_matched_case_insensitively() {
    let mut proposal = proposal_document();
    proposal.content = "# proposal\n\n## why\n\nLowercase heading.\n\n## What Changes\n\nA change.\n"
        .to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    assert_eq!(validate(&documents), Vec::new());
}

#[test]
fn h1_inside_fenced_code_block_does_not_satisfy_h1_check() {
    let content = "\
```
# Fake Heading
```
Some prose.

## ADDED Requirements

### Requirement: User authentication
The system SHALL authenticate users.

#### Scenario: Valid login
- **WHEN** correct credentials
- **THEN** session begins
";
    let documents = vec![
        proposal_document(),
        specification_document("user-auth", content),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].message.contains("no H1 heading"));
}

#[test]
fn section_inside_fenced_code_block_does_not_satisfy_required_section() {
    let mut proposal = proposal_document();
    proposal.content = "\
# proposal

```
## Why
```

Reasons outside any section.

## What Changes

A change.
"
    .to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert!(
        diagnostics[0]
            .message
            .contains("missing required ## Why section")
    );
}

#[test]
fn required_section_after_another_h2_still_validates() {
    let mut proposal = proposal_document();
    proposal.content = "\
# proposal

## Context

Background.

## Why

Reasons.

## What Changes

A change.
"
    .to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    assert_eq!(validate(&documents), Vec::new());
}

#[test]
fn empty_required_section_is_reported() {
    let mut proposal = proposal_document();
    proposal.content =
        "# proposal\n\n## Why\n\n## What Changes\n\nA change.\n".to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].artifact_id, "summary");
    assert!(
        diagnostics[0]
            .message
            .contains("required ## Why section is empty")
    );
    assert_eq!(diagnostics[0].detail, "empty-required-section");
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
}

#[test]
fn required_section_with_only_subheading_is_empty() {
    let mut proposal = proposal_document();
    proposal.content =
        "# proposal\n\n## Why\n\n### Detail\n\n## What Changes\n\nA change.\n"
            .to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert!(
        diagnostics[0]
            .message
            .contains("required ## Why section is empty")
    );
}

#[test]
fn required_section_at_end_of_document_is_empty() {
    let mut proposal = proposal_document();
    proposal.content =
        "# proposal\n\n## What Changes\n\nA change.\n\n## Why\n".to_string();
    let documents = vec![
        proposal,
        specification_document("user-auth", VALID_SPECIFICATION),
    ];
    let diagnostics = validate(&documents);
    assert_eq!(diagnostics.len(), 1);
    assert!(
        diagnostics[0]
            .message
            .contains("required ## Why section is empty")
    );
}

#[test]
fn multiple_required_sections_all_must_be_present() {
    use nbspec::structure_binding::parse_structure;

    let structure = parse_structure(
        r#"
name = "multi-section"
version = 1

[[contracts]]
id = "proposal-contract"
interpretation = "proposal"
arguments.require = ["Why", "Impact"]

[[artifacts]]
class-id = "proposal"
instruction = "Write demo guidance."
source = "proposal"
contract = "proposal-contract"
required = true

[[proposal-parts]]
class-id = "proposal"
storage.location = "proposal.md"
mode = "integral"
contract = "proposal-contract"
"#,
    )
    .unwrap();

    let only_why = RenderedDocument {
        artifact_id: "proposal".to_string(),
        tree_path: "proposal.md".to_string(),
        target_path: None,
        source_note: format!("{CHANGE_FOLDER}/proposal.md"),
        content: "# proposal\n\n## Why\n\nReasons.\n".to_string(),
    };
    let diagnostics = validate_change(
        std::slice::from_ref(&only_why),
        &structure,
        CHANGE_FOLDER,
    );
    assert_eq!(diagnostics.len(), 1);
    assert!(
        diagnostics[0]
            .message
            .contains("missing required ## Impact section"),
        "{}",
        diagnostics[0].message
    );

    let both = RenderedDocument {
        content: "# proposal\n\n## Why\n\nReasons.\n\n## Impact\n\nWide.\n"
            .to_string(),
        ..only_why.clone()
    };
    assert_eq!(
        validate_change(
            std::slice::from_ref(&both),
            &structure,
            CHANGE_FOLDER
        ),
        Vec::new()
    );
}

#[test]
fn target_document_empty_file_is_empty_document() {
    let diagnostics =
        validate_target_document("", "specifications", "docs/spec.md");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].detail, "empty-document");
    assert_eq!(diagnostics[0].line, None);
    assert_eq!(
        diagnostics[0].code,
        DiagnosticCode::InvalidContentInterpretation
    );
}

#[test]
fn target_document_heading_only_container_is_empty_section() {
    let diagnostics = validate_target_document(
        "# spec\n\n## Requirements\n",
        "specifications",
        "docs/spec.md",
    );
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].detail, "empty-section");
    assert_eq!(diagnostics[0].line, None);
}

#[test]
fn target_document_authored_without_container_is_missing_container() {
    let diagnostics = validate_target_document(
        "# spec\n\nSome authored prose without the container.\n",
        "specifications",
        "docs/spec.md",
    );
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].detail, "missing-requirements-container");
}

#[test]
fn target_document_repeated_containers_validate_and_anchor_lines() {
    let valid = "\
# spec

## Requirements

### Requirement: One
The system SHALL one.

#### Scenario: S1
- **WHEN** a
- **THEN** b

## Requirements

### Requirement: Two
The system SHALL two.

#### Scenario: S2
- **WHEN** c
- **THEN** d
";
    assert!(
        validate_target_document(valid, "specifications", "docs/spec.md")
            .is_empty()
    );

    let broken = "\
# spec

## Requirements

### Requirement: One
The system SHALL one.

#### Scenario: S1
- **WHEN** a
- **THEN** b

## Requirements

### Requirement: Two
The system SHALL two.
";
    let diagnostics =
        validate_target_document(broken, "specifications", "docs/spec.md");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].detail, "missing-scenario");
    assert_eq!(diagnostics[0].line, Some(14));
}
