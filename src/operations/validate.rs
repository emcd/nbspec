use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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
    validate_section_target_document, validate_target_document,
};

use super::context::{
    load_change_context, project_root, resolve_notebook_name,
};
use super::{OperationError, OperationOutcome, OperationResult};

/// Validates a change against the OpenSpec grammar and its structure.
///
/// Checks structure-required artifacts for authored content and
/// openspec-specification documents for grammar conformance, natively —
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

/// One proposals-enumeration failure: the entry or directory it
/// belongs to (`proposals` for directory-level failures) and its
/// error text. Callers shape these into their own reports.
pub(crate) struct ProposalEnumerationError {
    pub id: String,
    pub message: String,
}

/// The outcome of listing proposal candidates: the resolved
/// notebook root (`None` when the notebook is absent), sorted
/// candidate proposal ids, and enumeration failures in encounter
/// order.
pub(crate) struct ProposalCandidates {
    pub notebook_root: Option<PathBuf>,
    pub names: Vec<String>,
    pub errors: Vec<ProposalEnumerationError>,
}

/// Lists proposal candidates: direct child directories of
/// `proposals/` whose names pass proposal-id validation.
///
/// With `confine` false (the validate policy, preserved exactly),
/// entry metadata follows links and a candidate whose metadata
/// cannot be read is an enumeration error. With `confine` true
/// (the survey policy), the proposals root and every entry are
/// inspected without following links: a symlinked or non-directory
/// root yields one `proposals` error and no candidates, and a
/// symlinked entry yields a named error entry.
///
/// An absent notebook or absent `proposals/` directory yields no
/// candidates and no errors; other notebook failures are hard
/// errors.
pub(crate) async fn list_proposal_candidates(
    client: &NbClient,
    notebook: Option<&str>,
    confine: bool,
) -> Result<ProposalCandidates, OperationError> {
    let notebook_name = resolve_notebook_name(notebook)?;
    // Missing-notebook lifecycle (pinned): an absent notebook
    // contributes zero proposal items and creates nothing; other
    // notebook failures remain hard errors.
    let notebook_root = match client
        .show_notebook_path(Some(notebook_name.as_str()))
        .await
    {
        Ok(path) => path,
        Err(nb_api::NbError::NotFound { .. }) => {
            return Ok(ProposalCandidates {
                notebook_root: None,
                names: Vec::new(),
                errors: Vec::new(),
            });
        },
        Err(error) => return Err(error.into()),
    };
    let proposals_dir = notebook_root.join("proposals");
    let root_errors = |message: String| ProposalCandidates {
        notebook_root: Some(notebook_root.clone()),
        names: Vec::new(),
        errors: vec![ProposalEnumerationError {
            id: "proposals".to_string(),
            message,
        }],
    };
    if confine {
        match std::fs::symlink_metadata(&proposals_dir) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ProposalCandidates {
                    notebook_root: Some(notebook_root),
                    names: Vec::new(),
                    errors: Vec::new(),
                });
            },
            Err(error) => {
                return Ok(root_errors(format!(
                    "cannot inspect proposals directory: {error}"
                )));
            },
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Ok(root_errors(format!(
                    "proposals directory {} is a symlink; \
                     refusing to follow",
                    proposals_dir.display()
                )));
            },
            Ok(metadata) if !metadata.is_dir() => {
                return Ok(root_errors(format!(
                    "proposals path {} is not a directory; refusing",
                    proposals_dir.display()
                )));
            },
            Ok(_) => {},
        }
    }
    let read = match std::fs::read_dir(&proposals_dir) {
        Ok(read) => read,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ProposalCandidates {
                notebook_root: Some(notebook_root),
                names: Vec::new(),
                errors: Vec::new(),
            });
        },
        Err(error) => {
            return Ok(root_errors(format!(
                "cannot list proposals directory: {error}"
            )));
        },
    };
    let mut names: Vec<String> = Vec::new();
    let mut errors: Vec<ProposalEnumerationError> = Vec::new();
    for entry in read {
        match entry {
            Ok(entry) => {
                let name = entry.file_name().to_string_lossy().into_owned();
                if confine {
                    match std::fs::symlink_metadata(entry.path()) {
                        Ok(metadata) if metadata.file_type().is_symlink() => {
                            errors.push(ProposalEnumerationError {
                                id: name.clone(),
                                message: format!(
                                    "proposal entry {name} is a symlink; \
                                     refusing to follow",
                                ),
                            });
                        },
                        Ok(metadata) => {
                            if metadata.is_dir()
                                && validate_change_id(&name).is_ok()
                            {
                                names.push(name);
                            }
                        },
                        Err(error) => {
                            errors.push(ProposalEnumerationError {
                                id: name.clone(),
                                message: format!(
                                    "cannot inspect proposals entry \
                                     {name}: {error}"
                                ),
                            });
                        },
                    }
                } else {
                    match entry.metadata() {
                        Ok(meta) => {
                            if meta.is_dir()
                                && validate_change_id(&name).is_ok()
                            {
                                names.push(name);
                            }
                        },
                        Err(error) => {
                            errors.push(ProposalEnumerationError {
                                id: name.clone(),
                                message: format!(
                                    "cannot inspect proposals entry \
                                     {name}: {error}"
                                ),
                            });
                        },
                    }
                }
            },
            Err(error) => {
                errors.push(ProposalEnumerationError {
                    id: "proposals".to_string(),
                    message: format!(
                        "cannot list proposals directory: {error}"
                    ),
                });
            },
        }
    }
    names.sort();
    Ok(ProposalCandidates {
        notebook_root: Some(notebook_root),
        names,
        errors,
    })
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
    let listing = list_proposal_candidates(client, notebook, false).await?;
    let mut results: Vec<BulkItemResult> = listing
        .errors
        .into_iter()
        .map(|error| {
            BulkItemResult::error("proposal", &error.id, error.message)
        })
        .collect();
    for name in listing.names {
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

/// One durable document found by confined enumeration: its
/// declaring artifact (by declaration index and class id), the
/// filename stem that matched, the repository-relative path, and
/// the probed absolute path reads must use.
pub(crate) struct EnumeratedDocument {
    pub artifact_index: usize,
    pub class_id: String,
    pub artifact_id: String,
    pub path: String,
    pub absolute: PathBuf,
}

/// One fail-closed enumeration failure: the binding it belongs to
/// (by declaration index and, when attributable, class id), the
/// identity callers report (the location template for binding
/// failures, the repository-relative path for file failures),
/// and its error text.
pub(crate) struct ArtifactEnumerationError {
    pub artifact_index: usize,
    pub class_id: Option<String>,
    pub id: String,
    pub message: String,
    /// Every binding index that matched an ambiguous file (the
    /// error's own index plus each earlier dropped match), so
    /// census completeness can null every affected kind while
    /// the visible error row stays singular.
    pub affected_indices: Vec<usize>,
}

/// Enumerates the durable documents of a structure at their
/// storage locations: prefix/suffix filename matching requiring a
/// nonempty artifact id, confined directory probes and file
/// inspection, and fail-closed error entries for unsupported or
/// escaping templates, unlistable directories, non-regular or
/// vanished matches, and files matched by multiple bindings.
/// This is the enumeration half of the artifacts sweep, shared
/// with the survey inventory; validation of each enumerated
/// document stays with the caller.
pub(crate) fn enumerate_durable_documents(
    root: &Path,
    structure: &crate::structures::Structure,
) -> (Vec<EnumeratedDocument>, Vec<ArtifactEnumerationError>) {
    let mut documents: Vec<EnumeratedDocument> = Vec::new();
    let mut errors: Vec<ArtifactEnumerationError> = Vec::new();
    let mut seen: HashMap<String, (String, Vec<usize>)> = HashMap::new();
    let mut ambiguous: HashSet<String> = HashSet::new();
    for (artifact_index, artifact) in structure.artifacts.iter().enumerate() {
        let Some(location) = &artifact.storage.location else {
            continue;
        };
        let enum_error = |message: String| ArtifactEnumerationError {
            artifact_index,
            class_id: Some(artifact.class_id.clone()),
            id: location.clone(),
            message,
            affected_indices: Vec::new(),
        };
        if location.contains("{proposal-id}") {
            errors.push(enum_error(format!(
                "storage location {location:?} binds {{proposal-id}} and \
                 cannot be enumerated by a targetless sweep"
            )));
            continue;
        }
        let Some((dir_rel, prefix, suffix)) = split_location(location) else {
            errors.push(enum_error(format!(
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
            errors.push(enum_error(format!(
                "storage location {location:?} escapes the project root"
            )));
            continue;
        }
        // Confinement is probed before listing: a symlinked or
        // otherwise escaping directory is a failed enumeration,
        // never a successful zero, and a dangling link does not
        // read as genuine absence.
        let dir_abs = match probe_confined_directory(root, &dir_rel) {
            Ok(Some(absolute)) => absolute,
            Ok(None) => continue,
            Err(error) => {
                errors.push(enum_error(format!(
                    "cannot list artifact directory: {error}"
                )));
                continue;
            },
        };
        let read = match std::fs::read_dir(&dir_abs) {
            Ok(read) => read,
            Err(error) => {
                errors.push(enum_error(format!(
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
                    errors.push(enum_error(format!(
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
            let Some(artifact_id) = file_name
                .strip_prefix(&prefix)
                .and_then(|remainder| remainder.strip_suffix(&suffix))
                .filter(|id| !id.is_empty())
                .map(str::to_string)
            else {
                continue;
            };
            let rel = if dir_rel.is_empty() {
                file_name.clone()
            } else {
                format!("{dir_rel}/{file_name}")
            };
            // Confined inspection of the checked relative path:
            // symlinked ancestors or final component, non-file
            // occupants, and failures are item errors, and the
            // read below uses the probed absolute path.
            let inspected = match inspect_confined_target(root, &rel) {
                Ok(ConfinedTarget::RealFile { absolute }) => absolute,
                Ok(ConfinedTarget::NonFile { .. }) => {
                    errors.push(ArtifactEnumerationError {
                        artifact_index,
                        class_id: Some(artifact.class_id.clone()),
                        id: rel.clone(),
                        message: "matched entry is not a regular file"
                            .to_string(),
                        affected_indices: Vec::new(),
                    });
                    continue;
                },
                Ok(ConfinedTarget::Absent { .. }) => {
                    errors.push(ArtifactEnumerationError {
                        artifact_index,
                        class_id: Some(artifact.class_id.clone()),
                        id: rel.clone(),
                        message: "artifact document vanished during sweep"
                            .to_string(),
                        affected_indices: Vec::new(),
                    });
                    continue;
                },
                Err(error) => {
                    errors.push(ArtifactEnumerationError {
                        artifact_index,
                        class_id: Some(artifact.class_id.clone()),
                        id: rel.clone(),
                        message: error.to_string(),
                        affected_indices: Vec::new(),
                    });
                    continue;
                },
            };
            if seen.contains_key(&rel) {
                let (first, indices) =
                    seen.get_mut(&rel).expect("checked above");
                let first = first.clone();
                indices.push(artifact_index);
                if ambiguous.insert(rel.clone()) {
                    documents.retain(|document| document.path != rel);
                    errors.push(ArtifactEnumerationError {
                        artifact_index,
                        class_id: Some(artifact.class_id.clone()),
                        id: rel.clone(),
                        message: format!(
                            "matched by multiple artifact bindings: \
                             {first} and {}",
                            artifact.class_id
                        ),
                        affected_indices: indices.clone(),
                    });
                }
                continue;
            }
            seen.insert(
                rel.clone(),
                (artifact.class_id.clone(), vec![artifact_index]),
            );
            documents.push(EnumeratedDocument {
                artifact_index,
                class_id: artifact.class_id.clone(),
                artifact_id,
                path: rel.clone(),
                absolute: inspected,
            });
        }
    }
    // A third matching binding arrives after the ambiguous error
    // was recorded; complete its affected set from the final
    // match list so every affected kind knows its census is
    // incomplete.
    for error in &mut errors {
        if ambiguous.contains(&error.id)
            && let Some((_, indices)) = seen.get(&error.id)
        {
            error.affected_indices = indices.clone();
        }
    }
    (documents, errors)
}

fn sweep_artifacts() -> Result<Vec<BulkItemResult>, OperationError> {
    let root = project_root();
    let configuration = load_configuration(&root)?;
    let structure = resolve_structure(None, &configuration)?;
    let (documents, errors) = enumerate_durable_documents(&root, &structure);
    let mut results: Vec<BulkItemResult> = errors
        .into_iter()
        .map(|error| {
            BulkItemResult::error("artifact", &error.id, error.message)
        })
        .collect();
    for document in &documents {
        let artifact = &structure.artifacts[document.artifact_index];
        results.push(validate_one_artifact(
            &document.absolute,
            &document.path,
            artifact,
            &structure,
        ));
    }
    results.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(results)
}

/// The fail-closed external-processing refusal for one artifact,
/// when its storage profile requires an external parser or its
/// contract binds an external validator. `surface` names the
/// caller in the message ("the artifacts sweep" or "the
/// survey"); nothing is ever launched either way.
pub(crate) fn external_artifact_error(
    artifact: &crate::structures::ArtifactDecl,
    structure: &crate::structures::Structure,
    surface: &str,
) -> Option<String> {
    if let Some(profile_id) = &artifact.storage.profile {
        let driver = structure
            .storage_profiles
            .iter()
            .find(|profile| &profile.id == profile_id)
            .map(|profile| profile.driver.as_str())
            .unwrap_or("unknown");
        return Some(format!(
            "storage profile {profile_id} requires external parser \
             {driver}, which {surface} does not launch"
        ));
    }
    let contract = contract_for(structure, &artifact.contract)?;
    if contract.validator.is_some() {
        return Some(format!(
            "contract {} binds an external validator, which \
             {surface} does not invoke",
            contract.id
        ));
    }
    None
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
    if let Some(message) =
        external_artifact_error(artifact, structure, "the artifacts sweep")
    {
        return error(message);
    }
    let content = match std::fs::read_to_string(absolute) {
        Ok(content) => content,
        Err(io_error) => {
            return error(format!(
                "cannot read artifact document: {io_error}"
            ));
        },
    };
    if contract.interpretation
        == crate::interpretations::SPECIFICATION_INTERPRETATION
    {
        let diagnostics =
            validate_target_document(&content, &artifact.class_id, rel);
        if diagnostics.is_empty() {
            BulkItemResult::valid("artifact", rel)
        } else {
            BulkItemResult::invalid("artifact", rel, diagnostics)
        }
    } else if contract.interpretation
        == crate::interpretations::DESIGN_INTERPRETATION
    {
        let diagnostics = validate_section_target_document(
            &content,
            &artifact.class_id,
            rel,
            &contract.arguments.require,
        );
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
