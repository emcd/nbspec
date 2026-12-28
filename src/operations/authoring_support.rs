//! Exact-single-entry-effect verification for the authoring
//! verbs: canonical plan comparison plus REMOVED rationale
//! byte comparison (native removal plans keep names only).

use crate::format::DeltaPlan;
use crate::grammar::{Rename, Requirement};

use super::OperationError;
use super::authoring::{AuthoringVerb, refuse, refuse_doc};
use super::authoring_text::{
    GrammarKind, LocatedEntry, encode_body, header_line, removed_spans,
    rename_lines, validate_rationale,
};
use crate::grammar::fold_requirement_name;
use crate::section_grammar::is_reserved_section_title;
use crate::structures::PartMode;

type CanonEntry = (String, Option<String>, String, Vec<(String, String)>);

fn canon_entry(req: &Requirement) -> CanonEntry {
    (
        req.name.clone(),
        req.text.clone(),
        req.raw.clone(),
        req.scenarios
            .iter()
            .map(|s| (s.name.clone(), s.body.clone()))
            .collect(),
    )
}

#[allow(clippy::type_complexity)]
fn canon_plan(
    plan: &DeltaPlan,
) -> (
    Vec<CanonEntry>,
    Vec<CanonEntry>,
    Vec<String>,
    Vec<(String, String)>,
) {
    (
        plan.added.iter().map(canon_entry).collect(),
        plan.modified.iter().map(canon_entry).collect(),
        plan.removed.clone(),
        plan.renamed
            .iter()
            .map(|r| (r.from.clone(), r.to.clone()))
            .collect(),
    )
}

