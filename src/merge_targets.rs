//! Merge target inspection and status classification.
//!
//! Confinement-checked reads, ownership/drift classification, the
//! display-facing `target_status`, and stale-target detection live
//! here so `merging` stays focused on planning reports and the
//! write phase. Factual behavior is unchanged by the move.

use std::path::{Path, PathBuf};

use crate::merging::{
    MergeError, Refusal, RefusalReason, plan_document_body_with_mode,
};
use crate::provenance;
use crate::rendering::RenderedDocument;

/// Merge target status relative to a change, as reported by
/// `display` and consulted during merge planning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetStatus {
    /// No file at the target yet.
    NotMerged,
    /// Target matches what this change's notes render to.
    Current,
    /// Target is clean but the notebook has newer content.
    UpdatePending,
    /// Target body no longer matches its provenance hash.
    Drifted,
    /// A file without provenance occupies the target.
    Unmanaged,
    /// The target's provenance names a different change and its body
    /// still matches that provenance: clean succession is available
    /// (a merge inherits the target without `--force`).
    OwnedByOtherChange(String),
    /// The target's provenance names a different change AND its body
    /// no longer matches that provenance: takeover requires `--force`.
    ForeignDrifted(String),
    /// A directory (or other non-file) occupies the target.
    NonFile,
    /// The document's delta operations cannot apply to the target
    /// (incoherence, dangling names, unparseable base): merge would
    /// refuse rather than write. Display-only; merge planning turns
    /// the same failure into a refusal.
    Unmergeable(String),
}

impl std::fmt::Display for TargetStatus {
    fn fmt(
        &self,
        formatter: &mut std::fmt::Formatter<'_>,
    ) -> std::fmt::Result {
        match self {
            TargetStatus::NotMerged => write!(formatter, "not merged"),
            TargetStatus::Current => write!(formatter, "merged, current"),
            TargetStatus::UpdatePending => {
                write!(formatter, "merged, notebook update pending")
            },
            TargetStatus::Drifted => {
                write!(formatter, "drifted (hand edits since last merge)")
            },
            TargetStatus::Unmanaged => {
                write!(
                    formatter,
                    "unmanaged file at target (not written by nbspec)"
                )
            },
            TargetStatus::OwnedByOtherChange(proposal_id) => {
                write!(
                    formatter,
                    "owned by change {proposal_id}; clean succession available"
                )
            },
            TargetStatus::ForeignDrifted(proposal_id) => {
                write!(
                    formatter,
                    "owned by change {proposal_id}, drifted since its materialization"
                )
            },
            TargetStatus::NonFile => {
                write!(formatter, "blocked: a non-file occupies the target")
            },
            TargetStatus::Unmergeable(reason) => {
                write!(formatter, "unmergeable delta: {reason}")
            },
        }
    }
}

/// One confined inspection of a merge target: absent, a non-file
/// occupant, or a real file with its body already read.
pub(crate) enum TargetRead {
    Absent,
    NonFile,
    Body(String),
}

/// Reads one merge target under confinement: absent targets,
/// non-file occupants, and real-file bodies without parsing.
pub(crate) fn read_target_body(
    project_root: &Path,
    target_path: &str,
) -> Result<TargetRead, MergeError> {
    let absolute = match inspect_confined_target(project_root, target_path)? {
        ConfinedTarget::Absent { .. } => return Ok(TargetRead::Absent),
        ConfinedTarget::NonFile { .. } => return Ok(TargetRead::NonFile),
        ConfinedTarget::RealFile { absolute } => absolute,
    };
    let content = std::fs::read_to_string(&absolute)
        .map_err(|error| MergeError::io(&absolute, error))?;
    Ok(TargetRead::Body(content))
}

