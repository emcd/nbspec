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
use crate::grammar::{
    Requirement, fold_requirement_name, has_exact_requirements_section,
    parse_delta_specification, parse_requirements_container,
};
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
    pub proposal_id: String,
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
            "proposal {proposal_id} is invalid: {count} {noun}",
            proposal_id = self.proposal_id,
        )?;
        for diagnostic in &self.diagnostics {
            write!(formatter, "\n{diagnostic}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationFailure {}

/// One item of a bulk validation sweep: a change namespace or a
/// durable artifact document, with its outcome. `error` carries
/// load/parse/enumeration failures; grammar failures carry
/// `diagnostics`. Both are empty/null on a valid item.
#[derive(Clone, Debug, Serialize)]
pub struct BulkItemResult {
    /// Item kind: `proposal` or `artifact`.
    pub kind: String,
    /// Change-id for proposals; repository-relative path (or the
    /// enumeration identity) for artifacts.
    pub id: String,
    /// Whether the item passed.
    pub valid: bool,
    /// Grammar diagnostics; empty when valid or on error items.
    pub diagnostics: Vec<Diagnostic>,
    /// Load/parse/enumeration error text; null when valid.
    pub error: Option<String>,
}

impl BulkItemResult {
    /// A passing item.
    pub fn valid(kind: &str, id: &str) -> Self {
        Self {
            kind: kind.to_string(),
            id: id.to_string(),
            valid: true,
            diagnostics: Vec::new(),
            error: None,
        }
    }

    /// An item failing grammar checks.
    pub fn invalid(
        kind: &str,
        id: &str,
        diagnostics: Vec<Diagnostic>,
    ) -> Self {
        Self {
            kind: kind.to_string(),
            id: id.to_string(),
            valid: false,
            diagnostics,
            error: None,
        }
    }

    /// An item failing to load, parse, or enumerate.
    pub fn error(kind: &str, id: &str, error: String) -> Self {
        Self {
            kind: kind.to_string(),
            id: id.to_string(),
            valid: false,
            diagnostics: Vec::new(),
            error: Some(error),
        }
    }
}

/// A failed bulk validation sweep, carrying every item result.
/// Display renders the full report: totals line first, one line
/// per item, then invalid items' diagnostics in the existing
/// `note:line: [artifact] message` form.
#[derive(Clone, Debug)]
pub struct BulkValidationFailure {
    /// Sweep scope: `proposals`, `artifacts`, or `all`.
    pub scope: String,
    /// Per-item results in report order.
    pub results: Vec<BulkItemResult>,
}

impl BulkValidationFailure {
    /// (passed, failed, total) counts over the results.
    pub fn totals(&self) -> (usize, usize, usize) {
        let failed = self.results.iter().filter(|item| !item.valid).count();
        let total = self.results.len();
        (total - failed, failed, total)
    }

    /// The full text report shared by CLI failure and success.
    pub fn report(&self) -> String {
        let (passed, failed, total) = self.totals();
        let mut text = format!(
            "validate: {passed} passed, {failed} failed ({total} items)"
        );
        for item in &self.results {
            if item.valid {
                text.push_str(&format!(
                    "\n- {} {}: valid",
                    item.kind, item.id
                ));
            } else if let Some(error) = &item.error {
                let first_line = error.lines().next().unwrap_or_default();
                text.push_str(&format!(
                    "\n- {} {}: error ({first_line})",
                    item.kind, item.id
                ));
            } else {
                let count = item.diagnostics.len();
                let noun = if count == 1 {
                    "diagnostic"
                } else {
                    "diagnostics"
                };
                text.push_str(&format!(
                    "\n- {} {}: invalid ({count} {noun})",
                    item.kind, item.id
                ));
                for diagnostic in &item.diagnostics {
                    text.push_str(&format!("\n{diagnostic}"));
                }
            }
        }
        text
    }
}

impl BulkValidationFailure {
    /// Structured sweep payload shared by CLI success and MCP
    /// results on both outcomes.
    pub fn structured(&self) -> serde_json::Value {
        let (passed, failed, total) = self.totals();
        serde_json::json!({
            "valid": failed == 0,
            "scope": self.scope,
            "total": total,
            "passed": passed,
            "failed": failed,
            "results": self.results.iter().map(|item| {
                serde_json::json!({
                    "kind": item.kind,
                    "id": item.id,
                    "valid": item.valid,
                    "diagnostics": serde_json::to_value(&item.diagnostics)
                        .unwrap_or(serde_json::json!([])),
                    "error": item.error,
                })
            }).collect::<Vec<_>>(),
        })
    }
}

impl fmt::Display for BulkValidationFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.report())
    }
}

