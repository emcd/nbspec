use nb_api::{NbClient, NbError};
use serde_json::{Map, Value, json};

use crate::changes::{change_folder, validate_change_id};
use crate::delta_apply::check_delta_coherence_with;
use crate::extension::{ExtensionFormat, ParserExtension};
use crate::format::StorageFormat;
use crate::interpretations::primary_unit_descriptor;
use crate::merge_targets::target_status_with_structure;
use crate::rendering::{RenderedDocument, render_documents};
use crate::structure_binding::{resolve_doc_binding, resolve_part_storage};
use crate::structure_layout::{
    authoring_order, namespace_folders, namespace_notes,
};
use crate::structures::{PartMode, Structure};
use crate::worknotes::WorkChecklist;

use super::context::{load_change_context, project_root};
use super::helpers::{
    artifact_has_content, bind_storage_side, folder_listing, load_metadata,
    metadata_summary, read_work_note, render_work_checklist, show_note_source,
    structure_for,
};
use super::{OperationError, OperationOutcome, OperationResult};

/// Displays change status: the meta summary, artifact readiness
/// against the structure `requires` graph, `work` todo progress,
/// and drift; `include_contents` additionally includes root
/// artifact note contents and per-artifact-folder listings.
///
/// # Errors
///
/// Returns notebook access errors and meta note parse failures.
pub async fn display_status(
    client: &NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
    include_contents: bool,
) -> OperationResult {
    validate_change_id(proposal_id)?;
    let notebook_name = super::context::resolve_notebook_name(notebook)?;
    let notebook = Some(notebook_name.as_str());
    let folder = change_folder(proposal_id);
    let metadata = load_metadata(client, &folder, notebook).await?;
    let structure = structure_for(&metadata)?;

    let mut output = metadata_summary(&metadata);
    if include_contents {
        for note in namespace_notes(&structure, proposal_id)? {
            let selector = format!("{folder}/{note}.md");
            let body = match client
                .show_note(
                    nb_api::NoteTarget::selector(selector.clone()),
                    notebook,
                )
                .await
            {
                Ok(show) => show_note_source(&show)
                    .unwrap_or_else(|error| format!("(unreadable: {error})")),
                Err(NbError::NotFound { .. }) => "(missing)".to_string(),
                Err(error) => format!("(unreadable: {error})"),
            };
            output.push_str(&format!("\n## {note}\n\n{body}\n"));
        }
    }
    output.push_str("\n## artifacts\n\n");
    let mut authored: Vec<&str> = Vec::new();
    let mut artifact_states: Vec<Value> = Vec::new();
    for artifact in authoring_order(&structure) {
        let content_result = artifact_has_content(
            client,
            &folder,
            &structure,
            &artifact.class_id,
            notebook,
        )
        .await;
        let unmet: Vec<&str> = artifact
            .requires
            .iter()
            .map(String::as_str)
            .filter(|dependency| !authored.contains(dependency))
            .collect();
        let state = match &content_result {
            Ok(true) => {
                authored.push(artifact.class_id.as_str());
                "authored".to_string()
            },
            Ok(false) if unmet.is_empty() => "ready to author".to_string(),
            Ok(false) => format!("blocked on {}", unmet.join(", ")),
            Err(msg) => format!("unreadable: {msg}"),
        };
        output.push_str(&format!("- {}: {state}\n", artifact.class_id));
        let mut entry = Map::new();
        entry.insert(
            "id".to_string(),
            Value::String(artifact.class_id.clone()),
        );
        entry.insert("state".to_string(), Value::String(state));
        if !unmet.is_empty() {
            entry.insert(
                "blocked_on".to_string(),
                Value::Array(
                    unmet
                        .iter()
                        .map(|s| Value::String(s.to_string()))
                        .collect(),
                ),
            );
        }
        artifact_states.push(Value::Object(entry));
    }
    if include_contents {
        for subfolder in namespace_folders(&structure, proposal_id)? {
            let listing = folder_listing(
                client,
                &format!("{folder}/{subfolder}"),
                notebook,
            )
            .await;
            let listing_text =
                listing.unwrap_or_else(|msg| format!("(unreadable: {msg})"));
            output.push_str(&format!("\n## {subfolder}/\n\n{listing_text}\n"));
        }
    }

    output.push_str("\n## tasks\n\n");
    let change_directory = client
        .show_notebook_path(notebook)
        .await?
        .join(change_folder(proposal_id));
    let work_summary = work_summary(&change_directory);
    let work_structured = match &work_summary {
        WorkSummary::Checklist(checklist) => {
            let (complete, total) = checklist.progress();
            json!({ "complete": complete, "total": total })
        },
        WorkSummary::Missing => {
            json!({ "complete": 0, "total": 0, "missing": true })
        },
        WorkSummary::ParseError(message) => {
            json!({ "complete": 0, "total": 0, "parse_error": message })
        },
    };
    output.push_str(&render_work_report(&work_summary));

    output.push_str("\n## review\n\n");
    let (review_text, review_structured) =
        super::review::review_report(&change_directory, &folder, &structure);
    output.push_str(&review_text);

    output.push_str("\n## drift\n\n");
    let drift_lines = drift_report_lines(
        &change_directory,
        &folder,
        &structure,
        proposal_id,
    )?;
    output.push_str(&drift_lines.text);
    let structured_drift: Vec<Value> = drift_lines
        .items
        .iter()
        .map(|item| {
            json!({
                "path": item.path,
                "status": item.status,
            })
        })
        .collect();

    let mut structured = Map::new();
    structured.insert(
        "proposal_id".to_string(),
        Value::String(metadata.proposal_id.clone()),
    );
    structured.insert(
        "title".to_string(),
        metadata
            .title
            .as_ref()
            .map(|t| Value::String(t.clone()))
            .unwrap_or(Value::Null),
    );
    structured.insert(
        "status".to_string(),
        Value::String(metadata.status.to_string()),
    );
    structured.insert(
        "structure".to_string(),
        Value::String(metadata.structure.clone()),
    );
    structured.insert(
        "notebook".to_string(),
        Value::String(metadata.notebook.clone()),
    );
    structured.insert("review".to_string(), review_structured);
    structured.insert(
        "updated_at".to_string(),
        Value::String(metadata.updated_at.to_string()),
    );
    structured.insert("artifacts".to_string(), Value::Array(artifact_states));
    structured.insert("work".to_string(), work_structured);
    structured.insert("drift".to_string(), Value::Array(structured_drift));

    Ok(OperationOutcome::new(output, Value::Object(structured)))
}

