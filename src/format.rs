//! Storage-format seam: unit identification and delta addressing behind a trait.
//!
//! Every structural rule in nbspec used to key off Markdown headers
//! directly (`grammar`). This module abstracts the two aspects a
//! storage format provides so delta application (`delta_apply`) and
//! merge planning (`merging`) work through the trait instead:
//!
//! - **Unit identification**: named, ordered, nestable addressable
//!   units parsed from a target document.
//! - **Delta addressing**: the standard `Add` / `Modify` /
//!   `Delete` / `Rename` operations parsed from a delta note,
//!   with per-format coherence rules.
//!
//! Unit addresses are opaque strings normalized per format
//! (exact match after normalization). Markdown folds case and
//! whitespace and refuses near-miss typos; a proof format would
//! match theorem names exactly. Bodies stay opaque to every
//! stage: formats report structure, never body semantics.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::extension::{ExtensionFailure, NamedFailure};
use crate::grammar::{
    Rename, Requirement, TargetBlock, UnpairedSide, duplicate_section_kinds,
    find_unpaired_renames, fold_requirement_name, parse_delta_specification,
    parse_target_blocks,
};

/// One addressable unit of a merge target, generalized from the
/// Markdown requirement block. `scenarios` holds nested unit names
/// in source order; formats without sub-structure report an empty
/// list and merge replaces the whole unit body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetUnit {
    /// Unit name from its header line.
    pub name: String,
    /// Full block including the header line, trailing whitespace trimmed.
    pub raw: String,
    /// Nested unit names in source order (empty when the format
    /// reports no sub-structure).
    pub scenarios: Vec<String>,
    /// 1-indexed line number of the unit header.
    pub start_line: usize,
    /// 1-indexed line number of the block's last non-blank line.
    pub end_line: usize,
}

impl From<&TargetBlock> for TargetUnit {
    fn from(block: &TargetBlock) -> Self {
        Self {
            name: block.name.clone(),
            raw: block.raw.clone(),
            scenarios: block.scenarios.clone(),
            start_line: block.start_line,
            end_line: block.end_line,
        }
    }
}

/// Delta operations against a target's unit map, generalized from
/// the Markdown delta specification.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeltaPlan {
    /// Units to append.
    pub added: Vec<Requirement>,
    /// Units to replace by exact name.
    pub modified: Vec<Requirement>,
    /// Unit names to delete.
    pub removed: Vec<String>,
    /// Rename pairs applied before removals.
    pub renamed: Vec<Rename>,
    /// True when the note carries any delta content at all.
    pub has_delta_content: bool,
}

/// Document framing around units: the title line and the standing
/// purpose section, if the format defines them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentFrame {
    /// Title line (Markdown `# ` heading) when present.
    pub title: Option<String>,
    /// Standing purpose section (Markdown `## Purpose`) when present.
    pub purpose: Option<String>,
}

