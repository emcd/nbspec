//! Deterministic scratch-workspace rendering.
//!
//! Renders a notebook change to the file tree its structure bindings
//! declare: artifact notes are read directly from the notebook
//! directory (notebooks are plain git-backed folders; `nb-api`
//! exposes their paths) and copied byte-for-byte, so identical notes
//! always produce a byte-identical tree. Rendering writes only to
//! scratch destinations — never to the repository working tree.
//!
//! Notebook paths derive from each artifact's paired proposal part:
//! the part's location template decides the note-vs-folder layout,
//! and the artifact's target decides the durable destination.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::provenance::content_hash;
use crate::structure_binding::resolve_notebook_segment;
use crate::structure_layout::artifact_pair;
use crate::structures::Structure;

/// Errors from rendering.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("IO failure at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("unresolvable structure binding: {0}")]
    Binding(String),

    #[error("duplicate {kind} {path} from {sources}")]
    DuplicateTarget {
        kind: String,
        path: String,
        sources: String,
    },

    #[error("duplicate emitted diff path {path} from {sources}")]
    DuplicateEmittedPath { path: String, sources: String },

    #[error("applied diff preview refused for {path}: {reason}")]
    AppliedPreviewRefused { path: String, reason: String },
}

impl RenderError {
    fn io(path: &Path, source: std::io::Error) -> Self {
        RenderError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// One document of a rendered change tree.
///
/// `tree_path` and `target_path` are stored as forward-slash strings
/// (logical paths) rather than `PathBuf` so they round-trip identically
/// across platforms and match the structure's location convention.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedDocument {
    /// Structure artifact the document belongs to.
    pub artifact_id: String,
    /// Path within the rendered tree (matches the artifact's paired
    /// proposal-part location), for example
    /// `specifications/change-authoring.md`. Always forward-slash.
    pub tree_path: String,
    /// Repository-relative merge destination, when the artifact
    /// declares a `target`; `None` marks render-only documents.
    /// Always forward-slash when `Some`.
    pub target_path: Option<String>,
    /// Notebook-relative source note file, for provenance.
    pub source_note: String,
    /// Verbatim note content.
    pub content: String,
}

/// Optional confined-read checker for render entry points.
type NoteCheck = fn(&Path) -> Result<(), RenderError>;

/// Renders a change's artifact notes into an ordered document list:
/// artifacts in structure declaration order, documents within a folder
/// artifact sorted by path. Notes the change has not authored yet
/// (absent files) are skipped; control-plane files (`meta`, the
/// `work` todo note) belong to no artifact and never render.
///
/// # Errors
///
/// Returns [`RenderError::Io`] when the notebook directory cannot be
/// read, and [`RenderError::Binding`] when an artifact's declared
/// pairing is missing (unreachable for validated structures).
pub fn render_documents(
    change_directory: &Path,
    change_folder: &str,
    structure: &Structure,
) -> Result<Vec<RenderedDocument>, RenderError> {
    render_documents_inner(change_directory, change_folder, structure, None)
}

/// Survey-confined rendering: identical to [`render_documents`],
/// except every note is required to be a regular non-symlink file
/// immediately before it is read, refusing FIFOs, devices, and
/// other non-regular occupants that an ordinary pathname read
/// could block on. Other callers keep the shipped behavior.
pub(crate) fn render_documents_confined(
    change_directory: &Path,
    change_folder: &str,
    structure: &Structure,
) -> Result<Vec<RenderedDocument>, RenderError> {
    render_documents_inner(
        change_directory,
        change_folder,
        structure,
        Some(require_regular_note),
    )
}

fn require_regular_note(path: &Path) -> Result<(), RenderError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(RenderError::io(
                path,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "notebook path is a symlink; refusing to follow",
                ),
            ))
        },
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(RenderError::io(
            path,
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "notebook note is not a regular file; refusing",
            ),
        )),
        Err(error) => Err(RenderError::io(path, error)),
    }
}

