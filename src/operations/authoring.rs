//! Block-addressed authoring verbs: `add`, `modify`, `remove`,
//! `rename`, and `edit` over differential proposal documents.
//!
//! Each verb addresses one primary unit by rendered tree path and
//! exact unit name, takes the new content in target form, and
//! encodes the delta form itself. Existence, structural-unit,
//! coherence, addressability, and exact-single-entry-effect
//! checks all run on an in-memory splice before one
//! fingerprint-bound notebook transaction commits; pre-commit
//! refusals write nothing on nbspec's side. Format-pair
//! eligibility is static preflight: external delta sides and
//! mixed native-section/external-target pairs refuse before any
//! parser launches.

use nb_api::NbClient;
use serde_json::json;

use crate::format::{DeltaPlan, StorageFormat, TargetUnit};
use crate::grammar::fold_requirement_name;
use crate::section_grammar::is_reserved_section_title;
use crate::structures::PartMode;

use super::authoring_support::{
    check_result_addresses, dest_reserved_elsewhere, edit_replacement,
    map_commit_error, resolve_creation, resolve_edit_entry,
    verify_exact_effect,
};
use super::authoring_text::{
    GrammarKind, LocatedEntry, encode_body, header_line, insert_entry,
    join_pairs, lines_of, locate_entries, rename_lines, splice_pairs,
    split_lines, validate_rationale,
};
use super::bindings::{LazyRegistry, bind_storage_side};
use super::context::{
    load_change_context_at, project_root, resolve_notebook_name,
};
use super::{OperationError, OperationOutcome, OperationResult};
/// The five authoring verbs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthoringVerb {
    /// Create an ADDED entry for a target-absent unit.
    Add,
    /// Create a MODIFIED entry for a target-present unit.
    Modify,
    /// Create a REMOVED entry for a target-present unit.
    Remove,
    /// Create a RENAMED entry for a target-present unit.
    Rename,
    /// Replace the contents of an existing delta entry.
    Edit,
}

impl AuthoringVerb {
    fn operation_label(self) -> &'static str {
        match self {
            Self::Add => "added",
            Self::Modify => "modified",
            Self::Remove => "removed",
            Self::Rename => "renamed",
            Self::Edit => "edited",
        }
    }
}

pub(crate) fn refuse(message: impl Into<String>) -> OperationError {
    OperationError::InvalidArgument(message.into())
}

pub(crate) fn refuse_doc(
    document: &str,
    reason: impl Into<String>,
) -> OperationError {
    refuse(format!(
        "authoring refused for {document}: {}",
        reason.into()
    ))
}

/// Validates a unit or destination name argument: single-line and
/// non-blank after trimming. Returns the trimmed name.
pub fn validate_unit_name(value: &str, label: &str) -> Result<String, String> {
    if value.contains(['\n', '\r']) {
        return Err(format!("{label} must be a single line"));
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} must not be blank"));
    }
    Ok(trimmed.to_string())
}

fn validate_document_path(document: &str) -> Result<String, String> {
    let trimmed = document.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\n', '\r', '\\'])
        || trimmed.starts_with('/')
    {
        return Err(format!(
            "document {document:?} is not a rendered tree path"
        ));
    }
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!(
                "document {document:?} is not a rendered tree path"
            ));
        }
    }
    Ok(trimmed.to_string())
}

/// The target-side format for existence reads and addressability
/// planning: native in-process, or a bound external parser owned
/// for the duration of the call.
enum BoundTarget<'a> {
    Native(Box<dyn StorageFormat + Send>),
    External(crate::extension::ExtensionFormat<'a>),
}

impl BoundTarget<'_> {
    fn as_format(&self) -> &dyn StorageFormat {
        match self {
            Self::Native(format) => format.as_ref(),
            Self::External(format) => format,
        }
    }
}

fn capture_head(
    notebook_path: &std::path::Path,
) -> Result<String, OperationError> {
    crate::retirement::capture_notebook_head(notebook_path).map_err(|error| {
        refuse(format!(
            "cannot bind the authoring write to a notebook revision: {error}"
        ))
    })
}

