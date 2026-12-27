use std::path::Path;

use nb_api::{NbError, ShowNote};

use crate::changes::note_has_authored_content;
use crate::worknotes::{WorkChecklist, parse_work_note};

use super::OperationError;
use super::context::project_root;

// ── notebook helpers ────────────────────────────────────────────────

pub(crate) async fn folder_exists(
    client: &nb_api::NbClient,
    folder: &str,
    notebook: Option<&str>,
) -> bool {
    // Filesystem-grounded (decisions/4): `nb list <folder>/` exits 1
    // with empty output on empty subfolders once nb-api 0.4.0
    // maintains `.index` files, so scraping its success for existence
    // misreports every empty folder as missing (which then collides
    // at commit when re-created). Probe the resolved notebook path
    // on disk instead; resolution failure reads as absent and the
    // caller's transaction surfaces the real error.
    match client.show_notebook_path(notebook).await {
        Ok(root) => root.join(folder).is_dir(),
        Err(_) => false,
    }
}

pub(crate) async fn folder_listing(
    client: &nb_api::NbClient,
    folder: &str,
    notebook: Option<&str>,
) -> Result<String, String> {
    // Fast path on disk before the typed listing: a missing
    // directory is `(empty)`, and so is a directory whose full
    // inspection finds no note-like entries. Inspection faults
    // other than absence (permissions, a non-directory occupant,
    // mid-scan I/O) propagate as errors so display reports the
    // established `unreadable` state instead of masking them as
    // empty. When the notebook root itself does not resolve, the
    // probe is skipped and the typed listing fails at notebook
    // resolution, which classify maps to unreadable — an absent
    // notebook never reads as `(empty)`.
    if let Ok(root) = client.show_notebook_path(notebook).await {
        let directory = root.join(folder);
        match dir_has_notes(&directory) {
            Ok(false) => return Ok("(empty)".to_string()),
            Ok(true) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok("(empty)".to_string());
            },
            Err(error) => {
                return Err(format!(
                    "cannot inspect {}: {error}",
                    directory.display()
                ));
            },
        }
    }
    let notes = client.list_notes(Some(folder), &[], None, notebook).await;
    let folders = client.list_folders(Some(folder), notebook).await;
    classify_folder_listing(notes, folders)
}

/// Reports whether a notebook directory holds note-like entries:
/// subdirectories (listed as folder entries) or visible files
/// other than Git/notebook bookkeeping (`.gitkeep`, `.index`,
/// dotfiles), which the typed listings do not count.
///
/// Fallible by design: only absence (`NotFound`) and a fully,
/// successfully inspected note-less directory read as empty. Any
/// other inspection fault propagates so callers report `unreadable`
/// rather than masking it. An unrepresentable (non-UTF-8) entry name
/// conservatively counts as a note, routing to the typed listing
/// instead of claiming an inspected-empty directory.
fn dir_has_notes(directory: &Path) -> Result<bool, std::io::Error> {
    let mut has_notes = false;
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Ok(true);
        };
        if name.starts_with('.') || name == ".gitkeep" || name == ".index" {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_file() {
            has_notes = true;
            break;
        }
    }
    Ok(has_notes)
}

