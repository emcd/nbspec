//! Surgical delta application for merge.
//!
//! Upstream-shaped (`specs-apply.ts:buildUpdatedSpec`): the delta note
//! is pre-validated for coherence, then its operations apply in order
//! `RENAMED → REMOVED → MODIFIED → ADDED` against the target's
//! requirement-block map with exact-name matching. Every document
//! carrying delta sections applies surgically — including
//! `ADDED`-only notes, whose blocks append, no-op when identical, or
//! refuse when differing. Notes without delta sections keep the
//! legacy whole-write path (merging.rs branches before calling
//! here). Collision overwrite applies only when the caller observed
//! actually overridden drift; hash-valid collisions always refuse.

use std::collections::HashMap;

use serde::Serialize;

use crate::extension::NamedFailure;
use crate::format::{DeltaPlan, Format, MarkdownFormat};

pub use crate::grammar::has_requirements_section;

/// One typed preflight merge diagnostic: a stable code plus a
/// human-readable message and scope-appropriate identity. The
/// `target` (repository-relative document path) is filled by the
/// merging layer, which knows the plan target; `delta_apply`
/// produces diagnostics with `target: None`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MergeDiagnostic {
    /// Stable diagnostic code (e.g. `ScenarioDropped`).
    pub code: String,
    /// Human-readable message naming the affected names.
    pub message: String,
    /// Repository-relative merge target, when known.
    pub target: Option<String>,
    /// Affected requirement name, when applicable.
    pub requirement: Option<String>,
    /// Affected scenario name, when applicable.
    pub scenario: Option<String>,
}

/// Outcome of planning one surgical document against its target.
pub struct AppliedDoc {
    /// Rebuilt durable body to stamp and write (unused when skipped).
    pub body: String,
    /// Compatibility projection of [`AppliedDoc::diagnostics`]
    /// messages: the same human-readable strings the structured
    /// `warnings` report field has always carried.
    pub warnings: Vec<String>,
    /// Typed preflight diagnostics with codes and identity.
    pub diagnostics: Vec<MergeDiagnostic>,
    /// True when no effective operation remains: warn, write nothing.
    pub skipped: bool,
}

/// Why delta planning failed. Incoherence and dangling names are
/// validation failures: `--force` overrides drift, never these.
/// Extension failures are subprocess failures: fail-closed under
/// every flag.
#[derive(Debug)]
pub enum ApplyFailure {
    /// Intra-note incoherence: an authoring error.
    Incoherent(String),
    /// A delta operation cannot apply to the target.
    Dangling(String),
    /// A third-party parser failed to produce structure.
    Extension(NamedFailure),
}

/// Records one preflight diagnostic, keeping the `warnings` string
/// projection in sync with the typed entry.
fn push_diagnostic(
    warnings: &mut Vec<String>,
    diagnostics: &mut Vec<MergeDiagnostic>,
    code: &str,
    message: String,
    requirement: Option<String>,
    scenario: Option<String>,
) {
    warnings.push(message.clone());
    diagnostics.push(MergeDiagnostic {
        code: code.to_string(),
        message,
        target: None,
        requirement,
        scenario,
    });
}

impl ApplyFailure {
    fn incoherent(message: String) -> Self {
        Self::Incoherent(message)
    }

    fn dangling(message: String) -> Self {
        Self::Dangling(message)
    }

    /// Human-readable diagnostic naming names and lines. Extension
    /// failures report the parser and the failure kind.
    pub fn message(&self) -> String {
        match self {
            ApplyFailure::Incoherent(message)
            | ApplyFailure::Dangling(message) => message.clone(),
            ApplyFailure::Extension(named) => format!(
                "extension {} failed: {}",
                named.extension, named.failure
            ),
        }
    }
}

