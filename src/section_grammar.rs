//! Markdown section grammar for `openspec-design` documents:
//! H2 sections are the addressable units, delta notes carry
//! them as `####` blocks under operation headers with nested
//! headings shifted two levels deeper, and apply reheads and
//! unshifts them back. The encoding is reversible by hash-run
//! length: boundaries are exact four-hash lines, nested body
//! headings are exact five-plus-hash lines, and stray
//! `#`/`##`/`###` lines inside a unit body refuse.

use std::collections::HashSet;

use crate::delta_apply::MergeDiagnostic;
use crate::format::DeltaPlan;
use crate::grammar::{
    Rename, Requirement, Scenario, fold_requirement_name, mask_fenced_lines,
};

/// Presence of each section-delta operation header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectionPresence {
    pub added: bool,
    pub modified: bool,
    pub removed: bool,
    pub renamed: bool,
}

/// A parsed section delta specification.
#[derive(Clone, Debug, Default)]
pub struct SectionDelta {
    pub added: Vec<Requirement>,
    pub modified: Vec<Requirement>,
    pub removed: Vec<String>,
    pub renamed: Vec<Rename>,
    pub presence: SectionPresence,
}

impl SectionDelta {
    /// Converts to the format-neutral plan shape.
    pub fn plan(&self) -> DeltaPlan {
        DeltaPlan {
            added: self.added.clone(),
            modified: self.modified.clone(),
            removed: self.removed.clone(),
            renamed: self.renamed.clone(),
            has_delta_content: self.presence.added
                || self.presence.modified
                || self.presence.removed
                || self.presence.renamed,
        }
    }
}

/// One H2 section of a target document (parser-internal span).
pub(crate) struct TargetSection {
    pub(crate) title: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

fn hash_run(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b'#').count()
}

/// Title of a heading line with an exact hash run, when the run
/// is the whole marker (followed by whitespace or end of line).
pub(crate) fn heading_title(line: &str, run: usize) -> Option<String> {
    if hash_run(line) != run {
        return None;
    }
    let rest = &line[run..];
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim().to_string())
}

pub(crate) fn normalize(content: &str) -> String {
    content.replace("\r\n", "\n")
}

/// Splits a document into preamble end and H2 section spans.
pub(crate) fn split_target_sections(
    lines: &[&str],
    mask: &[bool],
) -> (usize, Vec<TargetSection>) {
    let mut sections = Vec::new();
    let mut cursor = 0usize;
    while cursor < lines.len() {
        if !mask[cursor]
            && let Some(title) = heading_title(lines[cursor], 2)
        {
            let start = cursor;
            cursor += 1;
            while cursor < lines.len()
                && (mask[cursor] || heading_title(lines[cursor], 2).is_none())
            {
                cursor += 1;
            }
            sections.push(TargetSection {
                title,
                start,
                end: cursor,
            });
        } else {
            cursor += 1;
        }
    }
    let preamble_end = sections.first().map_or(lines.len(), |s| s.start);
    (preamble_end, sections)
}

/// Collects the addressable H2 section blocks of a design target
/// as generic target units (nested units are H3 titles).
pub fn parse_section_blocks(content: &str) -> Vec<crate::format::TargetUnit> {
    let normalized = normalize(content);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mask = mask_fenced_lines(&lines);
    let (_, sections) = split_target_sections(&lines, &mask);
    let mut units = Vec::new();
    for section in &sections {
        let mut end = section.end;
        while end > section.start + 1 && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        let raw = lines[section.start..section.end]
            .join("\n")
            .trim_end()
            .to_string();
        let scenarios = (section.start + 1..section.end)
            .filter(|&index| !mask[index])
            .filter_map(|index| heading_title(lines[index], 3))
            .collect();
        units.push(crate::format::TargetUnit {
            name: section.title.clone(),
            raw,
            scenarios,
            start_line: section.start + 1,
            end_line: end,
        });
    }
    units
}

/// Lenient census count of H2 sections (duplicate titles count).
pub fn section_count(content: &str) -> usize {
    let normalized = normalize(content);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mask = mask_fenced_lines(&lines);
    lines
        .iter()
        .zip(&mask)
        .filter(|(line, masked)| !**masked && heading_title(line, 2).is_some())
        .count()
}

