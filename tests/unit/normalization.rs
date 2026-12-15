//! Materialization normalization: legacy containers, fenced
//! lookalikes, normalized remerges, and vacuous skips through
//! `delta_apply::plan_delta_merge`.

use nbspec::delta_apply::{
    plan_delta_merge, plan_delta_merge_with, plan_delta_merge_with_plan,
};
use nbspec::format::{
    DocumentFrame, MarkdownFormat, StorageFormat, TargetUnit,
};

fn plan(delta: &str, target: Option<&str>) -> Result<String, String> {
    plan_delta_merge(delta, target, "alpha", false)
        .map(|applied| applied.body)
        .map_err(|failure| failure.message())
}

#[test]
fn legacy_container_target_is_not_addressable() {
    let delta = "\
# alpha

## MODIFIED Requirements

### Requirement: Alpha
The system SHALL alpha harder.

#### Scenario: Alphas
- **WHEN** alpha
- **THEN** alpha harder
";
    let legacy = "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n\n#### Scenario: Alphas\n- **WHEN** alpha\n- **THEN** alpha\n\n### Requirement: Beta\nThe system SHALL beta.\n";
    let error = plan(delta, Some(legacy)).unwrap_err();
    assert!(
        error.contains("not found"),
        "legacy blocks are not addressable merge state: {error}"
    );
}

#[test]
fn new_document_uses_requirements_container() {
    let delta = "\
# gamma

## ADDED Requirements

### Requirement: Gamma
The system SHALL gamma.
";
    let body = plan(delta, None).unwrap();
    assert!(
        body.starts_with("# gamma\n\n## Requirements\n"),
        "new durable body is normalized: {body}"
    );
}

#[test]
fn fenced_container_lookalike_survives_normalization() {
    let target = "# alpha\n\n```md\n## ADDED Requirements\n\n### Requirement: Ghost\nText.\n```\n\n## Requirements\n\n### Requirement: Alpha\nText.\n";
    let delta = "\
# alpha

## MODIFIED Requirements

### Requirement: Alpha
Changed.

#### Scenario: Alphas
- **WHEN** alpha
- **THEN** changed
";
    let body = plan(delta, Some(target)).unwrap();
    assert!(
        body.contains("```md\n## ADDED Requirements\n"),
        "fenced lookalike is prose and preserved: {body}"
    );
    assert!(
        body.contains("```\n\n## Requirements\n\n### Requirement: Alpha"),
        "structural container normalized: {body}"
    );
}

#[test]
fn normalized_target_remerges() {
    let target =
        "# alpha\n\n## Requirements\n\n### Requirement: Alpha\nText.\n";
    let delta = "\
# alpha

## MODIFIED Requirements

### Requirement: Alpha
Changed.

#### Scenario: Alphas
- **WHEN** alpha
- **THEN** changed
";
    let body = plan(delta, Some(target)).unwrap();
    assert!(
        body.contains("Changed."),
        "normalized target applies: {body}"
    );
    assert!(
        !body.contains("## ADDED Requirements"),
        "no legacy heading reintroduced: {body}"
    );
}

#[test]
fn vacuous_removed_only_plan_reports_skipped() {
    let delta = "\
# alpha

## REMOVED Requirements

### Requirement: Alpha
";
    let applied = plan_delta_merge(delta, None, "alpha", false).unwrap();
    assert!(applied.skipped, "vacuous absent-target plan skips");
}

/// A non-native storage format delegating every operation to
/// Markdown parsing: normalization must key on the format name, so
/// external-bound materialization keeps its prior output shape.
struct ExternalStub;

impl StorageFormat for ExternalStub {
    fn format_name(&self) -> &'static str {
        "external-stub"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        MarkdownFormat.normalize_unit_name(name)
    }

    fn parse_target_units(
        &self,
        content: &str,
    ) -> Result<Vec<TargetUnit>, nbspec::extension::NamedFailure> {
        // Simulate an external parser reading its own legacy
        // container convention by translating to the spelling the
        // native delegate now reads.
        let translated =
            content.replace("## ADDED Requirements", "## Requirements");
        MarkdownFormat.parse_target_units(&translated)
    }

    fn parse_delta(
        &self,
        content: &str,
    ) -> Result<nbspec::format::DeltaPlan, nbspec::extension::NamedFailure>
    {
        MarkdownFormat.parse_delta(content)
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        MarkdownFormat.check_delta_coherence(content)
    }

    fn reheader_unit(&self, name: &str, current_header: &str) -> String {
        MarkdownFormat.reheader_unit(name, current_header)
    }

    fn supports_nested_units(&self) -> bool {
        MarkdownFormat.supports_nested_units()
    }

    fn document_frame(&self, content: &str) -> DocumentFrame {
        MarkdownFormat.document_frame(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        MarkdownFormat.structural_mask(lines)
    }
}