/// Plans one surgical document: pre-validates coherence, then applies
/// against `target_body` (`None` for an absent target).
/// `title_fallback` names the rebuilt document when the delta note
/// carries no title line. `overwrite_collisions` resolves
/// `ADDED` collisions (existing block with differing content) by
/// delta-wins replacement: callers set it only when merging with
/// `--force` against an actually drifted target, where the
/// difference may itself be the drift. Hash-valid collisions always
/// refuse, and absences never resolve under any flag.
///
/// This is the Markdown shorthand: planning runs through the
/// format trait with [`MarkdownFormat`]. Other formats use
/// [`plan_delta_merge_with`].
pub fn plan_delta_merge(
    delta_content: &str,
    target_body: Option<&str>,
    title_fallback: &str,
    overwrite_collisions: bool,
) -> Result<AppliedDoc, ApplyFailure> {
    plan_delta_merge_with(
        &MarkdownFormat,
        delta_content,
        target_body,
        title_fallback,
        overwrite_collisions,
    )
}

/// Plans one surgical document through an explicit format: the
/// same contract as [`plan_delta_merge`], with unit
/// identification, delta addressing, coherence, and normalization
/// supplied by `format`.
pub fn plan_delta_merge_with(
    format: &dyn Format,
    delta_content: &str,
    target_body: Option<&str>,
    title_fallback: &str,
    overwrite_collisions: bool,
) -> Result<AppliedDoc, ApplyFailure> {
    check_delta_coherence_with(format, delta_content)?;
    let delta = format
        .parse_delta(delta_content)
        .map_err(ApplyFailure::Extension)?;

    let added_names: Vec<String> =
        delta.added.iter().map(|req| req.name.clone()).collect();
    if target_body.is_none()
        && delta.modified.is_empty()
        && delta.renamed.is_empty()
        && added_names.is_empty()
    {
        let message = format!(
            "no effective operation remains ({} REMOVED requirement(s) against an absent target); skipping without creating a target",
            delta.removed.len()
        );
        let diagnostic = MergeDiagnostic {
            code: "VacuousSkip".to_string(),
            message: message.clone(),
            target: None,
            requirement: None,
            scenario: None,
        };
        return Ok(AppliedDoc {
            body: String::new(),
            warnings: vec![message],
            diagnostics: vec![diagnostic],
            skipped: true,
        });
    }
    if target_body.is_none()
        && (!delta.modified.is_empty() || !delta.renamed.is_empty())
    {
        return Err(ApplyFailure::dangling(format!(
            "target does not exist; only ADDED requirements are allowed for new documents ({} MODIFIED, {} RENAMED)",
            delta.modified.len(),
            delta.renamed.len()
        )));
    }

    let mut warnings = Vec::new();
    let mut diagnostics = Vec::new();
    if target_body.is_none() {
        for name in &delta.removed {
            push_diagnostic(
                &mut warnings,
                &mut diagnostics,
                "AlreadyRemoved",
                format!(
                    "REMOVED requirement \"{name}\" ignored for a new document (nothing to remove)"
                ),
                Some(name.clone()),
                None,
            );
        }
        return Ok(AppliedDoc {
            body: build_new_document(
                format,
                delta_content,
                &delta,
                title_fallback,
            ),
            warnings,
            diagnostics,
            skipped: false,
        });
    }
    let target = target_body.expect("existing target");
    apply_onto_existing(
        format,
        delta_content,
        &delta,
        target,
        &mut warnings,
        &mut diagnostics,
        overwrite_collisions,
    )
}

/// Rejects incoherent deltas before any write: duplicate sections,
/// duplicates within a section, cross-section conflicts, unpaired
/// rename sides, and rename cycles. Target-independent: runs before
/// drift, succession, or force are consulted.
///
/// This is the Markdown shorthand; other formats use
/// [`check_delta_coherence_with`].
pub fn check_delta_coherence(delta_content: &str) -> Result<(), ApplyFailure> {
    check_delta_coherence_with(&MarkdownFormat, delta_content)
}

/// Rejects incoherent deltas through an explicit format before any
/// write: the same contract as [`check_delta_coherence`], with
/// coherence rules supplied by `format`.
pub fn check_delta_coherence_with(
    format: &dyn Format,
    delta_content: &str,
) -> Result<(), ApplyFailure> {
    format
        .check_delta_coherence(delta_content)
        .map_err(ApplyFailure::incoherent)
}