/// Creates, modifies, removes, renames, or edits one delta entry
/// in a live proposal. See the `authoring-verbs` specification
/// for the full contract.
///
/// # Errors
///
/// Returns [`OperationError::ChangeNotFound`] when the proposal
/// or notebook is absent, and invalid-argument refusals naming
/// the document for every pre-commit check failure. A refused
/// call writes nothing on nbspec's side.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub async fn author(
    client: &NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
    verb: AuthoringVerb,
    document: &str,
    unit: &str,
    body: Option<&str>,
    to: Option<&str>,
) -> OperationResult {
    crate::changes::validate_change_id(proposal_id)?;
    let unit = validate_unit_name(unit, "--unit").map_err(refuse)?;
    let document = validate_document_path(document).map_err(refuse)?;
    let to_name = match to {
        Some(value) => {
            Some(validate_unit_name(value, "--to").map_err(refuse)?)
        },
        None => None,
    };
    // Per-verb argument matrix (edit resolves by entry kind).
    match verb {
        AuthoringVerb::Add | AuthoringVerb::Modify => {
            if to_name.is_some() {
                return Err(refuse(
                    "--to is only accepted with rename or edit",
                ));
            }
            if body.is_none() {
                return Err(refuse(format!(
                    "{} requires a body (--body or --body-file)",
                    verb.operation_label()
                )));
            }
        },
        AuthoringVerb::Remove => {
            if to_name.is_some() {
                return Err(refuse(
                    "--to is only accepted with rename or edit",
                ));
            }
        },
        AuthoringVerb::Rename => {
            if body.is_some() {
                return Err(refuse("rename refuses a body"));
            }
            if to_name.is_none() {
                return Err(refuse("rename requires --to"));
            }
        },
        AuthoringVerb::Edit => {
            if body.is_some() && to_name.is_some() {
                return Err(refuse("edit takes a body or --to, not both"));
            }
        },
    }
    if to_name.as_deref().is_some_and(|value| {
        fold_requirement_name(value) == fold_requirement_name(&unit)
    }) {
        return Err(refuse("--to must differ from --unit"));
    }
    if body.is_some_and(|value| value.trim().is_empty()) {
        return Err(refuse("body must not be blank"));
    }

    let notebook_name = resolve_notebook_name(notebook)?;
    let root = project_root();
    let configuration = crate::configuration::load_configuration(&root)?;
    let notebook_root = match client
        .show_notebook_path(Some(notebook_name.as_str()))
        .await
    {
        Ok(path) => path,
        Err(nb_api::NbError::NotFound { .. }) => {
            return Err(OperationError::ChangeNotFound {
                notebook: notebook_name.clone(),
                proposal_id: proposal_id.to_string(),
            });
        },
        Err(error) => return Err(error.into()),
    };
    // Bind every mapping assumption to the revision captured
    // before enumeration, plus the body fingerprint below.
    let head = capture_head(&notebook_root)?;
    let context = load_change_context_at(
        &notebook_root,
        &configuration,
        &notebook_name,
        proposal_id,
        true,
    )?;
    let structure = &context.structure;

    // Resolve the document: an existing rendered document wins;
    // otherwise the address must invert through a differential
    // part template for creation.
    let rendered = context
        .documents
        .iter()
        .find(|doc| doc.tree_path == document);
    let existing_document = rendered.is_some();
    let (artifact_id, part, contract, source_note, stem) = match rendered {
        Some(doc) => {
            let (_, part, contract) =
                crate::structure_binding::resolve_doc_binding(
                    structure,
                    &doc.artifact_id,
                )
                .map_err(|error| {
                    refuse_doc(
                        &document,
                        format!("cannot resolve binding: {error}"),
                    )
                })?;
            let stem = doc
                .tree_path
                .rsplit('/')
                .next()
                .unwrap_or(&doc.tree_path)
                .trim_end_matches(".md")
                .to_string();
            (
                doc.artifact_id.clone(),
                part,
                contract,
                Some(doc.source_note.clone()),
                stem,
            )
        },
        None => resolve_creation(structure, proposal_id, &document)?,
    };
    if part.mode != PartMode::Differential {
        return Err(refuse_doc(
            &document,
            "part is integral, not differential; authoring verbs \
             operate on differential documents only",
        ));
    }
    let kind = if contract.interpretation
        == crate::interpretations::DESIGN_INTERPRETATION
    {
        GrammarKind::Section
    } else {
        GrammarKind::Requirement
    };
    let artifact = structure
        .artifacts
        .iter()
        .find(|a| a.class_id == artifact_id)
        .ok_or_else(|| {
            refuse_doc(
                &document,
                format!("artifact {artifact_id:?} is not declared"),
            )
        })?;

    // Static format-pair preflight: no registry load, no launch.
    let (delta_driver, _delta_args) =
        crate::structure_binding::resolve_part_storage(structure, part)
            .map_err(|error| {
                refuse_doc(
                    &document,
                    format!("cannot resolve delta storage selection: {error}"),
                )
            })?;
    let (target_driver, target_args) =
        crate::structure_binding::resolve_artifact_storage(
            structure, artifact,
        )
        .map_err(|error| {
            refuse_doc(
                &document,
                format!("cannot resolve target storage selection: {error}"),
            )
        })?;
    if delta_driver.is_some() {
        return Err(refuse_doc(
            &document,
            "delta side selects an external storage format; \
             authoring verbs require a native grammar (hand-author \
             the delta note instead)",
        ));
    }
    if crate::format::native_format_for_interpretation(
        &contract.interpretation,
    )
    .is_none()
    {
        return Err(refuse_doc(
            &document,
            format!(
                "no shipped grammar for interpretation {:?}",
                contract.interpretation
            ),
        ));
    }
    if kind == GrammarKind::Section && target_driver.is_some() {
        return Err(refuse_doc(
            &document,
            "native section delta with an external target format \
             is an unsupported mixed pairing; bind matching \
             grammars on both sides",
        ));
    }

    // Current note snapshot (existing documents) bound to its
    // fingerprint; fragmented bodies refuse.
    let (snapshot_pairs, fingerprint) = match &source_note {
        Some(source) if existing_document => {
            let show = client
                .show_note(
                    nb_api::NoteTarget::path(source),
                    Some(notebook_name.as_str()),
                )
                .await?;
            if !show.body_contiguous {
                return Err(refuse_doc(
                    &document,
                    "source note body is fragmented; refusing to \
                     splice a partial view",
                ));
            }
            let body = crate::operations::helpers::show_note_body(&show)?;
            (split_lines(&body), Some(show.fingerprint))
        },
        // Creation: the source path is resolved but no note
        // exists yet (and none may be read).
        _ => (Vec::new(), None),
    };
    let current_lines = lines_of(&snapshot_pairs);
    let current_text = current_lines.join("\n");
    // The native format is created only now (after the snapshot
    // awaits above) and dropped before the transaction awaits
    // below, keeping this future Send for the MCP dispatch.
    let native = crate::format::native_format_for_interpretation(
        &contract.interpretation,
    )
    .expect("native checked at preflight");
    let plan_before: DeltaPlan = if existing_document {
        native.parse_delta(&current_text).map_err(|failure| {
            refuse_doc(
                &document,
                format!("current note does not parse: {}", failure.failure),
            )
        })?
    } else {
        DeltaPlan::default()
    };

    // Durable target units through the bound target format.
    let target_path = crate::structure_binding::resolve_artifact_target(
        structure,
        &artifact_id,
        proposal_id,
        &document,
    )
    .map_err(|error| {
        refuse_doc(&document, format!("cannot resolve target: {error}"))
    })?;
    // Confined target read (the merge path's reader): symlink
    // ancestors, non-files, and unsupported shapes refuse here,
    // before any parser binding or launch. Provenance is
    // stripped before parsing, as render does.
    let target_body: Option<String> =
        match crate::merge_targets::read_target_body(&root, &target_path) {
            Ok(crate::merge_targets::TargetRead::Body(content)) => {
                Some(crate::provenance::split_document(&content).1.to_string())
            },
            Ok(crate::merge_targets::TargetRead::Absent) => None,
            Ok(crate::merge_targets::TargetRead::NonFile) => {
                return Err(refuse_doc(
                    &document,
                    format!("target {target_path} is occupied by a non-file"),
                ));
            },
            Err(error) => {
                return Err(refuse_doc(
                    &document,
                    format!("confined target read failed: {error}"),
                ));
            },
        };
    // Creation must not collide with an existing durable
    // target owned by another rendered document, nor with an
    // existing source file.
    if !existing_document {
        if context.documents.iter().any(|doc| {
            doc.target_path.as_deref() == Some(target_path.as_str())
        }) {
            return Err(refuse_doc(
                &document,
                format!(
                    "target {target_path} is already owned by another document in this proposal"
                ),
            ));
        }
        if let Some(source) = &source_note {
            let rel = source
                .strip_prefix(&format!("proposals/{proposal_id}/"))
                .unwrap_or(source);
            if context.change_directory.join(rel).exists() {
                return Err(refuse_doc(
                    &document,
                    format!(
                        "source note {rel} already exists; refusing to overwrite it"
                    ),
                ));
            }
        }
    }
    let mut registry = LazyRegistry::default();
    let parser_owned: Option<crate::extension::ParserExtension> =
        match &target_driver {
            Some(driver) => {
                let (extensions, trust) = registry
                    .get(&configuration, &root)
                    .map_err(|reason| refuse_doc(&document, reason))?;
                let parser = bind_storage_side(
                    extensions,
                    trust,
                    Some(driver.clone()),
                    &target_args,
                    &document,
                )
                .map_err(|reason| refuse_doc(&document, reason))?;
                Some(parser.expect("driver selected binds a parser"))
            },
            None => None,
        };
    let target_format: BoundTarget<'_> = match &parser_owned {
        Some(parser) => BoundTarget::External(
            crate::extension::ExtensionFormat::new(parser),
        ),
        None => BoundTarget::Native(
            crate::format::native_format_for_interpretation(
                &contract.interpretation,
            )
            .expect("native checked above"),
        ),
    };
    if let Some(text) = &target_body
        && let Some(shape) = crate::section_grammar::unsupported_shape_message(
            target_format.as_format().format_name(),
            text,
        )
    {
        return Err(refuse_doc(
            &document,
            format!("unsupported target shape: {shape}"),
        ));
    }
    let target_units: Vec<TargetUnit> = match &target_body {
        Some(text) => target_format
            .as_format()
            .parse_target_units(text)
            .map_err(|failure| {
                refuse_doc(
                    &document,
                    format!("target does not parse: {}", failure.failure),
                )
            })?,
        None => Vec::new(),
    };
    let target_exact =
        |name: &str| target_units.iter().any(|u| u.name == name);
    let target_folded = |name: &str| {
        let folded = fold_requirement_name(name);
        target_units
            .iter()
            .any(|u| fold_requirement_name(&u.name) == folded)
    };

    let entries = locate_entries(&current_lines, kind);
    let folded = |name: &str| fold_requirement_name(name);
    // Every delta entry matching a name on either rename side
    // (folded), for unambiguous refusal messages.
    let delta_matches = |name: &str| -> Vec<&LocatedEntry> {
        entries
            .iter()
            .filter(|entry| {
                folded(&entry.name) == folded(name)
                    || entry
                        .to
                        .as_deref()
                        .is_some_and(|to| folded(to) == folded(name))
            })
            .collect()
    };
    let describe = |entry: &LocatedEntry| match &entry.to {
        Some(to) => format!("{} entry {:?} -> {:?}", entry.op, entry.name, to),
        None => format!("{} entry {:?}", entry.op, entry.name),
    };
    if verb != AuthoringVerb::Edit {
        let matches = delta_matches(&unit);
        if matches.len() > 1 {
            let describing = matches
                .iter()
                .map(|entry| describe(entry))
                .collect::<Vec<_>>()
                .join(", ");
            let mut message =
                format!("unit {unit:?} is ambiguous across entries ");
            message.push_str(&format!(
                "({describing}); edit by hand to disambiguate"
            ));
            return Err(refuse_doc(&document, message));
        }
        if let Some(entry) = matches.first() {
            return Err(refuse_doc(
                &document,
                format!(
                    "unit {unit:?} already has a {} entry; use edit \
                     to replace its contents",
                    entry.op
                ),
            ));
        }
        if verb == AuthoringVerb::Rename {
            let dest = to_name.as_deref().expect("checked above");
            let matches = delta_matches(dest);
            if matches.len() > 1 {
                let describing = matches
                    .iter()
                    .map(|entry| describe(entry))
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut message = format!(
                    "destination {dest:?} is ambiguous across entries "
                );
                message.push_str(&format!(
                    "({describing}); edit by hand to disambiguate"
                ));
                return Err(refuse_doc(&document, message));
            }
            if let Some(entry) = matches.first() {
                return Err(refuse_doc(
                    &document,
                    format!(
                        "destination {dest:?} is already reserved by \
                         the existing {} entry for {:?}",
                        entry.op, entry.name
                    ),
                ));
            }
        }
    }
    match verb {
        AuthoringVerb::Add => {
            if target_folded(&unit) {
                return Err(refuse_doc(
                    &document,
                    format!("unit {unit:?} already exists in the target"),
                ));
            }
        },
        AuthoringVerb::Modify | AuthoringVerb::Remove => {
            if !target_exact(&unit) {
                return Err(refuse_doc(
                    &document,
                    format!("unit {unit:?} is absent from the target"),
                ));
            }
        },
        AuthoringVerb::Rename => {
            let dest = to_name.as_deref().expect("checked above");
            if !target_exact(&unit) {
                return Err(refuse_doc(
                    &document,
                    format!("unit {unit:?} is absent from the target"),
                ));
            }
            if target_folded(dest) {
                return Err(refuse_doc(
                    &document,
                    format!(
                        "destination {dest:?} already exists in the target"
                    ),
                ));
            }
            if kind == GrammarKind::Section && is_reserved_section_title(dest)
            {
                return Err(refuse_doc(
                    &document,
                    format!(
                        "destination {dest:?} names a delta operation header"
                    ),
                ));
            }
        },
        AuthoringVerb::Edit => {},
    }

    // Encode the intended entry and splice it in memory.
    let op_label = verb.operation_label();
    let (new_pairs, edited_entry, expected_span, expected_op, expected_name): (
        Vec<(String, String)>,
        Option<LocatedEntry>,
        Vec<String>,
        &'static str,
        String,
    ) = match verb {
        AuthoringVerb::Add | AuthoringVerb::Modify => {
            let body_text = body.ok_or_else(|| {
                refuse(format!(
                    "{} requires a body (--body or --body-file)",
                    verb.operation_label()
                ))
            })?;
            let encoded = encode_body(kind, body_text, &unit)
                .map_err(|m| refuse_doc(&document, m))?;
            (
                insert_entry(&snapshot_pairs, kind, op_label, &encoded),
                None,
                encoded,
                op_label,
                unit.clone(),
            )
        },
        AuthoringVerb::Remove => {
            let mut lines = vec![header_line(kind, &unit)];
            if let Some(rationale) = body {
                lines.extend(
                    validate_rationale(rationale, kind)
                        .map_err(|m| refuse_doc(&document, m))?,
                );
            }
            (
                insert_entry(&snapshot_pairs, kind, op_label, &lines),
                None,
                lines,
                op_label,
                unit.clone(),
            )
        },
        AuthoringVerb::Rename => {
            let lines = rename_lines(
                kind,
                &unit,
                to_name.as_deref().expect("checked above"),
            );
            (
                insert_entry(&snapshot_pairs, kind, op_label, &lines),
                None,
                lines,
                "renamed",
                unit.clone(),
            )
        },
        AuthoringVerb::Edit => {
            let entry = resolve_edit_entry(&entries, &unit, &document)?;
            // Per-operation rechecks against the target.
            match entry.op {
                "added" => {
                    if target_folded(&unit) {
                        return Err(refuse_doc(
                            &document,
                            format!(
                                "unit {unit:?} now exists in the \
                                     target; the preserved ADDED \
                                     entry no longer addresses it"
                            ),
                        ));
                    }
                },
                "modified" | "removed" => {
                    if !target_exact(&unit) {
                        return Err(refuse_doc(
                            &document,
                            format!(
                                "unit {unit:?} is absent from the \
                                     target; the preserved {} entry \
                                     no longer addresses it",
                                entry.op
                            ),
                        ));
                    }
                },
                "renamed" => {
                    let dest = to_name.clone().unwrap_or_else(|| {
                        entry.to.clone().unwrap_or_default()
                    });
                    if !target_exact(&entry.name) {
                        return Err(refuse_doc(
                            &document,
                            format!(
                                "rename source {:?} is absent \
                                     from the target",
                                entry.name
                            ),
                        ));
                    }
                    if target_folded(&dest)
                        || dest_reserved_elsewhere(
                            &entries,
                            entry.start,
                            &dest,
                        )
                    {
                        return Err(refuse_doc(
                            &document,
                            format!(
                                "rename destination {dest:?} is \
                                     already occupied or reserved"
                            ),
                        ));
                    }
                },
                _ => unreachable!("entry ops are exhaustive"),
            }
            let replacement = edit_replacement(
                kind,
                &entry,
                body,
                to_name.as_deref(),
                &unit,
                &document,
            )?;
            (
                splice_pairs(
                    &snapshot_pairs,
                    entry.start,
                    entry.end,
                    &replacement,
                ),
                Some(entry.clone()),
                replacement,
                entry.op,
                entry.name.clone(),
            )
        },
    };
    let result_lines = lines_of(&new_pairs);
    let result_text = result_lines.join("\n");
    let plan_after = native.parse_delta(&result_text).map_err(|failure| {
        refuse_doc(
            &document,
            format!("resulting note does not parse: {}", failure.failure),
        )
    })?;
    native
        .check_delta_coherence(&result_text)
        .map_err(|message| refuse_doc(&document, message))?;
    verify_exact_effect(
        verb,
        kind,
        &plan_before,
        &plan_after,
        &current_lines,
        &result_lines,
        &unit,
        to_name.as_deref(),
        body,
        edited_entry.as_ref(),
        &document,
    )
    .map_err(|reason| refuse_doc(&document, reason))?;
    // The addressed entry in the result must carry exactly the
    // encoded lines the verb intended (content, not just count).
    let result_entries = locate_entries(&result_lines, kind);
    let addressed = result_entries
        .iter()
        .find(|entry| entry.op == expected_op && entry.name == expected_name);
    match addressed {
        Some(entry)
            if result_lines[entry.start..entry.end] == expected_span => {},
        _ => {
            return Err(refuse_doc(
                &document,
                "resulting entry does not carry exactly the intended content",
            ));
        },
    }
    // Strict addressability: every preserved operation must
    // still address the target (no stale removals riding along).
    check_result_addresses(&plan_after, &target_units)
        .map_err(|reason| refuse_doc(&document, reason))?;
    // Addressability: the resulting plan must still plan cleanly
    // against the current target (catches stranded dependents).
    crate::delta_apply::plan_delta_merge_with_plan(
        native.as_ref(),
        &result_text,
        &plan_after,
        target_format.as_format(),
        target_body.as_deref(),
        &stem,
        false,
    )
    .map_err(|failure| {
        refuse_doc(
            &document,
            format!(
                "resulting delta does not address the target: {}",
                failure.message()
            ),
        )
    })?;

    // Commit through one fingerprint- and revision-bound
    // transaction. Formats and the registry are dropped first:
    // they are not needed past this point and keeping them
    // across the awaits would make this future !Send.
    drop(native);
    drop(target_format);
    drop(registry);
    let new_body = join_pairs(&new_pairs);
    let operation_value = match verb {
        AuthoringVerb::Edit => edited_entry
            .as_ref()
            .map(|entry| entry.op)
            .unwrap_or("edited")
            .to_string(),
        other => other.operation_label().to_string(),
    };
    let mut tx = client
        .transaction(Some(notebook_name.as_str()))
        .await
        .map_err(map_commit_error)?;
    tx.assert_revision(&head).map_err(|source| {
        refuse(format!(
            "notebook revision changed since reading ({source}); \
             nothing was written"
        ))
    })?;
    match (&source_note, &fingerprint) {
        (Some(source), Some(fp)) => {
            tx.replace_note_body(
                nb_api::NoteTarget::path(source),
                &new_body,
                fp.clone(),
            )
            .map_err(|source| {
                refuse(format!(
                    "note changed since it was read ({source}); \
                     nothing was written"
                ))
            })?;
        },
        _ => {
            let source =
                source_note.clone().expect("creation source resolved above");
            tx.add_note(&source, Some(&stem), &new_body, &[]).map_err(
                |source| {
                    refuse(format!(
                        "cannot create the delta note ({source}); \
                         nothing was written"
                    ))
                },
            )?;
        },
    }
    tx.commit().await.map_err(map_commit_error)?;
    let text = format!(
        "Wrote {operation} entry {unit:?} in {document} of proposal {proposal_id}.",
        operation = operation_value,
    );
    Ok(OperationOutcome::new(
        text,
        json!({
            "proposal_id": proposal_id,
            "document": document,
            "unit": unit,
            "operation": operation_value,
            "source_note": source_note,
        }),
    ))
}
