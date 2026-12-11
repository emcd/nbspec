//! Surgical merge planning under declared modes.
//!
//! Whole-section parts materialize whole with no delta validation;
//! differential parts carrying differential sections apply surgically from
//! a single parsed plan, and plans with no effective operations warn
//! and skip instead of falling back to whole-write.

use std::collections::HashMap;

use crate::delta_apply::{
    AppliedDoc, ApplyFailure, MergeDiagnostic, plan_delta_merge_with,
};
use crate::extension::{
    ExtensionFailure, ExtensionRegistry, ParserExtension, ValidatorExtension,
};
use crate::format::{DeltaPlan, MarkdownFormat, StorageFormat};
use crate::merge_refusals::{Refusal, RefusalReason};
use crate::merge_targets::TargetRead;
use crate::provenance;
use crate::rendering::RenderedDocument;

/// Planned durable body for one rendered document: whole-write for
/// notes without delta sections (status quo), surgical application
/// for every note carrying `ADDED` / `MODIFIED` / `REMOVED` /
/// `RENAMED` sections — including `ADDED`-only notes, whose blocks
/// append, no-op when identical, or refuse when differing.
pub(crate) struct PlannedDoc {
    /// Durable body to compare, stamp, and write.
    pub(crate) new_body: String,
    /// Non-blocking diagnostics for merge reporting.
    pub(crate) warnings: Vec<String>,
    /// Typed preflight diagnostics with codes and identity.
    pub(crate) diagnostics: Vec<MergeDiagnostic>,
    /// True when no effective operation remains: warn, write nothing.
    pub(crate) skipped: bool,
}

/// Plans one document's durable body under an explicit declared mode.
/// Whole-section notes materialize whole with no delta validation (a
/// whole part carrying delta-shaped prose is carried as content, not
/// parsed for operations). Delta-section notes always parse through
/// the bound driver: an empty plan warns and skips (absent target)
/// or compares unchanged (present target), never whole-writes.
/// Planning failures map to the never-force-overridable refusal
/// kinds.
pub(crate) fn plan_document_body_with_mode(
    document: &RenderedDocument,
    target_path: &str,
    target: &TargetRead,
    overwrite_collisions: bool,
    format: &dyn StorageFormat,
    mode: crate::structures::PartMode,
) -> Result<PlannedDoc, RefusalReason> {
    if mode == crate::structures::PartMode::Integral {
        return Ok(PlannedDoc {
            new_body: document.content.clone(),
            warnings: Vec::new(),
            diagnostics: Vec::new(),
            skipped: false,
        });
    }
    // Shared native declaration gate: a native differential carrying
    // no operation declaration refuses here exactly as in merge
    // preflight, so previews and direct planning agree. Third-party
    // drivers keep their own declaration semantics; only the native
    // Markdown probe applies, keyed on the bound format.
    if format.format_name() == "markdown"
        && let Some(message) =
            MarkdownFormat::differential_declaration_diagnostic(
                &document.content,
            )
    {
        return Err(RefusalReason::IncoherentDelta(message));
    }
    let target_body = match target {
        // Surgical application works on the split body part, never
        // the provenance header: the rebuilt body is re-stamped on
        // write, so planning over the header would double-stamp and
        // misalign every span. Unmanaged content splits to itself.
        TargetRead::Body(content) => {
            Some(provenance::split_document(content).1)
        },
        TargetRead::Absent | TargetRead::NonFile => None,
    };
    let fallback = target_path
        .rsplit('/')
        .next()
        .and_then(|file| file.strip_suffix(".md"))
        .unwrap_or(target_path);
    match plan_delta_merge_with(
        format,
        &document.content,
        target_body,
        fallback,
        overwrite_collisions,
    ) {
        Ok(applied) => Ok(finish_planned(target_path, applied)),
        Err(failure) => Err(map_apply_failure(failure)),
    }
}

/// Attaches the plan target to preflight diagnostics carried on an
/// applied document.
pub(crate) fn finish_planned(
    target_path: &str,
    applied: AppliedDoc,
) -> PlannedDoc {
    let mut diagnostics = applied.diagnostics;
    for diagnostic in &mut diagnostics {
        if diagnostic.target.is_none() {
            diagnostic.target = Some(target_path.to_string());
        }
    }
    PlannedDoc {
        new_body: applied.body,
        warnings: applied.warnings,
        diagnostics,
        skipped: applied.skipped,
    }
}

/// Maps a delta-planning failure to its never-force-overridable
/// refusal kind. Extension failures surface only from the selected
/// parser (native parsing is infallible), so the plan path always
/// attributes to a parser.
pub(crate) fn map_apply_failure(failure: ApplyFailure) -> RefusalReason {
    match failure {
        ApplyFailure::Incoherent(message) => {
            RefusalReason::IncoherentDelta(message)
        },
        ApplyFailure::Dangling(message) => {
            RefusalReason::DanglingDelta(message)
        },
        ApplyFailure::Extension(named) => RefusalReason::ParserFailed {
            extension: named.extension,
            failure: named.failure,
        },
    }
}