/// Structural contract every mergeable storage format implements.
/// Normalization, masking, and coherence are per-format; the
/// planning algorithm above the trait is shared.
pub trait StorageFormat {
    /// Stable format name for diagnostics.
    fn format_name(&self) -> &'static str;
    /// Normalizes a unit name for equivalence checks: duplicate
    /// detection, cross-section conflict checks, and near-miss
    /// typo diagnosis. Identity itself stays exact-match per
    /// format policy (Markdown: exact match wins, a normalized
    /// collision with different spelling refuses as a typo);
    /// normalization defines the equivalence classes, never a
    /// fuzzy lookup. Exact-identity formats return the name
    /// unchanged, which reduces every equivalence class to one
    /// member and disables typo diagnosis entirely.
    fn normalize_unit_name(&self, name: &str) -> String;
    /// Parses the addressable units of a target document.
    /// Subprocess failures and structurally invalid results
    /// (empty names, out-of-document spans, exact duplicates)
    /// refuse; planning never applies unchecked structure.
    fn parse_target_units(
        &self,
        content: &str,
    ) -> Result<Vec<TargetUnit>, NamedFailure>;
    /// Opt-in native primary-unit counting for census surfaces
    /// (the survey inventory): `Some(count)` when this format
    /// offers in-process counting of its primary units, `None`
    /// by default when it does not. The default deliberately
    /// does NOT fall back to [`Self::parse_target_units`]: that
    /// generic parser may launch a subprocess (the extension
    /// format implements it that way), so a no-launch caller
    /// must never treat it as a counting path. Counting-capable
    /// formats override this method only with an in-process
    /// implementation; census tolerance (counting units in
    /// otherwise invalid documents) is the implementer's
    /// contract.
    fn primary_unit_count(&self, content: &str) -> Option<usize> {
        let _ = content;
        None
    }
    /// Parses the delta operations of a delta note. Operations
    /// naming empty units refuse; planning never applies
    /// unchecked operations.
    fn parse_delta(&self, content: &str) -> Result<DeltaPlan, NamedFailure>;
    /// Rejects incoherent deltas before any write. Returns the
    /// human-readable diagnostic on failure.
    fn check_delta_coherence(&self, content: &str) -> Result<(), String>;
    /// Native declaration diagnostic for a differential document
    /// carrying no operation declaration, when this format defines
    /// declaration semantics. Third-party formats report through
    /// parse results instead and keep the default `None`.
    fn declaration_diagnostic(&self, _content: &str) -> Option<String> {
        None
    }
    /// Renders an in-place reheader for a renamed unit. Rename
    /// preserves the unit's slot; only the header line changes.
    /// `current_header` is the unit's existing header line: flat
    /// formats ignore it and emit their canonical header, while
    /// nested formats preserve the line's structural marker so a
    /// nested unit keeps its level.
    fn reheader_unit(&self, name: &str, current_header: &str) -> String;
    /// Reports whether the format nests sub-units inside units.
    /// Merge applies the finest operation the format reports and
    /// never synthesizes sub-structure.
    fn supports_nested_units(&self) -> bool;
    /// Extracts the document frame (title and purpose, when the
    /// format defines them).
    fn document_frame(&self, content: &str) -> DocumentFrame;
    /// Masks prose lines that must never parse as structure
    /// (Markdown fenced code blocks). `true` means structural.
    fn structural_mask(&self, lines: &[&str]) -> Vec<bool>;
}

/// The native Markdown format: the grammar nbspec has always
/// parsed, carried over with byte-identical behavior.
pub struct MarkdownFormat;

impl MarkdownFormat {
    /// Reports whether Markdown text carries differential sections. A
    /// Markdown-only text probe for native declaration semantics:
    /// third-party formats must not inherit Markdown presence
    /// semantics and instead report declaration through their own
    /// parse results. Native production paths (merge preflight,
    /// planning, and preview) branch on this for native documents
    /// only.
    pub fn has_delta_content(content: &str) -> bool {
        let presence = parse_delta_specification(content).presence;
        presence.added
            || presence.modified
            || presence.removed
            || presence.renamed
    }

    /// Native declaration diagnostic for a differential document
    /// carrying no operation declaration. Returns `Some` generic
    /// message (Markdown section names scoped to the native driver
    /// only) when the content declares nothing, else `None`.
    /// Default-specific authoring advice lives in structure
    /// instructions, not in this diagnostic.
    pub fn differential_declaration_diagnostic(
        content: &str,
    ) -> Option<String> {
        if Self::has_delta_content(content) {
            None
        } else {
            Some(
                "native differential declares no operations (ADDED, MODIFIED, REMOVED, or RENAMED Requirements)"
                    .to_string(),
            )
        }
    }
}

