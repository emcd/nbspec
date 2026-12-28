//! Text-level delta encoding and splicing for the authoring
//! verbs: line splitting with terminator preservation, entry
//! location, target-form body encoding, and insertion.

use crate::grammar::{
    mask_fenced_lines, parse_delta_specification, requirement_header_name,
};
use crate::section_grammar::{
    heading_title, is_reserved_section_title, shift_heading,
    split_target_sections,
};

/// Which native grammar a document binds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrammarKind {
    Requirement,
    Section,
}

impl GrammarKind {
    pub(crate) fn family(self) -> &'static str {
        match self {
            Self::Requirement => "Requirements",
            Self::Section => "Sections",
        }
    }
    pub(crate) fn op_title(self, label: &str) -> String {
        format!("{} {}", label.to_uppercase(), self.family())
    }
}

/// Reports whether fence lines in `lines` balance under the
/// grammar masking rules (an unclosed fence would swallow or
/// reinterpret following structure).
pub fn fences_balanced(lines: &[&str]) -> bool {
    fn fence_run(line: &str) -> Option<(char, usize, &str)> {
        let leading = line.bytes().take_while(|byte| *byte == b' ').count();
        if leading > 3 {
            return None;
        }
        let indented = &line[leading..];
        let mut chars = indented.chars();
        let ch = chars.next()?;
        if ch != '`' && ch != '~' {
            return None;
        }
        let len = 1 + chars.take_while(|c| *c == ch).count();
        if len < 3 {
            return None;
        }
        Some((ch, len, &indented[len..]))
    }
    let mut open: Option<(char, usize)> = None;
    for line in lines {
        if let Some((ch, len, rest)) = fence_run(line) {
            match open {
                None => open = Some((ch, len)),
                Some((open_ch, open_len))
                    if ch == open_ch
                        && len >= open_len
                        && rest.trim().is_empty() =>
                {
                    open = None;
                },
                _ => {},
            }
        }
    }
    open.is_none()
}

pub(crate) fn split_lines(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for chunk in body.split_inclusive('\n') {
        if let Some(stripped) = chunk.strip_suffix("\r\n") {
            out.push((stripped.to_string(), "\r\n".to_string()));
        } else if let Some(stripped) = chunk.strip_suffix('\n') {
            out.push((stripped.to_string(), "\n".to_string()));
        } else {
            out.push((chunk.to_string(), String::new()));
        }
    }
    out
}

pub(crate) fn lines_of(pairs: &[(String, String)]) -> Vec<String> {
    pairs.iter().map(|(line, _)| line.clone()).collect()
}

pub(crate) fn join_pairs(pairs: &[(String, String)]) -> String {
    let mut out = String::new();
    for (line, term) in pairs {
        out.push_str(line);
        out.push_str(term);
    }
    out
}

fn detected_eol(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .find_map(|(_, term)| {
            if term.is_empty() {
                None
            } else {
                Some(term.clone())
            }
        })
        .unwrap_or_else(|| "\n".to_string())
}

/// Splices replacement lines over `lines[start..end]`, preserving
/// the terminators of untouched lines byte-for-byte. Inserted
/// lines take the document's detected line ending; a splice at
/// end-of-file preserves a missing final newline, and appending
/// after an unterminated terminal line completes it.
pub(crate) fn splice_pairs(
    pairs: &[(String, String)],
    start: usize,
    end: usize,
    replacement: &[String],
) -> Vec<(String, String)> {
    let eol = detected_eol(pairs);
    let mut out: Vec<(String, String)> = pairs[..start].to_vec();
    if start == pairs.len()
        && !replacement.is_empty()
        && out.last().is_some_and(|(_, term)| term.is_empty())
    {
        out.last_mut().expect("checked").1 = eol.clone();
    }
    let at_eof = end >= pairs.len();
    let preserve_unterminated =
        at_eof && pairs.last().is_some_and(|(_, term)| term.is_empty());
    for (index, line) in replacement.iter().enumerate() {
        let last = index + 1 == replacement.len();
        let term = if last && preserve_unterminated {
            String::new()
        } else {
            eol.clone()
        };
        out.push((line.clone(), term));
    }
    out.extend_from_slice(&pairs[end.min(pairs.len())..]);
    out
}

fn last_nonblank(lines: &[String], from: usize, to: usize) -> Option<usize> {
    (from..to.min(lines.len()))
        .rev()
        .find(|&index| !lines[index].trim().is_empty())
}

