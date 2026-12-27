use std::collections::HashMap;

use nb_api::NbClient;
use serde_json::json;

use crate::delta_apply::{
    check_delta_coherence_with, plan_delta_merge_with_plan,
};
use crate::extension::{ExtensionFormat, ParserExtension};
use crate::format::StorageFormat;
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
use super::helpers::{
    LazyRegistry, bind_storage_side, read_work_note, storage_driver_conflict,
};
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
/// tooling. Differential parts show applied results through
/// their bound storage formats (see [`applied_preview_bodies`]);
/// nbspec itself never modifies the repository working tree,
/// though a bound parser launched under grant is a trusted
/// executable outside a filesystem sandbox.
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

/// Computes applied preview results for differential documents
/// with merge targets, keyed by tree path: `Some(section)` carries
/// the confined-read baseline alongside the applied body so
/// formatting never reopens the target; `None` means merge would
/// skip the document (vacuous absent-target plans and
/// declared-empty plans alike). Each side binds independently
/// through merge preflight (a side with no driver parses natively;
/// a selected driver must be registered and granted). Static
/// preflight runs per document in rendered order — driver
/// resolution and conflicts, binding, launch-free coherence —
/// with the registry loading lazily at the first document that
/// needs it, so the first failure in rendered order within the
/// static phase refuses the whole diff launching nothing.
/// Parsing, contract addresses, confined target reads, and
/// no-overwrite application then run per document under the bound
/// formats, with no validator launched and no review,
/// ownership/drift, or strict policy enforced.
fn applied_preview_bodies(
    context: &ChangeContext,
) -> Result<HashMap<String, Option<AppliedSection>>, RenderError> {
    struct Pending<'a> {
        document: &'a crate::rendering::RenderedDocument,
        parser_delta: Option<ParserExtension>,
        parser_target: Option<ParserExtension>,
    }
    let mut pending: Vec<Pending<'_>> = Vec::new();
    let mut registry = LazyRegistry::default();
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
        let (part_driver, part_arguments) =
            resolve_part_storage(&context.structure, part)
                .map_err(|error| refused(error.to_string()))?;
        let (artifact_driver, artifact_arguments) =
            resolve_artifact_storage(&context.structure, artifact)
                .map_err(|error| refused(error.to_string()))?;
        if let Some(conflict) =
            storage_driver_conflict(&part_driver, &artifact_driver)
        {
            return Err(refused(conflict));
        }
        let interpretation = crate::structure_layout::contract_for(
            &context.structure,
            &artifact.contract,
        )
        .map_or("", |contract| contract.interpretation.as_str());
        let mut bind_side =
            |driver: &Option<String>,
             arguments: &std::collections::HashMap<String, String>|
             -> Result<Option<ParserExtension>, RenderError> {
                if driver.is_none() {
                    return Ok(None);
                }
                let (extensions, trust) = registry
                    .get(&context.configuration, &context.root)
                    .map_err(&refused)?;
                bind_storage_side(
                    extensions,
                    trust,
                    driver.clone(),
                    arguments,
                    target_path,
                )
                .map_err(&refused)
            };
        let parser_delta = bind_side(&part_driver, &part_arguments)?;
        let parser_target = bind_side(&artifact_driver, &artifact_arguments)?;
        if interpretation == crate::interpretations::DESIGN_INTERPRETATION
            && parser_delta.is_some() ^ parser_target.is_some()
        {
            return Err(refused(format!(
                "unsupported storage combination for {target_path}: external parser on exactly one side; bind matching grammars on both sides"
            )));
        }
        let native =
            crate::format::native_format_for_interpretation(interpretation);
        if native.is_none()
            && (parser_delta.is_none() || parser_target.is_none())
        {
            return Err(refused(format!(
                "no shipped grammar for interpretation {interpretation:?}; select a storage driver or rename the contract interpretation"
            )));
        }
        let extension = parser_delta.as_ref().map(ExtensionFormat::new);
        let format: &dyn StorageFormat = match &extension {
            Some(bound) => bound,
            None => native.as_deref().expect("checked above"),
        };
        check_delta_coherence_with(format, &document.content)
            .map_err(|failure| refused(failure.message()))?;
        if let Some(message) = format.declaration_diagnostic(&document.content)
        {
            return Err(refused(message));
        }
        pending.push(Pending {
            document,
            parser_delta,
            parser_target,
        });
    }
    // Phase two: parse, address-check, read targets confined, and
    // apply per document under the bound formats.
    let mut applied: HashMap<String, Option<AppliedSection>> = HashMap::new();
    for item in &pending {
        let document = item.document;
        let target_path = document.target_path.as_deref().unwrap_or_default();
        let refused = |reason: String| RenderError::AppliedPreviewRefused {
            path: target_path.to_string(),
            reason,
        };
        let (_, _, contract) =
            resolve_doc_binding(&context.structure, &document.artifact_id)
                .map_err(|error| refused(error.to_string()))?;
        let native = crate::format::native_format_for_interpretation(
            &contract.interpretation,
        );
        if native.is_none()
            && (item.parser_delta.is_none() || item.parser_target.is_none())
        {
            return Err(refused(format!(
                "no shipped grammar for interpretation {:?}; select a storage driver or rename the contract interpretation",
                contract.interpretation
            )));
        }
        let extension_delta =
            item.parser_delta.as_ref().map(ExtensionFormat::new);
        let delta_format: &dyn StorageFormat = match &extension_delta {
            Some(bound) => bound,
            None => native.as_deref().expect("checked above"),
        };
        let extension_target =
            item.parser_target.as_ref().map(ExtensionFormat::new);
        let target_format: &dyn StorageFormat = match &extension_target {
            Some(bound) => bound,
            None => native.as_deref().expect("checked above"),
        };
        let plan =
            delta_format
                .parse_delta(&document.content)
                .map_err(|named| {
                    refused(format!("{}: {}", named.extension, named.failure))
                })?;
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
        // as merge planning refuses them, on native targets only:
        // interpreting operations against a delta-operation
        // container would twin or silently drop blocks the
        // normalized reader cannot see.
        let unsupported = target_body.as_deref().and_then(|body| {
            crate::section_grammar::unsupported_shape_message(
                target_format.format_name(),
                body,
            )
        });
        if let Some(shape) = unsupported {
            return Err(refused(format!("unsupported target shape: {shape}")));
        }
        let fallback = target_path
            .rsplit('/')
            .next()
            .and_then(|file| file.strip_suffix(".md"))
            .unwrap_or(target_path);
        let applied_doc = plan_delta_merge_with_plan(
            delta_format,
            &document.content,
            &plan,
            target_format,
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
