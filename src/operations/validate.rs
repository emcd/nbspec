use std::collections::{HashMap, HashSet};
use std::path::Path;

use nb_api::NbClient;
use serde_json::json;

use crate::changes::{note_has_authored_content, validate_change_id};
use crate::configuration::load_configuration;
use crate::merge_targets::{
    ConfinedTarget, inspect_confined_target, probe_confined_directory,
};
use crate::structure_layout::contract_for;
use crate::structures::resolve_structure;
use crate::validation::{
    BulkItemResult, BulkValidationFailure, ValidationFailure, validate_change,
    validate_target_document,
};

use super::context::{
    load_change_context, project_root, resolve_notebook_name,
};
use super::{OperationError, OperationOutcome, OperationResult};

/// Validates a change against the OpenSpec grammar and its structure.
///
/// Checks structure-required artifacts for authored content and
/// delta-specification documents for grammar conformance, natively —
/// no external binary. A valid change yields a single summary line
/// and process success; an invalid change yields
/// [`ValidationFailure`] (wrapped), whose display lists one
/// `note:line: [artifact] message` diagnostic per line, anchored to
/// notebook notes rather than filesystem paths. Neither outcome
/// touches the repository working tree or the scratch workspace.
///
/// # Errors
///
/// Returns [`OperationError::Invalid`] listing every violation,
/// [`OperationError::ChangeNotFound`] when the change namespace is
/// absent, and notebook, configuration, schema, or IO errors
/// otherwise.
pub async fn validate(
    client: &NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
) -> OperationResult {
    let context = load_change_context(client, notebook, proposal_id).await?;
    let diagnostics = validate_change(
        &context.documents,
        &context.structure,
        &context.folder,
    );
    if !diagnostics.is_empty() {
        return Err(crate::operations::OperationError::Invalid(
            ValidationFailure {
                proposal_id: proposal_id.to_string(),
                diagnostics,
            },
        ));
    }
    let text = format!(
        "Proposal {proposal_id} is valid: {count} documents checked against structure {structure}.",
        count = context.documents.len(),
        structure = context.structure.name,
    );
    let structured = json!({
        "valid": true,
        "proposal_id": proposal_id,
        "documents_checked": context.documents.len(),
        "structure": context.structure.name,
    });
    Ok(OperationOutcome::new(text, structured))
}

/// Shared sweep finishing: any failed item (including failed
/// enumeration entries) makes the outcome a bulk failure carrying
/// the full report; otherwise the report is a success outcome.
fn finish_bulk(scope: &str, results: Vec<BulkItemResult>) -> OperationResult {
    let failure = BulkValidationFailure {
        scope: scope.to_string(),
        results,
    };
    if failure.totals().1 > 0 {
        Err(OperationError::BulkInvalid(Box::new(failure)))
    } else {
        let structured = failure.structured();
        Ok(OperationOutcome::new(failure.report(), structured))
    }
}

/// Sweeps every change namespace in the notebook.
///
/// Candidates are direct child directories of `proposals/` whose
/// names pass change-id validation, selected before any meta load:
/// a candidate with missing or malformed meta is a failed item
/// (error), never absence. An absent `proposals/` directory is an
/// empty sweep; an unreadable one is a failed enumeration item.
pub async fn validate_proposals(
    client: &NbClient,
    notebook: Option<&str>,
) -> OperationResult {
    let results = sweep_proposals(client, notebook).await?;
    finish_bulk("proposals", results)
}

/// Sweeps both collections: proposals first, then artifacts.
/// A configured-structure load failure is a hard error before any
/// report, matching the artifacts-only form.
pub async fn validate_all(
    client: &NbClient,
    notebook: Option<&str>,
) -> OperationResult {
    let mut results = sweep_proposals(client, notebook).await?;
    let mut artifacts = sweep_artifacts()?;
    results.append(&mut artifacts);
    finish_bulk("all", results)
}

/// Sweeps the durable artifact documents of the configured
/// structure. External parsers and validators are never launched:
/// artifacts bound to them count as failed items with explicit
/// errors.
pub async fn validate_artifacts(
    _client: &NbClient,
    _notebook: Option<&str>,
) -> OperationResult {
    let results = sweep_artifacts()?;
    finish_bulk("artifacts", results)
}

