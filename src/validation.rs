//! Native change validation over the structure bindings.
//!
//! Applies structural rules to a change's rendered documents without
//! invoking any external binary: structure-required artifacts must
//! carry authored content, and documents whose paired part declares
//! differential mode must satisfy the OpenSpec 1.x
//! requirement/scenario/delta grammar. Diagnostics identify notebook
//! notes and artifact ids, with 1-indexed line numbers within the
//! note where feasible — never scratch or repository file paths.

use std::collections::HashSet;
use std::fmt;

use serde::Serialize;

use crate::changes::{
    first_h1_title, h2_section_content, note_has_authored_content,
};
use crate::grammar::{Requirement, parse_delta_specification};
use crate::rendering::RenderedDocument;
use crate::structure_layout::{
    ArtifactLayout, artifact_pair, contract_for, layout_for, part_layout,
};
use crate::structures::{PartMode, Structure};

/// Umbrella layer of a validation diagnostic, owned by the MCP
/// tool surface: storage-format failures vs content-interpretation
/// failures. Specific codes travel in [`Diagnostic::detail`],
/// owned by the producing format/interpretation registries.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiagnosticCode {
    /// The storage format itself is malformed for its document shape.
    InvalidStorageFormat,
    /// The content violates its interpretation's grammar or contract.
    InvalidContentInterpretation,
}

/// One validation violation, anchored to a notebook note.
///
/// Serialized verbatim into the MCP `validate` tool's structured
/// return — the field names below are the wire-format contract.
/// `line` is null when the failure is required-artifact or
/// document-level rather than line-anchored.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Diagnostic {
    /// Notebook note path, for example
    /// `proposals/add-foo/specifications/user-auth.md`.
    pub note: String,
    /// Structure artifact the note belongs to.
    pub artifact_id: String,
    /// 1-indexed line within the note content, where feasible.
    pub line: Option<usize>,
    /// The violated rule, stated for humans and agents alike.
    pub message: String,
    /// Umbrella layer of the failure, for structured consumers.
    pub code: DiagnosticCode,
    /// Registry-owned specific code from the producing layer
    /// (format-owned under `InvalidStorageFormat`,
    /// interpretation-owned under `InvalidContentInterpretation`).
    pub detail: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(
                formatter,
                "{note}:{line}: [{artifact}] {message}",
                note = self.note,
                artifact = self.artifact_id,
                message = self.message,
            ),
            None => write!(
                formatter,
                "{note}: [{artifact}] {message}",
                note = self.note,
                artifact = self.artifact_id,
                message = self.message,
            ),
        }
    }
}

/// A failed validation: the change id and every diagnostic found.
///
/// Displays as a summary line followed by one diagnostic per line in
/// `note:line: [artifact] message` form, so agents can split lines
/// and map each violation back to its notebook note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidationFailure {
    /// The validated change.
    pub change_id: String,
    /// Violations in document order.
    pub diagnostics: Vec<Diagnostic>,
}