/// Finds the `[body_start, section_end)` line span of one
/// operation section (`## <OP> <Family>`), when present.
fn operation_section(
    lines: &[String],
    kind: GrammarKind,
    op_label: &str,
) -> Option<(usize, usize)> {
    let mask = mask_fenced_lines(
        lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice(),
    );
    let wanted = kind.op_title(op_label).to_lowercase();
    let mut start: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        if mask[index] {
            continue;
        }
        let Some(title) = heading_title(line, 2) else {
            continue;
        };
        if let Some(body_start) = start {
            return Some((body_start, index));
        }
        if title.to_lowercase() == wanted {
            start = Some(index + 1);
        }
    }
    start.map(|body_start| (body_start, lines.len()))
}

fn is_any_h2(line: &str) -> bool {
    heading_title(line, 2).is_some()
}

/// One existing delta entry located in note lines.
#[derive(Clone, Debug)]
pub(crate) struct LocatedEntry {
    pub(crate) op: &'static str,
    pub(crate) name: String,
    pub(crate) to: Option<String>,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

fn unit_header_name(line: &str, kind: GrammarKind) -> Option<String> {
    match kind {
        GrammarKind::Requirement => requirement_header_name(line),
        GrammarKind::Section => heading_title(line, 4),
    }
}

fn bullet_unit_name(line: &str, kind: GrammarKind) -> Option<String> {
    let rest = line.trim_start().strip_prefix('-')?.trim_start();
    let rest = rest.strip_prefix('`').unwrap_or(rest);
    unit_header_name(rest.trim_end().trim_end_matches('`').trim_end(), kind)
}

/// Locates every delta entry span in note lines. Rename spans
/// cover FROM through TO lines inclusive.
pub(crate) fn locate_entries(
    lines: &[String],
    kind: GrammarKind,
) -> Vec<LocatedEntry> {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mask = mask_fenced_lines(&refs);
    let mut entries = Vec::new();
    let mut current_op: Option<&'static str> = None;
    let mut index = 0;
    while index < lines.len() {
        if mask[index] {
            index += 1;
            continue;
        }
        if let Some(title) = heading_title(&lines[index], 2) {
            let lower = title.to_lowercase();
            current_op = ["added", "modified", "removed", "renamed"]
                .into_iter()
                .find(|op| lower == kind.op_title(op).to_lowercase());
            index += 1;
            continue;
        }
        let Some(op) = current_op else {
            index += 1;
            continue;
        };
        if op == "renamed" {
            if let Some(from) = labeled_name(&lines[index], kind, "FROM:") {
                let start = index;
                let mut end = index + 1;
                let mut to = None;
                while end < lines.len() {
                    if !mask[end] {
                        if let Some(found) =
                            labeled_name(&lines[end], kind, "TO:")
                        {
                            to = Some(found);
                            end += 1;
                            break;
                        }
                        if is_any_h2(&lines[end]) {
                            break;
                        }
                    }
                    end += 1;
                }
                entries.push(LocatedEntry {
                    op,
                    name: from,
                    to,
                    start,
                    end,
                });
                index = end;
                continue;
            }
            index += 1;
            continue;
        }
        // Bullet spellings name removals only (the parser's
        // rule); under ADDED/MODIFIED they are ordinary prose
        // inside the enclosing entry's span.
        let name = unit_header_name(&lines[index], kind).or_else(|| {
            if op == "removed" {
                bullet_unit_name(&lines[index], kind)
            } else {
                None
            }
        });
        if let Some(name) = name {
            let start = index;
            let mut end = index + 1;
            while end < lines.len() {
                if !mask[end]
                    && (is_any_h2(&lines[end])
                        || unit_header_name(&lines[end], kind).is_some()
                        || (op == "removed"
                            && bullet_unit_name(&lines[end], kind).is_some()))
                {
                    break;
                }
                end += 1;
            }
            let trimmed_end = last_nonblank(lines, start, end)
                .map(|last| last + 1)
                .unwrap_or(end);
            entries.push(LocatedEntry {
                op,
                name,
                to: None,
                start,
                end: trimmed_end,
            });
            index = end;
            continue;
        }
        index += 1;
    }
    entries
}

fn labeled_name(line: &str, kind: GrammarKind, label: &str) -> Option<String> {
    let rest = line.trim_start();
    let rest = rest.strip_prefix('-').map_or(rest, str::trim_start);
    let rest = rest.strip_prefix(label)?.trim_start();
    let rest = rest.strip_prefix('`').unwrap_or(rest);
    let rest = rest.trim_end().trim_end_matches('`').trim_end();
    match kind {
        GrammarKind::Requirement => requirement_header_name(rest),
        GrammarKind::Section => heading_title(rest, 4),
    }
}

/// Extracts REMOVED entry spans (header through rationale,
/// trailing blanks trimmed) keyed by unit name, for byte-level
/// neighbor comparison the name-only plans cannot express.
pub(crate) fn removed_spans(
    lines: &[String],
    kind: GrammarKind,
) -> Vec<(String, Vec<String>)> {
    locate_entries(lines, kind)
        .into_iter()
        .filter(|entry| entry.op == "removed")
        .map(|entry| {
            (entry.name.clone(), lines[entry.start..entry.end].to_vec())
        })
        .collect()
}

/// Encodes one target-form requirement body or refuses it:
/// exactly one complete requirement naming `unit`, with
/// normative text and at least one non-empty scenario.
/// The body's content lines: trailing blank lines dropped,
/// every other line verbatim (including trailing spaces).
fn content_lines(body: &str) -> Vec<String> {
    let mut lines: Vec<String> = body.lines().map(str::to_string).collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    lines
}

pub fn encode_requirement_body(
    body: &str,
    unit: &str,
) -> Result<Vec<String>, String> {
    let lines: Vec<&str> = body.lines().collect();
    if !fences_balanced(&lines) {
        return Err("body has an unclosed code fence".to_string());
    }
    let first = lines
        .iter()
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| "body must not be blank".to_string())?;
    match requirement_header_name(first) {
        Some(name) if name == unit => {},
        Some(name) => {
            return Err(format!(
                "body header names {name:?}, not the addressed unit {unit:?}"
            ));
        },
        None => {
            return Err(format!(
                "body must start with the target-form header for {unit:?}"
            ));
        },
    }
    // Full consumption: nothing non-blank may follow the unit
    // block (a following `##` section such as Purpose, or an
    // empty operation header, would splice in unrequested
    // structure the entry count alone cannot see).
    let mask = mask_fenced_lines(&lines);
    let first_index = lines
        .iter()
        .position(|line| {
            requirement_header_name(line) == Some(unit.to_string())
        })
        .expect("first non-blank line checked above");
    let mut block_end = lines.len();
    for index in (first_index + 1)..lines.len() {
        if !mask[index] && is_any_h2(lines[index]) {
            block_end = index;
            break;
        }
    }
    if lines[block_end..]
        .iter()
        .any(|line| !line.trim().is_empty())
    {
        return Err(concat!(
            "body contains content after the unit block; ",
            "supply exactly one complete unit"
        )
        .to_string());
    }
    let content = content_lines(body);
    let wrapped = format!("## ADDED Requirements\n\n{}\n", content.join("\n"));
    let parsed = parse_delta_specification(&wrapped);
    if parsed.added.len() != 1 {
        return Err(format!(
            "body must contain exactly one complete requirement (found {})",
            parsed.added.len()
        ));
    }
    let req = &parsed.added[0];
    if req.text.is_none() {
        return Err(format!("requirement {unit:?} has no normative text"));
    }
    if req.scenarios.is_empty()
        || req.scenarios.iter().any(|s| s.body.trim().is_empty())
    {
        return Err(format!(
            "requirement {unit:?} needs at least one scenario with content"
        ));
    }
    Ok(content)
}