/// Proves the parsed difference between the before and after
/// plans is exactly the intended single entry, and (for
/// REMOVED entries, whose plans keep names only) that
/// non-addressed rationale bytes are unchanged.
#[allow(clippy::too_many_arguments)]
pub(crate) fn verify_exact_effect(
    verb: AuthoringVerb,
    kind: GrammarKind,
    before: &DeltaPlan,
    after: &DeltaPlan,
    before_lines: &[String],
    after_lines: &[String],
    unit: &str,
    to: Option<&str>,
    body: Option<&str>,
    edited: Option<&LocatedEntry>,
    _document: &str,
) -> Result<(), String> {
    let (b_added, b_modified, b_removed, b_renamed) = canon_plan(before);
    let (a_added, a_modified, a_removed, a_renamed) = canon_plan(after);
    let fail = |reason: String| reason;
    fn appends_one<T: PartialEq>(before_list: &[T], after_list: &[T]) -> bool {
        after_list.len() == before_list.len() + 1
            && after_list[..before_list.len()] == before_list[..]
    }
    match verb {
        AuthoringVerb::Add => {
            if !(appends_one(&b_added, &a_added)
                && a_modified == b_modified
                && a_removed == b_removed
                && a_renamed == b_renamed)
            {
                return Err(fail(
                    "result would change more than the one intended ADDED entry".to_string(),
                ));
            }
        },
        AuthoringVerb::Modify => {
            if !(appends_one(&b_modified, &a_modified)
                && a_added == b_added
                && a_removed == b_removed
                && a_renamed == b_renamed)
            {
                return Err(fail(
                    "result would change more than the one intended MODIFIED entry".to_string(),
                ));
            }
        },
        AuthoringVerb::Remove => {
            if !(appends_one(&b_removed, &a_removed)
                && a_removed.last().is_some_and(|name| name == unit)
                && a_added == b_added
                && a_modified == b_modified
                && a_renamed == b_renamed)
            {
                return Err(fail(
                    "result would change more than the one intended REMOVED entry".to_string(),
                ));
            }
        },
        AuthoringVerb::Rename => {
            let pair = (
                unit.to_string(),
                to.ok_or_else(|| fail("rename requires --to".to_string()))?
                    .to_string(),
            );
            if !(appends_one(&b_renamed, &a_renamed)
                && a_renamed.last() == Some(&pair)
                && a_added == b_added
                && a_modified == b_modified
                && a_removed == b_removed)
            {
                return Err(fail(
                    "result would change more than the one intended RENAMED entry".to_string(),
                ));
            }
        },
        AuthoringVerb::Edit => {
            let entry = edited
                .ok_or_else(|| fail("edit located no entry".to_string()))?;
            let replaces_one = |before_list: &[CanonEntry],
                                after_list: &[CanonEntry],
                                index: usize|
             -> bool {
                before_list.len() == after_list.len()
                    && before_list.iter().enumerate().all(|(i, old)| {
                        i == index || Some(old) == after_list.get(i)
                    })
                    && after_list.get(index).is_some_and(|new| new.0 == unit)
            };
            match entry.op {
                "added" => {
                    let index = b_added
                        .iter()
                        .position(|e| e.0 == unit)
                        .ok_or_else(|| fail("located entry is missing from the parsed plan".to_string()))?;
                    if !(replaces_one(&b_added, &a_added, index)
                        && a_modified == b_modified
                        && a_removed == b_removed
                        && a_renamed == b_renamed)
                    {
                        return Err(fail(
                            "edit would change more than the addressed ADDED entry".to_string(),
                        ));
                    }
                },
                "modified" => {
                    let index = b_modified
                        .iter()
                        .position(|e| e.0 == unit)
                        .ok_or_else(|| fail("located entry is missing from the parsed plan".to_string()))?;
                    if !(replaces_one(&b_modified, &a_modified, index)
                        && a_added == b_added
                        && a_removed == b_removed
                        && a_renamed == b_renamed)
                    {
                        return Err(fail(
                            "edit would change more than the addressed MODIFIED entry".to_string(),
                        ));
                    }
                },
                "removed" => {
                    if !(a_added == b_added
                        && a_modified == b_modified
                        && a_removed == b_removed
                        && a_renamed == b_renamed)
                    {
                        return Err(fail(
                            "edit would change more than the addressed REMOVED entry".to_string(),
                        ));
                    }
                },
                "renamed" => {
                    let index = b_renamed
                        .iter()
                        .position(|(from, old_to)| {
                            from == &entry.name
                                && Some(old_to) == entry.to.as_ref()
                        })
                        .ok_or_else(|| fail("located entry is missing from the parsed plan".to_string()))?;
                    let dest = to.ok_or_else(|| {
                        fail("renamed edit requires --to".to_string())
                    })?;
                    let pair_ok = a_renamed.len() == b_renamed.len()
                        && a_renamed[index]
                            == (entry.name.clone(), dest.to_string())
                        && a_renamed.iter().enumerate().all(|(i, new)| {
                            i == index || Some(new) == b_renamed.get(i)
                        });
                    if !(pair_ok
                        && a_added == b_added
                        && a_modified == b_modified
                        && a_removed == b_removed)
                    {
                        return Err(fail(
                            "edit would change more than the addressed RENAMED entry".to_string(),
                        ));
                    }
                },
                _ => unreachable!("entry ops are exhaustive"),
            }
        },
    }
    // REMOVED rationale bytes: plans keep names only, so compare
    // spans directly. Non-addressed entries must be identical;
    // an edited REMOVED entry must carry exactly the supplied
    // rationale under its header.
    let before_spans = removed_spans(before_lines, kind);
    let after_spans = removed_spans(after_lines, kind);
    let addressed_removed = matches!(
        (verb, edited),
        (AuthoringVerb::Edit, Some(entry)) if entry.op == "removed"
    );
    for (name, span) in &before_spans {
        if addressed_removed && name == unit {
            continue;
        }
        let after_span = after_spans
            .iter()
            .find(|(after_name, _)| after_name == name)
            .map(|(_, lines)| lines);
        if after_span != Some(span) {
            return Err(fail(format!(
                "result would alter the existing REMOVED entry for {name:?}"
            )));
        }
    }
    if addressed_removed {
        let mut expected = vec![header_line(kind, unit)];
        if let Some(rationale) = body {
            expected.extend(
                validate_rationale(rationale, kind)
                    .expect("rationale validated during splice"),
            );
        }
        let actual = after_spans
            .iter()
            .find(|(name, _)| name == unit)
            .map(|(_, lines)| lines.clone());
        if actual != Some(expected) {
            return Err(fail(
                "edited REMOVED entry does not carry exactly the supplied rationale".to_string(),
            ));
        }
    }
    if verb == AuthoringVerb::Remove && body.is_none() {
        let expected = vec![header_line(kind, unit)];
        let actual = after_spans
            .iter()
            .find(|(name, _)| name == unit)
            .map(|(_, lines)| lines.clone());
        if actual != Some(expected) {
            return Err(fail(
                "REMOVED entry does not carry exactly its header".to_string(),
            ));
        }
    }
    if verb == AuthoringVerb::Remove
        && let Some(rationale) = body
    {
        let mut expected = vec![header_line(kind, unit)];
        expected.extend(
            validate_rationale(rationale, kind)
                .expect("rationale validated during splice"),
        );
        let actual = after_spans
            .iter()
            .find(|(name, _)| name == unit)
            .map(|(_, lines)| lines.clone());
        if actual != Some(expected) {
            return Err(fail(
                "REMOVED entry does not carry exactly the supplied rationale"
                    .to_string(),
            ));
        }
    }
    // Operation declarations themselves are part of the exact
    // effect: the only permitted change is appending the verb's
    // own operation header when its section was absent.
    let before_headers = op_headers(before_lines, kind);
    let after_headers = op_headers(after_lines, kind);
    let verb_op = match verb {
        AuthoringVerb::Add => Some("added"),
        AuthoringVerb::Modify => Some("modified"),
        AuthoringVerb::Remove => Some("removed"),
        AuthoringVerb::Rename => Some("renamed"),
        AuthoringVerb::Edit => None,
    };
    let mut expected_headers = before_headers.clone();
    if let Some(op) = verb_op {
        let title = kind.op_title(op).to_lowercase();
        if !expected_headers.contains(&title) {
            expected_headers.push(title);
        }
    }
    if after_headers != expected_headers {
        return Err(fail(
            "result would change operation declarations beyond the intended entry".to_string(),
        ));
    }
    Ok(())
}