/// Pre-split name for the status operation, kept so the original
/// `operations::display::display` path retains its signature and
/// status semantics.
pub use self::display_status as display;

/// Displays the authoring instruction for one proposal part of a
/// change, resolved live from the change's structure through the
/// declared `source` pairing. An unpaired part (no artifact sources
/// it) succeeds with an explicit no-instruction notice and null
/// guidance fields; an unknown part class-id refuses.
///
/// # Errors
///
/// Returns notebook access errors, meta parse failures, and an
/// invalid-argument refusal naming an unknown proposal part.
pub async fn display_instructions(
    client: &NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
    part_id: &str,
) -> OperationResult {
    validate_change_id(proposal_id)?;
    let notebook_name = super::context::resolve_notebook_name(notebook)?;
    let notebook = Some(notebook_name.as_str());
    let folder = change_folder(proposal_id);
    let metadata = load_metadata(client, &folder, notebook).await?;
    let structure = structure_for(&metadata)?;
    let Some(part) = structure
        .proposal_parts
        .iter()
        .find(|part| part.class_id == part_id)
    else {
        let known: Vec<&str> = structure
            .proposal_parts
            .iter()
            .map(|part| part.class_id.as_str())
            .collect();
        return Err(OperationError::InvalidArgument(format!(
            "unknown proposal-part class-id {part_id:?}; known parts: {}",
            known.join(", ")
        )));
    };
    let paired = structure.artifacts.iter().find(|artifact| {
        artifact.source.as_deref().unwrap_or(&artifact.class_id)
            == part.class_id
    });
    let text = match paired {
        Some(artifact) => {
            // Declared text is returned verbatim: leading
            // indentation can be meaningful Markdown (indented
            // code blocks), so trimming belongs only to the
            // load-time blank check.
            let instruction =
                artifact.instruction.as_deref().unwrap_or_default();
            match artifact.description.as_deref() {
                Some(description) => {
                    format!("## {part_id}\n\n{description}\n\n{instruction}\n")
                },
                None => format!("## {part_id}\n\n{instruction}\n"),
            }
        },
        None => format!(
            "## {part_id}\n\n(no instruction declared for proposal part {part_id})\n"
        ),
    };
    let structured = match paired {
        Some(artifact) => json!({
            "proposal_id": metadata.proposal_id,
            "part_id": part.class_id,
            "artifact_id": artifact.class_id,
            "description": artifact.description,
            "instruction": artifact.instruction,
            "requires": artifact.requires,
        }),
        None => json!({
            "proposal_id": metadata.proposal_id,
            "part_id": part.class_id,
            "artifact_id": null,
            "description": null,
            "instruction": null,
            "requires": [],
        }),
    };
    Ok(OperationOutcome::new(text, structured))
}

