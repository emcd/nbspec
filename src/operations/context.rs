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
    pub(crate) metadata: crate::changes::ChangeMetadata,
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
    load_change_context_at(
        &notebook_root,
        &configuration,
        &notebook_name,
        proposal_id,
        false,
    )
}

/// Loads a change context at an already-resolved notebook root
/// with an already-loaded configuration, so enumeration and load
/// can share one resolved namespace (the survey). With
/// `confine`, the candidate directory and RECORD note are
/// inspected without following links and canonicalized against
/// the expected paths before any bytes are read. This is a
/// stable-tree contract: shapes present at inspection are
/// refused, but pathname checks do not bind reads against
/// concurrent namespace mutation. Rendering's own namespace
/// gate then confines artifact reads. Without it, the
/// shipped loader behavior is preserved exactly. `notebook_root`
/// must already be canonical when `confine` is set.
pub(crate) fn load_change_context_at(
    notebook_root: &std::path::Path,
    configuration: &Configuration,
    notebook_name: &str,
    proposal_id: &str,
    confine: bool,
) -> Result<ChangeContext, OperationError> {
    let folder = change_folder(proposal_id);
    let expected_directory = notebook_root.join(&folder);
    let change_directory = if confine {
        confined_change_directory(&expected_directory, proposal_id)?
    } else {
        if !expected_directory.is_dir() {
            return Err(OperationError::ChangeNotFound {
                notebook: notebook_name.to_string(),
                proposal_id: proposal_id.to_string(),
            });
        }
        expected_directory
    };
    super::helpers::refuse_mixed_layout(&change_directory)?;
    let metadata = if confine {
        read_metadata_confined(&change_directory, proposal_id)?
    } else {
        read_metadata(&change_directory)?
    };
    // Structures own the live workflow: the selected structure is
    // resolved from actual metadata and configuration (persisted
    // `nbspec-default` names resolve to the embedded default; unknown
    // names refuse), and rendering plans from its bindings directly.
    let structure =
        resolve_structure(Some(&metadata.structure), configuration)?;
    let documents = if confine {
        crate::rendering::render_documents_confined(
            &change_directory,
            &folder,
            &structure,
        )?
    } else {
        render_documents(&change_directory, &folder, &structure)?
    };
    Ok(ChangeContext {
        notebook_name: notebook_name.to_string(),
        root: project_root(),
        configuration: configuration.clone(),
        folder,
        change_directory,
        metadata,
        structure,
        documents,
    })
}

fn confined_note_read(path: PathBuf, reason: String) -> OperationError {
    OperationError::NoteRead {
        path,
        source: std::io::Error::new(std::io::ErrorKind::InvalidInput, reason),
    }
}

/// Confined candidate-directory resolution: non-following
/// inspection, then canonical equality with the expected path
/// under the (canonical) notebook root.
fn confined_change_directory(
    expected: &std::path::Path,
    proposal_id: &str,
) -> Result<PathBuf, OperationError> {
    let refusal =
        |reason: String| confined_note_read(expected.to_path_buf(), reason);
    match std::fs::symlink_metadata(expected) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(refusal(format!(
                "proposal directory {proposal_id} is a symlink; \
             refusing to follow"
            )))
        },
        Ok(metadata) if !metadata.is_dir() => Err(refusal(format!(
            "proposal path {proposal_id} is not a directory; refusing"
        ))),
        Ok(_) => match expected.canonicalize() {
            Ok(canonical) if canonical == expected => Ok(canonical),
            Ok(_) => Err(refusal(format!(
                "proposal directory {proposal_id} escapes the \
                 notebook namespace; refusing"
            ))),
            Err(source) => Err(OperationError::NoteRead {
                path: expected.to_path_buf(),
                source,
            }),
        },
        Err(source) => Err(OperationError::NoteRead {
            path: expected.to_path_buf(),
            source,
        }),
    }
}

/// Confined RECORD read: non-following inspection, canonical
/// parent binding, then read of the canonical path checked.
fn read_metadata_confined(
    change_directory: &std::path::Path,
    proposal_id: &str,
) -> Result<crate::changes::ChangeMetadata, OperationError> {
    let path = change_directory.join(format!("{META_NOTE}.md"));
    let refusal = |reason: String| confined_note_read(path.clone(), reason);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(refusal(format!(
                "RECORD note for proposal {proposal_id} is a \
                 symlink; refusing to follow"
            )));
        },
        Ok(metadata) if !metadata.is_file() => {
            return Err(refusal(format!(
                "RECORD note for proposal {proposal_id} is not a \
                 regular file; refusing"
            )));
        },
        Ok(_) => {},
        Err(source) => {
            return Err(OperationError::NoteRead { path, source });
        },
    }
    let canonical =
        path.canonicalize()
            .map_err(|source| OperationError::NoteRead {
                path: path.clone(),
                source,
            })?;
    if canonical.parent() != Some(change_directory) {
        return Err(refusal(format!(
            "RECORD note for proposal {proposal_id} escapes the \
             proposal namespace; refusing"
        )));
    }
    let content = std::fs::read_to_string(&canonical).map_err(|source| {
        OperationError::NoteRead {
            path: canonical.clone(),
            source,
        }
    })?;
    Ok(parse_meta_note(&content)?)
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