/// Unmasked level-2 heading titles (lowercased) in order.
fn op_headers(lines: &[String], _kind: GrammarKind) -> Vec<String> {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mask = crate::grammar::mask_fenced_lines(&refs);
    lines
        .iter()
        .enumerate()
        .filter(|(index, _)| !mask[*index])
        .filter_map(|(_, line)| crate::section_grammar::heading_title(line, 2))
        .map(|title| title.to_lowercase())
        .collect()
}

/// Strict target addressability for every entry of the
/// resulting plan, in merge order (renames, removals,
/// modifications, additions) over exact names. Unlike merge
/// planning this refuses stale preserved operations (for
/// example a REMOVED entry whose target unit vanished) instead
/// of permitting idempotent skips.
pub(crate) fn check_result_addresses(
    plan: &DeltaPlan,
    targets: &[crate::format::TargetUnit],
) -> Result<(), String> {
    let mut evolving: Vec<String> =
        targets.iter().map(|unit| unit.name.clone()).collect();
    // Renames resolve to a fixpoint (as merge planning does):
    // a pending rename applies when its source is present and
    // its destination is free, so chains apply in any
    // declaration order and destination-vacating moves unblock
    // their dependents. Entries still pending at no progress
    // are stale or destination-occupied and refuse.
    let mut pending: Vec<&Rename> = plan.renamed.iter().collect();
    while !pending.is_empty() {
        let mut progressed = false;
        let mut remaining: Vec<&Rename> = Vec::new();
        for rename in pending {
            let source_at =
                evolving.iter().position(|name| name == &rename.from);
            let dest_free = !evolving.iter().any(|name| name == &rename.to);
            match (source_at, dest_free) {
                (Some(pos), true) => {
                    evolving[pos] = rename.to.clone();
                    progressed = true;
                },
                _ => remaining.push(rename),
            }
        }
        if !progressed {
            let rename = remaining.first().expect("pending non-empty");
            return Err(format!(
                "RENAMED entry {:?} -> {:?} does not address the target (source absent or destination occupied)",
                rename.from, rename.to
            ));
        }
        pending = remaining;
    }
    for name in &plan.removed {
        match evolving.iter().position(|current| current == name) {
            Some(pos) => {
                evolving.remove(pos);
            },
            None => {
                return Err(format!(
                    "REMOVED entry {name:?} does not address the target (stale or absent)"
                ));
            },
        }
    }
    for requirement in &plan.modified {
        if !evolving.iter().any(|name| name == &requirement.name) {
            return Err(format!(
                "MODIFIED entry {:?} does not address the target (absent)",
                requirement.name
            ));
        }
    }
    for requirement in &plan.added {
        if evolving.iter().any(|name| name == &requirement.name) {
            return Err(format!(
                "ADDED entry {:?} collides with the target",
                requirement.name
            ));
        }
        evolving.push(requirement.name.clone());
    }
    Ok(())
}

