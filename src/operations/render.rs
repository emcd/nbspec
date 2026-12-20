use std::collections::HashMap;

use nb_api::NbClient;
use serde_json::json;

use crate::delta_apply::{
    check_delta_coherence_with, plan_delta_merge_with_plan,
};
use crate::format::{MarkdownFormat, StorageFormat};
use crate::interchange::export::render_tasks_md;
use crate::merge_plan::delta_addresses;
use crate::merge_targets::{TargetRead, read_target_body};
use crate::rendering::{
    AppliedSection, RenderError, complete_change_diff, write_tree,
    write_tree_confined,
};
use crate::structure_binding::{
    check_address_against_contract, resolve_artifact_storage,
    resolve_doc_binding, resolve_part_storage,
};
use crate::structure_layout::artifact_pair;
use crate::structures::PartMode;

use super::context::{ChangeContext, load_change_context, render_destination};
use super::helpers::read_work_note;
use super::{OperationOutcome, OperationResult};

/// Renders a change for review.
///
/// Ordinary rendering reads artifact notes from the notebook
/// directory and writes the tree the structure bindings declare to
/// the scratch destination, replacing any previous render of the
/// same change. With `diff`, the operation is output-only: it
/// composes one complete-change unified diff (see
/// [`complete_change_diff`]) without creating, replacing, or
/// refreshing any scratch tree, so it pipes cleanly into review
/// tooling. Native differential parts show applied results (see
/// [`applied_preview_bodies`]). The repository working tree is
/// never modified either way.
///
/// # Errors
///
/// Returns [`super::OperationError::ChangeNotFound`] when the change
/// namespace is absent, and notebook, configuration, schema, or IO
/// errors otherwise.
pub async fn render(
    client: &NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
    diff: bool,
) -> OperationResult {
    let context = load_change_context(client, notebook, proposal_id).await?;
    if diff {
        let tasks_content = read_work_note(&context.change_directory)
            .map(|work| render_tasks_md(&work));
        let applied = applied_preview_bodies(&context)?;
        let text = complete_change_diff(
            &context.documents,
            &context.root,
            proposal_id,
            tasks_content.as_deref(),
            &applied,
        )?;
        let lines = text.lines().count();
        let structured = json!({
            "proposal_id": proposal_id,
            "format": "diff",
            "lines": lines,
        });
        return Ok(OperationOutcome::new(text, structured));
    }
    let (destination, confined) = render_destination(
        &context.configuration,
        &context.notebook_name,
        proposal_id,
    );
    if confined {
        write_tree_confined(&context.documents, &destination)?;
    } else {
        write_tree(&context.documents, &destination)?;
    }
    let text = format!(
        "Rendered {count} documents of proposal {proposal_id} to {destination}.",
        count = context.documents.len(),
        destination = destination.display(),
    );
    let structured = json!({
        "proposal_id": proposal_id,
        "format": "tree",
        "documents_count": context.documents.len(),
        "destination": destination.display().to_string(),
    });
    Ok(OperationOutcome::new(text, structured))
}

/// Computes applied preview results for native differential
/// documents with merge targets, keyed by tree path:
/// `Some(section)` carries the confined-read baseline alongside
/// the applied body so formatting never reopens the target;
/// `None` means merge would skip the document (vacuous
/// absent-target plans and declared-empty plans alike). Native
/// means both sides resolve to no storage driver; the preview runs
/// the same confined target read, coherence, contract-address, and
/// no-overwrite apply rules as native merge planning, launches no
/// parser or validator, and enforces no review, ownership/drift, or
/// strict policy. A differential part requiring an external parser
/// on either side, or one that cannot apply coherently, refuses the
/// whole diff via [`RenderError::AppliedPreviewRefused`] — the
/// caller returns no partial output.
fn applied_preview_bodies(
    context: &ChangeContext,
) -> Result<HashMap<String, Option<AppliedSection>>, RenderError> {
    let mut applied: HashMap<String, Option<AppliedSection>> = HashMap::new();
    for document in &context.documents {
        let Some((artifact, part)) =
            artifact_pair(&context.structure, &document.artifact_id)
        else {
            continue;
        };
        if part.mode != PartMode::Differential {
            continue;
        }
        let Some(target_path) = document.target_path.as_deref() else {
            continue;
        };
        let refused = |reason: String| RenderError::AppliedPreviewRefused {
            path: target_path.to_string(),
            reason,
        };
        let (part_driver, _) = resolve_part_storage(&context.structure, part)
            .map_err(|error| refused(error.to_string()))?;
        let (artifact_driver, _) =
            resolve_artifact_storage(&context.structure, artifact)
                .map_err(|error| refused(error.to_string()))?;
        if let Some(driver) = part_driver.or(artifact_driver) {
            return Err(refused(format!(
                "requires external parser {driver}; applied preview is \
                 native-only and launches nothing"
            )));
        }
        check_delta_coherence_with(&MarkdownFormat, &document.content)
            .map_err(|failure| refused(failure.message()))?;
        if let Some(message) =
            MarkdownFormat::differential_declaration_diagnostic(
                &document.content,
            )
        {
            return Err(refused(message));
        }
        let plan = MarkdownFormat.parse_delta(&document.content).map_err(
            |named| refused(format!("{}: {}", named.extension, named.failure)),
        )?;
        // Declared-empty plans skip exactly as merge does (warn and
        // write nothing): omit the section instead of surfacing a
        // normalization-only heading change the merge would never make.
        if plan.added.is_empty()
            && plan.modified.is_empty()
            && plan.removed.is_empty()
            && plan.renamed.is_empty()
        {
            applied.insert(document.tree_path.clone(), None);
            continue;
        }
        let (_, _, contract) =
            resolve_doc_binding(&context.structure, &document.artifact_id)
                .map_err(|error| refused(error.to_string()))?;
        for address in delta_addresses(&plan) {
            check_address_against_contract(contract, &address)
                .map_err(|error| refused(error.to_string()))?;
        }
        let target_body = match read_target_body(&context.root, target_path) {
            Ok(TargetRead::Body(content)) => {
                Some(crate::provenance::split_document(&content).1.to_string())
            },
            Ok(TargetRead::Absent) => None,
            Ok(TargetRead::NonFile) => {
                return Err(refused(
                    "target is occupied by a non-file".to_string(),
                ));
            },
            Err(error) => {
                return Err(refused(format!(
                    "confined target read failed: {error}"
                )));
            },
        };
        // Unsupported native shapes refuse the whole diff exactly
        // as merge planning refuses them (declared-empty plans
        // already omitted above): interpreting operations against
        // a delta-operation container would twin or silently drop
        // blocks the normalized reader cannot see.
        if let Some(body) = target_body.as_deref()
            && let Some(container) =
                crate::grammar::structural_delta_container(body)
        {
            return Err(refused(format!(
                "unsupported target shape: native target carries \
                 structural delta-operation container `## {container}` \
                 instead of `## Requirements`"
            )));
        }
        let fallback = target_path
            .rsplit('/')
            .next()
            .and_then(|file| file.strip_suffix(".md"))
            .unwrap_or(target_path);
        let applied_doc = plan_delta_merge_with_plan(
            &MarkdownFormat,
            &document.content,
            &plan,
            &MarkdownFormat,
            target_body.as_deref(),
            fallback,
            false,
        )
        .map_err(|failure| refused(failure.message()))?;
        applied.insert(
            document.tree_path.clone(),
            if applied_doc.skipped {
                None
            } else {
                Some(AppliedSection {
                    baseline: target_body.clone(),
                    body: applied_doc.body,
                })
            },
        );
    }
    Ok(applied)
}