fn render_documents_inner(
    change_directory: &Path,
    change_folder: &str,
    structure: &Structure,
    check: Option<NoteCheck>,
) -> Result<Vec<RenderedDocument>, RenderError> {
    // The change id binds `{proposal-id}` placeholders in location
    // templates; it is the folder name below `proposals/`.
    let proposal_id = change_folder
        .split('/')
        .next_back()
        .filter(|stem| !stem.is_empty())
        .ok_or_else(|| {
            RenderError::Binding(format!(
                "change folder {change_folder:?} names no change id"
            ))
        })?;
    // Namespace gate: every notebook path we open or walk is
    // verified against the canonicalized change directory, since
    // lexical template checks cannot see through symlinks.
    let gate = NamespaceGate::new(change_directory)?;
    let mut documents = Vec::new();
    // Resolves one notebook-side template path for this change,
    // checking confinement before any read.
    let resolve_notebook = |template: &str| -> Result<String, RenderError> {
        resolve_notebook_segment(template, proposal_id)
            .map_err(|error| RenderError::Binding(error.to_string()))
    };
    // Paired artifacts render through their bindings: the tree path
    // from the part template, the durable target from the artifact
    // location. Whole parts with no paired artifact render
    // archive-only; delta parts without a binding were refused at
    // structure load, so every rendered delta pairs.
    let mut paired_parts: HashSet<&str> = HashSet::new();
    for artifact in &structure.artifacts {
        let (_, part) = artifact_pair(structure, &artifact.class_id)
            .ok_or_else(|| {
                RenderError::Binding(format!(
                    "artifact {} has no paired proposal part",
                    artifact.class_id
                ))
            })?;
        paired_parts.insert(part.class_id.as_str());
        let part_location =
            part.storage.location.as_deref().ok_or_else(|| {
                RenderError::Binding(format!(
                    "proposal-part {} names no storage location",
                    part.class_id
                ))
            })?;
        for document in render_part_notes(
            part_location,
            change_directory,
            change_folder,
            &gate,
            &resolve_notebook,
            check,
        )? {
            let (tree_path, source_note, content) = document;
            let target_path = match artifact.storage.location.as_deref() {
                Some(_) => Some(resolve_render_target(
                    structure,
                    &artifact.class_id,
                    proposal_id,
                    &tree_path,
                )?),
                None => None,
            };
            documents.push(RenderedDocument {
                artifact_id: artifact.class_id.clone(),
                target_path,
                source_note,
                tree_path,
                content,
            });
        }
    }
    for part in &structure.proposal_parts {
        if paired_parts.contains(part.class_id.as_str()) {
            continue;
        }
        // Unpaired integral parts render archive-only through their own
        // template; they carry content, never differentials.
        let part_location =
            part.storage.location.as_deref().ok_or_else(|| {
                RenderError::Binding(format!(
                    "proposal-part {} names no storage location",
                    part.class_id
                ))
            })?;
        for document in render_part_notes(
            part_location,
            change_directory,
            change_folder,
            &gate,
            &resolve_notebook,
            check,
        )? {
            let (tree_path, source_note, content) = document;
            documents.push(RenderedDocument {
                artifact_id: part.class_id.clone(),
                target_path: None,
                source_note,
                tree_path,
                content,
            });
        }
    }
    detect_collisions(&documents)?;
    Ok(documents)
}

/// Resolves one rendered document's durable target from its binding,
/// mapping structure errors to render errors (fail-closed before any
/// planning sees the document).
fn resolve_render_target(
    structure: &Structure,
    artifact_id: &str,
    proposal_id: &str,
    tree_path: &str,
) -> Result<String, RenderError> {
    crate::structure_binding::resolve_artifact_target(
        structure,
        artifact_id,
        proposal_id,
        tree_path,
    )
    .map_err(|error| RenderError::Binding(error.to_string()))
}