/// Finds an unmigrated underscore-stem counterpart of an absent
/// derived target: a regular file in the target directory whose
/// stem normalizes (lowercase, `-`/`_` separator runs collapsed —
/// the same equivalence materialization uses) to the derived
/// stem, carries a provenance header, and is not the derived path
/// itself. Returns `(counterpart_path, owner_change)`. Absence of
/// the directory or of any qualifying entry is `None`; this is
/// the fail-closed rollout guard that refuses to twin-create a
/// kebab-case target beside its snake_case original.
pub(crate) fn find_unmigrated_counterpart(
    project_root: &Path,
    target_path: &str,
) -> Result<Option<(String, String)>, MergeError> {
    // Root-level targets (no directory segment) scan the project
    // root itself; the derived path naming below stays relative.
    let (directory, file) = match target_path.rsplit_once('/') {
        Some((directory, file)) => (directory.to_string(), file),
        None => (String::new(), target_path),
    };
    let Some(stem) = file.strip_suffix(".md") else {
        return Ok(None);
    };
    let wanted = crate::rendering::kebab_stem(stem);
    let dir_absolute = if directory.is_empty() {
        project_root.to_path_buf()
    } else {
        project_root.join(&directory)
    };
    let entries = match std::fs::read_dir(&dir_absolute) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        },
        Err(error) => return Err(MergeError::io(&dir_absolute, error)),
    };
    for entry in entries {
        let entry =
            entry.map_err(|error| MergeError::io(&dir_absolute, error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(entry_stem) = name.strip_suffix(".md") else {
            continue;
        };
        if entry_stem == stem
            || crate::rendering::kebab_stem(entry_stem) != wanted
        {
            continue;
        }
        let path = entry.path();
        // A plausible counterpart (stem-equivalent) that cannot be
        // inspected must fail closed, never read as confident absence.
        match std::fs::symlink_metadata(&path) {
            Ok(metadata)
                if metadata.is_file()
                    && !metadata.file_type().is_symlink() => {},
            Ok(_) => continue,
            Err(error) => return Err(MergeError::io(&path, error)),
        }
        let raw = std::fs::read_to_string(&path)
            .map_err(|error| MergeError::io(&path, error))?;
        let (provenance, _) = crate::provenance::split_document(&raw);
        if let Some(provenance) = provenance {
            let counterpart = if directory.is_empty() {
                name.clone()
            } else {
                format!("{directory}/{name}")
            };
            return Ok(Some((counterpart, provenance.proposal_id)));
        }
    }
    Ok(None)
}

/// Classifies an already-read target body against a planned durable
/// body: ownership, drift, and rebuilt comparison. The succession
/// test compares the target's CURRENT content against the hash in
/// its OWN provenance header — never the proposed new content
/// against the old header.
pub(crate) fn classify_target_body(
    content: &str,
    new_body: &str,
    proposal_id: &str,
) -> TargetStatus {
    match ownership_state(content, proposal_id) {
        // Refine the clean-proceed placeholder against the PLANNED
        // body (rebuilt for surgical documents), never the raw delta
        // note: idempotent no-op merges report Current instead of
        // perpetual UpdatePending rewrites.
        TargetStatus::UpdatePending => {
            let (_, body) = provenance::split_document(content);
            if body == new_body {
                TargetStatus::Current
            } else {
                TargetStatus::UpdatePending
            }
        },
        state => state,
    }
}

/// Classifies target ownership and drift without comparing content:
/// the state phase of planning, which precedes application so
/// authors fix target state before hearing about dangling names.
/// Returns `UpdatePending` as the clean-proceed placeholder for
/// hash-valid own targets; callers refine it against the planned
/// body via [`classify_target_body`].
pub(crate) fn ownership_state(
    content: &str,
    proposal_id: &str,
) -> TargetStatus {
    let (header, body) = provenance::split_document(content);
    let Some(header) = header else {
        return TargetStatus::Unmanaged;
    };
    if header.proposal_id != proposal_id {
        // The succession test compares the target's CURRENT content
        // against the hash in its OWN provenance header — never the
        // proposed new content against the old header.
        if provenance::body_matches(&header, body) {
            return TargetStatus::OwnedByOtherChange(header.proposal_id);
        }
        return TargetStatus::ForeignDrifted(header.proposal_id);
    }
    if !provenance::body_matches(&header, body) {
        return TargetStatus::Drifted;
    }
    TargetStatus::UpdatePending
}

/// Classifies the merge target of one rendered document.
///
/// Surgical documents plan against the target and compare the
/// REBUILT body; planning failures report `Unmergeable` (display
/// stays total — merge planning turns the same failure into a
/// refusal).
///
/// # Errors
///
/// Returns [`MergeError::Io`] when the target path escapes confinement
/// (symlink ancestor or target-file symlink), when an intermediate
/// component exists but is not a directory, or when an existing real
/// target file cannot be read.
pub fn target_status(
    document: &RenderedDocument,
    project_root: &Path,
    proposal_id: &str,
) -> Result<TargetStatus, MergeError> {
    target_status_with_structure(
        document,
        project_root,
        proposal_id,
        &crate::structures::default_structure(),
    )
}

/// Classifies one merge target under an explicit structure: the
/// display/status preview of the production merge path. Declared
/// modes govern planning (never sniffed); documents whose artifact
/// has no binding report `Unmergeable`.
///
/// # Errors
///
/// Returns [`MergeError::Io`] under the same confinement conditions
/// as [`target_status`].
pub fn target_status_with_structure(
    document: &RenderedDocument,
    project_root: &Path,
    proposal_id: &str,
    structure: &crate::structures::Structure,
) -> Result<TargetStatus, MergeError> {
    let Some(target_path) = &document.target_path else {
        return Ok(TargetStatus::NotMerged);
    };
    // Declared mode governs the preview, exactly as in merge
    // planning. Extension-selected bindings are not previewed:
    // parsing would launch a subprocess, so the preview reports
    // explicitly that merge planning decides at merge time.
    let mode = match crate::structure_binding::part_mode(
        structure,
        &document.artifact_id,
    ) {
        Ok(mode) => mode,
        Err(_) => {
            return Ok(TargetStatus::Unmergeable(
                "artifact has no structure binding".to_string(),
            ));
        },
    };
    if let Some((artifact, part)) = crate::structure_layout::artifact_pair(
        structure,
        &document.artifact_id,
    ) && (artifact.storage.profile.is_some()
        || part.storage.profile.is_some())
    {
        return Ok(TargetStatus::Unmergeable(
            "extension-based status is not evaluated in previews; merge planning decides without launching here".to_string(),
        ));
    }
    let surgical = mode == crate::structures::PartMode::Differential;
    let interpretation = crate::structure_binding::resolve_doc_binding(
        structure,
        &document.artifact_id,
    )
    .map_or("", |(_, _, contract)| contract.interpretation.as_str())
    .to_string();
    let native =
        crate::format::native_format_for_interpretation(&interpretation);
    if surgical && native.is_none() {
        return Ok(TargetStatus::Unmergeable(format!(
            "no shipped grammar for interpretation {interpretation:?}; \
             rename the contract interpretation or select a storage              driver"
        )));
    }
    let native_fallback = crate::format::MarkdownFormat;
    let format: &dyn crate::format::StorageFormat =
        native.as_deref().unwrap_or(&native_fallback);
    let target = read_target_body(project_root, target_path)?;
    // Shared native declaration gate: a native differential carrying
    // no operation declaration previews as unmergeable with the same
    // reason merge refuses. Extension-selected bindings returned
    // above without launching; declared empty differentials keep
    // their warn-and-skip path downstream.
    if surgical
        && let Some(message) = format.declaration_diagnostic(&document.content)
    {
        return Ok(TargetStatus::Unmergeable(message));
    }
    // Coherence before state: target-independent authoring errors
    // surface even when the target itself would also refuse. Only
    // declared delta documents carrying delta sections validate.
    if surgical
        && let Err(failure) = crate::delta_apply::check_delta_coherence_with(
            format,
            &document.content,
        )
    {
        return Ok(TargetStatus::Unmergeable(failure.message()));
    }
    // State before application: fix target state before hearing
    // about dangling names. Only clean targets plan for comparison.
    match target {
        TargetRead::Absent => {
            // Display never forces: status reflects the unforced plan.
            match plan_document_body_with_mode(
                document,
                target_path,
                &target,
                false,
                format,
                mode,
            ) {
                Ok(_) => Ok(TargetStatus::NotMerged),
                Err(RefusalReason::IncoherentDelta(message))
                | Err(RefusalReason::DanglingDelta(message)) => {
                    Ok(TargetStatus::Unmergeable(message))
                },
                Err(_) => Ok(TargetStatus::Unmergeable(
                    "delta planning failed".to_string(),
                )),
            }
        },
        TargetRead::NonFile => Ok(TargetStatus::NonFile),
        TargetRead::Body(ref body) => {
            let state = ownership_state(body, proposal_id);
            if state != TargetStatus::UpdatePending {
                return Ok(state);
            }
            match plan_document_body_with_mode(
                document,
                target_path,
                &target,
                false,
                format,
                mode,
            ) {
                Ok(planned) => {
                    if planned.skipped {
                        return Ok(TargetStatus::NotMerged);
                    }
                    Ok(classify_target_body(
                        body,
                        &planned.new_body,
                        proposal_id,
                    ))
                },
                Err(RefusalReason::IncoherentDelta(message))
                | Err(RefusalReason::DanglingDelta(message)) => {
                    Ok(TargetStatus::Unmergeable(message))
                },
                Err(_) => Ok(TargetStatus::Unmergeable(
                    "delta planning failed".to_string(),
                )),
            }
        },
    }
}

/// Scans merge-target directories for files whose provenance names a
/// source note in the current change but whose path no longer matches
/// the rendered target. This detects H1-slug renames on
/// timestamp-named notes: the old target remains in the repository
/// after the slug changes.
///
/// Fails closed: any filesystem error (metadata, read_dir, entry,
/// read) returns `MergeError::Io` before any merge effects. Every
/// existing path component under the project root is validated with
/// non-following metadata; symlink ancestors and non-directory
/// intermediate components refuse. Symlink entries inside a real
/// directory are skipped (not followed).
pub(crate) fn detect_stale_targets(
    documents: &[RenderedDocument],
    project_root: &Path,
    proposal_id: &str,
) -> Result<Vec<Refusal>, MergeError> {
    use std::collections::HashMap;
    let mut source_to_target: HashMap<&str, &str> = HashMap::new();
    let mut target_dirs: HashMap<String, ()> = HashMap::new();
    for doc in documents {
        let Some(target) = &doc.target_path else {
            continue;
        };
        source_to_target.insert(doc.source_note.as_str(), target.as_str());
        let parent = Path::new(target)
            .parent()
            .and_then(|p| p.to_str())
            .unwrap_or("");
        target_dirs.entry(parent.to_string()).or_default();
    }
    let mut refusals = Vec::new();
    for dir in target_dirs.keys() {
        let Some(abs_dir) = probe_confined_directory(project_root, dir)?
        else {
            continue;
        };
        let entries = std::fs::read_dir(&abs_dir)
            .map_err(|e| MergeError::io(&abs_dir, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| MergeError::io(&abs_dir, e))?;
            let file_type = entry
                .file_type()
                .map_err(|e| MergeError::io(&entry.path(), e))?;
            if file_type.is_symlink() || !file_type.is_file() {
                continue;
            }
            let path = entry.path();
            let filename = entry.file_name().to_string_lossy().to_string();
            if !filename.ends_with(".md") {
                continue;
            }
            let rel_path = if dir.is_empty() {
                filename
            } else {
                format!("{dir}/{filename}")
            };
            let content = std::fs::read_to_string(&path)
                .map_err(|e| MergeError::io(&path, e))?;
            let (header, _) = provenance::split_document(&content);
            let Some(header) = header else {
                continue;
            };
            if header.proposal_id != proposal_id {
                continue;
            }
            if let Some(&expected_target) =
                source_to_target.get(header.note.as_str())
                && rel_path != expected_target
            {
                refusals.push(Refusal {
                    target: rel_path,
                    reason: RefusalReason::StaleTarget {
                        source_note: header.note.clone(),
                        new_target: expected_target.to_string(),
                    },
                });
            }
        }
    }
    Ok(refusals)
}

/// Outcome of a confined inspection of one durable target path.
pub(crate) enum ConfinedTarget {
    /// No final component; every existing ancestor is a real directory.
    Absent { absolute: PathBuf },
    /// Final component is a real regular file under confined ancestors.
    RealFile { absolute: PathBuf },
    /// Final component is a real non-file (directory or special).
    NonFile { absolute: PathBuf },
}

/// Walks each component of `relative` under `project_root` with
/// non-following metadata. Rejects symlink components (ancestors or
/// final) and intermediate non-directory occupants so merge never
/// follows a link out of the repository or treats ENOTDIR as absence.
pub(crate) fn inspect_confined_target(
    project_root: &Path,
    relative: &str,
) -> Result<ConfinedTarget, MergeError> {
    let relative_path = Path::new(relative);
    let mut absolute = project_root.to_path_buf();
    let components: Vec<_> = relative_path
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    if components.is_empty() {
        return Err(MergeError::io(
            project_root,
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "empty durable target path",
            ),
        ));
    }
    let last = components.len() - 1;
    for (index, name) in components.iter().enumerate() {
        absolute.push(name);
        let metadata = match std::fs::symlink_metadata(&absolute) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // Remainder is absent. Ancestors so far were real dirs.
                // Build the absent absolute from the confined Normal
                // components only, never by re-joining the raw
                // relative path (which could reintroduce separators
                // or dot components the walk filtered out).
                let mut absent = absolute.clone();
                for name in &components[index + 1..] {
                    absent.push(name);
                }
                return Ok(ConfinedTarget::Absent { absolute: absent });
            },
            Err(error) => return Err(MergeError::io(&absolute, error)),
            Ok(metadata) => metadata,
        };
        if metadata.file_type().is_symlink() {
            return Err(symlink_refusal(&absolute));
        }
        if index < last {
            if !metadata.is_dir() {
                return Err(MergeError::io(
                    &absolute,
                    std::io::Error::new(
                        std::io::ErrorKind::NotADirectory,
                        "intermediate path component is not a directory",
                    ),
                ));
            }
            continue;
        }
        // Final component.
        if metadata.is_file() {
            return Ok(ConfinedTarget::RealFile { absolute });
        }
        return Ok(ConfinedTarget::NonFile { absolute });
    }
    unreachable!("components non-empty")
}