async fn sweep_proposals(
    client: &NbClient,
    notebook: Option<&str>,
) -> Result<Vec<BulkItemResult>, OperationError> {
    let notebook_name = resolve_notebook_name(notebook)?;
    // Missing-notebook lifecycle (pinned): an absent notebook
    // contributes zero proposal items — exactly like an absent
    // proposals directory — and creates nothing; bare validate
    // still sweeps durable artifacts afterwards. Other notebook
    // failures remain hard errors.
    let proposals_dir = match client
        .show_notebook_path(Some(notebook_name.as_str()))
        .await
    {
        Ok(path) => path.join("proposals"),
        Err(nb_api::NbError::NotFound { .. }) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let read = match std::fs::read_dir(&proposals_dir) {
        Ok(read) => read,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        },
        Err(error) => {
            return Ok(vec![BulkItemResult::error(
                "proposal",
                "proposals",
                format!("cannot list proposals directory: {error}"),
            )]);
        },
    };
    let mut names: Vec<String> = Vec::new();
    let mut results: Vec<BulkItemResult> = Vec::new();
    for entry in read {
        match entry {
            Ok(entry) => {
                let name = entry.file_name().to_string_lossy().into_owned();
                match entry.metadata() {
                    Ok(meta) => {
                        if meta.is_dir() && validate_change_id(&name).is_ok() {
                            names.push(name);
                        }
                    },
                    Err(error) => {
                        results.push(BulkItemResult::error(
                            "proposal",
                            "proposals",
                            format!(
                                "cannot inspect proposals entry {name}: {error}"
                            ),
                        ));
                    },
                }
            },
            Err(error) => {
                results.push(BulkItemResult::error(
                    "proposal",
                    "proposals",
                    format!("cannot list proposals directory: {error}"),
                ));
            },
        }
    }
    names.sort();
    for name in names {
        match load_change_context(client, notebook, &name).await {
            Err(error) => {
                results.push(BulkItemResult::error(
                    "proposal",
                    &name,
                    error.to_string(),
                ));
            },
            Ok(context) => {
                let diagnostics = validate_change(
                    &context.documents,
                    &context.structure,
                    &context.folder,
                );
                if diagnostics.is_empty() {
                    results.push(BulkItemResult::valid("proposal", &name));
                } else {
                    results.push(BulkItemResult::invalid(
                        "proposal",
                        &name,
                        diagnostics,
                    ));
                }
            },
        }
    }
    Ok(results)
}

/// Splits a storage location at `{artifact-id}` into the
/// enumerated directory (project-relative, empty for the root),
/// the filename prefix, and the suffix. Returns `None` for
/// templates a targetless sweep cannot enumerate (other tokens,
/// directory-bearing suffixes).
fn split_location(location: &str) -> Option<(String, String, String)> {
    let (pre, post) = location.split_once("{artifact-id}")?;
    if pre.contains('{') || post.contains('{') || post.contains('/') {
        return None;
    }
    match pre.rfind('/') {
        Some(slash) => Some((
            pre[..slash].to_string(),
            pre[slash + 1..].to_string(),
            post.to_string(),
        )),
        None => Some((String::new(), pre.to_string(), post.to_string())),
    }
}