/// Namespace gate for notebook reads: canonicalizes the change
/// directory once, then verifies every path opened or walked stays
/// beneath it. Lexical template checks cannot see through symlinks
/// or dot segments that survive substitution, so each resolved path
/// is verified at the actual filesystem boundary before any read.
/// Missing paths are the caller's vacuous case, not a refusal.
struct NamespaceGate {
    canonical_root: PathBuf,
}

impl NamespaceGate {
    fn new(change_directory: &Path) -> Result<Self, RenderError> {
        let canonical_root = change_directory
            .canonicalize()
            .map_err(|error| RenderError::io(change_directory, error))?;
        Ok(Self { canonical_root })
    }

    /// Verifies an absolute path stays inside the namespace.
    /// Used for walked directories, which arrive absolute rather
    /// than notebook-relative.
    fn verify_absolute(&self, path: &Path) -> Result<(), RenderError> {
        let canonical = path
            .canonicalize()
            .map_err(|error| RenderError::io(path, error))?;
        if !canonical.starts_with(&self.canonical_root) {
            return Err(RenderError::io(
                path,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "notebook path escapes the change namespace; refusing to follow",
                ),
            ));
        }
        Ok(())
    }

    /// Verifies `relative` stays inside the namespace and returns
    /// the canonical absolute path, or `None` when absent.
    fn resolve(
        &self,
        change_directory: &Path,
        relative: &str,
    ) -> Result<Option<PathBuf>, RenderError> {
        let joined = change_directory.join(relative);
        refuse_notebook_link(&joined)?;
        let canonical = match joined.canonicalize() {
            Ok(canonical) => canonical,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(None);
            },
            Err(error) => return Err(RenderError::io(&joined, error)),
        };
        if !canonical.starts_with(&self.canonical_root) {
            return Err(RenderError::io(
                &joined,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "notebook path escapes the change namespace; refusing to follow",
                ),
            ));
        }
        Ok(Some(canonical))
    }
}

/// Refuses notebook paths that are symlinks: walked and read notes
/// must be real files in real directories, so link cycles and
/// escapes can never enter planning. Mirrors the merge-side symlink
/// refusal on durable targets.
fn refuse_notebook_link(path: &Path) -> Result<(), RenderError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(RenderError::io(
                path,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "notebook path is a symlink; refusing to follow",
                ),
            ))
        },
        Ok(_) => Ok(()),
        // Absent paths are the caller's vacuous case; the read
        // itself stays fail-closed on races below.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RenderError::io(path, error)),
    }
}

/// Reads every note under one part template: fixed notes directly,
/// folder parts by walking the resolved directory. Tree paths carry
/// the declared filename suffix; every path is confined before any
/// read. Returns `(tree_path, source_note, content)` triples.
#[allow(clippy::too_many_arguments)]
fn render_part_notes(
    template: &str,
    change_directory: &Path,
    change_folder: &str,
    gate: &NamespaceGate,
    resolve_notebook: &dyn Fn(&str) -> Result<String, RenderError>,
    check: Option<NoteCheck>,
) -> Result<Vec<(String, String, String)>, RenderError> {
    use crate::structure_binding::{template_directory, template_suffix};
    if !template.contains("{artifact-id}") {
        let note_path = resolve_notebook(template)?;
        let Some(file) = gate.resolve(change_directory, &note_path)? else {
            return Ok(Vec::new());
        };
        refuse_notebook_link(&file)?;
        if let Some(check) = check {
            check(&file)?;
        }
        let content = std::fs::read_to_string(&file)
            .map_err(|error| RenderError::io(&file, error))?;
        return Ok(vec![(
            note_path.clone(),
            format!("{change_folder}/{note_path}"),
            content,
        )]);
    }
    let directory = resolve_notebook(template_directory(template))?;
    let suffix = resolve_notebook(template_suffix(template))?;
    let Some(walk_root) = gate.resolve(change_directory, &directory)? else {
        return Ok(Vec::new());
    };
    let mut notes = Vec::new();
    for relative in walk_markdown(&walk_root, gate)? {
        let file = walk_root.join(&relative);
        // The walk already refused links, but the file is opened
        // through a fresh lookup: refuse again here so a swap
        // between listing and read cannot smuggle a link in.
        refuse_notebook_link(&file)?;
        if let Some(check) = check {
            check(&file)?;
        }
        let content = std::fs::read_to_string(&file)
            .map_err(|error| RenderError::io(&file, error))?;
        let materialization = materialization_filename(&relative, &content);
        let stem = materialization
            .strip_suffix(".md")
            .unwrap_or(&materialization);
        // Load validation guarantees a non-empty directory for
        // placeholder templates, so the tree path always anchors
        // under it; the declared suffix is honored, not assumed.
        let tree_path = format!("{directory}/{stem}{suffix}");
        notes.push((
            tree_path,
            format!("{change_folder}/{directory}/{relative}"),
            content,
        ));
    }
    Ok(notes)
}

