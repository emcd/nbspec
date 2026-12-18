//! Unit tests for operation-level review refusals and nb absence
//! classification.
//!
//! Review refusal paths fire before any notebook or filesystem access,
//! so a plain [`NbClient`] (pure configuration) suffices. Happy-path
//! recording is covered by the lifecycle integration test against a
//! real scratch notebook. Absence classification is pure string
//! matching against the pinned nb 7.24.0 diagnostic shape.

use nb_api::{NbClient, NbError};
use nbspec::operations::{
    self, OperationError, classify_folder_listing, classify_note_content,
    is_nb_missing_item,
};
use nbspec::reviews::VerdictValue;

fn client() -> NbClient {
    NbClient::new(&operations::context::pinned_nb_config(None))
        .expect("client construction is pure configuration")
}

#[tokio::test]
async fn review_refuses_unknown_gate() {
    let error = operations::review(
        &client(),
        Some("nbspec-test"),
        "add-demo",
        "publish",
        VerdictValue::Approve,
        Some("advisor"),
        None,
    )
    .await
    .expect_err("unknown gate must refuse");
    match error {
        OperationError::GateUnknown { gate, known } => {
            assert_eq!(gate, "publish");
            assert!(known.contains("merge"));
        },
        other => panic!("expected GateUnknown, got {other}"),
    }
}

#[tokio::test]
async fn review_refuses_explicit_empty_reviewer() {
    // Explicit is never absence: an empty --reviewer refuses rather
    // than falling through to Git identity.
    let error = operations::review(
        &client(),
        Some("nbspec-test"),
        "add-demo",
        "merge",
        VerdictValue::Approve,
        Some("   "),
        None,
    )
    .await
    .expect_err("explicit empty reviewer must refuse");
    assert!(matches!(error, OperationError::ReviewerUnresolved));
}

#[tokio::test]
async fn review_refuses_comment_less_revise() {
    let error = operations::review(
        &client(),
        Some("nbspec-test"),
        "add-demo",
        "merge",
        VerdictValue::Revise,
        Some("advisor"),
        None,
    )
    .await
    .expect_err("revise without a comment must refuse");
    assert!(matches!(error, OperationError::ReviseCommentMissing));
}

#[tokio::test]
async fn review_refuses_whitespace_only_revise_comment() {
    let error = operations::review(
        &client(),
        Some("nbspec-test"),
        "add-demo",
        "merge",
        VerdictValue::Revise,
        Some("advisor"),
        Some("  \n "),
    )
    .await
    .expect_err("whitespace-only comment must refuse");
    assert!(matches!(error, OperationError::ReviseCommentMissing));
}

#[test]
fn missing_item_matches_pinned_nb_diagnostic_with_si_control() {
    // nb 7.24.0 emits SI (\u{0f}) after SGR reset; nb-api strips ANSI
    // but leaves the C0 control. The classifier must still bind.
    let msg = "!\u{0f} Not found: scratch:proposals/add-demo/proposal.md\n";
    assert!(is_nb_missing_item(msg, "proposals/add-demo/proposal.md"));
    assert!(is_nb_missing_item(
        msg,
        "scratch:proposals/add-demo/proposal.md"
    ));
}

#[test]
fn missing_item_matches_folder_with_trailing_slash() {
    let msg =
        "!\u{0f} Not found: scratch:proposals/add-demo/specifications/\n";
    assert!(is_nb_missing_item(msg, "proposals/add-demo/specifications"));
    assert!(is_nb_missing_item(
        msg,
        "proposals/add-demo/specifications/"
    ));
}

#[test]
fn missing_item_rejects_wrong_selector_and_compound_prose() {
    let other = "!\u{0f} Not found: scratch:other.md\n";
    assert!(!is_nb_missing_item(other, "proposals/add-demo/proposal.md"));

    let compound = "backend exploded while handling ! Not found: proposals/add-demo/proposal.md\n";
    assert!(
        !is_nb_missing_item(compound, "proposals/add-demo/proposal.md"),
        "prose embedding the token must not classify as absence"
    );

    let search = "! Not found in scratch: some query\n";
    assert!(!is_nb_missing_item(search, "some query"));
}

