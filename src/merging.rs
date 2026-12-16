//! Durable artifact merge with provenance and drift protection.
//!
//! Merge is the only nbspec operation that writes to the repository
//! working tree, and it never creates git commits. It runs in two
//! phases: planning inspects every merge target and collects every
//! refusal — incoherent deltas, dangling names, mismatched pairings,
//! unresolvable bindings, dangling addresses, hand-edited targets,
//! unmanaged files, foreign-owned documents that drifted — and only a
//! violation-free plan executes, so a refused merge writes nothing.
//! Documents declare integral or differential mode through
//! their structure binding (see `structures`); differential notes
//! apply surgically against their targets (see `delta_apply`), while
//! integral notes materialize whole and empty deltas warn and
//! write nothing, never falling back to whole-write. `--force`
//! overrides target-state refusals (drift, unmanaged, foreign
//! ownership) but never delta incoherence, dangling names,
//! mismatched pairings, unresolvable bindings, dangling addresses,
//! or non-file occupants. `--force` adopts an unmanaged surgical
//! base only when it holds addressable requirement blocks, and
//! resolves `ADDED` collisions against drifted text delta-wins;
//! hash-valid collisions refuse regardless.

use std::path::{Path, PathBuf};

use thiserror::Error;

pub use crate::delta_apply::MergeDiagnostic;
use crate::delta_apply::plan_delta_merge_with_plan;
use crate::extension::ExtensionFormat;
pub use crate::extension::ExtensionRegistry;
use crate::format::{DeltaPlan, MarkdownFormat, StorageFormat};
use crate::provenance;
use crate::rendering::RenderedDocument;

use crate::merge_targets::{
    ConfinedTarget, TargetRead, classify_target_body, detect_stale_targets,
    inspect_confined_target, ownership_state, read_target_body,
};

/// Re-exported for the display surface and downstream callers:
/// target status classification lives in [`merge_targets`].
pub use crate::merge_targets::{TargetStatus, target_status};

/// Errors from merging.
#[derive(Debug, Error)]
pub enum MergeError {
    #[error("IO failure at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error(
        "merge refused; no files were written:\n{}",
        format_refusals(refusals)
    )]
    Refused { refusals: Vec<Refusal> },
}