/// Encodes one target-form section body into delta form:
/// re-headed to `####`, every heading shifted two deeper,
/// fenced lines untouched. Exactly one `##` unit naming
/// `unit` is required.
pub fn encode_section_body(
    body: &str,
    unit: &str,
) -> Result<Vec<String>, String> {
    if is_reserved_section_title(unit) {
        return Err(format!(
            "section title {unit:?} names a delta operation header"
        ));
    }
    let lines: Vec<&str> = body.lines().collect();
    if !fences_balanced(&lines) {
        return Err("body has an unclosed code fence".to_string());
    }
    let mask = mask_fenced_lines(&lines);
    let (preamble_end, sections) = split_target_sections(&lines, &mask);
    if lines[..preamble_end]
        .iter()
        .any(|line| !line.trim().is_empty())
    {
        return Err(format!(
            "body must contain exactly the {unit:?} section (preamble prose found)"
        ));
    }
    if sections.len() != 1 {
        return Err(format!(
            "body must contain exactly one complete section (found {})",
            sections.len()
        ));
    }
    let section = &sections[0];
    if section.title != unit {
        return Err(format!(
            "body header names {:?}, not the addressed unit {unit:?}",
            section.title
        ));
    }
    let mut encoded: Vec<String> = Vec::new();
    for (index, line) in lines[section.start..section.end].iter().enumerate() {
        let global = section.start + index;
        if index == 0 {
            encoded.push(format!("#### {unit}"));
        } else if mask[global] {
            encoded.push((*line).to_string());
        } else if heading_title(line, 2).is_some()
            || heading_title(line, 3).is_some()
            || heading_title(line, 4).is_some()
            || heading_title(line, 5).is_some()
            || heading_title(line, 6).is_some()
        {
            encoded.push(shift_heading(line, 2));
        } else {
            encoded.push((*line).to_string());
        }
    }
    while encoded.last().is_some_and(|line| line.trim().is_empty()) {
        encoded.pop();
    }
    Ok(encoded)
}

