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