/// Resolves a creation address through the structure's
/// differential part templates: returns artifact id, part,
/// contract, the would-be source note path, and stem.
pub(crate) fn resolve_creation<'a>(
    structure: &'a crate::structures::Structure,
    proposal_id: &str,
    document: &str,
) -> Result<
    (
        String,
        &'a crate::structures::ProposalPartDecl,
        &'a crate::structures::ContractDecl,
        Option<String>,
        String,
    ),
    OperationError,
> {
    type CreationMatch<'a> = (
        &'a crate::structures::ArtifactDecl,
        &'a crate::structures::ProposalPartDecl,
        &'a crate::structures::ContractDecl,
        String,
        String,
    );
    let mut matches: Vec<CreationMatch<'a>> = Vec::new();
    for part in &structure.proposal_parts {
        let Some(location) = part.storage.location.as_deref() else {
            continue;
        };
        if !location.contains("{artifact-id}") {
            let resolved = crate::structure_binding::resolve_notebook_segment(
                location,
                proposal_id,
            )
            .unwrap_or_else(|_| location.to_string());
            if part.mode == PartMode::Differential
                && resolved == document
                && let Some((artifact, part, contract)) =
                    creation_pair(structure, part)
            {
                let stem = resolved
                    .rsplit('/')
                    .next()
                    .unwrap_or(&resolved)
                    .trim_end_matches(".md")
                    .to_string();
                let source_note =
                    format!("proposals/{proposal_id}/{resolved}");
                matches.push((artifact, part, contract, source_note, stem));
            }
            continue;
        }
        let directory_raw =
            crate::structure_binding::template_directory(location);
        let directory = crate::structure_binding::resolve_notebook_segment(
            directory_raw,
            proposal_id,
        )
        .map_err(|error| {
            refuse_doc(
                document,
                format!("part template directory is not resolvable: {error}"),
            )
        })?;
        let suffix_raw = crate::structure_binding::template_suffix(location);
        let suffix = crate::structure_binding::resolve_notebook_segment(
            suffix_raw,
            proposal_id,
        )
        .map_err(|error| {
            refuse_doc(
                document,
                format!("part template suffix is not resolvable: {error}"),
            )
        })?;
        let Some(rest) = document.strip_prefix(&format!("{directory}/"))
        else {
            continue;
        };
        if rest.is_empty()
            || rest
                .split('/')
                .any(|seg| seg.is_empty() || seg == "." || seg == "..")
        {
            continue;
        }
        let Some(stem_path) = rest.strip_suffix(suffix.as_str()) else {
            continue;
        };
        if stem_path.is_empty() {
            continue;
        }
        // The address shape matches this part. Integral parts
        // refuse here; differential parts must invert through
        // the renderer's own naming rules below.
        if part.mode != PartMode::Differential {
            return Err(refuse_doc(
                document,
                "part is integral, not differential; authoring verbs \
                 operate on differential documents only",
            ));
        }
        let file_name = stem_path.rsplit('/').next().unwrap_or(stem_path);
        let timestamp_like = file_name.len() == 14
            && file_name.chars().all(|c| c.is_ascii_digit());
        // Forward materialization check, mirroring the renderer:
        // instance source notes are `{stem}.md` files anywhere
        // under the part directory; dot segments and `.todo.md`
        // files never render; the rendered stem is the kebab
        // normalization of the source stem (timestamp stems
        // render from the H1 slug instead). The requested
        // address must be exactly what creation would render.
        let invisible = rest.split('/').any(|seg| seg.starts_with('.'))
            || file_name.ends_with(".todo");
        if invisible
            || crate::rendering::kebab_stem(file_name) != file_name
            || timestamp_like
        {
            let rendered_stem = crate::rendering::kebab_stem(file_name);
            let rendered = format!("{directory}/{rendered_stem}{suffix}");
            let mut message = format!(
                "address does not invert to a renderable source note; \
                 the source would render as {rendered:?}"
            );
            message.push_str(" (or not render at all)");
            return Err(refuse_doc(document, message));
        }
        if let Some((artifact, part, contract)) =
            creation_pair(structure, part)
        {
            let source_rel = format!("{directory}/{stem_path}.md");
            let source_note = format!("proposals/{proposal_id}/{source_rel}");
            matches.push((
                artifact,
                part,
                contract,
                source_note,
                file_name.to_string(),
            ));
        }
    }
    match matches.len() {
        1 => {
            let (artifact, part, contract, source_note, stem) =
                matches.into_iter().next().ok_or_else(|| {
                    refuse_doc(document, "creation address vanished")
                })?;
            Ok((
                artifact.class_id.clone(),
                part,
                contract,
                Some(source_note),
                stem,
            ))
        },
        0 => Err(refuse_doc(
            document,
            "unknown document; no rendered document or \
             differential part template matches this tree path",
        )),
        _ => Err(refuse_doc(
            document,
            "document address is ambiguous across structure parts",
        )),
    }
}