/// Builds a new durable document from a delta note: the note's
/// title (or `title_fallback`), its purpose section when present,
/// and its `ADDED` blocks under a fresh `## ADDED Requirements` section.
fn build_new_document(
    format: &dyn Format,
    delta_content: &str,
    delta: &DeltaPlan,
    title_fallback: &str,
) -> String {
    let frame = format.document_frame(delta_content);
    let title = frame.title.unwrap_or_else(|| format!("# {title_fallback}"));
    let mut sections: Vec<String> = Vec::new();
    if let Some(purpose) = frame.purpose {
        sections.push(format!("## Purpose\n\n{purpose}"));
    }
    let mut added = String::from("## ADDED Requirements\n");
    for req in &delta.added {
        added.push('\n');
        added.push_str(req.raw.trim_end());
        added.push('\n');
    }
    sections.push(added);
    let mut body = format!("{title}\n\n{}", sections.join("\n\n"));
    while body.ends_with("\n\n") {
        body.pop();
    }
    if !body.ends_with('\n') {
        body.push('\n');
    }
    body
}

/// Applies a pre-validated delta onto an existing target body:
/// `RENAMED → REMOVED → MODIFIED → ADDED` against the target block
/// map with exact-name matching, then recomposes preserving title,
/// prose, and order. Collects non-blocking diagnostics into
/// `warnings` (compatibility strings) and `diagnostics` (typed).
#[allow(clippy::too_many_lines)]
fn apply_onto_existing(
    format: &dyn Format,
    delta_content: &str,
    delta: &DeltaPlan,
    target: &str,
    warnings: &mut Vec<String>,
    diagnostics: &mut Vec<MergeDiagnostic>,
    overwrite_collisions: bool,
) -> Result<AppliedDoc, ApplyFailure> {
    let blocks = format
        .parse_target_units(target)
        .map_err(ApplyFailure::Extension)?;
    // Structural refusal before application: duplicate target names
    // (exact or normalized) would apply partially while the twin
    // survives, so the target itself is invalid merge state.
    let mut seen_folded: HashMap<String, &str> = HashMap::new();
    for block in &blocks {
        let folded = format.normalize_unit_name(&block.name);
        if let Some(first) = seen_folded.insert(folded, block.name.as_str()) {
            return Err(ApplyFailure::dangling(format!(
                "target holds duplicate requirement \"{first}\" (also spelled \"{}\"); fix the target before merging",
                block.name
            )));
        }
    }
    // Exact-name map plus insertion-order slot list (renames keep
    // their slot under the new key).
    let mut by_name: HashMap<String, usize> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        by_name.entry(block.name.clone()).or_insert(index);
        order.push(block.name.clone());
    }
    // Chain links (from -> to) for final-state remerge resolution.
    let chain: HashMap<&str, &str> = delta
        .renamed
        .iter()
        .map(|rename| (rename.from.as_str(), rename.to.as_str()))
        .collect();
    // Unified span edits; ties at one start line apply reheaders
    // first so MODIFIED replacements (which already hold the new
    // header) win their span.
    let mut span_edits: Vec<(usize, SpanEdit)> = Vec::new();
    // Original target lines for seam cleanup: deletion seams are
    // resolved here, before any edit mutates the buffer.
    let target_lines: Vec<&str> = target.split('\n').collect();
    // Applied renames as (from, to) for removal resolution.
    let mut renamed: Vec<(String, String)> = Vec::new();
    // Fixpoint over declaration order: each pass applies every
    // rename whose source is present and whose destination is
    // vacant, and consumes renames whose chain already resolved.
    // This makes initial, reverse-declared, partial, and final
    // states converge identically instead of depending on listing
    // order; leftovers diagnose after the fixpoint settles.
    // No-op eligibility is decided on the ORIGINAL map before any
    // application: a rename whose source never existed and whose
    // chain final already exists was consumed by an earlier run.
    // (Evaluating it on the evolving map would misread names this
    // very run created as already-synced destinations.)
    let original: std::collections::HashSet<&str> =
        by_name.keys().map(String::as_str).collect();
    let mut pending: Vec<bool> = vec![true; delta.renamed.len()];
    for (index, rename) in delta.renamed.iter().enumerate() {
        if !original.contains(rename.from.as_str())
            && chain_final_in(
                &chain,
                &|name| original.contains(name),
                rename.to.as_str(),
            )
        {
            pending[index] = false;
        }
    }
    loop {
        let mut progressed = false;
        for (index, rename) in delta.renamed.iter().enumerate() {
            if !pending[index] {
                continue;
            }
            if !by_name.contains_key(&rename.from) {
                // Postcondition already holds: the source is absent
                // and the (possibly chained) destination is present —
                // whether it got there before this run (pre-pass) or
                // earlier in it. Consuming here (rather than erroring
                // "source not found") is what lets an intermediate-only
                // target converge: B→C applies first, then A→B resolves
                // against the arrived C.
                if chain_final_in(
                    &chain,
                    &|name| by_name.contains_key(name),
                    rename.to.as_str(),
                ) {
                    pending[index] = false;
                    progressed = true;
                }
                continue;
            }
            if by_name.contains_key(&rename.to) {
                continue;
            }
            if let Some(near) = near_miss(
                format,
                &by_name,
                &order,
                &rename.to,
                Some(&rename.from),
            ) {
                return Err(typo_error("RENAMED", &rename.to, &near));
            }
            let slot =
                by_name.remove(&rename.from).expect("renamed source slot");
            by_name.insert(rename.to.clone(), slot);
            if let Some(key) =
                order.iter_mut().find(|key| *key == &rename.from)
            {
                *key = rename.to.clone();
            }
            let block = &blocks[slot];
            let current_header =
                block.raw.lines().next().unwrap_or(&block.name).to_string();
            span_edits.push((
                block.start_line,
                SpanEdit::Reheader(
                    format.reheader_unit(&rename.to, &current_header),
                ),
            ));
            renamed.push((rename.from.clone(), rename.to.clone()));
            pending[index] = false;
            progressed = true;
        }
        if !progressed {
            break;
        }
    }
    for (index, rename) in delta.renamed.iter().enumerate() {
        if !pending[index] {
            continue;
        }
        if by_name.contains_key(&rename.to) {
            return Err(ApplyFailure::dangling(format!(
                "RENAMED failed for \"### Requirement: {}\": target already exists",
                rename.to
            )));
        }
        if let Some(near) =
            near_miss(format, &by_name, &order, &rename.from, None)
        {
            return Err(typo_error("RENAMED", &rename.from, &near));
        }
        return Err(ApplyFailure::dangling(format!(
            "RENAMED failed for \"### Requirement: {}\": source not found",
            rename.from
        )));
    }

    for name in &delta.removed {
        // The literal name wins (covers plain removals and
        // already-synced renames, whose map key is the destination);
        // otherwise resolve through applied renames to the
        // pre-rename slot. Slots index `blocks` directly.
        let slot = by_name.remove(name).or_else(|| {
            rename_to_from(&renamed, name)
                .and_then(|from| by_name.remove(&from))
        });
        if let Some(slot) = slot {
            let block = &blocks[slot];
            // Seam cleanup is decided here, against the original
            // target lines: consuming one adjacent blank keeps
            // deliberate spacing tidy. recompose must not re-derive
            // bounds from the mutated buffer, where earlier
            // bottom-up edits have already shifted lines.
            let mut from = block.start_line - 1;
            let mut to = block.end_line;
            if target_lines
                .get(to)
                .is_some_and(|line| line.trim().is_empty())
            {
                to += 1;
            } else if from > 0 && target_lines[from - 1].trim().is_empty() {
                from -= 1;
            }
            span_edits.push((block.start_line, SpanEdit::Delete { from, to }));
        } else {
            if let Some(near) = near_miss(format, &by_name, &order, name, None)
            {
                return Err(typo_error("REMOVED", name, &near));
            }
            push_diagnostic(
                warnings,
                diagnostics,
                "AlreadyRemoved",
                format!(
                    "REMOVED requirement \"{name}\" is not in the current target; treating it as already removed"
                ),
                Some(name.clone()),
                None,
            );
        }
    }

    for modified in &delta.modified {
        let Some(&slot) = by_name.get(&modified.name) else {
            if let Some(near) =
                near_miss(format, &by_name, &order, &modified.name, None)
            {
                return Err(typo_error("MODIFIED", &modified.name, &near));
            }
            return Err(ApplyFailure::dangling(format!(
                "MODIFIED failed for \"### Requirement: {}\": not found",
                modified.name
            )));
        };
        let current = &blocks[slot];
        // Scenario accounting only runs when the format reports
        // nested sub-units. Coarse formats bottom out at whole-unit
        // replacement: dropping unreported sub-structure is the
        // declared granularity, not a diagnostic event.
        let missing: Vec<&str> = if format.supports_nested_units() {
            current
                .scenarios
                .iter()
                .map(String::as_str)
                .filter(|scenario| {
                    !modified
                        .scenarios
                        .iter()
                        .any(|updated| updated.name == **scenario)
                })
                .collect()
        } else {
            Vec::new()
        };
        for scenario in &missing {
            push_diagnostic(
                warnings,
                diagnostics,
                "ScenarioDropped",
                format!(
                    "MODIFIED drops scenario \"{scenario}\" from \"### Requirement: {}\"; applying the drop",
                    modified.name
                ),
                Some(modified.name.clone()),
                Some((*scenario).to_string()),
            );
        }
        if current.raw.trim_end() != modified.raw.trim_end() {
            let block = &blocks[slot];
            span_edits.push((
                block.start_line,
                SpanEdit::Replace(
                    modified.raw.lines().map(str::to_string).collect(),
                    block.end_line,
                ),
            ));
        }
    }

    let mut appended: Vec<Vec<String>> = Vec::new();
    for added in &delta.added {
        if let Some(&slot) = by_name.get(&added.name) {
            if blocks[slot].raw.trim_end() == added.raw.trim_end() {
                continue;
            }
            if overwrite_collisions {
                let block = &blocks[slot];
                push_diagnostic(
                    warnings,
                    diagnostics,
                    "OverwriteCollision",
                    format!(
                        "ADDED collision for \"### Requirement: {}\" resolved by overwrite under --force",
                        added.name
                    ),
                    Some(added.name.clone()),
                    None,
                );
                span_edits.push((
                    block.start_line,
                    SpanEdit::Replace(
                        added.raw.lines().map(str::to_string).collect(),
                        block.end_line,
                    ),
                ));
                continue;
            }
            return Err(ApplyFailure::dangling(format!(
                "ADDED failed for \"### Requirement: {}\": target already holds it with different content",
                added.name
            )));
        }
        if let Some(near) =
            near_miss(format, &by_name, &order, &added.name, None)
        {
            return Err(typo_error("ADDED", &added.name, &near));
        }
        appended.push(added.raw.lines().map(str::to_string).collect());
    }

    let delta_frame = format.document_frame(delta_content);
    if let Some(delta_purpose) = delta_frame.purpose {
        match format.document_frame(target).purpose {
            Some(target_purpose) if target_purpose == delta_purpose => {}
            Some(_) => push_diagnostic(
                warnings,
                diagnostics,
                "IgnoredPurpose",
                "delta Purpose ignored; the target already has one (edit the target directly to change it)"
                    .to_string(),
                None,
                None,
            ),
            None => push_diagnostic(
                warnings,
                diagnostics,
                "IgnoredPurpose",
                "delta Purpose ignored; the target has none (edit the target directly to add one)"
                    .to_string(),
                None,
                None,
            ),
        }
    }

    reconcile_span_edits(&mut span_edits)?;
    Ok(AppliedDoc {
        body: recompose(target, span_edits, appended, format),
        warnings: std::mem::take(warnings),
        diagnostics: std::mem::take(diagnostics),
        skipped: false,
    })
}