/// Reports whether a title names a delta operation header and so
/// can never be a real section title in a valid plan.
pub fn is_reserved_section_title(title: &str) -> bool {
    let mut words = title.split_whitespace();
    let first = words.next().unwrap_or_default();
    let second = words.next().unwrap_or_default();
    words.next().is_none()
        && matches!(
            first.to_ascii_lowercase().as_str(),
            "added" | "modified" | "removed" | "renamed"
        )
        && matches!(
            second.to_lowercase().as_str(),
            "sections" | "requirements"
        )
}

pub(crate) fn operation_kind(title: &str) -> Option<&'static str> {
    match title.to_ascii_lowercase().as_str() {
        "added sections" => Some("added"),
        "modified sections" => Some("modified"),
        "removed sections" => Some("removed"),
        "renamed sections" => Some("renamed"),
        _ => None,
    }
}

/// The sections-family structural delta container title present
/// in a native target body, if any (lowercased heading title).
pub fn structural_section_container(content: &str) -> Option<String> {
    let normalized = normalize(content);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mask = mask_fenced_lines(&lines);
    lines.iter().zip(&mask).find_map(|(line, masked)| {
        if *masked {
            return None;
        }
        let title = heading_title(line, 2)?;
        is_reserved_section_title(&title).then(|| title.to_ascii_lowercase())
    })
}

/// Presence of each section operation header (no error path).
pub fn section_presence(content: &str) -> SectionPresence {
    let normalized = normalize(content);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mask = mask_fenced_lines(&lines);
    let mut presence = SectionPresence::default();
    for (line, masked) in lines.iter().zip(&mask) {
        if *masked {
            continue;
        }
        if let Some(title) = heading_title(line, 2)
            && let Some(kind) = operation_kind(&title)
        {
            match kind {
                "added" => presence.added = true,
                "modified" => presence.modified = true,
                "removed" => presence.removed = true,
                _ => presence.renamed = true,
            }
        }
    }
    presence
}

/// The native declaration diagnostic for section differentials.
pub fn section_declaration_diagnostic(content: &str) -> Option<String> {
    let presence = section_presence(content);
    if presence.added
        || presence.modified
        || presence.removed
        || presence.renamed
    {
        None
    } else {
        Some(
            "native differential declares no operations (ADDED, MODIFIED, REMOVED, or RENAMED Sections)"
                .to_string(),
        )
    }
}

/// Shifts a heading line's hash run by `delta` levels (delta
/// encoding shifts +2, apply shifts back); other lines verbatim.
pub(crate) fn shift_heading(line: &str, delta: i32) -> String {
    let run = hash_run(line);
    if run == 0 {
        return line.to_string();
    }
    let rest = &line[run..];
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return line.to_string();
    }
    let shifted = (run as i32 + delta).max(1) as usize;
    format!("{}{}", "#".repeat(shifted), rest)
}