#[test]
fn external_fresh_creation_keeps_legacy_heading() {
    let delta = "\
# gamma

## ADDED Requirements

### Requirement: Gamma
The system SHALL gamma.
";
    let applied =
        plan_delta_merge_with(&ExternalStub, delta, None, "gamma", false)
            .unwrap();
    assert!(
        applied
            .body
            .starts_with("# gamma\n\n## ADDED Requirements\n"),
        "external-bound fresh output is unchanged: {}",
        applied.body
    );
}

#[test]
fn external_recomposition_keeps_legacy_heading() {
    let delta = "\
# alpha

## MODIFIED Requirements

### Requirement: Alpha
Changed.

#### Scenario: Alphas
- **WHEN** alpha
- **THEN** changed
";
    let legacy_target = "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n\n#### Scenario: Alphas\n- **WHEN** alpha\n- **THEN** alpha\n\n### Requirement: Beta\nThe system SHALL beta.\n";
    let applied = plan_delta_merge_with(
        &ExternalStub,
        delta,
        Some(legacy_target),
        "alpha",
        false,
    )
    .unwrap();
    assert!(
        applied.body.contains("## ADDED Requirements\n"),
        "external-bound recomposition is unchanged: {}",
        applied.body
    );
    assert!(
        !applied.body.contains("\n## Requirements\n"),
        "no native heading imposed: {}",
        applied.body
    );
}

#[test]
fn mixed_external_part_native_target_creates_reopenable_body() {
    // Container selection follows the target storage: an external
    // proposal-side parser against a native target writes
    // `## Requirements`, and the successor reopens that same body.
    let delta = "\
# gamma

## ADDED Requirements

### Requirement: Gamma
The system SHALL gamma.
";
    let plan = ExternalStub.parse_delta(delta).unwrap();
    let applied = plan_delta_merge_with_plan(
        &ExternalStub,
        delta,
        &plan,
        &MarkdownFormat,
        None,
        "gamma",
        false,
    )
    .unwrap();
    assert!(
        applied.body.starts_with("# gamma\n\n## Requirements\n"),
        "native target selects the normalized container: {}",
        applied.body
    );
    let successor = "\
# gamma

## MODIFIED Requirements

### Requirement: Gamma
Changed.

#### Scenario: Gammas
- **WHEN** gamma
- **THEN** changed
";
    let plan2 = ExternalStub.parse_delta(successor).unwrap();
    let applied2 = plan_delta_merge_with_plan(
        &ExternalStub,
        successor,
        &plan2,
        &MarkdownFormat,
        Some(&applied.body),
        "gamma",
        false,
    )
    .unwrap();
    assert!(
        applied2.body.contains("Changed."),
        "mixed-bound fresh body reopens and applies: {}",
        applied2.body
    );
    assert!(
        applied2.body.contains("## Requirements\n"),
        "normalized container retained on reopen: {}",
        applied2.body
    );
}

#[test]
fn mixed_native_part_external_target_keeps_legacy_heading() {
    // The mirror image: native proposal side against an external
    // target keeps the external convention on fresh creation.
    let delta = "\
# gamma

## ADDED Requirements

### Requirement: Gamma
The system SHALL gamma.
";
    let plan = MarkdownFormat.parse_delta(delta).unwrap();
    let applied = plan_delta_merge_with_plan(
        &MarkdownFormat,
        delta,
        &plan,
        &ExternalStub,
        None,
        "gamma",
        false,
    )
    .unwrap();
    assert!(
        applied
            .body
            .starts_with("# gamma\n\n## ADDED Requirements\n"),
        "external target retains its convention: {}",
        applied.body
    );
}