/// Rejects documents that share a `tree_path` or a durable
/// `target_path` after H1-slug materialization. Two timestamp notes
/// with the same H1, a timestamp note whose slug matches a named
/// note, or distinct artifacts whose targets map to the same durable
/// destination, would silently overwrite each other.
fn detect_collisions(
    documents: &[RenderedDocument],
) -> Result<(), RenderError> {
    check_duplicates(
        documents,
        |d| Some(d.tree_path.as_str()),
        "rendered path",
    )?;
    check_duplicates(
        documents,
        |d| d.target_path.as_deref(),
        "durable target",
    )?;
    Ok(())
}

fn check_duplicates(
    documents: &[RenderedDocument],
    key: impl Fn(&RenderedDocument) -> Option<&str>,
    kind: &str,
) -> Result<(), RenderError> {
    use std::collections::HashMap;
    let mut seen: HashMap<&str, Vec<&str>> = HashMap::new();
    for document in documents {
        if let Some(k) = key(document) {
            seen.entry(k)
                .or_default()
                .push(document.source_note.as_str());
        }
    }
    for (path, sources) in &seen {
        if sources.len() > 1 {
            return Err(RenderError::DuplicateTarget {
                kind: kind.to_string(),
                path: path.to_string(),
                sources: sources.join(", "),
            });
        }
    }
    Ok(())
}

/// Computes the aggregate content hash of a rendered document set:
/// the SHA-256 hex digest over the sorted (tree_path, body hash)
/// pairs. The aggregate identifies the exact reviewable content of a
/// change — any body edit, addition, removal, or rename of a rendered
/// document changes the value — so review verdicts bind it. Sorting
/// makes the digest independent of enumeration order; a NUL separates
/// path from hash and a newline terminates each pair so adjacent
/// fields cannot alias across pair boundaries.
pub fn aggregate_content_hash(documents: &[RenderedDocument]) -> String {
    let mut pairs: Vec<(&str, String)> = documents
        .iter()
        .map(|document| {
            (document.tree_path.as_str(), content_hash(&document.content))
        })
        .collect();
    pairs.sort();
    let mut digest = Sha256::new();
    for (tree_path, body_hash) in pairs {
        digest.update(tree_path.as_bytes());
        digest.update([0u8]);
        digest.update(body_hash.as_bytes());
        digest.update(*b"\n");
    }
    format!("{:x}", digest.finalize())
}

/// Writes a rendered document list as a file tree, replacing any
/// previous contents of `destination` so stale files never survive a
/// re-render.
///
/// # Errors
///
/// Returns [`RenderError::Io`] when the destination cannot be
/// (re)created or written.
pub fn write_tree(
    documents: &[RenderedDocument],
    destination: &Path,
) -> Result<(), RenderError> {
    write_tree_inner(documents, destination, false)
}