/// Every external validator uses the same subprocess protocol under
/// the trust grant (see `structures`); the native Markdown format
/// above stays in-process.
impl StorageFormat for MarkdownFormat {
    fn format_name(&self) -> &'static str {
        "markdown"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        fold_requirement_name(name)
    }

    fn parse_target_units(
        &self,
        content: &str,
    ) -> Result<Vec<TargetUnit>, NamedFailure> {
        Ok(parse_target_blocks(content)
            .iter()
            .map(TargetUnit::from)
            .collect())
    }

    fn primary_unit_count(&self, content: &str) -> Option<usize> {
        Some(parse_target_blocks(content).len())
    }

    fn parse_delta(&self, content: &str) -> Result<DeltaPlan, NamedFailure> {
        Ok(plan_of(&parse_delta_specification(content)))
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        check_markdown_coherence(content)
    }

    fn reheader_unit(&self, name: &str, _current_header: &str) -> String {
        format!("### Requirement: {name}")
    }

    fn supports_nested_units(&self) -> bool {
        true
    }

    fn document_frame(&self, content: &str) -> DocumentFrame {
        DocumentFrame {
            title: content
                .lines()
                .find(|line| {
                    line.starts_with("# ") && !line.starts_with("## ")
                })
                .map(|line| line.trim_end().to_string()),
            purpose: crate::grammar::extract_purpose_section(content),
        }
    }

    fn declaration_diagnostic(&self, content: &str) -> Option<String> {
        Self::differential_declaration_diagnostic(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        crate::grammar::mask_fenced_lines(lines)
            .into_iter()
            .map(|masked| !masked)
            .collect()
    }
}

/// The native Markdown section format: the `openspec-design`
/// grammar whose units are H2 sections. Delta notes carry units
/// as `####` blocks with nested headings shifted two levels
/// deeper (see `section_grammar`).
pub struct MarkdownSectionFormat;

impl StorageFormat for MarkdownSectionFormat {
    fn format_name(&self) -> &'static str {
        "markdown-sections"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        fold_requirement_name(name)
    }

    fn parse_target_units(
        &self,
        content: &str,
    ) -> Result<Vec<TargetUnit>, NamedFailure> {
        Ok(crate::section_grammar::parse_section_blocks(content))
    }

    fn primary_unit_count(&self, content: &str) -> Option<usize> {
        Some(crate::section_grammar::section_count(content))
    }

    fn parse_delta(&self, content: &str) -> Result<DeltaPlan, NamedFailure> {
        crate::section_grammar::parse_section_delta(content)
            .map(|delta| delta.plan())
            .map_err(|message| NamedFailure {
                extension: "markdown-sections".to_string(),
                failure: ExtensionFailure::Malformed(message),
            })
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        crate::section_grammar::check_section_coherence(content)
    }

    fn declaration_diagnostic(&self, content: &str) -> Option<String> {
        crate::section_grammar::section_declaration_diagnostic(content)
    }

    fn reheader_unit(&self, name: &str, _current_header: &str) -> String {
        format!("## {name}")
    }

    fn supports_nested_units(&self) -> bool {
        true
    }

    fn document_frame(&self, content: &str) -> DocumentFrame {
        MarkdownFormat.document_frame(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        MarkdownFormat.structural_mask(lines)
    }
}

/// Chooses the native in-process format for a document's content
/// interpretation when no external driver is selected:
/// `openspec-design` documents parse under the section grammar,
/// everything else under the requirement grammar.
pub fn native_format_for_interpretation(
    interpretation: &str,
) -> Option<Box<dyn StorageFormat + Send>> {
    match interpretation {
        crate::interpretations::DESIGN_INTERPRETATION => {
            Some(Box::new(MarkdownSectionFormat))
        },
        name if crate::interpretations::is_retired_interpretation(name) => {
            None
        },
        // Custom interpretations over native Markdown storage keep
        // the historical requirement-grammar routing; only the
        // retired shipped names route nowhere.
        _ => Some(Box::new(MarkdownFormat)),
    }
}