pub(crate) fn delta_addresses(delta: &DeltaPlan) -> Vec<String> {
    let mut addresses: Vec<String> = Vec::new();
    for requirement in delta.added.iter().chain(delta.modified.iter()) {
        addresses.push(requirement.name.clone());
    }
    addresses.extend(delta.removed.iter().cloned());
    for rename in &delta.renamed {
        addresses.push(rename.from.clone());
        addresses.push(rename.to.clone());
    }
    addresses
}

/// One document's preflight-resolved binding: everything the
/// planning loop needs, fixed before the first extension launch.
/// No subprocess runs before every document's binding resolves.
pub(crate) struct BoundPlan<'a> {
    pub(crate) document: &'a RenderedDocument,
    pub(crate) target_path: Option<String>,
    pub(crate) mode: crate::structures::PartMode,
    pub(crate) contract: &'a crate::structures::ContractDecl,
    pub(crate) parser_delta: Option<ParserExtension>,
    pub(crate) parser_target: Option<ParserExtension>,
    pub(crate) validator: Option<ValidatorExtension>,
}

/// Binds one side's selected parser to its effective invocation:
/// the registered base command plus the side's resolved arguments.
/// A missing registration is a configuration error; a missing
/// project grant is a trust refusal; a statically unlaunchable
/// invocation refuses before any launch. Returns `None` when the
/// side selects no driver (native handling).
#[allow(clippy::too_many_arguments)]
pub(crate) fn bind_parser(
    extensions: &ExtensionRegistry,
    trust: &crate::structure_binding::TrustSnapshot,
    driver: Option<String>,
    args: &HashMap<String, String>,
    target_label: &str,
    refusals: &mut Vec<Refusal>,
) -> Option<Option<ParserExtension>> {
    let name = match driver {
        Some(name) => name,
        None => return Some(None),
    };
    let Some(registered) = extensions.parsers.get(&name) else {
        refusals.push(Refusal {
            target: target_label.to_string(),
            reason: RefusalReason::ParserFailed {
                extension: name,
                failure: ExtensionFailure::Start("not registered".to_string()),
            },
        });
        return None;
    };
    // Any selected parser needs the project grant, exactly like a
    // bound validator: structural-only routes need no extension or
    // grant, and an ungranted selection refuses before any launch.
    if !trust.granted {
        refusals.push(Refusal {
            target: target_label.to_string(),
            reason: RefusalReason::UntrustedExtensions(vec![format!(
                "parser {name}"
            )]),
        });
        return None;
    }
    let mut effective = registered.clone();
    effective.command =
        crate::extension::resolve_invocation(&registered.command, args);
    if check_invocation(
        "parser",
        &name,
        &effective.command,
        target_label,
        refusals,
    ) {
        return None;
    }
    Some(Some(effective))
}

/// Refuses a statically invalid effective invocation at preflight:
/// an empty base command — or a program slot that is empty or looks
/// like a flag — can never spawn, so it is a configuration refusal.
/// Failures only the OS can report at spawn stay execution failures.
pub(crate) fn check_invocation(
    kind: &str,
    name: &str,
    effective: &[String],
    target_path: &str,
    refusals: &mut Vec<Refusal>,
) -> bool {
    let unlaunchable = effective.is_empty()
        || effective[0].is_empty()
        || effective[0].starts_with("--");
    if unlaunchable {
        refusals.push(Refusal {
            target: target_path.to_string(),
            reason: RefusalReason::UnresolvableBinding(format!(
                "{kind} {name} resolves to an unlaunchable invocation \
                 {effective:?}; check the registry command"
            )),
        });
    }
    unlaunchable
}

/// Runs the bound validator (if any) against planned output and
/// applies the contract's severity with one-way strict promotion:
/// advisory findings report as diagnostics (promoted under
/// `--strict`), while a refusal-severity contract refuses without
/// any flag and is never demoted. Execution failures refuse
/// fail-closed. Returns the findings to report, or the refusal when
/// the run refuses.
pub(crate) fn check_with_contract(
    validator: Option<&ValidatorExtension>,
    contract: &crate::structures::ContractDecl,
    body: &str,
    strict: bool,
) -> Result<Vec<MergeDiagnostic>, RefusalReason> {
    let Some(validator) = validator else {
        return Ok(Vec::new());
    };
    match validator.check(body) {
        Ok(findings) => {
            let mut diagnostics = Vec::new();
            for finding in findings {
                diagnostics.push(MergeDiagnostic {
                    code: finding.code,
                    message: finding.message,
                    target: None,
                    requirement: finding.requirement,
                    scenario: finding.scenario,
                });
            }
            if diagnostics.is_empty() {
                return Ok(diagnostics);
            }
            if !contract.severity.eq("advisory") {
                return Err(RefusalReason::ContractFindings {
                    contract: contract.id.clone(),
                    diagnostics,
                });
            }
            if strict {
                return Err(RefusalReason::StrictDiagnostics(diagnostics));
            }
            Ok(diagnostics)
        },
        Err(failure) => Err(RefusalReason::ValidatorFailed {
            extension: validator.name.clone(),
            failure,
        }),
    }
}