/// Splits one delta unit body into nested H3-equivalent blocks
/// (exact five-hash lines), unshifting heading levels by two.
fn parse_nested(
    body: &[&str],
    body_mask: &[bool],
    body_start: usize,
) -> Vec<Scenario> {
    let mut scenarios = Vec::new();
    let mut cursor = 0usize;
    while cursor < body.len() {
        if !body_mask[cursor]
            && let Some(title) = heading_title(body[cursor], 5)
        {
            let header_index = cursor;
            cursor += 1;
            let content_start = cursor;
            while cursor < body.len()
                && (body_mask[cursor]
                    || (heading_title(body[cursor], 5).is_none()
                        && hash_run(body[cursor]) != 4))
            {
                cursor += 1;
            }
            let text = body[content_start..cursor]
                .iter()
                .zip(&body_mask[content_start..cursor])
                .map(|(line, masked)| {
                    if *masked {
                        line.to_string()
                    } else {
                        shift_heading(line, -2)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string();
            scenarios.push(Scenario {
                name: title,
                body: text,
                line: body_start + header_index + 1,
            });
        } else {
            cursor += 1;
        }
    }
    scenarios
}

fn unit_text(body: &[&str]) -> Option<String> {
    for line in body {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            return None;
        }
        return Some(trimmed.to_string());
    }
    None
}

fn stray_error(line: &str, line_number: usize) -> String {
    format!(
        "stray heading on line {line_number} in section delta \
         ({:?}): unit boundaries are #### lines and nested headings \
         are encoded two levels deeper (##### and beyond); fence \
         quoted headings",
        line.trim_end()
    )
}

/// Parses a section delta specification. Stray headings, empty
/// unit titles, and duplicate operation sections refuse.
pub fn parse_section_delta(content: &str) -> Result<SectionDelta, String> {
    let normalized = normalize(content);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mask = mask_fenced_lines(&lines);
    let mut delta = SectionDelta::default();
    let mut current_op: Option<&'static str> = None;
    let mut pending_from: Option<String> = None;
    let mut seen_ops: HashSet<&'static str> = HashSet::new();
    let mut cursor = 0usize;
    while cursor < lines.len() {
        let line = lines[cursor];
        let line_number = cursor + 1;
        if mask[cursor] {
            cursor += 1;
            continue;
        }
        if let Some(title) = heading_title(line, 2) {
            match operation_kind(&title) {
                Some(kind) => {
                    if !seen_ops.insert(kind) {
                        return Err(format!(
                            "duplicate \"## {kind} Sections\" section: \
                             repeated delta sections leave operations \
                             silently ignored"
                        ));
                    }
                    current_op = Some(kind);
                    match kind {
                        "added" => delta.presence.added = true,
                        "modified" => delta.presence.modified = true,
                        "removed" => delta.presence.removed = true,
                        _ => delta.presence.renamed = true,
                    }
                },
                None => {
                    // Any unmasked H2 before the first operation
                    // header is structural content outside the
                    // delta addresses: refuse rather than preserve
                    // it as an unaddressed preamble section.
                    return Err(stray_error(line, line_number));
                },
            }
            cursor += 1;
            continue;
        }
        let run = hash_run(line);
        match current_op {
            None => {
                cursor += 1;
            },
            Some("added" | "modified") => {
                if run == 4 && heading_title(line, 4).is_some() {
                    let title = heading_title(line, 4).expect("checked");
                    if title.is_empty() {
                        return Err(format!(
                            "section unit on line {line_number} has an \
                             empty title"
                        ));
                    }
                    let header_index = cursor;
                    cursor += 1;
                    let body_start = cursor;
                    while cursor < lines.len() {
                        if !mask[cursor] {
                            let inner_run = hash_run(lines[cursor]);
                            if inner_run == 4
                                && heading_title(lines[cursor], 4).is_some()
                            {
                                break;
                            }
                            if inner_run == 2
                                && heading_title(lines[cursor], 2).is_some_and(
                                    |t| operation_kind(&t).is_some(),
                                )
                            {
                                break;
                            }
                            if (1..=3).contains(&inner_run)
                                && heading_title(lines[cursor], inner_run)
                                    .is_some()
                            {
                                return Err(stray_error(
                                    lines[cursor],
                                    cursor + 1,
                                ));
                            }
                        }
                        cursor += 1;
                    }
                    let body = &lines[body_start..cursor];
                    let raw = std::iter::once(lines[header_index])
                        .chain(body.iter().copied())
                        .collect::<Vec<_>>()
                        .join("\n")
                        .trim_end()
                        .to_string();
                    let requirement = Requirement {
                        name: title,
                        text: unit_text(body),
                        scenarios: parse_nested(
                            body,
                            &mask[body_start..cursor],
                            body_start,
                        ),
                        raw,
                        line: header_index + 1,
                    };
                    if current_op == Some("added") {
                        delta.added.push(requirement);
                    } else {
                        delta.modified.push(requirement);
                    }
                } else {
                    cursor += 1;
                }
            },
            Some("removed") => {
                if let Some(title) = heading_title(line, 4) {
                    if title.is_empty() {
                        return Err(format!(
                            "removed section on line {line_number} has \
                             an empty title"
                        ));
                    }
                    delta.removed.push(title);
                } else if let Some(title) = bullet_section_title(line) {
                    delta.removed.push(title);
                } else if (1..=3).contains(&run)
                    && heading_title(line, run).is_some()
                {
                    return Err(stray_error(line, line_number));
                }
                cursor += 1;
            },
            Some("renamed") => {
                if let Some(name) = labeled_section_name(line, "FROM:") {
                    if name.is_empty() {
                        return Err(format!(
                            "RENAMED FROM on line {line_number} has an empty section title"
                        ));
                    }
                    if pending_from.is_some() {
                        return Err(format!(
                            "unpaired RENAMED FROM before line {line_number}: each FROM must be answered by its TO line"
                        ));
                    }
                    pending_from = Some(name);
                } else if let Some(name) = labeled_section_name(line, "TO:") {
                    if name.is_empty() {
                        return Err(format!(
                            "RENAMED TO on line {line_number} has an empty section title"
                        ));
                    }
                    match pending_from.take() {
                        Some(from) => {
                            delta.renamed.push(Rename { from, to: name });
                        },
                        None => {
                            return Err(format!(
                                "orphan RENAMED TO on line {line_number}: no preceding FROM"
                            ));
                        },
                    }
                } else if (1..=4).contains(&run)
                    && heading_title(line, run).is_some()
                {
                    return Err(stray_error(line, line_number));
                }
                cursor += 1;
            },
            _ => unreachable!("operation kinds are exhaustive"),
        }
    }
    if pending_from.is_some() {
        return Err(
            "incomplete RENAMED pair at end of document: FROM has no matching TO"
                .to_string(),
        );
    }
    Ok(delta)
}

fn bullet_section_title(line: &str) -> Option<String> {
    let rest = line.trim_start().strip_prefix('-')?.trim_start();
    let rest = rest.strip_prefix('`').unwrap_or(rest);
    let candidate = rest.trim_end().trim_end_matches('`').trim_end();
    let title = heading_title(candidate, 4)?;
    Some(title.trim().to_string())
}

fn labeled_section_name(line: &str, label: &str) -> Option<String> {
    let rest = line.trim_start();
    let rest = rest.strip_prefix('-').map_or(rest, str::trim_start);
    let rest = rest.strip_prefix(label)?.trim_start();
    let rest = rest.strip_prefix('`').unwrap_or(rest);
    let candidate = rest.trim_end().trim_end_matches('`').trim_end();
    let title = heading_title(candidate, 4)?;
    Some(title.trim().to_string())
}

/// Checks section delta coherence: parse-level refusals plus the
/// shared plan coherence and reserved-title rules.
pub fn check_section_coherence(content: &str) -> Result<(), String> {
    let delta = parse_section_delta(content)?;
    for requirement in delta.added.iter().chain(&delta.modified) {
        if is_reserved_section_title(&requirement.name) {
            return Err(format!(
                "section title {:?} names a delta operation header; \
                 choose a different title",
                requirement.name
            ));
        }
    }
    for rename in &delta.renamed {
        if is_reserved_section_title(&rename.to) {
            return Err(format!(
                "RENAMED TO section title {:?} names a delta operation \
                 header; choose a different title",
                rename.to
            ));
        }
    }
    let plan = delta.plan();
    crate::format::check_plan_coherence(&plan, &|name| {
        fold_requirement_name(name)
    })
}

/// The unsupported-target-shape message for a native target body
/// under either native grammar, when the body carries a
/// structural delta-operation container as content.
pub fn unsupported_shape_message(
    format_name: &str,
    body: &str,
) -> Option<String> {
    match format_name {
        "markdown" => {
            crate::grammar::structural_delta_container(body).map(|container| {
                format!(
                    "native target carries structural delta-operation \
                     container `## {container}` instead of \
                     `## Requirements`"
                )
            })
        },
        "markdown-sections" => {
            structural_section_container(body).map(|container| {
                format!(
                    "native target carries structural delta-operation \
                     container `## {container}` as a content section"
                )
            })
        },
        _ => None,
    }
}

/// Merged-output diagnostics for an openspec-design target:
/// section target validation mapped to merge diagnostics owned
/// by the planning layer (target path filled).
pub fn merged_output_diagnostics(
    body: &str,
    artifact_id: &str,
    target_path: &str,
    required: &[String],
) -> Vec<MergeDiagnostic> {
    crate::validation::validate_section_target_document(
        body,
        artifact_id,
        target_path,
        required,
    )
    .into_iter()
    .map(|diagnostic| MergeDiagnostic {
        code: diagnostic.detail.clone(),
        message: diagnostic.message.clone(),
        target: Some(target_path.to_string()),
        requirement: None,
        scenario: None,
    })
    .collect()
}