/// One surgical edit at a 1-indexed line span. Ties at one start
/// line apply reheaders first so MODIFIED replacements (which
/// already hold the new header) win their span.
enum SpanEdit {
    /// Delete a precomputed half-open range. Bounds are fixed at
    /// plan time against the original target lines (including one
    /// adjacent blank for seam cleanup); recompose applies them
    /// verbatim, so earlier bottom-up edits can never invalidate
    /// a later range.
    Delete { from: usize, to: usize },
    /// Replace span lines with new content; payload is the content
    /// plus the 1-indexed inclusive end line.
    Replace(Vec<String>, usize),
    /// Re-spell one header line.
    Reheader(String),
}

/// Finds a still-present target requirement that matches `wanted`
/// only after per-format normalization (and is not `exempt`): a
/// mistyped header, not a missing requirement. Returns the target's
/// own spelling. Exact hits never reach here (callers check those
/// first); folded collisions across delta sections are caught
/// earlier by pre-validation, so a hit here is always a genuine typo.
fn near_miss(
    format: &dyn Format,
    by_name: &HashMap<String, usize>,
    order: &[String],
    wanted: &str,
    exempt: Option<&str>,
) -> Option<String> {
    let folded = format.normalize_unit_name(wanted);
    order
        .iter()
        .find(|key| {
            key.as_str() != wanted
                && Some(key.as_str()) != exempt
                && by_name.contains_key(key.as_str())
                && format.normalize_unit_name(key) == folded
        })
        .cloned()
}