impl std::error::Error for BulkValidationFailure {}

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
        let Some((artifact, part)) =
            artifact_pair(structure, &document.artifact_id)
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
        let contract = contract_for(structure, &artifact.contract);
        let interpretation =
            contract.map_or("", |contract| contract.interpretation.as_str());
        if interpretation == crate::interpretations::DESIGN_INTERPRETATION {
            validate_section_delta_document(
                document,
                &mut diagnostics,
                contract,
            );
        } else if !crate::interpretations::is_retired_interpretation(
            interpretation,
        ) {
            validate_delta_document(document, &mut diagnostics);
        }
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
        // Differential notes are held to their delta grammar, not
        // whole-document section presence; required sections apply
        // to authored integral documents here and to merged whole
        // outputs at merge time.
        if part.mode == PartMode::Differential {
            continue;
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

/// Applies the openspec-specification grammar rules to one document.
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

/// Validates one integral target document (a durable artifact)
/// against the openspec-specification target grammar: authored
/// content, the normalized `## Requirements` container (repeated
/// containers follow standing target-parser semantics), and the
/// per-requirement normative/scenario rules. `path` is the
/// repository-relative document path carried in diagnostics.
pub fn validate_target_document(
    content: &str,
    artifact_id: &str,
    path: &str,
) -> Vec<Diagnostic> {
    let make =
        |line: Option<usize>, detail: &str, message: String| Diagnostic {
            note: path.to_string(),
            artifact_id: artifact_id.to_string(),
            line,
            message,
            code: DiagnosticCode::InvalidContentInterpretation,
            detail: detail.to_string(),
        };
    // Container recognition comes first: a heading-only
    // document carrying the container is an empty container, not
    // an empty document (the generic authored-content heuristic
    // treats all-heading content as unauthored).
    if !has_exact_requirements_section(content) {
        if !note_has_authored_content(content) {
            return vec![make(
                None,
                "empty-document",
                "document has no authored content".to_string(),
            )];
        }
        return vec![make(
            None,
            "missing-requirements-container",
            "document has no ## Requirements section".to_string(),
        )];
    }
    let requirements = parse_requirements_container(content);
    if requirements.is_empty() {
        return vec![make(
            None,
            "empty-section",
            "Requirements section declares no requirements".to_string(),
        )];
    }
    let mut diagnostics = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for requirement in &requirements {
        if !seen.insert(requirement.name.as_str()) {
            diagnostics.push(make(
                Some(requirement.line),
                "duplicate-requirement",
                format!(
                    "duplicate requirement name in Requirements: {}",
                    requirement.name
                ),
            ));
        }
        if requirement.text.is_none() {
            diagnostics.push(make(
                Some(requirement.line),
                "missing-normative-text",
                format!(
                    "requirement {} has no normative text",
                    requirement.name
                ),
            ));
        }
        if requirement.scenarios.is_empty() {
            diagnostics.push(make(
                Some(requirement.line),
                "missing-scenario",
                format!(
                    "requirement {} has no #### Scenario: block",
                    requirement.name
                ),
            ));
        }
        for scenario in &requirement.scenarios {
            if scenario.body.is_empty() {
                diagnostics.push(make(
                    Some(scenario.line),
                    "empty-scenario",
                    format!(
                        "scenario {} has no WHEN/THEN content",
                        scenario.name
                    ),
                ));
            }
        }
    }
    diagnostics
}

/// Applies the openspec-design section-delta grammar rules to
/// one differential document: declaration presence, non-empty
/// operation sections, duplicate unit titles, and reserved
/// titles. Whole-document required sections never apply to
/// partial deltas.
fn validate_section_delta_document(
    document: &RenderedDocument,
    diagnostics: &mut Vec<Diagnostic>,
    contract: Option<&crate::structures::ContractDecl>,
) {
    let delta =
        match crate::section_grammar::parse_section_delta(&document.content) {
            Ok(delta) => delta,
            Err(message) => {
                let detail = if message.contains("empty title") {
                    "reserved-section-title"
                } else if message.starts_with("stray heading") {
                    "stray-heading"
                } else {
                    "incoherent-delta"
                };
                diagnostics.push(document_diagnostic(
                    document,
                    None,
                    DiagnosticCode::InvalidContentInterpretation,
                    detail,
                    message,
                ));
                return;
            },
        };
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
            "no delta sections (ADDED, MODIFIED, REMOVED, or RENAMED Sections)"
                .to_string(),
        ));
        return;
    }
    let empty_checks: [(bool, bool, &str); 4] = [
        (
            presence.added,
            delta.added.is_empty(),
            "ADDED Sections section declares no sections",
        ),
        (
            presence.modified,
            delta.modified.is_empty(),
            "MODIFIED Sections section declares no sections",
        ),
        (
            presence.removed,
            delta.removed.is_empty(),
            "REMOVED Sections section names no sections",
        ),
        (
            presence.renamed,
            delta.renamed.is_empty(),
            "RENAMED Sections section contains no FROM:/TO: pairs",
        ),
    ];
    for (present, empty, message) in empty_checks {
        if present && empty {
            diagnostics.push(document_diagnostic(
                document,
                None,
                DiagnosticCode::InvalidContentInterpretation,
                "empty-section",
                message.to_string(),
            ));
        }
    }
    for (section_label, units) in
        [("ADDED", &delta.added), ("MODIFIED", &delta.modified)]
    {
        let mut seen: HashSet<String> = HashSet::new();
        for unit in units {
            if !seen.insert(fold_requirement_name(&unit.name)) {
                diagnostics.push(document_diagnostic(
                    document,
                    Some(unit.line),
                    DiagnosticCode::InvalidContentInterpretation,
                    "duplicate-section-title",
                    format!(
                        "duplicate section title in {section_label} Sections: {}",
                        unit.name
                    ),
                ));
            }
            if crate::section_grammar::is_reserved_section_title(&unit.name) {
                diagnostics.push(document_diagnostic(
                    document,
                    Some(unit.line),
                    DiagnosticCode::InvalidContentInterpretation,
                    "reserved-section-title",
                    format!(
                        "section title {:?} names a delta operation header",
                        unit.name
                    ),
                ));
            }
        }
    }
    for rename in &delta.renamed {
        if crate::section_grammar::is_reserved_section_title(&rename.to) {
            diagnostics.push(document_diagnostic(
                document,
                None,
                DiagnosticCode::InvalidContentInterpretation,
                "reserved-section-title",
                format!(
                    "RENAMED TO section title {:?} names a delta \
                     operation header",
                    rename.to
                ),
            ));
        }
    }
    // Plan coherence and contract addresses mirror merge-time
    // checks so proposal validation catches what planning would
    // refuse; incoherence is reported even when a duplicate was
    // already diagnosed per-unit (messages are never filtered).
    let plan = delta.plan();
    if let Err(message) = crate::format::check_plan_coherence(&plan, &|name| {
        fold_requirement_name(name)
    }) {
        diagnostics.push(document_diagnostic(
            document,
            None,
            DiagnosticCode::InvalidContentInterpretation,
            "incoherent-delta",
            message,
        ));
    }
    if let Some(contract) = contract {
        for address in crate::merge_plan::delta_addresses(&plan) {
            if let Err(error) =
                crate::structure_binding::check_address_against_contract(
                    contract, &address,
                )
            {
                diagnostics.push(document_diagnostic(
                    document,
                    None,
                    DiagnosticCode::InvalidContentInterpretation,
                    "dangling-address",
                    error.to_string(),
                ));
            }
        }
    }
}

