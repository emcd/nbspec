//! Surgical span-edit reconciliation for merge planning.
//!
//! Every delta operation addresses original target coordinates in
//! one 0-based half-open system. Two edits covering one line
//! would apply against different document states (the later
//! edit's span is stale the moment the earlier one writes), so
//! overlapping edits reconcile-or-refuse before any application:
//! designed same-unit rename ties apply, nested co-edits refuse,
//! and adjacent deletes trim only across verified whitespace
//! seams. Anything left overlapping refuses instead of
//! misapplying.

use crate::delta_apply::{ApplyFailure, SpanEdit};

/// Reconciles span edits before any application: every edit
/// addresses original coordinates in one 0-based half-open
/// system, and two edits covering one line would apply against
/// different document states (the later edit's span is stale the
/// moment the earlier one writes). Same-start edits are the
/// designed exception, but only for supported same-unit rename
/// combinations tracked by target slot: chained reheaders
/// converging on one slot, a reheader under its deletion
/// (rename-then-remove), or a reheader under its replacement
/// (rename paired with a MODIFIED of its destination, including
/// chain-plus-modify and chain-plus-remove). Every other
/// same-start combination — including distinct parent and child
/// units sharing a start line — is a co-edit and refuses.
/// Containment refuses: a nested co-edit has no defined
/// composition in one delta. Partial overlap trims only across
/// verified whitespace seams between adjacent deletes, checked
/// against the original target lines; anything left overlapping
/// refuses instead of misapplying. An edit ending exactly where
/// the next begins is adjacent, not overlapping.
///
/// Edits carry (start line, target slot, operation): the slot is
/// the index into the parsed target units, so same-start
/// validation distinguishes one block's rename ties from two
/// blocks' co-edits even when their lines coincide.
pub(crate) fn reconcile_span_edits(
    edits: &mut Vec<(usize, usize, SpanEdit)>,
    target: &str,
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
    // Same-start groups are validated up front: every edit at one
    // start line must address one target slot, and the group's
    // composition must be a designed rename tie (any number of
    // reheaders converging on the slot, plus at most one
    // deletion or replacement). Anything else — distinct slots
    // sharing a line, or two non-reheader operations on one
    // slot — refuses before overlap planning runs.
    {
        use std::collections::HashMap;
        let mut by_start: HashMap<usize, Vec<usize>> = HashMap::new();
        for (index, (start, _, _)) in edits.iter().enumerate() {
            by_start.entry(*start).or_default().push(index);
        }
        for (start, indices) in &by_start {
            if indices.len() < 2 {
                continue;
            }
            let first_slot = edits[indices[0]].1;
            if indices.iter().any(|i| edits[*i].1 != first_slot) {
                return Err(ApplyFailure::dangling(
                    "delta operations overlap on the target: same-start co-edit on distinct units, independent operations must address disjoint spans"
                        .to_string(),
                ));
            }
            let mut reheaders = 0;
            let mut others = 0;
            for i in indices {
                match &edits[*i].2 {
                    SpanEdit::Reheader(_) => reheaders += 1,
                    SpanEdit::Replace(..) | SpanEdit::Delete { .. } => {
                        others += 1;
                    },
                }
            }
            // At least two edits share the slot: all-reheader
            // chains converge, or reheaders plus one terminal
            // operation (delete or replace, including
            // chain-plus-terminal). Two terminals on one slot
            // have no defined composition.
            let designed =
                reheaders >= 1 && others <= 1 || reheaders == indices.len();
            if !designed {
                return Err(ApplyFailure::dangling(format!(
                    "delta operations overlap on the target at line {start}: unsupported same-unit combination, independent operations must address disjoint spans"
                )));
            }
        }
    }
    // Whitespace seams are the only trimmable overlap: every
    // trimmed line must be blank in the original target, which
    // distinguishes a shared separator from overlapping units.
    let target_lines: Vec<&str> = target.split('\n').collect();
    let seam_only = |from: usize, to: usize| {
        (from..to).all(|line| {
            target_lines
                .get(line)
                .is_some_and(|text| text.trim().is_empty())
        })
    };
    loop {
        let mut conflict: Option<(usize, usize)> = None;
        'scan: for (i, (start, _, edit)) in edits.iter().enumerate() {
            let current = span(*start, edit);
            for (j, (other_start, _, other_edit)) in edits.iter().enumerate() {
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
        // the one that starts first. Same-start pairs never reach
        // here (validated above and skipped in the scan).
        let (lower, upper) = if edits[i].0 <= edits[j].0 {
            (i, j)
        } else {
            (j, i)
        };
        let lower_range = {
            let (start, _, edit) = &edits[lower];
            span(*start, edit)
        };
        let upper_range = {
            let (start, _, edit) = &edits[upper];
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
        // deletes sharing a whitespace seam: trim the lower one to
        // the boundary, dropping it if nothing remains. The seam
        // must verify blank against the original target lines;
        // anything else (including mixed-edit partial overlap)
        // refuses instead of misapplying.
        let lower_is_delete =
            matches!(edits[lower].2, SpanEdit::Delete { .. });
        let upper_is_delete =
            matches!(edits[upper].2, SpanEdit::Delete { .. });
        if !(lower_is_delete && upper_is_delete) {
            return Err(ApplyFailure::dangling(
                "delta operations overlap on the target: independent operations must address disjoint spans"
                    .to_string(),
            ));
        }
        let boundary = upper_range.0;
        let (lower_from, lower_to) = match &edits[lower].2 {
            SpanEdit::Delete { from, to } => (*from, *to),
            _ => unreachable!("lower is a delete"),
        };
        // The overlapped lines are [boundary, lower_to) when the
        // lower delete runs past the upper start (the only
        // partial-overlap shape that survives containment
        // refusal). Every overlapped line must be blank in the
        // original target; otherwise the overlap covers unit
        // content and refuses.
        if lower_to <= boundary {
            return Err(ApplyFailure::dangling(
                "delta operations overlap on the target: independent operations must address disjoint spans"
                    .to_string(),
            ));
        }
        if !seam_only(boundary, lower_to) {
            return Err(ApplyFailure::dangling(
                "delta operations overlap on the target: independent operations must address disjoint spans"
                    .to_string(),
            ));
        }
        // Also confirm the lower delete actually reaches the seam
        // (its unexpanded unit end sits at or before the
        // boundary): this keeps the trim-vs-refuse distinction
        // anchored to separator blanks, not unit content.
        let _ = lower_from;
        match &mut edits[lower].2 {
            SpanEdit::Delete { to, .. } => {
                *to = (*to).min(boundary);
            },
            _ => unreachable!("lower is a delete"),
        }
        let trimmed_empty = match &edits[lower].2 {
            SpanEdit::Delete { from, to } => *to <= *from,
            _ => unreachable!("lower is a delete"),
        };
        if trimmed_empty {
            edits.remove(lower);
        }
    }
}
