//! Format-seam coverage: the trait surface and planning through
//! it. Markdown parity is proven by the untouched `delta_merge` /
//! `merging` suites; these tests cover what is new: the format
//! trait and planning with fixture-parsed units. The stdio wire
//! protocol over real subprocesses lives in `format_stdio`.

use nbspec::delta_apply::plan_delta_merge_with;
use nbspec::extension::ExtensionRegistry;
use nbspec::format::{DeltaPlan, Format, MarkdownFormat, TargetUnit};

#[test]
fn markdown_normalization_folds_case_and_whitespace() {
    let format = MarkdownFormat;
    assert_eq!(
        format.normalize_unit_name("  Hello   World "),
        "hello world"
    );
    assert_eq!(format.normalize_unit_name("Alpha"), "alpha");
}

#[test]
fn markdown_reports_nested_units_and_delta_presence() {
    let format = MarkdownFormat;
    assert!(format.supports_nested_units());
    assert!(format.has_delta_content(
        "# a\n\n## MODIFIED Requirements\n\n### Requirement: X\nY.\n"
    ));
    assert!(!format.has_delta_content("# a\n\nPlain prose.\n"));
    assert_eq!(format.format_name(), "markdown");
}

#[test]
fn markdown_document_frame_extracts_title_and_purpose() {
    let format = MarkdownFormat;
    let frame = format.document_frame(
        "# Title\n\n## Purpose\n\nWhy.\n\n## ADDED Requirements\n",
    );
    assert_eq!(frame.title.as_deref(), Some("# Title"));
    assert_eq!(frame.purpose.as_deref(), Some("Why."));
}

#[test]
fn native_registry_carries_no_extensions() {
    let registry = ExtensionRegistry::native();
    assert!(registry.validators.is_empty());
    assert!(registry.parsers.is_empty());
}

/// A format that parses through an out-of-process fixture for
/// units and deltas, delegating Markdown-stable concerns
/// (normalization, coherence, framing, masking) to the native
/// implementation. Proves planning uses fixture-parsed units.
#[cfg(unix)]
struct FixtureFormat {
    units: Vec<TargetUnit>,
    delta: DeltaPlan,
}

#[cfg(unix)]
impl Format for FixtureFormat {
    fn format_name(&self) -> &'static str {
        "fixture"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        MarkdownFormat.normalize_unit_name(name)
    }

    fn parse_target_units(
        &self,
        _content: &str,
    ) -> Result<Vec<TargetUnit>, nbspec::extension::NamedFailure> {
        Ok(self.units.clone())
    }

    fn parse_delta(
        &self,
        _content: &str,
    ) -> Result<DeltaPlan, nbspec::extension::NamedFailure> {
        Ok(self.delta.clone())
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        MarkdownFormat.check_delta_coherence(content)
    }

    fn has_delta_content(&self, content: &str) -> bool {
        MarkdownFormat.has_delta_content(content)
    }

    fn reheader_unit(&self, name: &str, current_header: &str) -> String {
        MarkdownFormat.reheader_unit(name, current_header)
    }

    fn supports_nested_units(&self) -> bool {
        false
    }

    fn document_frame(&self, content: &str) -> nbspec::format::DocumentFrame {
        MarkdownFormat.document_frame(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        MarkdownFormat.structural_mask(lines)
    }
}

#[test]
#[cfg(unix)]
fn planning_uses_fixture_parsed_units_through_the_trait() {
    // Trait/planning behavior with fixture-parsed units: the
    // units and delta are constructed directly (no subprocess),
    // so this test never meets the write-then-exec trigger.
    // Real stdio transport stays covered at the boundary by the
    // round-trip tests above.
    let format = FixtureFormat {
        units: vec![TargetUnit {
            name: "Alpha".to_string(),
            raw: "### Requirement: Alpha\nOld.\n".to_string(),
            scenarios: vec![],
            start_line: 5,
            end_line: 7,
        }],
        delta: DeltaPlan {
            added: vec![nbspec::grammar::Requirement {
                name: "Gamma".to_string(),
                text: None,
                scenarios: vec![],
                raw: "### Requirement: Gamma\nNew.\n".to_string(),
                line: 5,
            }],
            modified: vec![],
            removed: vec![],
            renamed: vec![],
            has_delta_content: true,
        },
    };
    let applied = plan_delta_merge_with(
        &format,
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Gamma\nNew.\n",
        Some("# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOld.\n"),
        "alpha",
        false,
    )
    .expect("fixture-parsed delta plans");
    assert!(
        applied.body.contains("### Requirement: Gamma"),
        "planned from fixture units: {}",
        applied.body
    );
    assert!(
        applied.body.contains("### Requirement: Alpha"),
        "target units preserved: {}",
        applied.body
    );
}

#[test]
#[cfg(unix)]
fn coarse_format_replaces_whole_unit_without_scenario_accounting() {
    // A format reporting no sub-units applies whole-block
    // replacement: dropping scenario text the format never
    // reported is the declared granularity, not a diagnostic.
    let format = FixtureFormat {
        units: vec![TargetUnit {
            name: "Alpha".to_string(),
            raw: "### Requirement: Alpha\nOld text.\n\n#### Scenario: Old\n- **WHEN** x\n- **THEN** y\n"
                .to_string(),
            scenarios: vec![],
            start_line: 5,
            end_line: 10,
        }],
        delta: DeltaPlan {
            added: vec![],
            modified: vec![nbspec::grammar::Requirement {
                name: "Alpha".to_string(),
                text: Some("The system SHALL alpha.".to_string()),
                scenarios: vec![],
                raw: "### Requirement: Alpha\nThe system SHALL alpha.\n"
                    .to_string(),
                line: 5,
            }],
            removed: vec![],
            renamed: vec![],
            has_delta_content: true,
        },
    };
    assert!(!format.supports_nested_units());
    let applied = plan_delta_merge_with(
        &format,
        "# alpha\n\n## MODIFIED Requirements\n\n### Requirement: Alpha\nThe system SHALL alpha.\n",
        Some("# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOld text.\n\n#### Scenario: Old\n- **WHEN** x\n- **THEN** y\n"),
        "alpha",
        false,
    )
    .expect("coarse modify applies");
    assert!(
        applied.diagnostics.is_empty(),
        "no ScenarioDropped for unreported sub-structure: {:?}",
        applied.diagnostics
    );
    assert!(
        !applied.body.contains("#### Scenario: Old"),
        "whole-unit replacement drops the text: {}",
        applied.body
    );
    assert!(applied.body.contains("SHALL alpha."), "new text applied");
}
