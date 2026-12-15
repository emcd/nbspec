use nb_api::NbClient;
use serde_json::json;

use crate::interchange::export::render_tasks_md;
use crate::rendering::{complete_change_diff, write_tree};

use super::context::{load_change_context, render_destination};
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
/// tooling. The repository working tree is never modified either
/// way.
///
/// # Errors
///
/// Returns [`super::OperationError::ChangeNotFound`] when the change
/// namespace is absent, and notebook, configuration, schema, or IO
/// errors otherwise.
pub async fn render(
    client: &NbClient,
    notebook: Option<&str>,
    change_id: &str,
    diff: bool,
) -> OperationResult {
    let context = load_change_context(client, notebook, change_id).await?;
    if diff {
        let tasks_content = read_work_note(&context.change_directory)
            .map(|work| render_tasks_md(&work));
        let text = complete_change_diff(
            &context.documents,
            &context.root,
            change_id,
            tasks_content.as_deref(),
        )?;
        let lines = text.lines().count();
        let structured = json!({
            "change_id": change_id,
            "format": "diff",
            "lines": lines,
        });
        return Ok(OperationOutcome::new(text, structured));
    }
    let destination = render_destination(
        &context.configuration,
        &context.notebook_name,
        change_id,
    );
    write_tree(&context.documents, &destination)?;
    let text = format!(
        "Rendered {count} documents of change {change_id} to {destination}.",
        count = context.documents.len(),
        destination = destination.display(),
    );
    let structured = json!({
        "change_id": change_id,
        "format": "tree",
        "documents_count": context.documents.len(),
        "destination": destination.display().to_string(),
    });
    Ok(OperationOutcome::new(text, structured))
}
