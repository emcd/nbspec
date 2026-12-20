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
/// the configured scratch directory, else a private verified
/// anchor under the platform temporary root, else the local
/// `.auxiliary/temporary` fallback — namespaced by notebook and
/// change so renders never collide. The platform anchor path is
/// Unix-only: on other platforms privacy cannot be established
/// without ACL inspection, so scratch falls back local unless
/// configured.
pub(crate) fn render_destination(
    configuration: &Configuration,
    notebook_name: &str,
    proposal_id: &str,
) -> (PathBuf, bool) {
    if let Some(scratch) = &configuration.scratch_directory {
        return (scratch.join(notebook_name).join(proposal_id), false);
    }
    #[cfg(unix)]
    if let Some(destination) =
        temporary_destination(notebook_name, proposal_id)
    {
        return (destination, true);
    }
    (
        PathBuf::from(".auxiliary/temporary/nbspec/renders")
            .join(notebook_name)
            .join(proposal_id),
        false,
    )
}

/// The platform-temporary destination under a private verified
/// anchor, or `None` when the anchor or parent cannot be
/// verified (callers fall back local, touching nothing there).
#[cfg(unix)]
fn temporary_destination(
    notebook_name: &str,
    proposal_id: &str,
) -> Option<PathBuf> {
    use approots::{DirectoryClass, ResolvedRoot, platform_root};
    let root = platform_root("nbspec", DirectoryClass::Temporary).ok()?;
    // The platform root already carries the application segment;
    // it is the anchor itself.
    let anchor = verified_anchor(&root)?;
    let resolved = ResolvedRoot {
        path: anchor.clone(),
        provenance: root.provenance,
    }
    .join(&["renders", notebook_name, proposal_id])
    .ok()?;
    verify_destination_components(&anchor, notebook_name, proposal_id)?;
    Some(resolved.path)
}

/// Effective user id for ownership comparisons.
#[cfg(unix)]
fn effective_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

/// Whether a directory may serve as the temporary parent: a
/// non-symlink directory that is protected user-owned (effective
/// user, no group/other write) or an appropriately owned sticky
/// shared directory (effective user or root). Any other shared
/// or untrusted parent refuses.
#[cfg(unix)]
fn parent_acceptable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return false;
    }
    let mode = metadata.mode();
    let owner = metadata.uid();
    let user = effective_uid();
    (owner == user && mode & 0o022 == 0)
        || (mode & 0o1000 != 0 && (owner == user || owner == 0))
}

/// Returns the private anchor (the platform application root
/// itself) under a verified temporary parent: created
/// owner-only when absent (atomic creation; a losing racer
/// re-verifies) or reused only when already private at
/// inspection. No repair: wider permissions are never trusted
/// into privacy.
#[cfg(unix)]
fn verified_anchor(root: &approots::ResolvedRoot) -> Option<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let parent = root.path.parent()?;
    if !parent_acceptable(parent) {
        return None;
    }
    let anchor = root.path.clone();
    match std::fs::symlink_metadata(&anchor) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&anchor) {
                // Verify the created anchor before use (the
                // requested mode is subject to umask).
                Ok(()) => verify_existing_anchor(&anchor),
                Err(_) => verify_existing_anchor(&anchor),
            }
        },
        Ok(_) => verify_existing_anchor(&anchor),
        Err(_) => None,
    }
}

/// Verifies an existing anchor: non-symlink directory, owned by
/// the effective user, owner-only mode exactly.
#[cfg(unix)]
fn verify_existing_anchor(anchor: &std::path::Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::symlink_metadata(anchor).ok()?;
    if metadata.file_type().is_symlink()
        || !metadata.is_dir()
        || metadata.uid() != effective_uid()
        || metadata.mode() & 0o777 != 0o700
    {
        return None;
    }
    Some(anchor.to_path_buf())
}

/// Inspects every existing component of the in-anchor destination
/// path: each must be a non-symlink directory (absent components
/// are created later by the tree writer inside the anchor).
#[cfg(unix)]
fn verify_destination_components(
    anchor: &std::path::Path,
    notebook_name: &str,
    proposal_id: &str,
) -> Option<()> {
    let mut current = anchor.to_path_buf();
    for part in ["renders", notebook_name, proposal_id] {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Ok(metadata)
                if metadata.file_type().is_symlink() || !metadata.is_dir() =>
            {
                return None;
            },
            Ok(_) => {},
            Err(_) => return None,
        }
    }
    Some(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_render_destination_without_scratch_is_local() {
        // Windows has no platform-anchor scratch path (privacy
        // cannot be established without ACL inspection), so the
        // selector itself must return the local fallback.
        let configuration = Configuration {
            schema: None,
            project_directory: PathBuf::from("."),
            scratch_directory: None,
            archives: true,
            archive_directory: PathBuf::from("documentation/archives"),
            trusted_projects: Vec::new(),
            global_directory: None,
        };
        let (destination, confined) =
            render_destination(&configuration, "some-notebook", "add-demo");
        assert!(!confined);
        assert_eq!(
            destination,
            PathBuf::from(".auxiliary/temporary/nbspec/renders")
                .join("some-notebook")
                .join("add-demo")
        );
    }
}
