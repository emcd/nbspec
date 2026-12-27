//! Unit tests for the survey pure helpers: age humanization,
//! progress percent and bars, and gate-status mapping. Ordering
//! tiers and inventory sorting operate on internal rows and are
//! pinned end-to-end by the survey integration tests.

use jiff::Timestamp;
use nbspec::operations::survey::{
    gate_status_of, humanize_age, progress_bar, task_percent,
};
use nbspec::reviews::{GateEvaluation, Verdict, VerdictRecord, VerdictValue};

#[test]
fn age_humanizes_by_largest_whole_unit() {
    assert_eq!(humanize_age(-5), "just now");
    assert_eq!(humanize_age(0), "just now");
    assert_eq!(humanize_age(59), "just now");
    assert_eq!(humanize_age(60), "1m");
    assert_eq!(humanize_age(3_599), "59m");
    assert_eq!(humanize_age(3_600), "1h");
    assert_eq!(humanize_age(86_399), "23h");
    assert_eq!(humanize_age(86_400), "1d");
    assert_eq!(humanize_age(2 * 86_400 + 3_600), "2d");
}

#[test]
fn task_percent_floors_and_handles_zero_total() {
    assert_eq!(task_percent(0, 0), 0);
    assert_eq!(task_percent(2, 3), 66);
    assert_eq!(task_percent(1, 2), 50);
    assert_eq!(task_percent(3, 3), 100);
}

#[test]
fn progress_bar_fills_by_integer_proportion_and_caps() {
    assert_eq!(progress_bar(0, 0), "░".repeat(20));
    assert_eq!(progress_bar(1, 2), "█".repeat(10) + &"░".repeat(10));
    assert_eq!(progress_bar(1, 3), "█".repeat(6) + &"░".repeat(14));
    assert_eq!(progress_bar(3, 3), "█".repeat(20));
    assert_eq!(progress_bar(30, 3), "█".repeat(20));
    assert_eq!(progress_bar(1, 4).chars().count(), 20);
}

fn verdict(reviewer: &str, value: VerdictValue) -> Verdict {
    Verdict {
        record: VerdictRecord {
            reviewer: reviewer.to_string(),
            gate: "merge".to_string(),
            verdict: value,
            aggregate_hash: "abc".to_string(),
            timestamp: "2026-01-01T00:00:00Z".parse::<Timestamp>().unwrap(),
            comment: None,
        },
        note: "20260101000000-x-000000-0.md".to_string(),
    }
}

#[test]
fn gate_status_maps_evaluations_and_names_reviewers() {
    let approver = verdict("Ada", VerdictValue::Approve);
    assert_eq!(
        gate_status_of(&GateEvaluation::Satisfied(&approver)),
        ("current", Some("Ada".to_string()))
    );
    assert_eq!(
        gate_status_of(&GateEvaluation::StaleApproval(&approver)),
        ("stale", Some("Ada".to_string()))
    );
    let reviser = verdict("Bo", VerdictValue::Revise);
    assert_eq!(
        gate_status_of(&GateEvaluation::ReviseOutstanding(&reviser)),
        ("revise-outstanding", Some("Bo".to_string()))
    );
    assert_eq!(gate_status_of(&GateEvaluation::NoVerdict), ("absent", None));
}

#[test]
fn interpretation_registry_declares_shipped_units_only() {
    use nbspec::interpretations::primary_unit_descriptor;
    let descriptor = primary_unit_descriptor("openspec-specification")
        .expect("openspec-specification declares primary units");
    assert_eq!(descriptor.unit_name, "requirement");
    let sections = primary_unit_descriptor("openspec-design")
        .expect("openspec-design declares primary units");
    assert_eq!(sections.unit_name, "section");
    assert_eq!(primary_unit_descriptor("delta-specification"), None);
    assert_eq!(primary_unit_descriptor("design-note"), None);
    assert_eq!(primary_unit_descriptor("decision-record"), None);
    assert_eq!(primary_unit_descriptor("summary"), None);
    assert_eq!(primary_unit_descriptor("bogus"), None);
}

#[test]
fn markdown_format_counts_primary_units_census_style() {
    use nbspec::format::{MarkdownFormat, StorageFormat};
    let two = "# x\n\n## Requirements\n\n\
               ### Requirement: Alpha\nThe system SHALL a.\n\n\
               ### Requirement: Beta\nThe system SHALL b.\n\n\
               ## Requirements\n\n\
               ### Requirement: Gamma\nThe system SHALL c.\n";
    assert_eq!(MarkdownFormat.primary_unit_count(two), Some(3));
    // Missing container counts zero (census), never refuses.
    assert_eq!(
        MarkdownFormat.primary_unit_count("# x\n\nProse.\n"),
        Some(0)
    );
}

/// A format that offers no counting capability: its generic
/// unit parser panics if called, modeling a subprocess-backed
/// format whose parse would launch. The default
/// `primary_unit_count` must report no capability without ever
/// dispatching to `parse_target_units`.
struct TripwireFormat;

impl nbspec::format::StorageFormat for TripwireFormat {
    fn format_name(&self) -> &'static str {
        "tripwire"
    }
    fn normalize_unit_name(&self, name: &str) -> String {
        name.to_string()
    }
    fn parse_target_units(
        &self,
        _content: &str,
    ) -> Result<Vec<nbspec::format::TargetUnit>, nbspec::extension::NamedFailure>
    {
        panic!("generic unit parser must not be dispatched for counting")
    }
    fn parse_delta(
        &self,
        _content: &str,
    ) -> Result<nbspec::format::DeltaPlan, nbspec::extension::NamedFailure>
    {
        panic!("unused in tripwire")
    }
    fn check_delta_coherence(&self, _content: &str) -> Result<(), String> {
        Ok(())
    }
    fn reheader_unit(&self, name: &str, _current_header: &str) -> String {
        name.to_string()
    }
    fn supports_nested_units(&self) -> bool {
        false
    }
    fn document_frame(&self, _content: &str) -> nbspec::format::DocumentFrame {
        nbspec::format::DocumentFrame::default()
    }
    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        vec![false; lines.len()]
    }
}

#[test]
fn default_primary_unit_count_never_dispatches_generic_parser() {
    use nbspec::format::StorageFormat;
    assert_eq!(TripwireFormat.primary_unit_count("# x\n"), None);
}