/// Maps typed note and folder listings to display text: one
/// `[<selector>] <path>` line per entry, notes and folders
/// together ordered lexically by path; an empty combined listing
/// becomes `(empty)`, and any listing failure becomes `Err` for
/// the display unreadable path. Genuine scope absence is handled
/// by the filesystem probe in [`folder_listing`] before this
/// point, so a typed `NotFound` here (absent notebook, or a
/// scope removed mid-listing) is never flattened to `(empty)`.
pub fn classify_folder_listing(
    notes: Result<Vec<nb_api::ListEntry>, NbError>,
    folders: Result<Vec<nb_api::ListEntry>, NbError>,
) -> Result<String, String> {
    let mut entries = match (notes, folders) {
        (Ok(mut notes), Ok(folders)) => {
            notes.extend(folders);
            notes
        },
        (Err(error), _) => return Err(error.to_string()),
        (_, Err(error)) => return Err(error.to_string()),
    };
    if entries.is_empty() {
        return Ok("(empty)".to_string());
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(entries
        .iter()
        .map(|entry| format!("[{}] {}", entry.selector, entry.path))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Maps a `show_note` result to authored-content detection: genuine
/// absence is `Ok(false)`, other failures are `Err` for the display
/// unreadable path.
pub fn classify_note_content(
    result: Result<String, NbError>,
    selector: &str,
) -> Result<bool, String> {
    match result {
        Ok(content) => Ok(note_has_authored_content(&content)),
        Err(NbError::NotFound { .. }) => Ok(false),
        Err(NbError::CommandFailed { stderr, .. })
            if is_nb_missing_item(&stderr, selector) =>
        {
            Ok(false)
        },
        Err(error) => Err(error.to_string()),
    }
}

/// Extracts the body text of a structured `show_note` result.
/// nb-api 0.4.0 `show_note` returns [`ShowNote`] with the body as a
/// plain `String` (text-first surface, decisions/4); the display and
/// metadata paths operate on the body text directly.
pub(crate) fn show_note_body(show: &ShowNote) -> Result<String, NbError> {
    Ok(show.body.clone())
}

/// Extracts the raw source text of a structured `show_note` result.
/// Unlike the parsed `body` (which excludes the title heading and
/// tags prefix), `source` is the complete note file, matching what
/// `nb show` printed before nb-api returned structured results.
pub(crate) fn show_note_source(show: &ShowNote) -> Result<String, NbError> {
    Ok(show.source.clone())
}

/// Recognizes the pinned `nb` 7.24.0 missing-item diagnostic for a
/// requested note or folder selector.
///
/// After `nb-api` strips ANSI, the diagnostic is a line of the form
/// `![A-Z]* Not found: <target>` (the observed live form is `!B`)
/// where `<target>` is the bare selector or `notebook:selector`, and
/// folders may carry a trailing slash. Compound backend output that
/// merely embeds the `Not found:` token against a different selector
/// is not treated as absence.
pub fn is_nb_missing_item(message: &str, selector: &str) -> bool {
    let requested = selector.trim().trim_end_matches('/');
    if requested.is_empty() {
        return false;
    }
    message.lines().any(|line| {
        let Some(target) = nb_not_found_target(line) else {
            return false;
        };
        let target = target.trim_end_matches('/');
        target == requested
            || target
                .rsplit_once(':')
                .is_some_and(|(_, path)| path == requested)
    })
}

/// Extracts the target from a single pinned `! Not found: <target>`
/// line. Prefix may include C0 controls (nb emits SI after SGR reset)
/// and format-code letters (live `nb` emits e.g. `!B`); the line must
/// still open with the `!` marker so compound output that merely
/// embeds the `Not found:` token stays rejected.
fn nb_not_found_target(line: &str) -> Option<&str> {
    const MARKER: &str = "Not found: ";
    let trimmed = line.trim();
    let index = trimmed.find(MARKER)?;
    let prefix = &trimmed[..index];
    // Observed live grammar: `!`, `!B`, each possibly padded with
    // whitespace or C0 controls — but the format marker itself is a
    // contiguous run of ASCII uppercase letters with no interior
    // separators. `! BACKEND DOWN` (uppercase words split by spaces)
    // is compound prose, not a marker, and stays rejected.
    let padded =
        prefix.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    let marker = padded.strip_prefix('!')?;
    if !marker.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let target = trimmed[index + MARKER.len()..].trim();
    if target.is_empty() {
        None
    } else {
        Some(target)
    }
}

// ── work helpers ────────────────────────────────────────────────────

/// Reads the change's work todo note from the notebook filesystem:
/// the `*.todo.md` file whose checkbox title is `WORK_NOTE`.
/// Parsing the file directly avoids scraping `nb tasks` output,
/// which embeds terminal control sequences even with `--no-color`.
pub(crate) fn read_work_note(
    change_directory: &std::path::Path,
) -> Option<String> {
    use crate::changes::WORK_NOTE;
    let entries = std::fs::read_dir(change_directory).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().ends_with(".todo.md") {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let open_title = format!("# [ ] {WORK_NOTE}");
        let done_title = format!("# [x] {WORK_NOTE}");
        if content
            .lines()
            .any(|line| line == open_title || line == done_title)
        {
            return Some(content);
        }
    }
    None
}

/// Deterministic work-note capture for the merge work gate: the
/// scaffolded `tasks.todo.md` when present, else a unique
/// exact-title `.todo.md` note, with ambiguity and verified
/// absence kept distinct. Unlike [`read_work_note`] (display's
/// forgiving reader), inventory/read failures here are hard
/// errors, never silent absence.
#[derive(Clone, Debug)]
pub(crate) enum WorkCapture {
    /// No work-note candidate exists.
    Absent,
    /// Multiple exact-title candidates make the work note ambiguous.
    Ambiguous(Vec<String>),
    /// The selected work note and its captured raw bytes.
    Captured { relative: String, bytes: Vec<u8> },
}

/// Captures the work note for merge gating from the snapshot when
/// one was taken (same bytes the archive is built from), else from
/// a single filesystem read. Symlinked candidates and unreadable
/// entries are hard errors.
pub(crate) fn capture_work_note(
    change_directory: &Path,
    snapshot: Option<&crate::retirement::NamespaceSnapshot>,
) -> Result<WorkCapture, OperationError> {
    // A non-regular canonical occupant (directory, symlink, other)
    // is a hard error in both capture modes: snapshot walks do not
    // register directories, so without this probe the canonical
    // path would read as verified absence.
    let canonical_path = change_directory.join("tasks.todo.md");
    match std::fs::symlink_metadata(&canonical_path) {
        Ok(metadata)
            if metadata.is_file() && !metadata.file_type().is_symlink() => {},
        Ok(_) => {
            return Err(OperationError::NoteRead {
                path: canonical_path,
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "canonical tasks note is not a regular file; refusing",
                ),
            });
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
        Err(source) => {
            return Err(OperationError::NoteRead {
                path: canonical_path,
                source,
            });
        },
    }
    let inventory: Vec<(String, Vec<u8>)> = match snapshot {
        Some(snapshot) => snapshot
            .files
            .iter()
            .filter(|file| {
                !file.relative.contains('/')
                    && file.relative.ends_with(".todo.md")
            })
            .map(|file| (file.relative.clone(), file.bytes.clone()))
            .collect(),
        None => {
            let entries =
                std::fs::read_dir(change_directory).map_err(|source| {
                    OperationError::NoteRead {
                        path: change_directory.to_path_buf(),
                        source,
                    }
                })?;
            let mut names: Vec<String> = Vec::new();
            for entry in entries {
                let entry =
                    entry.map_err(|source| OperationError::NoteRead {
                        path: change_directory.to_path_buf(),
                        source,
                    })?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".todo.md") {
                    names.push(name);
                }
            }
            names.sort();
            let mut inventory = Vec::new();
            for name in names {
                let path = change_directory.join(&name);
                let metadata =
                    std::fs::symlink_metadata(&path).map_err(|source| {
                        OperationError::NoteRead {
                            path: path.clone(),
                            source,
                        }
                    })?;
                if metadata.file_type().is_symlink() {
                    return Err(OperationError::NoteRead {
                        path,
                        source: std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "tasks note is a symlink; refusing",
                        ),
                    });
                }
                if !metadata.is_file() {
                    continue;
                }
                let bytes = std::fs::read(&path).map_err(|source| {
                    OperationError::NoteRead {
                        path: path.clone(),
                        source,
                    }
                })?;
                inventory.push((name, bytes));
            }
            inventory
        },
    };
    if let Some((relative, bytes)) =
        inventory.iter().find(|(name, _)| name == "tasks.todo.md")
    {
        return Ok(WorkCapture::Captured {
            relative: relative.clone(),
            bytes: bytes.clone(),
        });
    }
    let candidates: Vec<&(String, Vec<u8>)> = inventory
        .iter()
        .filter(|(_, bytes)| is_work_title_bytes(bytes))
        .collect();
    match candidates.len() {
        0 => Ok(WorkCapture::Absent),
        1 => {
            let (relative, bytes) = candidates[0];
            Ok(WorkCapture::Captured {
                relative: relative.clone(),
                bytes: bytes.clone(),
            })
        },
        _ => Ok(WorkCapture::Ambiguous(
            candidates.iter().map(|(name, _)| name.clone()).collect(),
        )),
    }
}

/// Whether raw bytes carry an exact work title line, checked at
/// the byte level (LF or CRLF) before any decoding: a fallback
/// candidate whose body is invalid UTF-8 elsewhere is still a
/// recognizable work note and must be selected so the gate can
/// refuse it as malformed, never read as verified absence.
fn is_work_title_bytes(bytes: &[u8]) -> bool {
    bytes.split(|byte| *byte == b'\n').any(|line| {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        line == b"# [ ] tasks" || line == b"# [x] tasks"
    })
}

/// The outcome of classifying a captured work note for progress
/// reporting: verified absence, a parsed checklist, or the named
/// malformed cause. Shared by the merge work gate and the survey
/// so both agree on what "malformed" means; unchecked items are
/// a gate concern layered on top, not a classification.
pub(crate) enum CapturedWork {
    /// No work-note candidate exists.
    Absent,
    /// The captured note parsed into a checklist.
    Ready(WorkChecklist),
    /// The captured note is malformed or ambiguous; the string
    /// names the problem.
    Problem(String),
}

/// Classifies a captured work note without judging completeness.
pub(crate) fn captured_work(capture: &WorkCapture) -> CapturedWork {
    match capture {
        WorkCapture::Absent => CapturedWork::Absent,
        WorkCapture::Ambiguous(names) => CapturedWork::Problem(format!(
            "ambiguous tasks note: multiple exact-title candidates ({})",
            names.join(", ")
        )),
        WorkCapture::Captured { relative, bytes } => {
            let text = match String::from_utf8(bytes.clone()) {
                Ok(text) => text,
                Err(_) => {
                    return CapturedWork::Problem(format!(
                        "tasks note {relative} is not valid UTF-8"
                    ));
                },
            };
            if !text
                .lines()
                .any(|line| line == "# [ ] tasks" || line == "# [x] tasks")
            {
                return CapturedWork::Problem(format!(
                    "tasks note {relative} has no tasks title"
                ));
            }
            match parse_work_note(&text) {
                Err(error) => CapturedWork::Problem(format!(
                    "tasks note {relative} unparseable: {error}"
                )),
                Ok(checklist) => CapturedWork::Ready(checklist),
            }
        },
    }
}

/// The merge work-gate refusal cause for a captured work note:
/// `None` when the gate passes (verified absence, valid empty
/// checklist, or every item checked). Malformed recognized notes
/// and ambiguity produce force-overridable causes naming the
/// problem; hard I/O failures never reach here (capture errors).
pub(crate) fn work_gate_state(capture: &WorkCapture) -> Option<String> {
    match captured_work(capture) {
        CapturedWork::Absent => None,
        CapturedWork::Problem(cause) => Some(cause),
        CapturedWork::Ready(checklist) => {
            let (complete, total) = checklist.progress();
            let unchecked = total - complete;
            (unchecked > 0).then(|| {
                format!("{unchecked} of {total} work items unchecked")
            })
        },
    }
}

pub(crate) fn render_work_checklist(checklist: &WorkChecklist) -> String {
    let (complete, total) = checklist.progress();
    if total == 0 {
        return "no task items yet\n".to_string();
    }
    let mut output = format!("{complete}/{total} items complete\n");
    for item in &checklist.items {
        let marker = if item.complete { "x" } else { " " };
        output.push_str(&format!("- [{marker}] {}\n", item.text));
    }
    output
}

// ── artifact helpers ────────────────────────────────────────────────

/// Reports whether an artifact has authored content: notes must have
/// body content beyond their placeholder, folders must contain notes.
/// The layout comes from the artifact's declared pairing, never from
/// content.
pub(crate) async fn artifact_has_content(
    client: &nb_api::NbClient,
    folder: &str,
    structure: &crate::structures::Structure,
    artifact_id: &str,
    notebook: Option<&str>,
) -> Result<bool, String> {
    let Some(layout) =
        crate::structure_layout::layout_for(structure, artifact_id)
    else {
        return Ok(false);
    };
    match layout {
        crate::structure_layout::ArtifactLayout::Note(note) => {
            let selector = format!("{folder}/{note}.md");
            let content = client
                .show_note(nb_api::NoteTarget::selector(&selector), notebook)
                .await
                .and_then(|show| show_note_body(&show));
            classify_note_content(content, &selector)
        },
        crate::structure_layout::ArtifactLayout::Folder(subfolder) => {
            let listing = folder_listing(
                client,
                &format!("{folder}/{subfolder}"),
                notebook,
            )
            .await?;
            Ok(listing != "(empty)" && !listing.starts_with("0 "))
        },
    }
}

// ── metadata / configuration helpers (used by display) ──────────────

/// Resolves the live structure for a change's metadata: the binding
/// source for notebook paths, artifact targets, and display status.
pub(crate) fn structure_for(
    metadata: &crate::changes::ChangeMetadata,
) -> Result<crate::structures::Structure, OperationError> {
    let configuration =
        crate::configuration::load_configuration(&project_root())?;
    Ok(crate::structures::resolve_structure(
        Some(&metadata.structure),
        &configuration,
    )?)
}

pub(crate) fn metadata_summary(
    metadata: &crate::changes::ChangeMetadata,
) -> String {
    let title = metadata.title.as_deref().unwrap_or("(untitled)");
    format!(
        "Proposal: {id}\nTitle: {title}\nStatus: {status}\nStructure: {structure}\nNotebook: {notebook}\nUpdated: {updated}\n",
        id = metadata.proposal_id,
        status = metadata.status,
        structure = metadata.structure,
        notebook = metadata.notebook,
        updated = metadata.updated_at,
    )
}

/// Refuses a partially migrated namespace: `RECORD.md`
/// present alongside any old-layout evidence (`meta.md`,
/// `work.todo.md`, `proposal.md`, or a root todo note still
/// titled `work`). Without this, a half-migrated unchecked
/// `work` checklist could read as verified absence once the
/// new tasks selector runs. Old layout alone (no `RECORD.md`)
/// is left to each loader's fail-closed RECORD lookup.
pub(crate) fn refuse_mixed_layout(
    change_directory: &std::path::Path,
) -> Result<(), OperationError> {
    let Ok(read) = std::fs::read_dir(change_directory) else {
        return Ok(());
    };
    let mut names: Vec<String> = Vec::new();
    for entry in read.flatten() {
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    if !names.iter().any(|name| name == "RECORD.md") {
        return Ok(());
    }
    let mut mixture: Vec<String> = Vec::new();
    for old in ["meta.md", "work.todo.md", "proposal.md"] {
        if names.iter().any(|name| name == old) {
            mixture.push(old.to_string());
        }
    }
    // Prior fallback detection at the byte level, mirroring the
    // baseline gate selector: exact work-title lines anywhere in
    // the raw bytes (preamble tolerated, invalid UTF-8 elsewhere
    // still recognizable), with no basename exception — a
    // work-titled note at the future canonical basename is still
    // old-layout evidence. Uninspectable noncanonical entries
    // fail closed as mixture rather than reading as absence; a
    // non-regular canonical tasks occupant is left to the gate's
    // own hard error downstream.
    for name in &names {
        if !name.ends_with(".todo.md") {
            continue;
        }
        let path = change_directory.join(name);
        let canonical = name == "tasks.todo.md";
        let recognizable = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        bytes.split(|byte| *byte == b'\n').any(|line| {
                            let line =
                                line.strip_suffix(b"\r").unwrap_or(line);
                            line == b"# [ ] work" || line == b"# [x] work"
                        })
                    },
                    Err(_) => true,
                }
            },
            Ok(_) => !canonical,
            Err(_) => !canonical,
        };
        if recognizable && !mixture.contains(name) {
            mixture.push(name.clone());
        }
    }
    if mixture.is_empty() {
        return Ok(());
    }
    Err(OperationError::InvalidArgument(format!(
        "mixed notebook layout in {}: RECORD.md present alongside          old-layout {}; complete the migration before proceeding",
        change_directory.display(),
        mixture.join(", ")
    )))
}