impl fmt::Display for ValidationFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.diagnostics.len();
        let noun = if count == 1 {
            "violation"
        } else {
            "violations"
        };
        write!(
            formatter,
            "change {change_id} is invalid: {count} {noun}",
            change_id = self.change_id,
        )?;
        for diagnostic in &self.diagnostics {
            write!(formatter, "\n{diagnostic}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationFailure {}

/// Validates a change's rendered documents against its structure.
///
/// Reports missing required artifacts first, in structure declaration
/// order, then grammar violations per document in document order.
/// An empty result means the change is valid.
pub fn validate_change(
    documents: &[RenderedDocument],
    structure: &Structure,
    change_folder: &str,
) -> Vec<Diagnostic> {
    // Note paths bind `{proposal-id}` to the change id, exactly as
    // rendering does, so diagnostics name the same files that render.
    let proposal_id = change_folder.rsplit('/').next().unwrap_or("");
    let mut diagnostics = Vec::new();
    for artifact in &structure.artifacts {
        if !artifact.required {
            continue;
        }
        // A file within a folder artifact exists only because someone
        // authored it; a root note also has to outgrow its scaffold
        // placeholder to count.
        let layout = layout_for(structure, &artifact.class_id);
        let authored = documents.iter().any(|document| {
            document.artifact_id == artifact.class_id
                && match layout {
                    Some(ArtifactLayout::Note(_)) | None => {
                        note_has_authored_content(&document.content)
                    },
                    Some(ArtifactLayout::Folder(_)) => true,
                }
        });
        if authored {
            continue;
        }
        let note = match layout_for(structure, &artifact.class_id) {
            Some(ArtifactLayout::Note(stem)) => {
                match crate::structure_binding::resolve_notebook_segment(
                    &stem,
                    proposal_id,
                ) {
                    Ok(note) => format!("{change_folder}/{note}.md"),
                    Err(_) => format!("{change_folder}/{stem}.md"),
                }
            },
            Some(ArtifactLayout::Folder(folder)) => {
                match crate::structure_binding::resolve_notebook_segment(
                    &folder,
                    proposal_id,
                ) {
                    Ok(directory) => {
                        format!("{change_folder}/{directory}/")
                    },
                    Err(_) => format!("{change_folder}/{folder}/"),
                }
            },
            None => format!("{change_folder}/{}.md", artifact.class_id),
        };
        diagnostics.push(Diagnostic {
            note,
            artifact_id: artifact.class_id.clone(),
            line: None,
            message: "required artifact has no authored content".to_string(),
            code: DiagnosticCode::InvalidContentInterpretation,
            detail: "required-artifact-empty".to_string(),
        });
    }
    for document in documents {
        let Some((_, part)) = artifact_pair(structure, &document.artifact_id)
        else {
            continue;
        };
        if part.mode != PartMode::Differential {
            continue;
        }
        // A scaffolded root note awaiting authorship is already covered
        // by the required-artifact rule; a file within a folder artifact
        // exists only because someone authored it, so it always faces
        // the grammar. The layout comes from the paired part, never
        // from content.
        let authored = match part_layout(part) {
            ArtifactLayout::Note(_) => {
                note_has_authored_content(&document.content)
            },
            ArtifactLayout::Folder(_) => true,
        };
        if !authored {
            continue;
        }
        validate_delta_document(document, &mut diagnostics);
    }

    // Structural checks: H1 heading presence and required sections.
    // Section requirements come from the artifact's contract.
    for document in documents {
        let Some((artifact, part)) =
            artifact_pair(structure, &document.artifact_id)
        else {
            continue;
        };
        let authored = match part_layout(part) {
            ArtifactLayout::Note(_) => {
                note_has_authored_content(&document.content)
            },
            ArtifactLayout::Folder(_) => true,
        };
        if !authored {
            continue;
        }
        if first_h1_title(&document.content).is_none() {
            diagnostics.push(document_diagnostic(
                document,
                None,
                DiagnosticCode::InvalidStorageFormat,
                "missing-h1-heading",
                "document has no H1 heading".to_string(),
            ));
        }
        let required_sections = contract_for(structure, &artifact.contract)
            .map(|contract| contract.arguments.require.clone())
            .unwrap_or_default();
        for section in &required_sections {
            match h2_section_content(&document.content, section) {
                None => diagnostics.push(document_diagnostic(
                    document,
                    None,
                    DiagnosticCode::InvalidContentInterpretation,
                    "missing-required-section",
                    format!("missing required ## {section} section"),
                )),
                Some(false) => diagnostics.push(document_diagnostic(
                    document,
                    None,
                    DiagnosticCode::InvalidContentInterpretation,
                    "empty-required-section",
                    format!("required ## {section} section is empty"),
                )),
                Some(true) => {},
            }
        }
    }

    diagnostics
}

/// Applies the delta-specification grammar rules to one document.
fn validate_delta_document(
    document: &RenderedDocument,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let delta = parse_delta_specification(&document.content);
    let presence = delta.presence;
    if !(presence.added
        || presence.modified
        || presence.removed
        || presence.renamed)
    {
        diagnostics.push(document_diagnostic(
            document,
            None,
            DiagnosticCode::InvalidContentInterpretation,
            "no-delta-sections",
            "no delta sections (ADDED, MODIFIED, REMOVED, or RENAMED Requirements)".to_string(),
        ));
        return;
    }
    if presence.added && delta.added.is_empty() {
        diagnostics.push(document_diagnostic(
            document,
            None,
            DiagnosticCode::InvalidContentInterpretation,
            "empty-section",
            "ADDED Requirements section declares no requirements".to_string(),
        ));
    }
    if presence.modified && delta.modified.is_empty() {
        diagnostics.push(document_diagnostic(
            document,
            None,
            DiagnosticCode::InvalidContentInterpretation,
            "empty-section",
            "MODIFIED Requirements section declares no requirements"
                .to_string(),
        ));
    }
    if presence.removed && delta.removed.is_empty() {
        diagnostics.push(document_diagnostic(
            document,
            None,
            DiagnosticCode::InvalidContentInterpretation,
            "empty-section",
            "REMOVED Requirements section names no requirements".to_string(),
        ));
    }
    if presence.renamed && delta.renamed.is_empty() {
        diagnostics.push(document_diagnostic(
            document,
            None,
            DiagnosticCode::InvalidContentInterpretation,
            "empty-section",
            "RENAMED Requirements section contains no FROM:/TO: pairs"
                .to_string(),
        ));
    }
    validate_requirements(&delta.added, "ADDED", document, diagnostics);
    validate_requirements(&delta.modified, "MODIFIED", document, diagnostics);
}

/// Applies the requirement-block rules to one delta section: unique
/// names, normative text, and at least one scenario with content.
fn validate_requirements(
    requirements: &[Requirement],
    section: &str,
    document: &RenderedDocument,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut seen: HashSet<&str> = HashSet::new();
    for requirement in requirements {
        if !seen.insert(requirement.name.as_str()) {
            diagnostics.push(document_diagnostic(
                document,
                Some(requirement.line),
                DiagnosticCode::InvalidContentInterpretation,
                "duplicate-requirement",
                format!(
                    "duplicate requirement name in {section} Requirements: {}",
                    requirement.name
                ),
            ));
        }
        if requirement.text.is_none() {
            diagnostics.push(document_diagnostic(
                document,
                Some(requirement.line),
                DiagnosticCode::InvalidContentInterpretation,
                "missing-normative-text",
                format!(
                    "requirement {} has no normative text",
                    requirement.name
                ),
            ));
        }
        if requirement.scenarios.is_empty() {
            diagnostics.push(document_diagnostic(
                document,
                Some(requirement.line),
                DiagnosticCode::InvalidContentInterpretation,
                "missing-scenario",
                format!(
                    "requirement {} has no #### Scenario: block",
                    requirement.name
                ),
            ));
        }
        for scenario in &requirement.scenarios {
            if scenario.body.is_empty() {
                diagnostics.push(document_diagnostic(
                    document,
                    Some(scenario.line),
                    DiagnosticCode::InvalidContentInterpretation,
                    "empty-scenario",
                    format!(
                        "scenario {} has no WHEN/THEN content",
                        scenario.name
                    ),
                ));
            }
        }
    }
}

fn document_diagnostic(
    document: &RenderedDocument,
    line: Option<usize>,
    code: DiagnosticCode,
    detail: &str,
    message: String,
) -> Diagnostic {
    Diagnostic {
        note: document.source_note.clone(),
        artifact_id: document.artifact_id.clone(),
        line,
        message,
        code,
        detail: detail.to_string(),
    }
}
