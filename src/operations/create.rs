use nb_api::NbClient;
use serde_json::json;

use crate::changes::{
    ChangeMetadata, META_NOTE, PROPOSALS_FOLDER, WORK_NOTE, change_folder,
    render_meta_note, validate_change_id,
};
use crate::configuration::load_configuration;
use crate::structure_layout::{namespace_folders, namespace_notes};
use crate::structures::resolve_structure;

use super::context::{project_root, resolve_notebook_name};
use super::helpers::folder_exists;
use super::{META_TAG, OperationError, OperationOutcome, OperationResult};

/// Creates a change namespace in the project notebook.
///
/// Scaffolds `proposals/<change-id>/` with a populated `meta` note, a
/// `work` todo note, artifact notes, and artifact subfolders per the
/// resolved structure. Writes nothing to the repository working tree.
///
/// # Errors
///
/// Returns [`OperationError::AlreadyExists`] when the namespace is
/// already present, and notebook, schema, or validation errors
/// otherwise.
pub async fn create(
    client: &NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
    title: Option<&str>,
) -> OperationResult {
    validate_change_id(proposal_id)?;
    let notebook_name = resolve_notebook_name(notebook)?;
    let notebook = Some(notebook_name.as_str());
    let configuration = load_configuration(&project_root())?;
    // New namespaces scaffold from the resolved structure: the
    // embedded default with no custom configuration, a named
    // `structures/<name>.toml` file when configuration selects one.
    let structure = resolve_structure(None, &configuration)?;
    let folder = change_folder(proposal_id);

    if folder_exists(client, &folder, notebook).await {
        return Err(OperationError::AlreadyExists(proposal_id.to_string()));
    }

    // Tarball-claimed ids are retired history: recreating them would
    // silently collide with (and later risk overwriting) a shipped
    // record. The check resolves through the configured archive
    // directory, like every other archive path, and fails closed on
    // symlink or non-file occupants.
    let tarball_path = project_root()
        .join(&configuration.archive_directory)
        .join(format!("{proposal_id}.tar.zst"));
    match crate::retirement::read_archive_occupant(&tarball_path)? {
        crate::retirement::ArchiveOccupant::Absent => {},
        crate::retirement::ArchiveOccupant::File(_) => {
            return Err(OperationError::AlreadyExists(
                tarball_path.display().to_string(),
            ));
        },
        crate::retirement::ArchiveOccupant::Invalid(detail) => {
            return Err(crate::retirement::refuse_invalid_occupant(
                &tarball_path,
                &detail,
            ));
        },
    }

    // One transaction materializes the whole namespace under a single
    // checkpoint: the `proposals/` parent root (when missing), the
    // change folder, its artifact subfolders, the meta note, the
    // placeholder notes, and the work todo. Explicit paths are
    // mandatory because nb-api 0.3.0 one-shot `add_note` auto-names
    // (ignoring the title argument for the filename), and the change
    // namespace depends on stable names (`meta.md`, `proposal.md`,
    // `tasks.todo.md`, ...). Enqueueing the parent root here (rather
    // than committing it via a separate `ensure_folder` checkpoint)
    // keeps first-create atomic: a transaction failure rolls back the
    // parent root too, so no durable partial folder or checkpoint
    // survives.
    let proposals_missing =
        !folder_exists(client, PROPOSALS_FOLDER, notebook).await;
    let metadata = ChangeMetadata::new(
        proposal_id,
        title,
        &structure.name,
        &notebook_name,
    )?;
    let mut tx = client.transaction(notebook).await?;
    if proposals_missing {
        tx.add_folder(PROPOSALS_FOLDER)?;
    }
    tx.add_folder(&folder)?;
    // Scaffolding resolves notebook templates for this change and
    // checks confinement before any namespace mutation: resolved
    // paths stay inside the change namespace by construction.
    for subfolder in namespace_folders(&structure, proposal_id)? {
        tx.add_folder(&format!("{folder}/{subfolder}"))?;
    }
    tx.add_note(
        &format!("{folder}/{META_NOTE}.md"),
        Some(META_NOTE),
        &render_meta_note(&metadata)?,
        &[META_TAG.to_string()],
    )?;
    for note in namespace_notes(&structure, proposal_id)? {
        let placeholder = format!("<!-- Draft the {note} here. -->\n");
        tx.add_note(
            &format!("{folder}/{note}.md"),
            Some(&note),
            &placeholder,
            &[],
        )?;
    }
    tx.add_todo(
        &format!("{folder}/{WORK_NOTE}.todo.md"),
        WORK_NOTE,
        Some(&format!("Execution checklist for {proposal_id}.")),
        &[],
        &[META_TAG.to_string()],
    )?;
    tx.commit().await?;

    let text = format!(
        "Created proposal {proposal_id} (structure {structure_name}) under {folder}/ in notebook {notebook_name}.",
        structure_name = structure.name,
    );
    let structured = json!({
        "proposal_id": proposal_id,
        "structure": structure.name,
        "folder": folder,
        "notebook": notebook_name,
    });
    Ok(OperationOutcome::new(text, structured))
}
