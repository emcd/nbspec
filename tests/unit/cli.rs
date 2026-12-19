use nbspec::cli::failure_report;
use nbspec::operations::OperationError;
use nbspec::validation::{Diagnostic, DiagnosticCode, ValidationFailure};

#[test]
fn validation_failure_reports_without_error_banner() {
    let error = OperationError::Invalid(ValidationFailure {
        proposal_id: "add-demo".to_string(),
        diagnostics: vec![
            Diagnostic {
                note: "proposals/add-demo/specifications/user-auth.md".to_string(),
                artifact_id: "specifications".to_string(),
                line: Some(5),
                message: "requirement User authentication has no #### Scenario: block".to_string(),
                code: DiagnosticCode::InvalidContentInterpretation,
                detail: "missing-scenario".to_string(),
            },
            Diagnostic {
                note: "proposals/add-demo/proposal.md".to_string(),
                artifact_id: "proposal".to_string(),
                line: None,
                message: "required artifact has no authored content".to_string(),
                code: DiagnosticCode::InvalidContentInterpretation,
                detail: "required-artifact-empty".to_string(),
            },
        ],
    });
    let report = failure_report(&error);
    assert!(!report.contains("Error:"));
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(lines[0], "proposal add-demo is invalid: 2 violations");
    assert_eq!(
        lines[1],
        "proposals/add-demo/specifications/user-auth.md:5: [specifications] \
         requirement User authentication has no #### Scenario: block"
    );
    assert_eq!(
        lines[2],
        "proposals/add-demo/proposal.md: [proposal] required artifact has no authored content"
    );
}

#[test]
fn other_failures_carry_the_error_banner() {
    let error = OperationError::AlreadyExists("add-demo".to_string());
    assert_eq!(
        failure_report(&error),
        "Error: proposal already exists: add-demo"
    );
}

#[test]
fn review_verb_parses_with_gate_default() {
    use clap::Parser;
    use nbspec::cli::{Cli, Command, VerdictArg};
    let cli = Cli::parse_from([
        "nbspec",
        "review",
        "add-demo",
        "--verdict",
        "approve",
    ]);
    match cli.command {
        Command::Review {
            proposal_id,
            gate,
            verdict,
            comment,
            comment_file,
            reviewer,
        } => {
            assert_eq!(proposal_id, "add-demo");
            assert_eq!(gate, "merge", "gate defaults to the slice-1 gate");
            assert_eq!(verdict, VerdictArg::Approve);
            assert_eq!(comment, None);
            assert_eq!(comment_file, None);
            assert_eq!(reviewer, None);
        },
        other => panic!("expected Review, got {other:?}"),
    }
}

#[test]
fn survey_verb_parses_bare_overview_and_archives_views() {
    use clap::Parser;
    use nbspec::cli::{Cli, Command, SurveyView};
    let bare = Cli::parse_from(["nbspec", "survey"]);
    assert!(
        matches!(bare.command, Command::Survey { view: None }),
        "bare survey parses as the overview with no subcommand"
    );
    let overview = Cli::parse_from(["nbspec", "survey", "overview"]);
    assert!(
        matches!(
            overview.command,
            Command::Survey {
                view: Some(SurveyView::Overview)
            }
        ),
        "explicit overview subcommand parses"
    );
    let archives = Cli::parse_from(["nbspec", "survey", "archives"]);
    assert!(
        matches!(
            archives.command,
            Command::Survey {
                view: Some(SurveyView::Archives)
            }
        ),
        "archives subcommand parses"
    );
}

#[test]
fn survey_verb_refuses_positional_unknown_arguments() {
    use clap::Parser;
    use nbspec::cli::Cli;
    assert!(Cli::try_parse_from(["nbspec", "survey", "add-demo"]).is_err());
    assert!(Cli::try_parse_from(["nbspec", "survey", "bogus"]).is_err());
    assert!(Cli::try_parse_from(["nbspec", "survey", "--bogus"]).is_err());
}

#[test]
fn review_verb_requires_a_verdict() {
    use clap::Parser;
    use nbspec::cli::Cli;
    let result = Cli::try_parse_from(["nbspec", "review", "add-demo"]);
    assert!(result.is_err(), "verdict is a required argument");
}

#[test]
fn review_verb_takes_dash_comment_literally() {
    use clap::Parser;
    use nbspec::cli::{Cli, Command};
    let cli = Cli::parse_from([
        "nbspec",
        "review",
        "add-demo",
        "--verdict",
        "approve",
        "--comment",
        "-",
    ]);
    match cli.command {
        Command::Review { comment, .. } => {
            assert_eq!(
                comment.as_deref(),
                Some("-"),
                "--comment never interprets a value as a stdin marker"
            );
        },
        other => panic!("expected Review, got {other:?}"),
    }
}

#[test]
fn review_verb_accepts_comment_file() {
    use clap::Parser;
    use nbspec::cli::{Cli, Command};
    let cli = Cli::parse_from([
        "nbspec",
        "review",
        "add-demo",
        "--verdict",
        "revise",
        "--comment-file",
        "findings.md",
    ]);
    match cli.command {
        Command::Review {
            comment,
            comment_file,
            ..
        } => {
            assert_eq!(comment, None);
            assert_eq!(comment_file.as_deref(), Some("findings.md"));
        },
        other => panic!("expected Review, got {other:?}"),
    }
}

#[test]
fn review_verb_refuses_conflicting_comment_sources() {
    use clap::Parser;
    use nbspec::cli::Cli;
    let result = Cli::try_parse_from([
        "nbspec",
        "review",
        "add-demo",
        "--verdict",
        "revise",
        "--comment",
        "inline",
        "--comment-file",
        "findings.md",
    ]);
    assert!(
        result.is_err(),
        "--comment and --comment-file are mutually exclusive"
    );
}

#[test]
fn review_verb_accepts_comment_and_reviewer() {
    use clap::Parser;
    use nbspec::cli::{Cli, Command, VerdictArg};
    let cli = Cli::parse_from([
        "nbspec",
        "review",
        "add-demo",
        "--verdict",
        "revise",
        "--comment",
        "findings at reviews/9",
        "--reviewer",
        "Advisor",
    ]);
    match cli.command {
        Command::Review {
            verdict,
            comment,
            reviewer,
            ..
        } => {
            assert_eq!(verdict, VerdictArg::Revise);
            assert_eq!(comment.as_deref(), Some("findings at reviews/9"));
            assert_eq!(reviewer.as_deref(), Some("Advisor"));
        },
        other => panic!("expected Review, got {other:?}"),
    }
}