/// Reports the merge-target status of every durable document for
/// `display`. Returns both a text rendering and a typed list of
/// `(path, status)` items so the structured payload does not have to
/// scrape the text.
fn drift_report_lines(
    change_directory: &std::path::Path,
    folder: &str,
    structure: &Structure,
    proposal_id: &str,
) -> Result<DriftReportLines, OperationError> {
    let root = project_root();
    let documents = match render_documents(change_directory, folder, structure)
    {
        Ok(documents) => documents,
        Err(error) => {
            return Ok(DriftReportLines {
                text: format!("cannot compute drift: {error}\n"),
                items: Vec::new(),
            });
        },
    };
    let mut items: Vec<DriftItem> = Vec::new();
    let mut text = String::new();
    for document in &documents {
        let Some(target_path) = &document.target_path else {
            continue;
        };
        let status = target_status_with_structure(
            document,
            &root,
            proposal_id,
            structure,
        )?;
        let status_text = status.to_string();
        text.push_str(&format!("- {target_path}: {status_text}\n"));
        items.push(DriftItem {
            path: target_path.clone(),
            status: status_text,
        });
    }
    if text.is_empty() {
        text.push_str("no durable documents with merge targets yet\n");
    }
    Ok(DriftReportLines { text, items })
}

#[derive(Debug)]
struct DriftReportLines {
    text: String,
    items: Vec<DriftItem>,
}

#[derive(Debug)]
struct DriftItem {
    path: String,
    status: String,
}

/// Categorizes what `work_report` should render for a given change
/// directory. The display path needs both a typed summary (for the
/// structured payload) and a text rendering (for the status
/// view with contents); parsing the text back out is fragile.
enum WorkSummary {
    Checklist(WorkChecklist),
    Missing,
    ParseError(String),
}

/// Reads the work todo note and returns a typed summary without
/// rendering any text.
fn work_summary(change_directory: &std::path::Path) -> WorkSummary {
    let Some(content) = read_work_note(change_directory) else {
        return WorkSummary::Missing;
    };
    match crate::worknotes::parse_work_note(&content) {
        Ok(checklist) => WorkSummary::Checklist(checklist),
        Err(error) => WorkSummary::ParseError(error.to_string()),
    }
}

/// Renders the text form of a `WorkSummary`. Kept separate from
/// `work_summary` so callers needing structured data only can stop
/// at `work_summary` without paying for text formatting.
fn render_work_report(summary: &WorkSummary) -> String {
    match summary {
        WorkSummary::Checklist(checklist) => render_work_checklist(checklist),
        WorkSummary::Missing => "(no tasks todo note found)\n".to_string(),
        WorkSummary::ParseError(message) => format!("{message}\n"),
    }
}

/// One participating document prepared for the differences view:
/// its delta-side storage selection, resolved before any launch.
struct PendingDifference<'a> {
    document: &'a RenderedDocument,
    interpretation: String,
    driver: Option<String>,
    arguments: std::collections::HashMap<String, String>,
    parser: Option<ParserExtension>,
}

/// Refusal for a participating document that cannot be prepared or
/// parsed, naming the document in every case.
fn difference_refusal(
    document: &RenderedDocument,
    reason: &str,
) -> OperationError {
    OperationError::InvalidArgument(format!(
        "differences refused for {}: {reason}",
        document.tree_path
    ))
}