/// Validates one integral target document (a durable design)
/// against the openspec-design section target grammar: authored
/// content, contract-required H2 sections present and non-empty,
/// and no duplicate section titles. `path` is the
/// repository-relative document path carried in diagnostics.
pub fn validate_section_target_document(
    content: &str,
    artifact_id: &str,
    path: &str,
    required: &[String],
) -> Vec<Diagnostic> {
    let make =
        |line: Option<usize>, detail: &str, message: String| Diagnostic {
            note: path.to_string(),
            artifact_id: artifact_id.to_string(),
            line,
            message,
            code: DiagnosticCode::InvalidContentInterpretation,
            detail: detail.to_string(),
        };
    let sections = crate::section_grammar::parse_section_blocks(content);
    if sections.is_empty() && !note_has_authored_content(content) {
        return vec![make(
            None,
            "empty-document",
            "document has no authored content".to_string(),
        )];
    }
    if first_h1_title(content).is_none() {
        return vec![Diagnostic {
            note: path.to_string(),
            artifact_id: artifact_id.to_string(),
            line: None,
            message: "document has no H1 heading".to_string(),
            code: DiagnosticCode::InvalidStorageFormat,
            detail: "missing-h1-heading".to_string(),
        }];
    }
    let mut diagnostics = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for section in &sections {
        if crate::section_grammar::is_reserved_section_title(&section.name) {
            diagnostics.push(make(
                Some(section.start_line),
                "reserved-section-title",
                format!(
                    "section title {:?} names a delta operation header",
                    section.name
                ),
            ));
        }
        if !seen.insert(fold_requirement_name(&section.name)) {
            diagnostics.push(make(
                Some(section.start_line),
                "duplicate-section-title",
                format!(
                    "duplicate section title in document: {}",
                    section.name
                ),
            ));
        }
    }
    for name in required {
        match sections.iter().find(|section| &section.name == name) {
            None => diagnostics.push(make(
                None,
                "missing-required-section",
                format!("missing required ## {name} section"),
            )),
            Some(section) => {
                let body_empty = section
                    .raw
                    .lines()
                    .skip(1)
                    .all(|line| line.trim().is_empty());
                if body_empty {
                    diagnostics.push(make(
                        Some(section.start_line),
                        "empty-required-section",
                        format!("required ## {name} section is empty"),
                    ));
                }
            },
        }
    }
    diagnostics
}