impl MergeError {
    pub(crate) fn io(path: &Path, source: std::io::Error) -> Self {
        MergeError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

pub use crate::merge_refusals::{Refusal, RefusalReason};

fn format_refusals(refusals: &[Refusal]) -> String {
    refusals
        .iter()
        .map(|refusal| format!("- {}: {}", refusal.target, refusal.reason))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One ownership transfer of a target from another change: recorded
/// as a clean succession when the previous materialization was
/// intact (body matched its own provenance header), or as a forced
/// drift override when `--force` overwrote a drifted foreign target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Succession {
    /// Repository-relative target path, forward-slash logical path.
    pub target: String,
    /// Change that owned the target before this merge.
    pub previous_owner: String,
}

/// Outcome of a successful merge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeReport {
    /// Repository-relative paths written, forward-slash logical paths.
    pub written: Vec<String>,
    /// Repository-relative paths already byte-identical and left
    /// untouched, forward-slash logical paths.
    pub unchanged: Vec<String>,
    /// Set when `--force` overrode an unsatisfied review gate; carries
    /// the gate-state description so merge output reports the
    /// override loudly.
    pub review_gate_overridden: Option<String>,
    /// Work-gate refusal cause overridden by `--force`, when the
    /// work note could not establish completion (unchecked items,
    /// malformed or ambiguous capture) but force proceeded anyway.
    pub tasks_gate_overridden: Option<String>,
    /// Clean successions performed by this merge. Never silent:
    /// merge output announces each, naming both changes.
    pub successions: Vec<Succession>,
    /// Drifted foreign targets overwritten under `--force`. Never
    /// silent either: merge output states that a drifted target was
    /// overridden, naming its previous owner.
    pub drift_overrides: Vec<Succession>,
    /// Stale targets left behind when `--force` overrode an H1-slug
    /// rename on a timestamp-named note. The old file remains in the
    /// repository and must be removed manually. Never silent: merge
    /// output announces each stale path.
    pub stale_target_overrides: Vec<String>,
    /// Non-blocking merge warnings (already-removed names, ignored
    /// delta Purpose, skipped vacuous documents). Never silent: merge
    /// output prints each, and the structured report carries them.
    /// Compatibility projection of [`MergeReport::diagnostics`]
    /// messages; new consumers should prefer `diagnostics`.
    pub warnings: Vec<String>,
    /// Typed preflight diagnostics with stable codes and identity.
    /// The structured report carries these alongside `warnings`.
    pub diagnostics: Vec<MergeDiagnostic>,
}

pub(crate) use crate::merge_plan::{
    BoundPlan, PlannedDoc, bind_parser, check_invocation, check_with_contract,
    delta_addresses, finish_planned, map_apply_failure,
    plan_document_body_with_mode,
};

/// Transfers a change's durable documents to their merge targets,
/// stamped with provenance. Plans first — collecting every refusal
/// across every target — and writes only when the whole plan is
/// clean, so a refused merge modifies nothing. When `strict` is set,
/// every advisory preflight diagnostic promotes to a planning-time
/// refusal before any write; `--force` never bypasses that gate.
///
/// Only the validator bound to each document's artifact contract runs
/// against its planned merged output, with the contract's severity:
/// advisory findings report as diagnostics (promoted under `strict`),
/// while a refusal-severity contract refuses without any flag and is
/// never demoted. Structural-only contracts run no extension and
/// need no trust grant.
///
/// # Errors
///
/// Returns [`MergeError::Refused`] listing every violating target,
/// and [`MergeError::Io`] on read or write failures.
/// `extensions` carries the third-party registry: contract-bound
/// validators check planned outputs, registered parsers back
/// non-native storage formats. The parameter count follows the
/// established planning signature (documents, root, change, notebook,
/// gate, force, strict); a struct would churn every planning call
/// site for no behavior gain.
#[allow(clippy::too_many_arguments)]
pub fn merge_documents(
    documents: &[RenderedDocument],
    project_root: &Path,
    proposal_id: &str,
    notebook: &str,
    review_gate_state: Option<&str>,
    force: bool,
    strict: bool,
    extensions: &ExtensionRegistry,
) -> Result<MergeReport, MergeError> {
    // Legacy planning entry point: the embedded default structure
    // with an ungranted trust snapshot. Production merge planning
    // calls `merge_documents_with_structure` with the resolved
    // structure and a preflight trust snapshot; this wrapper keeps
    // the established call shape for default-path unit coverage.
    let trust = crate::structure_binding::TrustSnapshot {
        granted: false,
        project_root: project_root
            .canonicalize()
            .unwrap_or_else(|_| project_root.to_path_buf()),
    };
    let structure = crate::structures::default_structure();
    merge_documents_with_structure(
        documents,
        project_root,
        proposal_id,
        notebook,
        review_gate_state,
        None,
        force,
        strict,
        extensions,
        &structure,
        &trust,
    )
}

/// Names every delta operation's block address in one parsed plan:
/// added and modified units, removed names, and both rename sides.
/// Transfers a change's durable documents under an explicit structure
/// and trust snapshot: the production merge path. Resolves in two
/// phases. Phase one (preflight) binds every document — pairing,
/// resolved target equality, storage parser, contract validator, and
/// the canonical user-global grant — with zero extension launches;
/// any preflight refusal returns before the first launch, so a later
/// denied binding means zero launches even when an earlier document
/// selects an authorized extension. Phase two plans and executes
/// against those bindings: declared modes govern (never sniffed),
/// addresses validate on the same parsed plan that applies, and only
/// the bound validator checks each planned output.
///
/// # Errors
///
/// Returns [`MergeError::Refused`] listing every violating target,
/// and [`MergeError::Io`] on read or write failures.
#[allow(clippy::too_many_arguments)]
pub fn merge_documents_with_structure(
    documents: &[RenderedDocument],
    project_root: &Path,
    proposal_id: &str,
    notebook: &str,
    review_gate_state: Option<&str>,
    work_gate_state: Option<&str>,
    force: bool,
    strict: bool,
    extensions: &ExtensionRegistry,
    structure: &crate::structures::Structure,
    trust: &crate::structure_binding::TrustSnapshot,
) -> Result<MergeReport, MergeError> {
    let mut refusals = Vec::new();
    let mut writes: Vec<(String, String)> = Vec::new();
    let mut report = MergeReport::default();
    if let Some(state) = review_gate_state {
        if force {
            report.review_gate_overridden = Some(state.to_string());
        } else {
            refusals.push(Refusal {
                target: proposal_id.to_string(),
                reason: RefusalReason::ReviewGate(state.to_string()),
            });
        }
    }
    if let Some(state) = work_gate_state {
        if force {
            report.tasks_gate_overridden = Some(state.to_string());
        } else {
            refusals.push(Refusal {
                target: proposal_id.to_string(),
                reason: RefusalReason::WorkGate(state.to_string()),
            });
        }
    }
    let stale = detect_stale_targets(documents, project_root, proposal_id)?;
    if force {
        for r in &stale {
            report.stale_target_overrides.push(r.target.clone());
        }
    } else {
        refusals.extend(stale);
    }
    // Phase one — preflight: every binding resolves before the first
    // launch. Binding, target-equality, parser, validator, and trust
    // failures all refuse here with no writes and no launches. Parser
    // selection comes only from structure bindings; native Markdown
    // is the default when no binding names a driver.
    let mut bound: Vec<BoundPlan<'_>> = Vec::new();
    for document in documents {
        let target_path = document.target_path.clone();
        // Refusals name the durable target when one exists, else the
        // rendered tree path.
        let target_label: &str =
            target_path.as_deref().unwrap_or(&document.tree_path);
        let (artifact, part, contract) =
            match crate::structure_binding::resolve_doc_binding(
                structure,
                &document.artifact_id,
            ) {
                Ok(binding) => binding,
                Err(crate::structures::StructureError::MismatchedPairing(
                    message,
                )) => {
                    refusals.push(Refusal {
                        target: target_label.to_string(),
                        reason: RefusalReason::MismatchedPairing(message),
                    });
                    continue;
                },
                Err(error) => {
                    refusals.push(Refusal {
                        target: target_label.to_string(),
                        reason: RefusalReason::UnresolvableBinding(
                            error.to_string(),
                        ),
                    });
                    continue;
                },
            };
        // Single binding site: the resolved storage location must
        // equal the rendered target, or the plan would write through
        // two inconsistent sources. Archive-only documents have no
        // durable target to check.
        if let Some(target) = target_path.as_deref() {
            match crate::structure_binding::resolve_artifact_target(
                structure,
                &document.artifact_id,
                proposal_id,
                &document.tree_path,
            ) {
                Ok(expected) if expected == target => {},
                Ok(expected) => {
                    refusals.push(Refusal {
                        target: target_label.to_string(),
                        reason: RefusalReason::UnresolvableBinding(format!(
                            "binding resolves to {expected:?} but the \
                             rendered target is {target:?}"
                        )),
                    });
                    continue;
                },
                Err(error) => {
                    refusals.push(Refusal {
                        target: target_label.to_string(),
                        reason: RefusalReason::UnresolvableBinding(
                            error.to_string(),
                        ),
                    });
                    continue;
                },
            }
        }
        // Storage selection with independent effective arguments per
        // side: the delta parses with the part side's configuration and
        // the target reads with the artifact side's. Named profiles
        // bundle a driver with its arguments; explicit values beat
        // profile values within a side. Both sides naming different
        // drivers refuses fail-closed: units cannot reconcile across
        // drivers.
        let (artifact_driver, artifact_args) = match artifact {
            Some(artifact) => {
                match crate::structure_binding::resolve_artifact_storage(
                    structure, artifact,
                ) {
                    Ok(selection) => selection,
                    Err(error) => {
                        refusals.push(Refusal {
                            target: target_label.to_string(),
                            reason: RefusalReason::UnresolvableBinding(
                                error.to_string(),
                            ),
                        });
                        continue;
                    },
                }
            },
            None => (None, std::collections::HashMap::new()),
        };
        let (part_driver, part_args) =
            match crate::structure_binding::resolve_part_storage(
                structure, part,
            ) {
                Ok(selection) => selection,
                Err(error) => {
                    refusals.push(Refusal {
                        target: target_label.to_string(),
                        reason: RefusalReason::UnresolvableBinding(
                            error.to_string(),
                        ),
                    });
                    continue;
                },
            };
        if let (Some(first), Some(second)) = (&artifact_driver, &part_driver)
            && first != second
        {
            refusals.push(Refusal {
                target: target_label.to_string(),
                reason: RefusalReason::UnresolvableBinding(format!(
                    "artifact and part select different storage drivers                      ({first} vs {second}); dual-format planning is not                      supported"
                )),
            });
            continue;
        }
        let Some(parser_delta) = bind_parser(
            extensions,
            trust,
            part_driver,
            &part_args,
            target_label,
            &mut refusals,
        ) else {
            continue;
        };
        let Some(parser_target) = bind_parser(
            extensions,
            trust,
            artifact_driver,
            &artifact_args,
            target_label,
            &mut refusals,
        ) else {
            continue;
        };
        // Contract validator: only the bound validator may run, and
        // only under the canonical user-global grant. A missing
        // registration is a configuration error; a missing grant is a
        // trust refusal. Structural-only contracts need neither. The
        // effective invocation carries the contract's validator
        // arguments as documented invocation arguments.
        let validator = match contract.validator.as_deref() {
            None => None,
            Some(name) => match extensions
                .validators
                .iter()
                .find(|validator| validator.name == name)
            {
                Some(registered) => {
                    if !trust.granted {
                        refusals.push(Refusal {
                            target: target_label.to_string(),
                            reason: RefusalReason::UntrustedExtensions(vec![
                                format!("validator {name}"),
                            ]),
                        });
                        continue;
                    }
                    let mut effective = registered.clone();
                    effective.command = crate::extension::resolve_invocation(
                        &registered.command,
                        &contract.arguments.extra,
                    );
                    if check_invocation(
                        "validator",
                        name,
                        &effective.command,
                        target_label,
                        &mut refusals,
                    ) {
                        continue;
                    }
                    Some(effective)
                },
                None => {
                    refusals.push(Refusal {
                        target: target_label.to_string(),
                        reason: RefusalReason::UnresolvableBinding(format!(
                            "contract {} names validator {name}, \
                                 which is not registered",
                            contract.id
                        )),
                    });
                    continue;
                },
            },
        };
        // Coherence is launch-free for every driver (third-party
        // formats delegate text checks to Markdown): authoring errors
        // refuse here, before any extension in the whole run launches.
        // Parsing may launch a selected parser, so it stays in phase
        // two; binding, trust, registration, invocation-shape, and
        // coherence failures all land before the first launch.
        if part.mode == crate::structures::PartMode::Differential {
            let native = MarkdownFormat;
            let extension = parser_delta.as_ref().map(ExtensionFormat::new);
            let format: &dyn StorageFormat = match &extension {
                Some(bound) => bound,
                None => &native,
            };
            if let Err(failure) =
                crate::delta_apply::check_delta_coherence_with(
                    format,
                    &document.content,
                )
            {
                refusals.push(Refusal {
                    target: target_label.to_string(),
                    reason: RefusalReason::IncoherentDelta(failure.message()),
                });
                continue;
            }
            // Native differentials declare operations with Markdown
            // section headers (format semantics, not a mode probe):
            // a note carrying no operation declaration is an
            // authoring error and refuses. Third-party drivers
            // define their own declaration semantics through
            // parse_delta, so this launch-free Markdown probe
            // applies to native documents only. Genuinely declared
            // differentials with no effective operations stay on
            // the warn-and-skip path in phase two.
            if parser_delta.is_none()
                && let Some(message) =
                    MarkdownFormat::differential_declaration_diagnostic(
                        &document.content,
                    )
            {
                refusals.push(Refusal {
                    target: target_label.to_string(),
                    reason: RefusalReason::IncoherentDelta(message),
                });
                continue;
            }
        }
        bound.push(BoundPlan {
            document,
            target_path: target_path.clone(),
            mode: part.mode,
            contract,
            parser_delta,
            parser_target,
            validator,
        });
    }
    if !refusals.is_empty() {
        return Err(MergeError::Refused { refusals });
    }
    // Phase two — plan and execute against the preflight bindings.
    // Each side parses with its own effective invocation; the delta
    // side drives planning while the artifact side reads the target.
    for bound in &bound {
        let document = bound.document;
        // The planning parsers are the preflight-resolved effective
        // invocations (registered commands plus resolved arguments) or
        // native Markdown; nothing here re-resolves or launches.
        let native = MarkdownFormat;
        let extension_delta =
            bound.parser_delta.as_ref().map(ExtensionFormat::new);
        let format: &dyn StorageFormat = match &extension_delta {
            Some(bound) => bound,
            None => &native,
        };
        let extension_target =
            bound.parser_target.as_ref().map(ExtensionFormat::new);
        let target_format: &dyn StorageFormat = match &extension_target {
            Some(bound) => bound,
            None => &native,
        };
        let Some(target_path) = bound.target_path.as_deref() else {
            // Archive-only documents never write, but a bound
            // validator still checks their content before the archive
            // publishes: structural-only routes need nothing, bound
            // validators run under the preflight-snapped grant.
            if bound.validator.is_some() {
                match check_with_contract(
                    bound.validator.as_ref(),
                    bound.contract,
                    &document.content,
                    strict,
                ) {
                    Ok(diagnostics) => {
                        report.diagnostics.extend(diagnostics);
                    },
                    Err(reason) => {
                        refusals.push(Refusal {
                            target: document.tree_path.clone(),
                            reason,
                        });
                    },
                }
            }
            continue;
        };
        let target = read_target_body(project_root, target_path)?;
        if matches!(target, TargetRead::NonFile) {
            refusals.push(Refusal {
                target: target_path.to_string(),
                reason: RefusalReason::NonFileTarget,
            });
            continue;
        }
        // Declared mode alone governs: differential documents always
        // parse through the bound driver — coherence, parsing, and
        // address validation run with no content sniffing. A declared
        // whole part carrying delta-shaped prose is carried as content,
        // never parsed for operations.
        let surgical = bound.mode == crate::structures::PartMode::Differential;
        let mut parsed: Option<DeltaPlan> = None;
        if surgical {
            // Coherence already refused in phase one (launch-free for
            // every driver); this phase parses once and applies from
            // that same plan. A parse failure refuses here.
            let plan = match format.parse_delta(&document.content) {
                Ok(plan) => plan,
                Err(named) => {
                    refusals.push(Refusal {
                        target: target_path.to_string(),
                        reason: RefusalReason::ParserFailed {
                            extension: named.extension,
                            failure: named.failure,
                        },
                    });
                    continue;
                },
            };
            // Native backstop: preflight already refused undeclared
            // native differentials, but a second gate here keeps
            // direct planning paths consistent. Third-party
            // emptiness stays on the warn-and-skip path below.
            if bound.parser_delta.is_none()
                && let Some(message) =
                    MarkdownFormat::differential_declaration_diagnostic(
                        &document.content,
                    )
            {
                refusals.push(Refusal {
                    target: target_path.to_string(),
                    reason: RefusalReason::IncoherentDelta(message),
                });
                continue;
            }
            // Contract addresses before state: a delta naming a
            // section the applicable contract does not declare refuses
            // with a dangling-address diagnostic before drift or
            // succession. Addresses validate on this same parsed plan.
            let mut address_failed = false;
            for address in delta_addresses(&plan) {
                if let Err(error) =
                    crate::structure_binding::check_address_against_contract(
                        bound.contract,
                        &address,
                    )
                {
                    refusals.push(Refusal {
                        target: target_path.to_string(),
                        reason: RefusalReason::DanglingAddress(
                            error.to_string(),
                        ),
                    });
                    address_failed = true;
                    break;
                }
            }
            if address_failed {
                continue;
            }
            parsed = Some(plan);
        }
        // State before application: fix target state before hearing
        // about dangling names. Only the clean-proceed placeholder
        // (UpdatePending) falls through to application planning.
        let state = match &target {
            TargetRead::Absent => TargetStatus::NotMerged,
            TargetRead::Body(body) => ownership_state(body, proposal_id),
            TargetRead::NonFile => TargetStatus::NonFile,
        };
        if state == TargetStatus::NonFile {
            refusals.push(Refusal {
                target: target_path.to_string(),
                reason: RefusalReason::NonFileTarget,
            });
            continue;
        }
        // Surgical application onto an unmanaged base needs a
        // valid addressable block map — not merely a Requirements
        // heading: adopt populated targets under `--force`, refuse
        // block-less ones even then (there is nothing to apply
        // onto, and whole-writing a sparse delta note would corrupt).
        if surgical && matches!(state, TargetStatus::Unmanaged) {
            let populated = match &target {
                TargetRead::Body(body) => {
                    match target_format.parse_target_units(body) {
                        Ok(units) => !units.is_empty(),
                        Err(named) => {
                            refusals.push(Refusal {
                                target: target_path.to_string(),
                                reason: RefusalReason::ParserFailed {
                                    extension: named.extension,
                                    failure: named.failure,
                                },
                            });
                            continue;
                        },
                    }
                },
                _ => false,
            };
            if !force || !populated {
                refusals.push(Refusal {
                    target: target_path.to_string(),
                    reason: if force {
                        RefusalReason::DanglingDelta(
                            "unmanaged target has no addressable requirement blocks to apply onto"
                                .to_string(),
                        )
                    } else {
                        RefusalReason::Unmanaged
                    },
                });
                continue;
            }
        }
        let refusal = match &state {
            TargetStatus::Drifted => Some(RefusalReason::Drifted),
            TargetStatus::Unmanaged => Some(RefusalReason::Unmanaged),
            TargetStatus::ForeignDrifted(other) => {
                Some(RefusalReason::ForeignDrifted(other.clone()))
            },
            TargetStatus::NotMerged
            | TargetStatus::Current
            | TargetStatus::UpdatePending
            | TargetStatus::OwnedByOtherChange(_)
            | TargetStatus::NonFile
            | TargetStatus::Unmergeable(_) => None,
        };
        if let Some(reason) = refusal {
            if !force {
                refusals.push(Refusal {
                    target: target_path.to_string(),
                    reason,
                });
                continue;
            }
            if let RefusalReason::ForeignDrifted(previous_owner) = &reason {
                report.drift_overrides.push(Succession {
                    target: target_path.to_string(),
                    previous_owner: previous_owner.clone(),
                });
            }
        }
        if surgical {
            let plan = parsed.as_ref().expect("surgical plans parse once");
            if plan.added.is_empty()
                && plan.modified.is_empty()
                && plan.removed.is_empty()
                && plan.renamed.is_empty()
            {
                // An empty plan warns and skips without writing: an
                // unrecognized delta shape never falls through to a
                // raw whole-file write. Target-state refusals above
                // still apply first — a drifted target refuses even
                // when the delta is empty.
                let message =
                    "empty plan: no effective operations; writing nothing"
                        .to_string();
                report.warnings.push(message.clone());
                report.diagnostics.push(MergeDiagnostic {
                    code: "VacuousSkip".to_string(),
                    message,
                    target: Some(target_path.to_string()),
                    requirement: None,
                    scenario: None,
                });
                continue;
            }
        }
        // Unsupported native target shape refuses before any
        // operations are interpreted: a legacy delta-operation
        // container makes the target's blocks invisible to the
        // normalized reader, so ADDED would twin them and REMOVED
        // would silently no-op. Detection is structural-heading
        // only (fenced lookalikes are prose); declared-empty plans
        // already skipped above and never reach this check.
        if surgical
            && target_format.format_name() == "markdown"
            && let TargetRead::Body(content) = &target
            && let Some(container) = crate::grammar::structural_delta_container(
                crate::provenance::split_document(content).1,
            )
        {
            refusals.push(Refusal {
                target: target_path.to_string(),
                reason: RefusalReason::UnsupportedTargetShape(format!(
                    "native target carries structural delta-operation \
                     container `## {container}` instead of \
                     `## Requirements`"
                )),
            });
            continue;
        }
        // Application planning only runs on state-clean (or
        // force-overridden) targets. The collision overwrite derives
        // from actually overridden drift — never the raw command
        // flag — so force used for the review gate, a clean
        // succession, or unmanaged adoption still refuses clean
        // collisions; absences never resolve under any flag.
        let overwrite_collisions = force
            && matches!(
                state,
                TargetStatus::Drifted | TargetStatus::ForeignDrifted(_)
            );
        let mut planned = if surgical {
            let plan = parsed.as_ref().expect("surgical plans parse once");
            let target_body = match &target {
                // Surgical application works on the split body part,
                // never the provenance header: the rebuilt body is
                // re-stamped on write, so planning over the header
                // would double-stamp and misalign every span.
                // Unmanaged content splits to itself.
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
            match plan_delta_merge_with_plan(
                format,
                &document.content,
                plan,
                target_format,
                target_body,
                fallback,
                overwrite_collisions,
            ) {
                Ok(applied) => finish_planned(target_path, applied),
                Err(failure) => {
                    refusals.push(Refusal {
                        target: target_path.to_string(),
                        reason: map_apply_failure(failure),
                    });
                    continue;
                },
            }
        } else {
            // Whole-section parts and plain durable documents
            // materialize whole exactly as today.
            PlannedDoc {
                new_body: document.content.clone(),
                warnings: Vec::new(),
                diagnostics: Vec::new(),
                skipped: false,
            }
        };
        // Filename rollout guard: a differential creation at the
        // derived (kebab-normalized) target must not twin an
        // existing underscore-stem counterpart carrying provenance
        // from another change. Migration is an explicit git rename;
        // merge never retargets silently. Skipped documents create
        // nothing and never trip the guard.
        if surgical
            && !planned.skipped
            && matches!(target, TargetRead::Absent)
            && let Some((counterpart, owner)) =
                crate::merge_targets::find_unmigrated_counterpart(
                    project_root,
                    target_path,
                )?
        {
            refusals.push(Refusal {
                target: target_path.to_string(),
                reason: RefusalReason::UnmigratedCounterpart {
                    counterpart,
                    owner,
                },
            });
            continue;
        }
        if !planned.skipped {
            // Only the bound validator checks this output, with the
            // contract's severity. Structural-only contracts run no
            // extension and need no grant.
            if let Some(validator) = &bound.validator {
                match validator.check(&planned.new_body) {
                    Ok(findings) => {
                        for finding in findings {
                            planned.diagnostics.push(MergeDiagnostic {
                                code: finding.code,
                                message: finding.message,
                                target: Some(target_path.to_string()),
                                requirement: finding.requirement,
                                scenario: finding.scenario,
                            });
                        }
                        if !bound.contract.severity.eq("advisory")
                            && !planned.diagnostics.is_empty()
                        {
                            refusals.push(Refusal {
                                target: target_path.to_string(),
                                reason: RefusalReason::ContractFindings {
                                    contract: bound.contract.id.clone(),
                                    diagnostics: planned.diagnostics,
                                },
                            });
                            continue;
                        }
                    },
                    Err(failure) => {
                        refusals.push(Refusal {
                            target: target_path.to_string(),
                            reason: RefusalReason::ValidatorFailed {
                                extension: validator.name.clone(),
                                failure,
                            },
                        });
                        continue;
                    },
                }
            }
        }
        if planned.skipped {
            if strict && !planned.diagnostics.is_empty() {
                refusals.push(Refusal {
                    target: target_path.to_string(),
                    reason: RefusalReason::StrictDiagnostics(
                        planned.diagnostics,
                    ),
                });
            } else {
                report.warnings.extend(planned.warnings);
                report.diagnostics.extend(planned.diagnostics);
            }
            continue;
        }
        if strict && !planned.diagnostics.is_empty() {
            refusals.push(Refusal {
                target: target_path.to_string(),
                reason: RefusalReason::StrictDiagnostics(planned.diagnostics),
            });
            continue;
        }
        // Refine the clean-proceed placeholder against the planned
        // body for the write/unchanged decision.
        let status = match &target {
            TargetRead::Absent => TargetStatus::NotMerged,
            TargetRead::Body(body) => {
                classify_target_body(body, &planned.new_body, proposal_id)
            },
            TargetRead::NonFile => TargetStatus::NonFile,
        };
        if let TargetStatus::OwnedByOtherChange(previous_owner) = &status {
            report.successions.push(Succession {
                target: target_path.to_string(),
                previous_owner: previous_owner.clone(),
            });
        }
        if status == TargetStatus::Current {
            report.warnings.extend(planned.warnings);
            report.diagnostics.extend(planned.diagnostics);
            report.unchanged.push(target_path.to_string());
            continue;
        }
        report.warnings.extend(planned.warnings);
        report.diagnostics.extend(planned.diagnostics);
        // Stamp the PLANNED body (rebuilt for surgical documents),
        // never the raw delta note.
        let stamped = provenance::stamp(
            &planned.new_body,
            proposal_id,
            notebook,
            &document.source_note,
        );
        writes.push((target_path.to_string(), stamped));
    }
    if !refusals.is_empty() {
        return Err(MergeError::Refused { refusals });
    }
    for (target_path, content) in writes {
        // Re-validate confinement immediately before effects so a
        // race that introduces a symlink cannot open an escape.
        let absolute =
            match inspect_confined_target(project_root, &target_path)? {
                ConfinedTarget::Absent { absolute }
                | ConfinedTarget::RealFile { absolute } => absolute,
                ConfinedTarget::NonFile { absolute } => {
                    return Err(MergeError::io(
                        &absolute,
                        std::io::Error::new(
                            std::io::ErrorKind::AlreadyExists,
                            "non-file occupies target at write time",
                        ),
                    ));
                },
            };
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| MergeError::io(parent, error))?;
        }
        std::fs::write(&absolute, content)
            .map_err(|error| MergeError::io(&absolute, error))?;
        report.written.push(target_path);
    }
    Ok(report)
}