/// Confined tree writer for destinations under the verified
/// private scratch anchor: every directory created (the
/// destination replacement and document parents) gets owner-only
/// permissions on Unix, preserving privacy through replacement.
/// Other callers keep the shipped default-mode behavior.
pub(crate) fn write_tree_confined(
    documents: &[RenderedDocument],
    destination: &Path,
) -> Result<(), RenderError> {
    write_tree_inner(documents, destination, true)
}

fn write_tree_inner(
    documents: &[RenderedDocument],
    destination: &Path,
    private: bool,
) -> Result<(), RenderError> {
    if destination.exists() {
        std::fs::remove_dir_all(destination)
            .map_err(|error| RenderError::io(destination, error))?;
    }
    create_dir_all_mode(destination, private)?;
    for document in documents {
        let path = destination.join(Path::new(&document.tree_path));
        if let Some(parent) = path.parent() {
            create_dir_all_mode(parent, private)?;
        }
        std::fs::write(&path, &document.content)
            .map_err(|error| RenderError::io(&path, error))?;
    }
    Ok(())
}

fn create_dir_all_mode(path: &Path, private: bool) -> Result<(), RenderError> {
    if !private {
        return std::fs::create_dir_all(path)
            .map_err(|error| RenderError::io(path, error));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        // Create each missing ancestor top-down with owner-only
        // mode; existing directories are left untouched (the
        // caller verified the anchor path before descent).
        let mut missing: Vec<PathBuf> = Vec::new();
        let mut current: Option<&Path> = Some(path);
        while let Some(part) = current {
            if part.exists() {
                break;
            }
            missing.push(part.to_path_buf());
            current = part.parent();
        }
        for dir in missing.iter().rev() {
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            builder
                .create(dir)
                .map_err(|error| RenderError::io(dir, error))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)
            .map_err(|error| RenderError::io(path, error))
    }
}

/// One emitted patch section of a complete-change diff: the final
/// path reviewers key on, the baseline text (`None` diffs from
/// `/dev/null`), the rendered content, and the source label used in
/// collision diagnostics.
struct EmittedSection {
    path: String,
    old: Option<String>,
    new_content: String,
    source: String,
}

/// One applied-preview section's captured inputs: the confined
/// baseline body (provenance stripped; `None` when the target was
/// absent) and the applied result body computed from it.
pub struct AppliedSection {
    /// Current target body captured under confinement.
    pub baseline: Option<String>,
    /// Applied result body.
    pub body: String,
}