/// Probes a target-directory relative path with full ancestor
/// confinement. Returns `Ok(Some(absolute))` for a real directory,
/// `Ok(None)` when absent, and `Err` for symlinks, non-directory
/// intermediates/final, or metadata failures.
pub(crate) fn probe_confined_directory(
    project_root: &Path,
    relative: &str,
) -> Result<Option<PathBuf>, MergeError> {
    if relative.is_empty() {
        return Ok(Some(project_root.to_path_buf()));
    }
    match inspect_confined_target(project_root, relative)? {
        ConfinedTarget::Absent { .. } => Ok(None),
        ConfinedTarget::RealFile { absolute }
        | ConfinedTarget::NonFile { absolute } => {
            // For a directory probe the final component must be a real
            // directory. RealFile and non-dir NonFile are failures;
            // a real directory arrives as NonFile (not is_file).
            let metadata = std::fs::symlink_metadata(&absolute)
                .map_err(|error| MergeError::io(&absolute, error))?;
            if metadata.file_type().is_symlink() {
                return Err(symlink_refusal(&absolute));
            }
            if metadata.is_dir() {
                Ok(Some(absolute))
            } else {
                Err(MergeError::io(
                    &absolute,
                    std::io::Error::new(
                        std::io::ErrorKind::NotADirectory,
                        "target parent exists and is not a directory",
                    ),
                ))
            }
        },
    }
}

pub(crate) fn symlink_refusal(path: &Path) -> MergeError {
    MergeError::io(
        path,
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "symlink on durable target path; refusing to follow",
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_target_absolute_uses_confined_components() {
        let root = std::env::temp_dir().join(format!(
            "nbspec-confined-absent-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let inspected = inspect_confined_target(&root, "a/../b.md").unwrap();
        let ConfinedTarget::Absent { absolute } = inspected else {
            panic!("expected absent target");
        };
        assert_eq!(absolute, root.join("a").join("b.md"));
        assert!(!absolute.to_string_lossy().contains(".."));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