fn typo_error(operation: &str, wanted: &str, near: &str) -> ApplyFailure {
    ApplyFailure::dangling(format!(
        "{operation} failed for \"### Requirement: {wanted}\": not found, but \"### Requirement: {near}\" exists; fix the header to match it exactly"
    ))
}

/// Reconciles span edits before any application: every edit
/// addresses original coordinates, and two edits covering one
/// line would apply against different document states (the later
/// edit's span is stale the moment the earlier one writes).
/// Same-start edits are the designed exception: rename chains
/// converge several reheaders onto one slot, a
/// rename-then-remove lands a reheader under its deletion, and a
/// rename paired with a MODIFIED of its destination lands a
/// reheader under its replacement — every other same-start
/// combination is incoherent before planning ever runs.
/// Containment drops the contained edit (an ancestor delete or
/// replace subsumes its descendants). Adjacent-delete seam claims
/// trim to the boundary. Anything left overlapping refuses
/// instead of misapplying. Ranges are half-open [start, end): an
/// edit ending exactly where the next begins is adjacent, not
/// overlapping.
fn reconcile_span_edits(
    edits: &mut Vec<(usize, SpanEdit)>,
) -> Result<(), ApplyFailure> {
    // Half-open 0-based [start, end): reheaders occupy their
    // header line, Replace converts its 1-based inclusive end,
    // Deletes already carry adjusted 0-based bounds. One
    // coordinate system throughout: the comparison below never
    // mixes bases.
    fn span(start: usize, edit: &SpanEdit) -> (usize, usize) {
        match edit {
            SpanEdit::Reheader(_) => (start - 1, start),
            SpanEdit::Replace(_, end) => (start - 1, *end),
            SpanEdit::Delete { from, to } => (*from, *to),
        }
    }
    fn overlaps(a: (usize, usize), b: (usize, usize)) -> bool {
        a.0 < b.1 && b.0 < a.1
    }
    fn contains(outer: (usize, usize), inner: (usize, usize)) -> bool {
        outer.0 <= inner.0 && inner.1 <= outer.1
    }
    loop {
        let mut conflict: Option<(usize, usize)> = None;
        'scan: for (i, (start, edit)) in edits.iter().enumerate() {
            let current = span(*start, edit);
            for (j, (other_start, other_edit)) in edits.iter().enumerate() {
                if i == j || *start == *other_start {
                    continue;
                }
                if overlaps(current, span(*other_start, other_edit)) {
                    conflict = Some((i, j));
                    break 'scan;
                }
            }
        }
        let Some((i, j)) = conflict else {
            return Ok(());
        };
        // Order by position, not by discovery: the lower edit is
        // the one that starts first.
        let (lower, upper) = if edits[i].0 <= edits[j].0 {
            (i, j)
        } else {
            (j, i)
        };
        let lower_range = {
            let (start, edit) = &edits[lower];
            span(*start, edit)
        };
        let upper_range = {
            let (start, edit) = &edits[upper];
            span(*start, edit)
        };
        // Nesting has no defined composition in one delta:
        // refuse instead of silently dropping the inner edit.
        // (The scenario-removal follow-up will define nested
        // operations; the seam only addresses disjoint units.)
        if contains(lower_range, upper_range)
            || contains(upper_range, lower_range)
        {
            return Err(ApplyFailure::dangling(
                "delta operations overlap on the target: nested edits need explicit nested syntax, independent operations must address disjoint spans"
                    .to_string(),
            ));
        }
        // Partial overlap is only legitimate between adjacent
        // deletes sharing a seam blank: trim the lower one to the
        // boundary. Anything else refuses instead of misapplying.
        let lower_is_delete =
            matches!(edits[lower].1, SpanEdit::Delete { .. });
        let upper_is_delete =
            matches!(edits[upper].1, SpanEdit::Delete { .. });
        if !(lower_is_delete && upper_is_delete) {
            return Err(ApplyFailure::dangling(
                "delta operations overlap on the target: independent operations must address disjoint spans"
                    .to_string(),
            ));
        }
        let boundary = upper_range.0;
        match &mut edits[lower].1 {
            SpanEdit::Delete { to, .. } => {
                *to = (*to).min(boundary);
            },
            _ => unreachable!("lower is a delete"),
        }
        let trimmed_empty = match &edits[lower].1 {
            SpanEdit::Delete { from, to } => *to <= *from,
            _ => unreachable!("lower is a delete"),
        };
        if trimmed_empty {
            edits.remove(lower);
        }
    }
}

