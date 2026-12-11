//! Structure namespace layout: notebook manifestation of bound
//! artifacts and parts.
//!
//! Derives note-vs-folder layout from paired part templates, the
//! change-namespace inventory (folders, root notes), dependency
//! authoring order, and the small lookup helpers the render,
//! validate, display, and merge paths share.

use std::collections::HashSet;

use super::structures::{
    ArtifactDecl, ContractDecl, ProposalPartDecl, Structure,
};

/// Notebook layout of one artifact's manifestation within a change
/// namespace, derived from its paired part's location template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactLayout {
    /// A single note at the change root, named by the template
    /// without directories (for example `proposal.md` -> `proposal`).
    Note(String),
    /// A subfolder of the change namespace holding one note per
    /// document (for example `specifications/...` -> `specifications`).
    Folder(String),
}

/// Derives one part's notebook layout from its location template:
/// templates with a directory land in a folder, bare filenames are
/// root notes. The folder is the declared directory portion before
/// the last slash (never the filename prefix: load validation
/// refuses literal prefixes before `{artifact-id}`, so scaffold,
/// render, and target resolution share one directory-plus-suffix
/// rule). Templates without a placeholder name one fixed note.
pub fn part_layout(part: &ProposalPartDecl) -> ArtifactLayout {
    let location = part.storage.location.as_deref().unwrap_or("");
    if !location.contains("{artifact-id}") {
        let stem = location.strip_suffix(".md").unwrap_or(location);
        return ArtifactLayout::Note(stem.to_string());
    }
    let directory = crate::structure_binding::template_directory(location);
    if directory.is_empty() {
        ArtifactLayout::Note("{artifact-id}".to_string())
    } else {
        ArtifactLayout::Folder(directory.to_string())
    }
}

/// Returns the paired declarations for one artifact id: the artifact
/// and its declared source part.
pub fn artifact_pair<'a>(
    structure: &'a Structure,
    artifact_id: &str,
) -> Option<(&'a ArtifactDecl, &'a ProposalPartDecl)> {
    let artifact = structure
        .artifacts
        .iter()
        .find(|a| a.class_id == artifact_id)?;
    let source = artifact.source.as_deref().unwrap_or(&artifact.class_id);
    let part = structure
        .proposal_parts
        .iter()
        .find(|p| p.class_id == source)?;
    Some((artifact, part))
}

/// Returns the notebook layout for one artifact id through its
/// declared pairing.
pub fn layout_for(
    structure: &Structure,
    artifact_id: &str,
) -> Option<ArtifactLayout> {
    artifact_pair(structure, artifact_id).map(|(_, part)| part_layout(part))
}

/// Returns the contract for one contract id.
pub fn contract_for<'a>(
    structure: &'a Structure,
    contract_id: &str,
) -> Option<&'a ContractDecl> {
    structure.contracts.iter().find(|c| c.id == contract_id)
}

/// Returns the subfolder names a structure requires within a change
/// namespace, in artifact declaration order, plus folders for
/// unpaired whole parts (archive-only content still needs a home).
/// `{proposal-id}` segments are resolved for the given change; paths
/// are notebook-confined before they are used.
pub fn namespace_folders(
    structure: &Structure,
    proposal_id: &str,
) -> Result<Vec<String>, crate::structures::StructureError> {
    let mut folders: Vec<String> = Vec::new();
    for artifact in &structure.artifacts {
        if let Some(ArtifactLayout::Folder(name)) =
            layout_for(structure, &artifact.class_id)
        {
            let resolved = crate::structure_binding::resolve_notebook_segment(
                &name,
                proposal_id,
            )?;
            if !folders.contains(&resolved) {
                folders.push(resolved);
            }
        }
    }
    for part in &structure.proposal_parts {
        let paired = structure.artifacts.iter().any(|artifact| {
            artifact.source.as_deref().unwrap_or(&artifact.class_id)
                == part.class_id
        });
        if paired {
            continue;
        }
        if let ArtifactLayout::Folder(name) = part_layout(part) {
            let resolved = crate::structure_binding::resolve_notebook_segment(
                &name,
                proposal_id,
            )?;
            if !folders.contains(&resolved) {
                folders.push(resolved);
            }
        }
    }
    Ok(folders)
}

/// Returns the note names a structure requires at the change root, in
/// artifact declaration order, plus root notes for unpaired whole
/// parts. `{proposal-id}` segments are resolved for the given change.
pub fn namespace_notes(
    structure: &Structure,
    proposal_id: &str,
) -> Result<Vec<String>, crate::structures::StructureError> {
    let mut notes: Vec<String> = Vec::new();
    for artifact in &structure.artifacts {
        if let Some(ArtifactLayout::Note(name)) =
            layout_for(structure, &artifact.class_id)
        {
            let resolved = crate::structure_binding::resolve_notebook_segment(
                &name,
                proposal_id,
            )?;
            if !notes.contains(&resolved) {
                notes.push(resolved);
            }
        }
    }
    for part in &structure.proposal_parts {
        let paired = structure.artifacts.iter().any(|artifact| {
            artifact.source.as_deref().unwrap_or(&artifact.class_id)
                == part.class_id
        });
        if paired {
            continue;
        }
        if let ArtifactLayout::Note(name) = part_layout(part) {
            let resolved = crate::structure_binding::resolve_notebook_segment(
                &name,
                proposal_id,
            )?;
            if !notes.contains(&resolved) {
                notes.push(resolved);
            }
        }
    }
    Ok(notes)
}

/// Returns artifacts in a dependency-respecting authoring order:
/// every artifact appears after all artifacts it requires, with
/// declaration order preserved among peers.
pub fn authoring_order(structure: &Structure) -> Vec<&ArtifactDecl> {
    let mut ordered = Vec::with_capacity(structure.artifacts.len());
    let mut placed: HashSet<&str> = HashSet::new();
    while ordered.len() < structure.artifacts.len() {
        let mut progressed = false;
        for artifact in &structure.artifacts {
            if placed.contains(artifact.class_id.as_str()) {
                continue;
            }
            if artifact
                .requires
                .iter()
                .all(|dependency| placed.contains(dependency.as_str()))
            {
                placed.insert(artifact.class_id.as_str());
                ordered.push(artifact);
                progressed = true;
            }
        }
        debug_assert!(progressed, "validated structures have no cycles");
        if !progressed {
            break;
        }
    }
    ordered
}