/// Builds one complete-change unified diff covering every rendered
/// document of a change, in `git diff` format suitable for external
/// review tooling. Target-bearing documents diff against the current
/// target body with provenance headers stripped (unchanged targets
/// omitted; absent targets diff from `/dev/null`). Target-less
/// documents appear as new files under `proposals/<change-id>/`. The
/// optional synthesized tasks content (the caller reconstructs it
/// from the work note) appears last as
/// `proposals/<change-id>/tasks.md`.
///
/// `applied` carries caller-computed applied results for native
/// differential documents, keyed by tree path: `Some((baseline,
/// body))` diffs the applied result against the baseline captured
/// caller-side under confinement (the file is never reopened here)
/// instead of the raw delta text, and `None` (merge would skip the
/// document) omits the section. Documents absent from the map diff
/// their rendered content verbatim (integral parts and target-less
/// documents).
///
/// Every emitted path — targets, prefixed target-less paths, and the
/// synthesized tasks document — must be unambiguous. A duplicate
/// refuses with [`RenderError::DuplicateEmittedPath`] naming the
/// path, and no partial diff is returned. This is a
/// diff-composition rule only: the rendered set (and therefore the
/// aggregate hash) and merge planning are untouched.
///
/// # Errors
///
/// Returns [`RenderError::Io`] when an existing target cannot be
/// read, and [`RenderError::DuplicateEmittedPath`] on an emitted
/// path collision.
pub fn complete_change_diff(
    documents: &[RenderedDocument],
    project_root: &Path,
    proposal_id: &str,
    tasks_content: Option<&str>,
    applied: &std::collections::HashMap<String, Option<AppliedSection>>,
) -> Result<String, RenderError> {
    let mut sections: Vec<EmittedSection> = Vec::new();
    for document in documents {
        match &document.target_path {
            Some(target_path) => {
                // Applied sections compose solely from the caller's
                // confined baseline capture — never a reopened read,
                // so the diff baseline is byte-identical to the body
                // the apply ran against.
                let (current, new_content) =
                    match applied.get(&document.tree_path) {
                        Some(Some(section)) => {
                            (section.baseline.clone(), section.body.clone())
                        },
                        Some(None) => continue,
                        None => {
                            let absolute =
                                project_root.join(Path::new(target_path));
                            let current = if absolute.is_file() {
                                let raw = std::fs::read_to_string(&absolute)
                                    .map_err(|error| {
                                    RenderError::io(&absolute, error)
                                })?;
                                let (_, body) =
                                    crate::provenance::split_document(&raw);
                                Some(body.to_string())
                            } else {
                                None
                            };
                            (current, document.content.clone())
                        },
                    };
                if current.as_deref() == Some(new_content.as_str()) {
                    continue;
                }
                sections.push(EmittedSection {
                    path: target_path.clone(),
                    old: current,
                    new_content,
                    source: document.source_note.clone(),
                });
            },
            None => sections.push(EmittedSection {
                path: format!(
                    "proposals/{proposal_id}/{}",
                    document.tree_path
                ),
                old: None,
                new_content: document.content.clone(),
                source: document.source_note.clone(),
            }),
        }
    }
    if let Some(tasks) = tasks_content {
        sections.push(EmittedSection {
            path: format!("proposals/{proposal_id}/tasks.md"),
            old: None,
            new_content: tasks.to_string(),
            source: format!("proposals/{proposal_id}/tasks.todo.md"),
        });
    }
    check_emitted_collisions(&sections)?;
    let mut output = String::new();
    for section in &sections {
        output.push_str(&format!(
            "diff --git a/{path} b/{path}\n",
            path = section.path
        ));
        let (old_content, old_header) = match &section.old {
            Some(content) => (content.as_str(), format!("a/{}", section.path)),
            None => {
                output.push_str("new file mode 100644\n");
                ("", "/dev/null".to_string())
            },
        };
        let text_diff =
            similar::TextDiff::from_lines(old_content, &section.new_content);
        output.push_str(&format!(
            "{}",
            text_diff
                .unified_diff()
                .header(&old_header, &format!("b/{}", section.path))
        ));
    }
    Ok(output)
}

/// Refuses when two emitted sections share a final diff path.
/// Identity is lexical component equality, so redundant separators
/// or dot segments (`proposals/x//tasks.md` versus
/// `proposals/x/tasks.md`) collide exactly like identical
/// spellings. The first duplicate in emission order is reported —
/// naming the normalized path, with every colliding source — so
/// the diagnostic is deterministic.
fn check_emitted_collisions(
    sections: &[EmittedSection],
) -> Result<(), RenderError> {
    use std::collections::HashSet;
    let mut seen: HashSet<String> = HashSet::new();
    for section in sections {
        let key = lexical_path_key(&section.path);
        if !seen.insert(key.clone()) {
            let sources: Vec<&str> = sections
                .iter()
                .filter(|candidate| lexical_path_key(&candidate.path) == key)
                .map(|candidate| candidate.source.as_str())
                .collect();
            return Err(RenderError::DuplicateEmittedPath {
                path: key,
                sources: sources.join(", "),
            });
        }
    }
    Ok(())
}

/// Lexical identity key for an emitted diff path: split on `/`,
/// drop empty and `.` components, and resolve `..` against the
/// preceding component when one exists. Paths are logical
/// forward-slash strings, so no filesystem access is needed (or
/// permitted) to compare them.
fn lexical_path_key(path: &str) -> String {
    let mut components: Vec<&str> = Vec::new();
    for component in path.split('/') {
        match component {
            "" | "." => {},
            ".." => match components.last() {
                Some(&last) if last != ".." => {
                    components.pop();
                },
                _ => components.push(component),
            },
            other => components.push(other),
        }
    }
    components.join("/")
}