/// Reports the structured differential breakdown of a proposal:
/// per participating rendered document (differential mode whose
/// contract interpretation declares primary units), the delta
/// operations its bound storage format parses. Binding is
/// delta-side only — the artifact side never participates and no
/// merge target is opened. Every participating binding and
/// launch-free coherence check resolves before the first parser
/// launch; `--document` narrows that set to one document after the
/// proposal has loaded and rendered. Selection by exact `--unit`
/// name operates at unit level only.
///
/// # Errors
///
/// Returns notebook, configuration, and structure errors from
/// loading the proposal, invalid-argument refusals for unknown or
/// ambiguous selections, and per-document refusals naming the
/// document when binding, coherence, or parsing fails.
pub async fn display_differences(
    client: &NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
    document: Option<&str>,
    unit: Option<&str>,
    names_only: bool,
) -> OperationResult {
    let context = load_change_context(client, notebook, proposal_id).await?;
    let mut participating: Vec<&RenderedDocument> = Vec::new();
    for rendered in &context.documents {
        let (_, part, contract) =
            resolve_doc_binding(&context.structure, &rendered.artifact_id)
                .map_err(|error| {
                    difference_refusal(
                        rendered,
                        &format!("cannot resolve binding: {error}"),
                    )
                })?;
        if part.mode == PartMode::Differential
            && primary_unit_descriptor(&contract.interpretation).is_some()
        {
            participating.push(rendered);
        }
    }
    let selected: Vec<&RenderedDocument> = match document {
        Some(wanted) => {
            let matched: Vec<&RenderedDocument> = participating
                .iter()
                .copied()
                .filter(|rendered| rendered.tree_path == wanted)
                .collect();
            if matched.is_empty() {
                let known = participating
                    .iter()
                    .map(|rendered| rendered.tree_path.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let known = if known.is_empty() {
                    "(none)".to_string()
                } else {
                    known
                };
                return Err(OperationError::InvalidArgument(format!(
                    "unknown document {wanted:?}; participating \
                     documents: {known}"
                )));
            }
            matched
        },
        None => participating,
    };
    let mut pending: Vec<PendingDifference<'_>> = Vec::new();
    for rendered in selected {
        let (_, part, contract) =
            resolve_doc_binding(&context.structure, &rendered.artifact_id)
                .map_err(|error| {
                    difference_refusal(
                        rendered,
                        &format!("cannot resolve binding: {error}"),
                    )
                })?;
        let (driver, arguments) =
            resolve_part_storage(&context.structure, part).map_err(
                |error| {
                    difference_refusal(
                        rendered,
                        &format!("cannot resolve storage selection: {error}"),
                    )
                },
            )?;
        pending.push(PendingDifference {
            document: rendered,
            interpretation: contract.interpretation.clone(),
            driver,
            arguments,
            parser: None,
        });
    }
    // Registries load lazily at the first external document:
    // native-only proposals never consult them, and a registry
    // failure attributes to that document, in rendered order.
    let mut registry = crate::operations::helpers::LazyRegistry::default();
    // Phase one: bind and coherence-check every participating
    // document before the first launch. Any failure refuses the
    // whole view naming the first failing document in rendered
    // order, launching nothing.
    for item in &mut pending {
        if item.driver.is_some() {
            let (extensions, trust) = registry
                .get(&context.configuration, &context.root)
                .map_err(|reason| {
                    difference_refusal(item.document, &reason)
                })?;
            item.parser = bind_storage_side(
                extensions,
                trust,
                item.driver.clone(),
                &item.arguments,
                &item.document.tree_path,
            )
            .map_err(|reason| difference_refusal(item.document, &reason))?;
        }
        let native = crate::format::native_format_for_interpretation(
            &item.interpretation,
        );
        if item.parser.is_none() && native.is_none() {
            return Err(difference_refusal(
                item.document,
                &format!(
                    "no shipped grammar for interpretation {:?}",
                    item.interpretation
                ),
            ));
        }
        let extension = item.parser.as_ref().map(ExtensionFormat::new);
        let format: &dyn StorageFormat = match &extension {
            Some(bound) => bound,
            None => native.as_deref().expect("checked above"),
        };
        check_delta_coherence_with(format, &item.document.content).map_err(
            |failure| difference_refusal(item.document, &failure.message()),
        )?;
    }
    // Phase two: parse operation plans through the bound formats
    // and compose entries in rendered document order.
    let mut entries: Vec<Value> = Vec::new();
    for item in &pending {
        let native = crate::format::native_format_for_interpretation(
            &item.interpretation,
        );
        let extension = item.parser.as_ref().map(ExtensionFormat::new);
        let format: &dyn StorageFormat = match &extension {
            Some(bound) => bound,
            None => native.as_deref().expect("checked in phase one"),
        };
        let plan =
            format
                .parse_delta(&item.document.content)
                .map_err(|named| {
                    difference_refusal(
                        item.document,
                        &format!("{}: {}", named.extension, named.failure),
                    )
                })?;
        for requirement in &plan.added {
            entries.push(unit_entry(
                item.document,
                "added",
                requirement,
                names_only,
            ));
        }
        for requirement in &plan.modified {
            entries.push(unit_entry(
                item.document,
                "modified",
                requirement,
                names_only,
            ));
        }
        for name in &plan.removed {
            entries.push(json!({
                "document": item.document.tree_path,
                "target": item.document.target_path,
                "operation": "removed",
                "unit_name": name,
            }));
        }
        for rename in &plan.renamed {
            entries.push(json!({
                "document": item.document.tree_path,
                "target": item.document.target_path,
                "operation": "renamed",
                "from": rename.from,
                "to": rename.to,
            }));
        }
    }
    if let Some(wanted) = unit {
        entries = select_unit(entries, wanted, document)?;
    }
    let count = entries.len();
    let text = render_differences_text(proposal_id, &entries, names_only);
    let structured = json!({
        "proposal_id": proposal_id,
        "difference_count": count,
        "differences": entries,
    });
    Ok(OperationOutcome::new(text, structured))
}

/// Builds one added/modified entry from a parsed requirement.
fn unit_entry(
    document: &RenderedDocument,
    operation: &str,
    requirement: &crate::grammar::Requirement,
    names_only: bool,
) -> Value {
    let mut entry = json!({
        "document": document.tree_path,
        "target": document.target_path,
        "operation": operation,
        "unit_name": requirement.name,
    });
    if !names_only {
        entry["text"] = json!(requirement.text);
        entry["raw"] = json!(requirement.raw);
        entry["nested_units"] = json!(
            requirement
                .scenarios
                .iter()
                .map(|scenario| json!({
                    "name": scenario.name,
                    "body": scenario.body,
                }))
                .collect::<Vec<_>>()
        );
    }
    entry
}

/// Narrows entries to the exact unit name. An unmatched name
/// refuses naming it; a name matching entries in more than one
/// document refuses naming the candidate documents unless
/// `--document` already narrowed the set.
fn select_unit(
    entries: Vec<Value>,
    wanted: &str,
    document: Option<&str>,
) -> Result<Vec<Value>, OperationError> {
    let matches: Vec<Value> = entries
        .into_iter()
        .filter(|entry| {
            entry.get("unit_name").and_then(Value::as_str) == Some(wanted)
                || entry.get("from").and_then(Value::as_str) == Some(wanted)
                || entry.get("to").and_then(Value::as_str) == Some(wanted)
        })
        .collect();
    if matches.is_empty() {
        let scope = match document {
            Some(name) => format!(" in document {name:?}"),
            None => String::new(),
        };
        return Err(OperationError::InvalidArgument(format!(
            "no difference names unit {wanted:?}{scope}"
        )));
    }
    if document.is_none() {
        let mut documents: Vec<&str> = Vec::new();
        for entry in &matches {
            let name =
                entry.get("document").and_then(Value::as_str).unwrap_or("");
            if !documents.contains(&name) {
                documents.push(name);
            }
        }
        if documents.len() > 1 {
            return Err(OperationError::InvalidArgument(format!(
                "unit {wanted:?} matches multiple documents: {}; \
                 narrow with --document",
                documents.join(", ")
            )));
        }
    }
    Ok(matches)
}

/// Renders the differences text: entries grouped by document in
/// order, operation lines under each document heading.
fn render_differences_text(
    proposal_id: &str,
    entries: &[Value],
    names_only: bool,
) -> String {
    let mut text = format!(
        "Differences for proposal {proposal_id} ({})\n",
        entries.len()
    );
    if entries.is_empty() {
        text.push_str("\n(no differences)\n");
        return text;
    }
    let mut current: Option<&str> = None;
    for entry in entries {
        let document =
            entry.get("document").and_then(Value::as_str).unwrap_or("");
        if current != Some(document) {
            current = Some(document);
            text.push_str(&format!("\n## {document}"));
            if let Some(target) = entry.get("target").and_then(Value::as_str) {
                text.push_str(&format!(" -> {target}"));
            }
            text.push('\n');
        }
        let operation =
            entry.get("operation").and_then(Value::as_str).unwrap_or("");
        match operation {
            "renamed" => {
                let from =
                    entry.get("from").and_then(Value::as_str).unwrap_or("");
                let to = entry.get("to").and_then(Value::as_str).unwrap_or("");
                text.push_str(&format!("\n- renamed: {from} -> {to}\n"));
            },
            "removed" => {
                let name = entry
                    .get("unit_name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                text.push_str(&format!("\n- removed: {name}\n"));
            },
            _ => {
                let name = entry
                    .get("unit_name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                text.push_str(&format!("\n- {operation}: {name}\n"));
                if !names_only
                    && let Some(raw) = entry.get("raw").and_then(Value::as_str)
                {
                    text.push_str(&format!("\n{raw}\n"));
                }
            },
        }
    }
    text
}
