//! Surgical apply for section delta plans: recomposes design
//! documents from parsed section deltas against stable original
//! spans, verifying the recomposed addresses match the plan.

use std::collections::HashMap;

use crate::delta_apply::{AppliedDoc, ApplyFailure, MergeDiagnostic};
use crate::format::DeltaPlan;
use crate::grammar::{Requirement, fold_requirement_name, mask_fenced_lines};

use super::section_grammar::{
    heading_title, normalize, operation_kind, parse_section_blocks,
    shift_heading, split_target_sections,
};

fn unshifted_lines(unit: &Requirement) -> Vec<String> {
    let raw_lines: Vec<&str> = unit.raw.lines().collect();
    let mask = mask_fenced_lines(&raw_lines);
    raw_lines
        .iter()
        .zip(&mask)
        .map(|(line, masked)| {
            if *masked {
                line.to_string()
            } else {
                shift_heading(line, -2)
            }
        })
        .collect()
}

fn eol_suffix(target: &str) -> &'static str {
    if target.contains("\r\n") { "\r" } else { "" }
}

fn with_eol(lines: Vec<String>, suffix: &str) -> Vec<String> {
    if suffix.is_empty() {
        lines
    } else {
        lines
            .into_iter()
            .map(|line| format!("{line}{suffix}"))
            .collect()
    }
}

fn diagnostic(
    warnings: &mut Vec<String>,
    diagnostics: &mut Vec<MergeDiagnostic>,
    code: &str,
    message: String,
    requirement: Option<String>,
) {
    warnings.push(message.clone());
    diagnostics.push(MergeDiagnostic {
        code: code.to_string(),
        message,
        target: None,
        requirement,
        scenario: None,
    });
}

/// Completes the former terminal line with the target's line
/// ending when it becomes internal (append follows it), so a
/// CRLF target without a final newline keeps CRLF separators.
fn complete_terminal_line(lines: &mut [String], suffix: &str) {
    if suffix.is_empty() {
        return;
    }
    if let Some(last) = lines.last_mut()
        && !last.is_empty()
        && !last.ends_with('\r')
    {
        last.push('\r');
    }
}