fn creation_pair<'a>(
    structure: &'a crate::structures::Structure,
    part: &'a crate::structures::ProposalPartDecl,
) -> Option<(
    &'a crate::structures::ArtifactDecl,
    &'a crate::structures::ProposalPartDecl,
    &'a crate::structures::ContractDecl,
)> {
    let artifact = structure.artifacts.iter().find(|a| {
        a.source.as_deref().unwrap_or(&a.class_id) == part.class_id
    })?;
    let contract =
        crate::structure_layout::contract_for(structure, &artifact.contract)?;
    Some((artifact, part, contract))
}

/// Maps a transaction failure to its typed refusal:
/// dirty-baseline, revision, fingerprint, and collision
/// failures are known pre-commit refusals (nothing was
/// written); only genuinely indeterminate outcomes say so.
pub fn map_commit_error(source: nb_api::NbError) -> OperationError {
    use nb_api::NbError;
    match source {
        NbError::DirtyBaseline { guidance } => refuse(format!(
            "notebook worktree is dirty ({guidance}); nothing was \
             written - commit or discard the notebook changes and retry"
        )),
        NbError::FingerprintMismatch { guidance, .. } => refuse(format!(
            "note changed since it was read ({guidance}); nothing \
             was written - re-run the verb"
        )),
        NbError::PlanValidation { kind, message, .. }
            if kind == "revision_mismatch" =>
        {
            refuse(format!(
                "notebook revision changed since capture \
                 ({message}); nothing was written - re-run the verb"
            ))
        },
        NbError::PathCollision { path, .. } => refuse(format!(
            "creation collides with an existing note at {path}; \
             nothing was written"
        )),
        NbError::IndeterminateCommit { guidance, .. }
        | NbError::RecoveryRequired { guidance, .. } => refuse(format!(
            "commit outcome is indeterminate ({guidance}); \
             re-check the note before retrying - no rollback is promised"
        )),
        other => refuse(format!(
            "commit failed ({other}); re-check the note before retrying"
        )),
    }
}