/// Converts a parsed Markdown delta specification into the
/// format-neutral plan shape.
fn plan_of(delta: &crate::grammar::DeltaSpecification) -> DeltaPlan {
    DeltaPlan {
        added: delta.added.clone(),
        modified: delta.modified.clone(),
        removed: delta.removed.clone(),
        renamed: delta.renamed.clone(),
        has_delta_content: delta.presence.added
            || delta.presence.modified
            || delta.presence.removed
            || delta.presence.renamed,
    }
}

/// Rejects incoherent Markdown deltas before any write: duplicate
/// sections, duplicates within a section, cross-section
/// conflicts, unpaired rename sides, and rename cycles.
/// Target-independent: runs before drift, succession, or force
/// are consulted.
fn check_markdown_coherence(content: &str) -> Result<(), String> {
    let delta = parse_delta_specification(content);
    prevalidate(&delta, content)
}

/// Rejects incoherent deltas before any write: duplicates within a
/// section, cross-section conflicts, and unpaired rename sides.
fn prevalidate(
    delta: &crate::grammar::DeltaSpecification,
    delta_content: &str,
) -> Result<(), String> {
    if let Some(first) =
        find_unpaired_renames(delta_content).into_iter().next()
    {
        let missing = match first.side {
            UnpairedSide::From => "TO",
            UnpairedSide::To => "FROM",
        };
        return Err(format!(
            "RENAMED entry on line {} has no matching {missing}: write each rename as a FROM: line followed immediately by its TO: line",
            first.line
        ));
    }
    if let Some(kind) =
        duplicate_section_kinds(delta_content).into_iter().next()
    {
        return Err(format!(
            "duplicate \"## {kind}\" section: repeated delta sections leave operations silently ignored"
        ));
    }
    let plan = plan_of(delta);
    check_plan_coherence(&plan, &|name| fold_requirement_name(name))
}