/// Validates optional REMOVED rationale prose: balanced fences
/// and no line that would parse as a further delta entry.
pub fn validate_rationale(
    body: &str,
    kind: GrammarKind,
) -> Result<Vec<String>, String> {
    let lines: Vec<&str> = body.lines().collect();
    if !fences_balanced(&lines) {
        return Err("rationale has an unclosed code fence".to_string());
    }
    let mask = mask_fenced_lines(&lines);
    for (index, line) in lines.iter().enumerate() {
        if mask[index] {
            continue;
        }
        let hits_entry = match kind {
            GrammarKind::Requirement => {
                requirement_header_name(line).is_some()
                    || bullet_unit_name(line, kind).is_some()
            },
            GrammarKind::Section => {
                (1..=4).any(|run| heading_title(line, run).is_some())
            },
        };
        if hits_entry {
            return Err("rationale contains a unit header line; it would \
                 create a further delta entry"
                .to_string());
        }
    }
    Ok(content_lines(body))
}

pub(crate) fn rename_lines(
    kind: GrammarKind,
    from: &str,
    to: &str,
) -> Vec<String> {
    match kind {
        GrammarKind::Requirement => vec![
            format!("FROM: ### Requirement: {from}"),
            format!("TO: ### Requirement: {to}"),
        ],
        GrammarKind::Section => {
            vec![format!("FROM: #### {from}"), format!("TO: #### {to}")]
        },
    }
}

pub(crate) fn header_line(kind: GrammarKind, unit: &str) -> String {
    match kind {
        GrammarKind::Requirement => format!("### Requirement: {unit}"),
        GrammarKind::Section => format!("#### {unit}"),
    }
}

pub(crate) fn encode_body(
    kind: GrammarKind,
    body: &str,
    unit: &str,
) -> Result<Vec<String>, String> {
    match kind {
        GrammarKind::Requirement => encode_requirement_body(body, unit),
        GrammarKind::Section => encode_section_body(body, unit),
    }
}

/// Inserts encoded unit lines at the end of their operation
/// section, or appends the section when absent.
pub(crate) fn insert_entry(
    pairs: &[(String, String)],
    kind: GrammarKind,
    op_label: &str,
    encoded: &[String],
) -> Vec<(String, String)> {
    let lines = lines_of(pairs);
    match operation_section(&lines, kind, op_label) {
        Some((body_start, section_end)) => {
            let insert_at = last_nonblank(&lines, body_start, section_end)
                .map(|last| last + 1)
                .unwrap_or(body_start);
            let mut replacement: Vec<String> = Vec::new();
            if insert_at > 0 && !lines[insert_at - 1].trim().is_empty() {
                replacement.push(String::new());
            }
            replacement.extend_from_slice(encoded);
            splice_pairs(pairs, insert_at, insert_at, &replacement)
        },
        None => {
            let mut replacement: Vec<String> = Vec::new();
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                replacement.push(String::new());
            }
            replacement.push(format!("## {}", kind.op_title(op_label)));
            replacement.push(String::new());
            replacement.extend_from_slice(encoded);
            splice_pairs(pairs, lines.len(), lines.len(), &replacement)
        },
    }
}