fn sweep_artifacts() -> Result<Vec<BulkItemResult>, OperationError> {
    let root = project_root();
    let configuration = load_configuration(&root)?;
    let structure = resolve_structure(None, &configuration)?;
    let mut results: Vec<BulkItemResult> = Vec::new();
    let mut seen: HashMap<String, String> = HashMap::new();
    let mut ambiguous: HashSet<String> = HashSet::new();
    for artifact in &structure.artifacts {
        let Some(location) = &artifact.storage.location else {
            continue;
        };
        let enum_error = |message: String| {
            BulkItemResult::error("artifact", location, message)
        };
        if location.contains("{proposal-id}") {
            results.push(enum_error(format!(
                "storage location {location:?} binds {{proposal-id}} and \
                 cannot be enumerated by a targetless sweep"
            )));
            continue;
        }
        let Some((dir_rel, prefix, suffix)) = split_location(location) else {
            results.push(enum_error(format!(
                "storage location {location:?} is not enumerable by the \
                 artifacts sweep"
            )));
            continue;
        };
        if dir_rel
            .split('/')
            .any(|part| part == ".." || part.is_empty() && !dir_rel.is_empty())
            || dir_rel.starts_with('/')
        {
            results.push(enum_error(format!(
                "storage location {location:?} escapes the project root"
            )));
            continue;
        }
        // Confinement is probed before listing: a symlinked or
        // otherwise escaping directory is a failed enumeration,
        // never a successful zero, and a dangling link does not
        // read as genuine absence.
        let dir_abs = match probe_confined_directory(&root, &dir_rel) {
            Ok(Some(absolute)) => absolute,
            Ok(None) => continue,
            Err(error) => {
                results.push(enum_error(format!(
                    "cannot list artifact directory: {error}"
                )));
                continue;
            },
        };
        let read = match std::fs::read_dir(&dir_abs) {
            Ok(read) => read,
            Err(error) => {
                results.push(enum_error(format!(
                    "cannot list artifact directory: {error}"
                )));
                continue;
            },
        };
        let mut file_names: Vec<String> = Vec::new();
        let mut list_failed = false;
        for entry in read {
            match entry {
                Ok(entry) => {
                    file_names.push(
                        entry.file_name().to_string_lossy().into_owned(),
                    );
                },
                Err(error) => {
                    list_failed = true;
                    results.push(enum_error(format!(
                        "cannot list artifact directory: {error}"
                    )));
                },
            }
        }
        if list_failed {
            continue;
        }
        file_names.sort();
        for file_name in file_names {
            // Prefix and suffix match the remainder after
            // stripping, never overlapping bytes of the whole
            // filename, and the artifact id must be nonempty:
            // `spec-{artifact-id}-draft.md` does not match
            // `spec-draft.md`.
            let matches = file_name
                .strip_prefix(&prefix)
                .and_then(|remainder| remainder.strip_suffix(&suffix))
                .is_some_and(|id| !id.is_empty());
            if !matches {
                continue;
            }
            let rel = if dir_rel.is_empty() {
                file_name.clone()
            } else {
                format!("{dir_rel}/{file_name}")
            };
            // Confined inspection of the checked relative path:
            // symlinked ancestors or final component, non-file
            // occupants, and failures are item errors, and the
            // read below uses the probed absolute path.
            let inspected = match inspect_confined_target(&root, &rel) {
                Ok(ConfinedTarget::RealFile { absolute }) => absolute,
                Ok(ConfinedTarget::NonFile { .. }) => {
                    results.push(BulkItemResult::error(
                        "artifact",
                        &rel,
                        "matched entry is not a regular file".to_string(),
                    ));
                    continue;
                },
                Ok(ConfinedTarget::Absent { .. }) => {
                    results.push(BulkItemResult::error(
                        "artifact",
                        &rel,
                        "artifact document vanished during sweep".to_string(),
                    ));
                    continue;
                },
                Err(error) => {
                    results.push(BulkItemResult::error(
                        "artifact",
                        &rel,
                        error.to_string(),
                    ));
                    continue;
                },
            };
            if let Some(first) = seen.get(&rel) {
                if ambiguous.insert(rel.clone()) {
                    results.retain(|item| {
                        !(item.kind == "artifact" && item.id == rel)
                    });
                    results.push(BulkItemResult::error(
                        "artifact",
                        &rel,
                        format!(
                            "matched by multiple artifact bindings: \
                             {first} and {}",
                            artifact.class_id
                        ),
                    ));
                }
                continue;
            }
            seen.insert(rel.clone(), artifact.class_id.clone());
            results.push(validate_one_artifact(
                &inspected, &rel, artifact, &structure,
            ));
        }
    }
    results.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(results)
}

fn validate_one_artifact(
    absolute: &Path,
    rel: &str,
    artifact: &crate::structures::ArtifactDecl,
    structure: &crate::structures::Structure,
) -> BulkItemResult {
    let error =
        |message: String| BulkItemResult::error("artifact", rel, message);
    let Some(contract) = contract_for(structure, &artifact.contract) else {
        return error(format!(
            "artifact {} references unknown contract {}",
            artifact.class_id, artifact.contract
        ));
    };
    if let Some(profile_id) = &artifact.storage.profile {
        let driver = structure
            .storage_profiles
            .iter()
            .find(|profile| &profile.id == profile_id)
            .map(|profile| profile.driver.as_str())
            .unwrap_or("unknown");
        return error(format!(
            "storage profile {profile_id} requires external parser \
             {driver}, which the artifacts sweep does not launch"
        ));
    }
    if contract.validator.is_some() {
        return error(format!(
            "contract {} binds an external validator, which the \
             artifacts sweep does not invoke",
            contract.id
        ));
    }
    let content = match std::fs::read_to_string(absolute) {
        Ok(content) => content,
        Err(io_error) => {
            return error(format!(
                "cannot read artifact document: {io_error}"
            ));
        },
    };
    if contract.interpretation == "delta-specification" {
        let diagnostics =
            validate_target_document(&content, &artifact.class_id, rel);
        if diagnostics.is_empty() {
            BulkItemResult::valid("artifact", rel)
        } else {
            BulkItemResult::invalid("artifact", rel, diagnostics)
        }
    } else if note_has_authored_content(&content) {
        BulkItemResult::valid("artifact", rel)
    } else {
        error("document has no authored content".to_string())
    }
}
