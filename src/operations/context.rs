use std::path::PathBuf;

use crate::changes::{
    META_NOTE, change_folder, parse_meta_note, validate_change_id,
};
use crate::configuration::{Configuration, load_configuration};
use crate::rendering::render_documents;
use crate::structures::{Structure, resolve_structure};

use super::OperationError;

/// Resolved context shared by operations that read a change from the
/// notebook filesystem (render, merge, validate): the effective
/// notebook and project roots, loaded configuration, the resolved
/// structure holding every binding, and the change's rendered
/// document list.
pub(crate) struct ChangeContext {
    pub(crate) notebook_name: String,
    pub(crate) root: PathBuf,
    pub(crate) configuration: Configuration,
    pub(crate) folder: String,
    pub(crate) change_directory: PathBuf,
    pub(crate) structure: Structure,
    pub(crate) documents: Vec<crate::rendering::RenderedDocument>,
}

/// Resolves the shared operation preamble: validates the change id,
/// resolves the notebook and project root, loads configuration,
/// locates the change directory, and renders the change's documents
/// in memory per its meta-note schema.
///
/// # Errors
///
/// Returns [`OperationError::ChangeNotFound`] when the change
/// namespace is absent, and notebook, configuration, schema, or IO
/// errors otherwise.
pub(crate) async fn load_change_context(
    client: &nb_api::NbClient,
    notebook: Option<&str>,
    proposal_id: &str,
) -> Result<ChangeContext, OperationError> {
    validate_change_id(proposal_id)?;
    let notebook_name = resolve_notebook_name(notebook)?;
    let root = project_root();
    let configuration = load_configuration(&root)?;
    let folder = change_folder(proposal_id);
    // Missing-notebook lifecycle (pinned per entry point): reads
    // never create a notebook; an absent notebook means the
    // proposal namespace is absent, reported as such instead of
    // a raw nb-api NotFound. Other failures propagate.
    let notebook_root = match client
        .show_notebook_path(Some(notebook_name.as_str()))
        .await
    {
        Ok(root) => root,
        Err(nb_api::NbError::NotFound { .. }) => {
            return Err(OperationError::ChangeNotFound {
                notebook: notebook_name,
                proposal_id: proposal_id.to_string(),
            });
        },
        Err(error) => return Err(error.into()),
    };
    let change_directory = notebook_root.join(&folder);
    if !change_directory.is_dir() {
        return Err(OperationError::ChangeNotFound {
            notebook: notebook_name,
            proposal_id: proposal_id.to_string(),
        });
    }
    super::helpers::refuse_mixed_layout(&change_directory)?;
    let metadata = read_metadata(&change_directory)?;
    // Structures own the live workflow: the selected structure is
    // resolved from actual metadata and configuration (persisted
    // `nbspec-default` names resolve to the embedded default; unknown
    // names refuse), and rendering plans from its bindings directly.
    let structure =
        resolve_structure(Some(&metadata.structure), &configuration)?;
    let documents = render_documents(&change_directory, &folder, &structure)?;
    Ok(ChangeContext {
        notebook_name,
        root,
        configuration,
        folder,
        change_directory,
        structure,
        documents,
    })
}

/// Resolves the effective notebook for an operation: the explicit
/// argument, or the Git-derived project notebook. Operations pass the
/// resolved name to every client call rather than deferring to the
/// client's configured default, which [`nb_api::NbClient`] does not
/// expose; an effective-default getter in nb-api would allow deferring
/// instead.
pub(crate) fn resolve_notebook_name(
    notebook: Option<&str>,
) -> Result<String, OperationError> {
    notebook
        .map(String::from)
        .or_else(nb_api::derive_git_notebook_name)
        .ok_or(OperationError::NotebookUnresolved)
}

/// Builds the nb-api client configuration shared by the CLI, the
/// MCP server, and tests. Notebook store resolution is nb-api's
/// domain and is taken as-is (resolver-default precedence):
/// an rc assignment may override the `NB_DIR` seed exactly as
/// real `nb` behaves. No app-level precedence pin, probe, or
/// validation is layered on top; the resolver is the single
/// authoritative reader of the active rc. The one shim lives
/// in the executable entry point (see the `nbspec` binary),
/// which absolutizes a relative explicit `NB_DIR` before the
/// runtime starts.
pub fn pinned_nb_config(notebook: Option<String>) -> nb_api::Config {
    nb_api::Config {
        notebook,
        ..nb_api::Config::default()
    }
}

/// Resolves the project repository root, falling back to the current
/// directory outside a Git repository.
pub(crate) fn project_root() -> PathBuf {
    nb_api::git_rev_parse(&["--show-toplevel"])
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Reads and parses a change's meta note from the notebook
/// filesystem.
pub(crate) fn read_metadata(
    change_directory: &std::path::Path,
) -> Result<crate::changes::ChangeMetadata, OperationError> {
    let path = change_directory.join(format!("{META_NOTE}.md"));
    let content = std::fs::read_to_string(&path)
        .map_err(|source| OperationError::NoteRead { path, source })?;
    Ok(parse_meta_note(&content)?)
}

/// Resolves the scratch destination for a change's rendered tree:
/// the configured scratch directory, or the platform cache directory,
/// namespaced by notebook and change so renders never collide.
pub(crate) fn render_destination(
    configuration: &Configuration,
    notebook_name: &str,
    proposal_id: &str,
) -> PathBuf {
    use approots::{DirectoryClass, platform_root};
    /// Render segment beneath the platform cache root. Matches the
    /// legacy `directories::ProjectDirs` layout, where only Windows
    /// nests an extra class word.
    #[cfg(windows)]
    const RENDERS_SUFFIX: &[&str] = &["cache", "renders"];
    #[cfg(not(windows))]
    const RENDERS_SUFFIX: &[&str] = &["renders"];
    let base = configuration.scratch_directory.clone().unwrap_or_else(|| {
        platform_root("nbspec", DirectoryClass::Cache)
            .and_then(|root| root.join(RENDERS_SUFFIX))
            .map(|root| root.path)
            .unwrap_or_else(|_| {
                PathBuf::from(".auxiliary/temporary/nbspec/renders")
            })
    });
    base.join(notebook_name).join(proposal_id)
}