/// Collects Markdown files under a directory recursively, as sorted
/// forward-slash directory-relative paths. Todo notes and hidden
/// files are not documents and are skipped. Symlinks — files or
/// directories — refuse instead of being followed or descended, so
/// link cycles and escapes can never enter planning. Returns logical
/// paths (forward-slash strings), not `PathBuf`, so the values are
/// stable across platforms.
fn walk_markdown(
    directory: &Path,
    gate: &NamespaceGate,
) -> Result<Vec<String>, RenderError> {
    let mut files = Vec::new();
    collect_markdown(directory, "", &mut files, gate)?;
    files.sort();
    Ok(files)
}

fn collect_markdown(
    directory: &Path,
    prefix: &str,
    files: &mut Vec<String>,
    gate: &NamespaceGate,
) -> Result<(), RenderError> {
    // Every descended directory is verified against the namespace
    // before listing: no link, wherever it points, is ever walked
    // through.
    gate.verify_absolute(directory)?;
    refuse_notebook_link(directory)?;
    let entries = std::fs::read_dir(directory)
        .map_err(|error| RenderError::io(directory, error))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| RenderError::io(directory, error))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        // Never follow links while walking: refuse outright rather
        // than descending into an aliased subtree or reading an
        // aliased note.
        refuse_notebook_link(&path)?;
        let relative = if prefix.is_empty() {
            name.clone().into_owned()
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            collect_markdown(&path, &relative, files, gate)?;
        } else if name.ends_with(".md") && !name.ends_with(".todo.md") {
            files.push(relative);
        }
    }
    Ok(())
}

/// Checks whether a filename stem matches nb's timestamp naming
/// pattern (`YYYYMMDDHHMMSS`, exactly 14 digits).
fn looks_like_nb_timestamp(stem: &str) -> bool {
    stem.len() == 14 && stem.chars().all(|c| c.is_ascii_digit())
}

/// Extracts the first H1 heading from note content and converts it
/// to a kebab-case slug. Returns `None` when no H1 is found or the
/// slug would be empty. Uses [`crate::changes::first_h1_title`] for
/// fence-aware, column-zero heading recognition.
fn kebab_slug_from_h1(content: &str) -> Option<String> {
    let title = crate::changes::first_h1_title(content)?;
    let slug: String = title
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() { None } else { Some(slug) }
}

/// Normalizes a document-note filename stem to kebab-case:
/// lowercased, with separator runs (`-`/`_`) collapsed to single
/// hyphens. This is a normalization of slug-shaped stems (the
/// shapes note-creation tooling produces), not general kebab-case
/// validation of arbitrary filenames.
pub(crate) fn kebab_stem(stem: &str) -> String {
    stem.to_lowercase()
        .split(['-', '_'])
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Resolves the materialization filename for a document note within
/// a folder artifact. When the filename stem matches nb's timestamp
/// pattern, derives a kebab-case slug from the note's H1 heading
/// instead. Falls back to the kebab-normalized original filename
/// when the H1 is absent or the filename is not a timestamp, so
/// underscore-stemmed notes materialize to kebab-case targets.
fn materialization_filename(relative: &str, content: &str) -> String {
    let path = Path::new(relative);
    let filename = path
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or(relative);
    let stem = filename.strip_suffix(".md").unwrap_or(filename);
    let materialized_stem = if looks_like_nb_timestamp(stem)
        && let Some(slug) = kebab_slug_from_h1(content)
    {
        slug
    } else {
        kebab_stem(stem)
    };
    match path.parent().and_then(|p| p.to_str()) {
        Some(parent) if !parent.is_empty() => {
            format!("{parent}/{materialized_stem}.md")
        },
        _ => format!("{materialized_stem}.md"),
    }
}
