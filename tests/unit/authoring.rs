//! Authoring verbs: target-form body encoding, fence rules,
//! and rationale validation (pure text helpers).

use nbspec::operations::authoring::validate_unit_name;
use nbspec::operations::authoring_text::{
    GrammarKind, encode_requirement_body, encode_section_body,
    fences_balanced, validate_rationale,
};

#[test]
fn requirement_body_encodes_verbatim() {
    let body = "\
### Requirement: Widget retries

The system SHALL retry failed operations up to three times.

#### Scenario: Transient failure recovers
- **WHEN** the first attempt fails
- **THEN** the operation succeeds on retry
";
    let encoded =
        encode_requirement_body(body, "Widget retries").expect("encodes");
    assert_eq!(encoded[0], "### Requirement: Widget retries");
    assert!(encoded.iter().any(|line| line.contains("SHALL retry")));
}

#[test]
fn requirement_body_with_second_unit_refuses() {
    let body = "\
### Requirement: Widget retries

The system SHALL retry.

#### Scenario: One
- **WHEN** a
- **THEN** b

### Requirement: Widget timeouts

The system SHALL time out.

#### Scenario: Two
- **WHEN** c
- **THEN** d
";
    let error = encode_requirement_body(body, "Widget retries")
        .expect_err("two units refuse");
    assert!(error.contains("exactly one"), "{error}");
}

#[test]
fn requirement_body_without_scenario_refuses() {
    let body = "### Requirement: Widget retries\n\nThe system SHALL retry.\n";
    let error = encode_requirement_body(body, "Widget retries")
        .expect_err("scenario required");
    assert!(error.contains("scenario"), "{error}");
}

#[test]
fn section_body_shifts_nested_headings_and_spares_fences() {
    let body = "\
## Config loading

Sources are resolved in order.

### Precedence

```text
### not a heading
```

#### Details

Deep text.
";
    let encoded =
        encode_section_body(body, "Config loading").expect("encodes");
    assert_eq!(encoded[0], "#### Config loading");
    assert!(encoded.contains(&"##### Precedence".to_string()));
    assert!(encoded.contains(&"###### Details".to_string()));
    assert!(encoded.contains(&"### not a heading".to_string()));
    assert!(!encoded.contains(&"### Precedence".to_string()));
}

#[test]
fn section_body_with_wrong_header_refuses() {
    let error = encode_section_body("## Other\n\ntext\n", "Config loading")
        .expect_err("header mismatch");
    assert!(error.contains("not the addressed unit"), "{error}");
}

#[test]
fn delta_form_section_text_refuses_as_body() {
    // display differences prints #### units; that is not
    // target-form input.
    let error = encode_section_body("#### Context\n\nbody\n", "Context")
        .expect_err("delta form refuses");
    assert!(error.contains("exactly"), "{error}");
}

#[test]
fn unclosed_fence_refuses() {
    assert!(!fences_balanced(&["```", "code"]));
    assert!(fences_balanced(&["```", "code", "```"]));
    let error = encode_section_body("## Context\n\n```\ncode\n", "Context")
        .expect_err("unclosed fence refuses");
    assert!(error.contains("unclosed"), "{error}");
}

#[test]
fn rationale_with_smuggled_header_refuses() {
    let error = validate_rationale(
        "Because reasons.\n\n### Requirement: Other\n",
        GrammarKind::Requirement,
    )
    .expect_err("smuggled header refuses");
    assert!(error.contains("further delta entry"), "{error}");
    let error = validate_rationale(
        "- `### Requirement: Other`",
        GrammarKind::Requirement,
    )
    .expect_err("bullet spelling refuses");
    assert!(error.contains("further delta entry"), "{error}");
}

#[test]
fn rationale_fenced_lookalike_passes() {
    let ok = validate_rationale(
        "Example:\n\n```\n### Requirement: Other\n```\n",
        GrammarKind::Requirement,
    )
    .expect("fenced lookalike is prose");
    assert!(ok.iter().any(|line| line.contains("Requirement: Other")));
}

#[test]
fn section_rationale_with_heading_refuses() {
    let error = validate_rationale(
        "Notes.\n\n#### Other section\n",
        GrammarKind::Section,
    )
    .expect_err("heading in rationale refuses");
    assert!(error.contains("further delta entry"), "{error}");
}

#[test]
fn requirement_encoding_preserves_trailing_spaces_on_content_lines() {
    let body = "### Requirement: Spaced\n\
The system SHALL space.\n\
\n\
#### Scenario: S\n\
- **WHEN** x\n\
- **THEN** y   \n";
    let encoded = encode_requirement_body(body, "Spaced").expect("encodes");
    assert_eq!(encoded.last().map(String::as_str), Some("- **THEN** y   "));
}

#[test]
fn unit_name_validation_rejects_blank_and_multiline() {
    assert!(validate_unit_name("  ", "--unit").is_err());
    assert!(validate_unit_name("a\nb", "--unit").is_err());
    assert!(validate_unit_name("a\rb", "--to").is_err());
    assert_eq!(
        validate_unit_name("  Widget retries  ", "--unit").expect("trims"),
        "Widget retries"
    );
}

#[test]
fn commit_error_mapping_distinguishes_typed_refusals() {
    use nbspec::operations::authoring_support::map_commit_error;
    let dirty = map_commit_error(nb_api::NbError::DirtyBaseline {
        guidance: "commit first".to_string(),
    })
    .to_string();
    assert!(dirty.contains("dirty"), "{dirty}");
    assert!(dirty.contains("nothing was written"), "{dirty}");

    let revision = map_commit_error(nb_api::NbError::PlanValidation {
        kind: "revision_mismatch".to_string(),
        message: "expected aaa, observed bbb".to_string(),
        plan_index: None,
    })
    .to_string();
    assert!(revision.contains("revision changed"), "{revision}");
    assert!(revision.contains("nothing was written"), "{revision}");

    let fingerprint = map_commit_error(nb_api::NbError::FingerprintMismatch {
        target: nb_api::NoteTarget::path("proposals/x/summary.md"),
        guidance: "stale".to_string(),
    })
    .to_string();
    assert!(
        fingerprint.contains("changed since it was read"),
        "{fingerprint}"
    );

    let indeterminate =
        map_commit_error(nb_api::NbError::IndeterminateCommit {
            pre_revision: "aaa".to_string(),
            post_revision_observed: None,
            guidance: "unknown".to_string(),
        })
        .to_string();
    assert!(indeterminate.contains("indeterminate"), "{indeterminate}");
}