/// Resolves a removal name through applied renames: a removal
/// naming a rename destination addresses the pre-rename block.
fn rename_to_from(renamed: &[(String, String)], name: &str) -> Option<String> {
    renamed
        .iter()
        .find(|(_, to)| to == name)
        .map(|(from, _)| from.clone())
}

/// Follows rename links from `to` to the chain's final name and
/// reports whether that name is present: a fully applied chain
/// (or single rename) re-applies as a no-op. Cycles cannot reach
/// here (pre-validation rejects them); the bound is defensive.
fn chain_final_in(
    chain: &HashMap<&str, &str>,
    is_present: &dyn Fn(&str) -> bool,
    to: &str,
) -> bool {
    let mut destination = to;
    let mut guard = 0;
    while let Some(next) = chain.get(destination) {
        guard += 1;
        if guard > chain.len() {
            return false;
        }
        destination = next;
    }
    is_present(destination)
}

/// Recomposes the durable body from the target's lines with
/// byte-preservation discipline: the target is split on `\n` only
/// (untouched lines round-trip byte-identical, including `\r` and
/// deliberate blank spacing), span edits apply bottom-up, and only
/// local seams are tidied (one adjacent blank consumed on deletion,
/// section-body trimming on append). Inserted lines (replacements,
/// appends, re-spelled headers) adopt the target's EOL style.
/// Trailing-newline state mirrors the target. No global
/// normalization ever runs here.
fn recompose(
    target: &str,
    span_edits: Vec<(usize, SpanEdit)>,
    appended: Vec<Vec<String>>,
    format: &dyn Format,
) -> String {
    let eol = if target.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> =
        target.split('\n').map(str::to_string).collect();
    // Bottom-up so earlier line numbers stay valid; ties at one
    // start reheader first so MODIFIED replacements (which already
    // hold the new header) win their span.
    let mut edits = span_edits;
    edits.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| span_edit_order(&a.1).cmp(&span_edit_order(&b.1)))
    });
    for (start, edit) in edits {
        match edit {
            SpanEdit::Reheader(header) => {
                lines[start - 1] = eol_terminated(header, eol);
            },
            SpanEdit::Replace(replacement, end) => {
                let replacement = eol_lines(replacement, eol);
                lines.splice(start - 1..end, replacement);
            },
            SpanEdit::Delete { from, to } => {
                lines.drain(from..to);
            },
        }
    }
    if !appended.is_empty() {
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mask = format.structural_mask(&refs);
        append_blocks(&mut lines, eol_lines_many(appended, eol), eol, &mask);
    }
    lines.join("\n")
}