#[test]
fn missing_item_matches_bare_and_qualified_selectors() {
    let inner = "! Not found: home:proposals/x/proposal.md\n";
    assert!(is_nb_missing_item(inner, "proposals/x/proposal.md"));
    assert!(is_nb_missing_item(inner, "home:proposals/x/proposal.md"));
}

#[test]
fn classify_note_content_maps_absence_and_failures() {
    let selector = "proposals/x/proposal.md";
    assert!(
        !classify_note_content(
            Ok("# proposal\n\n<!-- scaffold -->\n".into()),
            selector
        )
        .unwrap()
    );
    assert!(
        classify_note_content(Ok("# proposal\n\nBody.\n".into()), selector)
            .unwrap()
    );
    assert!(
        !classify_note_content(
            Err(NbError::CommandFailed {
                command: "nb show".into(),
                stderr: "!\u{0f} Not found: home:proposals/x/proposal.md\n"
                    .into(),
                exit_code: Some(1),
            }),
            selector
        )
        .unwrap()
    );
    let err = classify_note_content(
        Err(NbError::CommandFailed {
            command: "nb show".into(),
            stderr: "permission denied".into(),
            exit_code: Some(1),
        }),
        selector,
    )
    .unwrap_err();
    assert!(err.contains("permission denied"), "{err}");
}

fn list_entry(
    selector: &str,
    path: &str,
    kind: nb_api::EntityKind,
) -> nb_api::ListEntry {
    nb_api::ListEntry {
        selector: selector.to_string(),
        path: path.to_string(),
        kind,
        numeric_id: None,
    }
}

#[test]
fn classify_folder_listing_maps_absence_and_failures() {
    // Entryless combined listings render (empty).
    assert_eq!(
        classify_folder_listing(Ok(vec![]), Ok(vec![])).unwrap(),
        "(empty)"
    );
    // Typed failures never flatten to (empty): genuine scope
    // absence is resolved by the filesystem probe before classify,
    // so a typed NotFound here is the unreadable path.
    let err = classify_folder_listing(
        Err(NbError::NotFound {
            selector: "home:proposals/x/specifications".into(),
        }),
        Ok(vec![]),
    )
    .unwrap_err();
    assert!(err.contains("proposals/x/specifications"), "{err}");
    let err = classify_folder_listing(
        Ok(vec![]),
        Err(NbError::CommandFailed {
            command: "nb ls".into(),
            stderr: "backend exploded".into(),
            exit_code: Some(1),
        }),
    )
    .unwrap_err();
    assert!(err.contains("backend exploded"), "{err}");
}

#[test]
fn classify_folder_listing_renders_mixed_entries_in_path_order() {
    let listing = classify_folder_listing(
        Ok(vec![list_entry(
            "home:proposals/x/b.md",
            "proposals/x/b.md",
            nb_api::EntityKind::Note,
        )]),
        Ok(vec![list_entry(
            "home:proposals/x/a-dir",
            "proposals/x/a-dir",
            nb_api::EntityKind::Folder,
        )]),
    )
    .unwrap();
    assert_eq!(
        listing,
        "[home:proposals/x/a-dir] proposals/x/a-dir\n\
         [home:proposals/x/b.md] proposals/x/b.md"
    );
    // A folders-only scope lists its folders instead of (empty).
    let folders_only = classify_folder_listing(
        Ok(vec![]),
        Ok(vec![list_entry(
            "home:proposals/x/only-dir",
            "proposals/x/only-dir",
            nb_api::EntityKind::Folder,
        )]),
    )
    .unwrap();
    assert_eq!(
        folders_only,
        "[home:proposals/x/only-dir] proposals/x/only-dir"
    );
}

#[test]
fn pinned_config_uses_resolver_default_precedence() {
    // No app-level precedence pin: the shared construction takes
    // the resolver default, so store resolution (including rc
    // parsing over the NB_DIR seed) is nb-api's authoritative
    // behavior, exactly as real `nb` behaves.
    let config = operations::context::pinned_nb_config(None);
    assert_eq!(config.nbrc_mode, nb_api::ResolutionMode::ParseNbrc);
    assert_eq!(config.nbrc_mode, nb_api::ResolutionMode::default());
}