pub(crate) async fn load_metadata(
    client: &nb_api::NbClient,
    folder: &str,
    notebook: Option<&str>,
) -> Result<crate::changes::ChangeMetadata, OperationError> {
    use crate::changes::{META_NOTE, parse_meta_note};
    // Missing-notebook lifecycle (pinned): display enters here
    // rather than through load_change_context, so genuine
    // notebook absence maps to the same proposal-not-found
    // outcome at this seam. Other failures — and missing or
    // malformed RECORD handling below — are unchanged.
    let notebook_root = match client.show_notebook_path(notebook).await {
        Ok(root) => root,
        Err(NbError::NotFound { .. }) => {
            return Err(OperationError::ChangeNotFound {
                notebook: notebook.unwrap_or_default().to_string(),
                proposal_id: folder
                    .strip_prefix("proposals/")
                    .unwrap_or(folder)
                    .to_string(),
            });
        },
        Err(error) => return Err(error.into()),
    };
    let change_directory = notebook_root.join(folder);
    refuse_mixed_layout(&change_directory)?;
    let show = client
        .show_note(
            nb_api::NoteTarget::selector(format!("{folder}/{META_NOTE}.md")),
            notebook,
        )
        .await?;
    let content = show_note_body(&show)?;
    Ok(parse_meta_note(&content)?)
}

// ── extension registry and storage binding helpers ─────────────────

pub(crate) use super::bindings::{
    KindBinding, LazyRegistry, bind_storage_side, count_kind_units,
    extension_registry, kind_bindings, storage_driver_conflict,
};