/// Validates a parsed delta plan's own coherence: duplicate names
/// within a section, cross-section conflicts, duplicate scenarios
/// within a requirement, and rename cycles. Operates on the plan
/// itself rather than source text, so externally produced plans
/// face the same bar as natively parsed ones. `normalize`
/// supplies the format's equivalence relation.
pub(crate) fn check_plan_coherence(
    delta: &DeltaPlan,
    normalize: &dyn Fn(&str) -> String,
) -> Result<(), String> {
    let in_section = |names: Vec<(String, String)>, section: &'static str| {
        let mut local: HashMap<String, String> = HashMap::new();
        for (folded, display) in names {
            if local.insert(folded, display.clone()).is_some() {
                return Err(format!(
                    "duplicate requirement in {section} for header \"### Requirement: {display}\""
                ));
            }
        }
        Ok(())
    };
    in_section(
        delta
            .added
            .iter()
            .map(|req| (normalize(&req.name), req.name.clone()))
            .collect(),
        "ADDED",
    )?;
    in_section(
        delta
            .modified
            .iter()
            .map(|req| (normalize(&req.name), req.name.clone()))
            .collect(),
        "MODIFIED",
    )?;
    in_section(
        delta
            .removed
            .iter()
            .map(|name| (normalize(name), name.clone()))
            .collect(),
        "REMOVED",
    )?;
    // Scenario names are unique within their containing
    // requirement (per-scope uniqueness): a repeated scenario
    // header is an authoring error, never a merge choice.
    for requirement in delta.added.iter().chain(delta.modified.iter()) {
        let mut seen: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        for scenario in &requirement.scenarios {
            if !seen.insert(normalize(&scenario.name)) {
                return Err(format!(
                    "duplicate scenario \"{}\" in \"### Requirement: {}\": scenario names must be unique within their requirement",
                    scenario.name, requirement.name
                ));
            }
        }
    }

    let added_names: Vec<String> =
        delta.added.iter().map(|req| req.name.clone()).collect();
    let modified_names: Vec<String> =
        delta.modified.iter().map(|req| req.name.clone()).collect();
    let added: HashMap<String, &str> = plan_fold_map(&added_names, normalize);
    let modified: HashMap<String, &str> =
        plan_fold_map(&modified_names, normalize);
    let removed: HashMap<String, &str> =
        plan_fold_map(&delta.removed, normalize);
    let mut renamed_from: HashMap<String, &str> = HashMap::new();
    let mut renamed_to: HashMap<String, &str> = HashMap::new();
    for rename in &delta.renamed {
        renamed_from.insert(normalize(&rename.from), rename.from.as_str());
        renamed_to.insert(normalize(&rename.to), rename.to.as_str());
    }
    if renamed_from.len() != delta.renamed.len() {
        return Err(
            "duplicate FROM in RENAMED: each rename source may appear once"
                .to_string(),
        );
    }
    if renamed_to.len() != delta.renamed.len() {
        return Err(
            "duplicate TO in RENAMED: each rename destination may appear once"
                .to_string(),
        );
    }
    if let Some(cycle) = find_rename_cycle(&delta.renamed) {
        return Err(format!(
            "rename cycle through \"### Requirement: {cycle}\": write the direct rename instead"
        ));
    }
    let conflict = |name: &str, first: &str, second: &str| {
        format!(
            "requirement present in multiple sections ({first} and {second}) for header \"### Requirement: {name}\""
        )
    };
    for (folded, display) in &added {
        if removed.contains_key(folded.as_str()) {
            return Err(conflict(display, "ADDED", "REMOVED"));
        }
        if modified.contains_key(folded.as_str()) {
            return Err(conflict(display, "ADDED", "MODIFIED"));
        }
    }
    for (folded, display) in &modified {
        if removed.contains_key(folded.as_str()) {
            return Err(conflict(display, "MODIFIED", "REMOVED"));
        }
    }
    for rename in &delta.renamed {
        let from_folded = normalize(&rename.from);
        let to_folded = normalize(&rename.to);
        if removed.contains_key(from_folded.as_str()) {
            return Err(conflict(&rename.from, "RENAMED", "REMOVED"));
        }
        if modified.contains_key(from_folded.as_str()) {
            return Err(format!(
                "when a rename exists, MODIFIED must reference the NEW header \"### Requirement: {}\"",
                rename.to
            ));
        }
        if added.contains_key(to_folded.as_str()) {
            return Err(format!(
                "RENAMED TO header collides with ADDED for \"### Requirement: {}\"",
                rename.to
            ));
        }
    }
    Ok(())
}

/// Builds a normalized-name to display-name map over owned names.
fn plan_fold_map<'a>(
    names: &'a Vec<String>,
    normalize: &dyn Fn(&str) -> String,
) -> HashMap<String, &'a str> {
    let mut map = HashMap::new();
    for name in names {
        map.entry(normalize(name)).or_insert(name.as_str());
    }
    map
}

/// Finds a rename cycle by following rename destinations.
/// The graph is built on folded names — the same discipline as
/// coherence and typo checks — so `A→b, B→A` cycles refuse exactly
/// like exact-string ones. Chains (`A→B→C`) stay legal; only true
/// cycles refuse, since no application order can satisfy them.
fn find_rename_cycle(renamed: &[crate::grammar::Rename]) -> Option<String> {
    let mut edges: HashMap<String, String> = HashMap::new();
    for rename in renamed {
        edges.insert(
            fold_requirement_name(&rename.from),
            fold_requirement_name(&rename.to),
        );
    }
    for rename in renamed {
        let start = fold_requirement_name(&rename.from);
        let mut visited: Vec<String> = vec![start.clone()];
        let mut current = fold_requirement_name(&rename.to);
        while let Some(next) = edges.get(&current) {
            if visited.contains(next) {
                return Some(rename.to.clone());
            }
            visited.push(current);
            current = next.clone();
        }
    }
    None
}