/// Resolves the single existing entry an `edit` addresses:
/// exact-name candidates must be exactly one.
pub(crate) fn resolve_edit_entry(
    entries: &[LocatedEntry],
    unit: &str,
    document: &str,
) -> Result<LocatedEntry, OperationError> {
    // A rename entry is a candidate by either side: addressing
    // its TO name reaches the same entry a FROM address would.
    let exact: Vec<&LocatedEntry> = entries
        .iter()
        .filter(|entry| {
            entry.name == unit || entry.to.as_deref() == Some(unit)
        })
        .collect();
    if exact.len() > 1 {
        let candidates = exact
            .iter()
            .map(|e| format!("{} {:?}", e.op, e.name))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(refuse_doc(
            document,
            format!(
                "unit {unit:?} is ambiguous across entries \
                 ({candidates}); edit by hand to disambiguate"
            ),
        ));
    }
    if let Some(entry) = exact.into_iter().next() {
        if entry.op == "renamed" && entry.name != unit {
            return Err(refuse_doc(
                document,
                format!(
                    "unit {unit:?} is the destination of a RENAMED \
                     entry; address it by its FROM name {:?}",
                    entry.name
                ),
            ));
        }
        return Ok(entry.clone());
    }
    let folded_matches: Vec<&LocatedEntry> = entries
        .iter()
        .filter(|entry| {
            fold_requirement_name(&entry.name) == fold_requirement_name(unit)
                || entry.to.as_deref().is_some_and(|to| {
                    fold_requirement_name(to) == fold_requirement_name(unit)
                })
        })
        .collect();
    if let Some(entry) = folded_matches.first() {
        return Err(refuse_doc(
            document,
            format!(
                "no entry named {unit:?}; a {} entry named {:?} \
                 differs only by case or spacing",
                entry.op, entry.name
            ),
        ));
    }
    Err(refuse_doc(
        document,
        format!("no delta entry named {unit:?} to edit"),
    ))
}

pub(crate) fn dest_reserved_elsewhere(
    entries: &[LocatedEntry],
    edited_start: usize,
    dest: &str,
) -> bool {
    let folded = fold_requirement_name(dest);
    entries.iter().any(|entry| {
        !(entry.op == "renamed" && entry.start == edited_start)
            && (fold_requirement_name(&entry.name) == folded
                || entry
                    .to
                    .as_deref()
                    .is_some_and(|to| fold_requirement_name(to) == folded))
    })
}

/// Computes the replacement lines for an `edit` by entry kind,
/// enforcing the pinned body/to matrix.
pub(crate) fn edit_replacement(
    kind: GrammarKind,
    entry: &LocatedEntry,
    body: Option<&str>,
    to: Option<&str>,
    unit: &str,
    document: &str,
) -> Result<Vec<String>, OperationError> {
    let refuse_edit = |reason: String| refuse_doc(document, reason);
    match entry.op {
        "added" | "modified" => {
            if to.is_some() {
                return Err(refuse_edit(
                    "edit of an added/modified entry refuses --to".to_string(),
                ));
            }
            let body = body.ok_or_else(|| {
                refuse_edit(
                    "edit of an added/modified entry requires a body"
                        .to_string(),
                )
            })?;
            encode_body(kind, body, unit).map_err(refuse_edit)
        },
        "removed" => {
            if to.is_some() {
                return Err(refuse_edit(
                    "edit of a removed entry refuses --to".to_string(),
                ));
            }
            let mut lines = vec![header_line(kind, unit)];
            if let Some(rationale) = body {
                lines.extend(
                    validate_rationale(rationale, kind)
                        .map_err(refuse_edit)?,
                );
            }
            Ok(lines)
        },
        "renamed" => {
            if body.is_some() {
                return Err(refuse_edit(
                    "edit of a renamed entry refuses a body; pass --to"
                        .to_string(),
                ));
            }
            let dest = to.ok_or_else(|| {
                refuse_edit(
                    "edit of a renamed entry requires --to".to_string(),
                )
            })?;
            if fold_requirement_name(dest)
                == fold_requirement_name(&entry.name)
            {
                return Err(refuse_edit(
                    "--to must differ from the rename source".to_string(),
                ));
            }
            if kind == GrammarKind::Section && is_reserved_section_title(dest)
            {
                return Err(refuse_edit(format!(
                    "destination {dest:?} names a delta operation header"
                )));
            }
            Ok(rename_lines(kind, &entry.name, dest))
        },
        _ => Err(refuse_edit("unknown entry operation".to_string())),
    }
}