/// Sort key for same-start edits: reheaders before replacements.
fn span_edit_order(edit: &SpanEdit) -> u8 {
    match edit {
        SpanEdit::Reheader(_) => 0,
        SpanEdit::Replace(_, _) => 1,
        SpanEdit::Delete { .. } => 2,
    }
}

/// Maps LF-normalized inserted lines onto the target's EOL style.
fn eol_lines(lines: Vec<String>, eol: &str) -> Vec<String> {
    eol_terminated_many(lines, eol)
}

fn eol_lines_many(blocks: Vec<Vec<String>>, eol: &str) -> Vec<Vec<String>> {
    blocks
        .into_iter()
        .map(|block| eol_terminated_many(block, eol))
        .collect()
}

fn eol_terminated_many(lines: Vec<String>, eol: &str) -> Vec<String> {
    lines
        .into_iter()
        .map(|line| eol_terminated(line, eol))
        .collect()
}

fn eol_terminated(line: String, eol: &str) -> String {
    if eol == "\r\n" && !line.ends_with('\r') {
        format!("{line}\r")
    } else {
        line
    }
}

/// Appends new requirement blocks at the end of the target's
/// `## ADDED Requirements` section body (trailing blanks trimmed so
/// exactly one blank line separates the last existing block), or
/// creates the section at the end of the document when absent.
/// Section scans skip fenced lines through `mask` (true means
/// structural), so an example `## ADDED Requirements` never
/// captures insertion.
/// Separators adopt the target EOL style.
fn append_blocks(
    lines: &mut Vec<String>,
    appended: Vec<Vec<String>>,
    eol: &str,
    mask: &[bool],
) {
    let section_at = lines.iter().enumerate().position(|(index, line)| {
        mask[index]
            && line
                .strip_prefix("##")
                .filter(|rest| !rest.starts_with('#'))
                .is_some_and(|rest| {
                    rest.trim().eq_ignore_ascii_case("ADDED Requirements")
                })
    });
    let blank = blank_line(eol);
    let mut addition: Vec<String> = Vec::new();
    for block in appended {
        addition.push(blank.clone());
        addition.extend(block);
    }
    match section_at {
        Some(header) => {
            let mut end = header + 1;
            while end < lines.len()
                && !(is_section_header(&lines[end]) && mask[end])
            {
                end += 1;
            }
            // Insert before the existing separator/trailing entries
            // so deliberate spacing and terminal shape survive.
            let mut at = end;
            while at > header + 1 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            let inserted = addition.len();
            lines.splice(at..at, addition);
            if at + inserted < lines.len()
                && !lines[at + inserted].trim().is_empty()
            {
                lines.insert(at + inserted, blank);
            }
        },
        None => {
            let mut at = lines.len();
            while at > 0 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            let mut insertion: Vec<String> = Vec::new();
            if at > 0 {
                insertion.push(blank);
            }
            insertion
                .push(format!("## ADDED Requirements{}", crlf_suffix(eol)));
            insertion.extend(addition);
            lines.splice(at..at, insertion);
        },
    }
}

/// Blank separator line in the target's EOL style.
fn blank_line(eol: &str) -> String {
    crlf_suffix(eol).to_string()
}

/// The `\r` that terminates a CRLF line body after splitting on `\n`.
fn crlf_suffix(eol: &str) -> &str {
    if eol == "\r\n" { "\r" } else { "" }
}

/// Reports `## <title>` section headers (exactly two hashes,
/// non-blank title).
fn is_section_header(line: &str) -> bool {
    line.strip_prefix("##")
        .filter(|rest| !rest.starts_with('#'))
        .is_some_and(|rest| !rest.trim().is_empty())
}