/// Applies a parsed section plan onto a target body (or builds a
/// fresh document against an absent target). All operations
/// resolve against the original target spans and are spliced
/// bottom-up once, so edits never shift the coordinates of
/// later operations. Preamble and untouched sections round-trip
/// verbatim; new lines adopt the target's line-ending style.
pub fn apply_section_delta(
    delta_content: &str,
    delta: &DeltaPlan,
    target_body: Option<&str>,
    title_fallback: &str,
    overwrite_collisions: bool,
) -> Result<AppliedDoc, ApplyFailure> {
    let mut warnings: Vec<String> = Vec::new();
    let mut diagnostics: Vec<MergeDiagnostic> = Vec::new();
    if target_body.is_none() {
        if !delta.modified.is_empty() || !delta.renamed.is_empty() {
            return Err(ApplyFailure::dangling(format!(
                "target does not exist; only ADDED sections are \
                 allowed for new documents ({} MODIFIED, {} RENAMED)",
                delta.modified.len(),
                delta.renamed.len()
            )));
        }
        if delta.added.is_empty() {
            if !delta.removed.is_empty() {
                diagnostic(
                    &mut warnings,
                    &mut diagnostics,
                    "VacuousSkip",
                    format!(
                        "no effective operation remains ({} REMOVED \
                         section(s) against an absent target); \
                         skipping without creating a target",
                        delta.removed.len()
                    ),
                    None,
                );
            }
            return Ok(AppliedDoc {
                body: String::new(),
                warnings,
                diagnostics,
                skipped: true,
            });
        }
        for name in &delta.removed {
            diagnostic(
                &mut warnings,
                &mut diagnostics,
                "AlreadyRemoved",
                format!(
                    "REMOVED section \"{name}\" ignored for a new \
                     document (nothing to remove)"
                ),
                Some(name.clone()),
            );
        }
        let normalized = normalize(delta_content);
        let lines: Vec<&str> = normalized.split('\n').collect();
        let mask = mask_fenced_lines(&lines);
        let title_index =
            lines.iter().zip(&mask).position(|(line, masked)| {
                !*masked && heading_title(line, 1).is_some()
            });
        let title = title_index
            .map(|index| lines[index].trim_end().to_string())
            .unwrap_or_else(|| format!("# {title_fallback}"));
        let first_op = lines.iter().zip(&mask).position(|(line, masked)| {
            !*masked
                && heading_title(line, 2)
                    .is_some_and(|title| operation_kind(&title).is_some())
        });
        let mut body: Vec<String> = vec![title];
        if let Some(op_index) = first_op {
            let after_title = title_index.map_or(0, |index| index + 1);
            if op_index > after_title {
                let preamble = &lines[after_title..op_index];
                if preamble.iter().any(|line| !line.trim().is_empty()) {
                    body.extend(preamble.iter().map(|line| line.to_string()));
                }
            }
        }
        for added in &delta.added {
            if body.last().is_some_and(|line| !line.is_empty()) {
                body.push(String::new());
            }
            body.extend(unshifted_lines(added));
        }
        let mut text = body.join("\n");
        text.push('\n');
        let actual: Vec<String> = parse_section_blocks(&text)
            .into_iter()
            .map(|unit| unit.name)
            .collect();
        let expected: Vec<String> =
            delta.added.iter().map(|added| added.name.clone()).collect();
        if actual != expected {
            return Err(ApplyFailure::dangling(format!(
                "recomposed output does not match planned section \
                 addresses (expected {expected:?}, found {actual:?}); \
                 refusing to publish structurally inconsistent output"
            )));
        }
        return Ok(AppliedDoc {
            body: text,
            warnings,
            diagnostics,
            skipped: false,
        });
    }
    let target = target_body.expect("existing target");
    let suffix = eol_suffix(target);
    let mut lines: Vec<String> =
        target.split('\n').map(str::to_string).collect();
    let line_refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mask = mask_fenced_lines(&line_refs);
    let (_, sections) = split_target_sections(&line_refs, &mask);
    struct Slot {
        title: String,
        start: usize,
        end: usize,
        consumed: bool,
    }
    let mut slots: Vec<Slot> = Vec::new();
    {
        let mut seen_folded: HashMap<String, &str> = HashMap::new();
        for section in &sections {
            let folded = fold_requirement_name(&section.title);
            if let Some(first) = seen_folded.insert(folded, &section.title) {
                return Err(ApplyFailure::dangling(format!(
                    "target holds duplicate section \"{first}\" (also \
                     spelled \"{}\"); fix the target before merging",
                    section.title
                )));
            }
            let mut end = section.end;
            while end > section.start + 1 && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            slots.push(Slot {
                title: section.title.clone(),
                start: section.start,
                end,
                consumed: false,
            });
        }
    }
    let mut expected_titles: Vec<Option<String>> =
        slots.iter().map(|slot| Some(slot.title.clone())).collect();
    let original_len = lines.len();
    let find_slot = |slots: &[Slot], name: &str| {
        slots
            .iter()
            .position(|slot| !slot.consumed && slot.title == name)
    };
    let near_miss = |slots: &[Slot], wanted: &str| {
        let folded = fold_requirement_name(wanted);
        slots
            .iter()
            .filter(|slot| !slot.consumed)
            .map(|slot| slot.title.as_str())
            .find(|title| {
                *title != wanted && fold_requirement_name(title) == folded
            })
            .map(str::to_string)
    };
    // All edits resolve against original spans and splice once,
    // bottom-up, at the end: indices never go stale.
    let mut edits: Vec<(usize, usize, Vec<String>)> = Vec::new();
    let mut reheaders: HashMap<usize, Vec<String>> = HashMap::new();
    // RENAMED fixpoint on slot titles (chains/reverse declarations).
    let mut pending = vec![true; delta.renamed.len()];
    loop {
        let mut progressed = false;
        for (index, rename) in delta.renamed.iter().enumerate() {
            if !pending[index] {
                continue;
            }
            let Some(slot) = find_slot(&slots, &rename.from) else {
                continue;
            };
            if find_slot(&slots, &rename.to).is_some() {
                continue;
            }
            let start = slots[slot].start;
            let original = &lines[start];
            let header = format!("## {}", rename.to);
            let header = if original.ends_with('\r') {
                format!("{header}\r")
            } else {
                header
            };
            reheaders.insert(start, vec![header]);
            slots[slot].title.clone_from(&rename.to);
            expected_titles[slot] = Some(rename.to.clone());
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
        if find_slot(&slots, &rename.to).is_some() {
            return Err(ApplyFailure::dangling(format!(
                "RENAMED failed for \"## {}\": target already exists",
                rename.to
            )));
        }
        if let Some(near) = near_miss(&slots, &rename.from) {
            return Err(ApplyFailure::dangling(format!(
                "RENAMED failed for \"## {}\": not found, but \"## \
                 {}\" exists; fix the header to match it exactly",
                rename.from, near
            )));
        }
        return Err(ApplyFailure::dangling(format!(
            "RENAMED failed for \"## {}\": source not found",
            rename.from
        )));
    }
    for name in &delta.removed {
        let Some(slot) = find_slot(&slots, name) else {
            diagnostic(
                &mut warnings,
                &mut diagnostics,
                "AlreadyRemoved",
                format!(
                    "REMOVED section \"{name}\" already absent from \
                     target; nothing to remove"
                ),
                Some(name.clone()),
            );
            continue;
        };
        let (start, end) = (slots[slot].start, slots[slot].end);
        let mut delete_end = end;
        if lines
            .get(delete_end)
            .is_some_and(|line| line.trim().is_empty())
            && delete_end + 1 < lines.len()
        {
            delete_end += 1;
        }
        edits.push((start, delete_end, Vec::new()));
        reheaders.remove(&start);
        expected_titles[slot] = None;
        slots[slot].consumed = true;
    }
    for modified in &delta.modified {
        let Some(slot) = find_slot(&slots, &modified.name) else {
            if let Some(near) = near_miss(&slots, &modified.name) {
                return Err(ApplyFailure::dangling(format!(
                    "MODIFIED failed for \"## {}\": not found, but \
                     \"## {}\" exists; fix the header to match it \
                     exactly",
                    modified.name, near
                )));
            }
            return Err(ApplyFailure::dangling(format!(
                "MODIFIED failed for \"## {}\": source not found",
                modified.name
            )));
        };
        let (start, end) = (slots[slot].start, slots[slot].end);
        edits.push((start, end, with_eol(unshifted_lines(modified), suffix)));
        reheaders.remove(&start);
        slots[slot].consumed = true;
    }
    let mut appends: Vec<String> = Vec::new();
    let mut appended_titles: Vec<String> = Vec::new();
    for added in &delta.added {
        if let Some(slot) = find_slot(&slots, &added.name) {
            let (start, end) = (slots[slot].start, slots[slot].end);
            let existing: Vec<String> = lines[start..end]
                .iter()
                .map(|line| line.trim_end_matches('\r').to_string())
                .collect();
            let incoming = unshifted_lines(added);
            if existing == incoming {
                continue;
            }
            if !overwrite_collisions {
                return Err(ApplyFailure::dangling(format!(
                    "ADDED failed for \"## {}\": target already exists \
                     with different content",
                    added.name
                )));
            }
            edits.push((start, end, with_eol(incoming, suffix)));
            reheaders.remove(&start);
            slots[slot].consumed = true;
            continue;
        }
        appends.extend(with_eol(unshifted_lines(added), suffix));
        appended_titles.push(added.name.clone());
    }
    for (start, header_lines) in reheaders {
        edits.push((start, start + 1, header_lines));
    }
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
    let terminal_touched =
        edits.iter().any(|(_, end, _)| *end >= original_len);
    for (start, end, replacement) in edits {
        lines.splice(start..end, replacement);
    }
    if !appends.is_empty() {
        let trailing_artifact =
            lines.last().is_some_and(|line| line.is_empty());
        let separator = suffix.to_string();
        if trailing_artifact {
            let artifact = lines.pop().expect("checked present");
            complete_terminal_line(&mut lines, suffix);
            if lines.last().is_some_and(|line| !line.is_empty()) {
                lines.push(separator);
            }
            lines.extend(appends);
            lines.push(artifact);
        } else {
            complete_terminal_line(&mut lines, suffix);
            if lines.last().is_some_and(|line| !line.is_empty()) {
                lines.push(separator);
            }
            if let Some(last) = appends.last_mut()
                && last.ends_with('\r')
            {
                last.pop();
            }
            lines.extend(appends);
        }
    }
    let mut body = lines.join("\n");
    if terminal_touched && !target.ends_with('\n') && body.ends_with('\r') {
        body.pop();
    }
    let actual: Vec<String> = parse_section_blocks(&body)
        .into_iter()
        .map(|unit| unit.name)
        .collect();
    let mut expected: Vec<String> =
        expected_titles.into_iter().flatten().collect();
    expected.extend(appended_titles);
    if actual != expected {
        return Err(ApplyFailure::dangling(format!(
            "recomposed output does not match planned section \
             addresses (expected {expected:?}, found {actual:?}); \
             refusing to publish structurally inconsistent output"
        )));
    }
    Ok(AppliedDoc {
        body,
        warnings,
        diagnostics,
        skipped: false,
    })
}
