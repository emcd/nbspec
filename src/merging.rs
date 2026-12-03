//! Durable artifact merge with provenance and drift protection.
//!
//! Merge is the only nbspec operation that writes to the repository
//! working tree, and it never creates git commits. It runs in two
//! phases: planning inspects every merge target and collects every
//! refusal — incoherent deltas, dangling names, hand-edited targets,
//! unmanaged files, foreign-owned documents that drifted — and only a
//! violation-free plan executes, so a refused merge writes nothing.
//! Documents carrying delta operations apply surgically against
//! their targets (see `delta_apply`); notes without delta sections
//! write whole. `--force` overrides target-state refusals (drift,
//! unmanaged, foreign ownership) but never delta incoherence,
//! dangling names, or non-file occupants. `--force` adopts an
//! unmanaged surgical base only when it holds addressable
//! requirement blocks, and resolves `ADDED` collisions against
//! drifted text delta-wins; hash-valid collisions refuse regardless.

use std::path::{Path, PathBuf};

use thiserror::Error;

pub use crate::delta_apply::MergeDiagnostic;
use crate::delta_apply::{ApplyFailure, plan_delta_merge_with};
pub use crate::extension::ExtensionRegistry;
use crate::extension::{ExtensionFailure, ExtensionFormat};
use crate::format::{Format, MarkdownFormat};
use crate::grammar::parse_delta_specification;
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

/// One reason a merge target cannot be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Repository-relative merge target, forward-slash logical path.
    pub target: String,
    /// Why the target cannot be written.
    pub reason: RefusalReason,
}

/// Classification of a merge refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefusalReason {
    /// The document's delta operations are incoherent (duplicates,
    /// cross-section conflicts, unpaired renames): an authoring
    /// error `--force` never overrides.
    IncoherentDelta(String),
    /// A delta operation cannot apply to the target (dangling name,
    /// typo, collision, unparseable base, operation against an
    /// absent target): a validation failure `--force` never
    /// overrides. Only drift refusals below yield to `--force`.
    DanglingDelta(String),
    /// The target body no longer matches its provenance hash: hand
    /// edits since the last merge.
    Drifted,
    /// A file exists at the target without a provenance header, so
    /// nbspec did not write it.
    Unmanaged,
    /// The target belongs to a different change AND has drifted from
    /// its recorded provenance. Clean-provenance foreign targets do
    /// not refuse: they succeed by clean succession (see
    /// [`MergeReport::successions`]).
    ForeignDrifted(String),
    /// A directory (or other non-file) occupies the target; nbspec
    /// never removes such occupants, so `--force` cannot override.
    NonFileTarget,
    /// The review gate is unsatisfied. The payload describes the gate
    /// state: no verdict, stale approval naming the bound hash,
    /// outstanding revise, or unparseable verdict naming the note.
    /// Policy, not integrity: `--force` overrides it, loudly.
    ReviewGate(String),
    /// A file in the repository has provenance naming a source note
    /// in the current change, but its path no longer matches the
    /// rendered target — typically because an H1 edit on a
    /// timestamp-named note changed the materialization slug.
    /// `--force` overrides (the old file remains and must be removed
    /// manually).
    StaleTarget {
        source_note: String,
        new_target: String,
    },
    /// Project settings register extensions (or select a parser)
    /// without an explicit user trust grant. The project must be
    /// named in the user-global `trusted_projects` allowlist, or
    /// the registrations go. Never force-overridable.
    UntrustedExtensions(Vec<String>),
    /// A parser extension failed to execute (start, timeout,
    /// malformed output, protocol mismatch, or unsuccessful exit).
    /// Fail-closed: planning never applies unchecked structure.
    ParserFailed {
        extension: String,
        failure: ExtensionFailure,
    },
    /// A validator extension failed to execute (start, timeout,
    /// malformed output, protocol mismatch, or unsuccessful exit).
    /// Fail-closed: a failed check never counts as passing, under
    /// `--strict`, `--force`, or neither.
    ValidatorFailed {
        extension: String,
        failure: ExtensionFailure,
    },
    /// One or more preflight diagnostics fired under `--strict`.
    /// Strict promotes every preflight diagnostic to a planning-time
    /// refusal before any write; `--force` never bypasses it.
    StrictDiagnostics(Vec<MergeDiagnostic>),
}

impl std::fmt::Display for RefusalReason {
    fn fmt(
        &self,
        formatter: &mut std::fmt::Formatter<'_>,
    ) -> std::fmt::Result {
        match self {
            RefusalReason::IncoherentDelta(message) => write!(
                formatter,
                "incoherent delta operations: {message} (--force does not override)"
            ),
            RefusalReason::DanglingDelta(message) => write!(
                formatter,
                "delta operation cannot apply: {message} (--force does not override)"
            ),
            RefusalReason::Drifted => write!(
                formatter,
                "drifted since last merge (hand edits present); \
                 rerun with --force to overwrite"
            ),
            RefusalReason::Unmanaged => write!(
                formatter,
                "an unmanaged file occupies the target (no nbspec \
                 provenance); rerun with --force to overwrite"
            ),
            RefusalReason::ForeignDrifted(change_id) => write!(
                formatter,
                "owned by change {change_id} and drifted from its recorded \
                 provenance; rerun with --force to take over"
            ),
            RefusalReason::NonFileTarget => write!(
                formatter,
                "a directory or other non-file occupies the target; \
                 remove it manually (--force does not override)"
            ),
            RefusalReason::ReviewGate(state) => write!(
                formatter,
                "review gate unsatisfied: {state}; record an approving \
                 verdict with nbspec review, or rerun with --force to \
                 override the gate"
            ),
            RefusalReason::StaleTarget {
                source_note,
                new_target,
            } => write!(
                formatter,
                "provenance names source note {source_note} but target moved \
                 to {new_target} (H1-derived slug changed); remove this stale \
                 file or rerun with --force to proceed"
            ),
            RefusalReason::StrictDiagnostics(diagnostics) => {
                let detail = diagnostics
                    .iter()
                    .map(|diagnostic| {
                        format!("[{}] {}", diagnostic.code, diagnostic.message)
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                write!(
                    formatter,
                    "strict mode refuses {count} preflight diagnostic(s): {detail} (--force does not override strict)",
                    count = diagnostics.len(),
                )
            },
            RefusalReason::UntrustedExtensions(names) => write!(
                formatter,
                "project settings register extension(s) {} without an explicit user trust grant; name this project in user-global trusted_projects to run them, or remove the registrations (--force does not override)",
                names.join(", ")
            ),
            RefusalReason::ParserFailed { extension, failure } => write!(
                formatter,
                "parser extension {extension} failed ({failure}); planning never applies unchecked structure (--force does not override)"
            ),
            RefusalReason::ValidatorFailed { extension, failure } => write!(
                formatter,
                "validator extension {extension} failed ({failure}); a failed check never passes (--force and non-strict mode do not override)"
            ),
        }
    }
}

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

/// Plans one document's durable body against an already-read target.
/// Any delta-section presence switches from whole-write to surgical
/// application; planning failures map to the never-force-overridable
/// refusal kinds.
pub(crate) fn plan_document_body(
    document: &RenderedDocument,
    target_path: &str,
    target: &TargetRead,
    overwrite_collisions: bool,
    format: &dyn Format,
) -> Result<PlannedDoc, RefusalReason> {
    let surgical = format.has_delta_content(&document.content);
    if !surgical {
        return Ok(PlannedDoc {
            new_body: document.content.clone(),
            warnings: Vec::new(),
            diagnostics: Vec::new(),
            skipped: false,
        });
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
        Ok(applied) => {
            let mut diagnostics = applied.diagnostics;
            for diagnostic in &mut diagnostics {
                if diagnostic.target.is_none() {
                    diagnostic.target = Some(target_path.to_string());
                }
            }
            Ok(PlannedDoc {
                new_body: applied.body,
                warnings: applied.warnings,
                diagnostics,
                skipped: applied.skipped,
            })
        },
        Err(failure) => Err(match failure {
            ApplyFailure::Incoherent(message) => {
                RefusalReason::IncoherentDelta(message)
            },
            ApplyFailure::Dangling(message) => {
                RefusalReason::DanglingDelta(message)
            },
            // Extension failures surface only from the selected
            // parser (native parsing is infallible), so the plan
            // path always attributes to a parser.
            ApplyFailure::Extension(named) => RefusalReason::ParserFailed {
                extension: named.extension,
                failure: named.failure,
            },
        }),
    }
}

/// Reports whether a document carries delta sections (surgical
/// path) or plain content (whole-write path).
pub(crate) fn is_surgical_document(document: &RenderedDocument) -> bool {
    let presence = parse_delta_specification(&document.content).presence;
    presence.added || presence.modified || presence.removed || presence.renamed
}

/// Transfers a change's durable documents to their merge targets,
/// stamped with provenance. Plans first — collecting every refusal
/// across every target — and writes only when the whole plan is
/// clean, so a refused merge modifies nothing. When `strict` is set,
/// every preflight diagnostic promotes to a planning-time refusal
/// before any write; `--force` never bypasses that gate.
///
/// Enabled validators from `extensions` check each planned output
/// before writes: findings join the report as advisory diagnostics
/// (promoted under `strict` like any preflight diagnostic), while
/// any execution failure refuses fail-closed.
///
/// # Errors
///
/// Returns [`MergeError::Refused`] listing every violating target,
/// and [`MergeError::Io`] on read or write failures.
/// `extensions` carries the third-party registry: validators run
/// against every planned output, parsers back future non-native
/// formats. The parameter count follows the established planning
/// signature (documents, root, change, notebook, gate, force,
/// strict); a struct would churn every planning call site for no
/// behavior gain.
#[allow(clippy::too_many_arguments)]
pub fn merge_documents(
    documents: &[RenderedDocument],
    project_root: &Path,
    change_id: &str,
    notebook: &str,
    review_gate_state: Option<&str>,
    force: bool,
    strict: bool,
    extensions: &ExtensionRegistry,
) -> Result<MergeReport, MergeError> {
    let mut refusals = Vec::new();
    let mut writes: Vec<(String, String)> = Vec::new();
    let mut report = MergeReport::default();
    if let Some(state) = review_gate_state {
        if force {
            report.review_gate_overridden = Some(state.to_string());
        } else {
            refusals.push(Refusal {
                target: change_id.to_string(),
                reason: RefusalReason::ReviewGate(state.to_string()),
            });
        }
    }
    let stale = detect_stale_targets(documents, project_root, change_id)?;
    if force {
        for r in &stale {
            report.stale_target_overrides.push(r.target.clone());
        }
    } else {
        refusals.extend(stale);
    }
    // Format resolution: native Markdown unless user configuration
    // names a registered third-party parser. Unknown names refuse
    // fail-closed before any planning.
    let markdown = MarkdownFormat;
    let override_format: Option<ExtensionFormat> =
        match &extensions.default_format {
            None => None,
            Some(name) => match extensions.parsers.get(name) {
                Some(parser) => Some(ExtensionFormat::new(parser)),
                None => {
                    return Err(MergeError::Refused {
                        refusals: vec![Refusal {
                            target: change_id.to_string(),
                            reason: RefusalReason::ParserFailed {
                                extension: name.clone(),
                                failure: ExtensionFailure::Start(
                                    "not registered".to_string(),
                                ),
                            },
                        }],
                    });
                },
            },
        };
    for document in documents {
        let Some(target_path) = &document.target_path else {
            continue;
        };
        let format: &dyn Format = override_format
            .as_ref()
            .map(|format| format as &dyn Format)
            .unwrap_or(&markdown);
        let target = read_target_body(project_root, target_path)?;
        if matches!(target, TargetRead::NonFile) {
            refusals.push(Refusal {
                target: target_path.clone(),
                reason: RefusalReason::NonFileTarget,
            });
            continue;
        }
        // Coherence before state: target-independent authoring
        // errors refuse before drift, succession, or force are
        // consulted, so authors fix the note first.
        if format.has_delta_content(&document.content)
            && let Err(failure) =
                crate::delta_apply::check_delta_coherence_with(
                    format,
                    &document.content,
                )
        {
            refusals.push(Refusal {
                target: target_path.clone(),
                reason: RefusalReason::IncoherentDelta(failure.message()),
            });
            continue;
        }
        // State before application: fix target state before hearing
        // about dangling names. Only the clean-proceed placeholder
        // (UpdatePending) falls through to application planning.
        let state = match &target {
            TargetRead::Absent => TargetStatus::NotMerged,
            TargetRead::Body(body) => ownership_state(body, change_id),
            TargetRead::NonFile => TargetStatus::NonFile,
        };
        if state == TargetStatus::NonFile {
            refusals.push(Refusal {
                target: target_path.clone(),
                reason: RefusalReason::NonFileTarget,
            });
            continue;
        }
        // Surgical application onto an unmanaged base needs a
        // valid addressable block map — not merely a Requirements
        // heading: adopt populated targets under `--force`, refuse
        // block-less ones even then (there is nothing to apply
        // onto, and whole-writing a sparse delta note would corrupt).
        if format.has_delta_content(&document.content)
            && matches!(state, TargetStatus::Unmanaged)
        {
            let populated = match &target {
                TargetRead::Body(body) => {
                    match format.parse_target_units(body) {
                        Ok(units) => !units.is_empty(),
                        Err(named) => {
                            refusals.push(Refusal {
                                target: target_path.clone(),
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
                    target: target_path.clone(),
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
                    target: target_path.clone(),
                    reason,
                });
                continue;
            }
            if let RefusalReason::ForeignDrifted(previous_owner) = &reason {
                report.drift_overrides.push(Succession {
                    target: target_path.clone(),
                    previous_owner: previous_owner.clone(),
                });
            }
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
        let mut planned = match plan_document_body(
            document,
            target_path,
            &target,
            overwrite_collisions,
            format,
        ) {
            Ok(planned) => planned,
            Err(reason) => {
                refusals.push(Refusal {
                    target: target_path.clone(),
                    reason,
                });
                continue;
            },
        };
        if !planned.skipped {
            let mut extension_failed = false;
            for validator in &extensions.validators {
                match validator.check(&planned.new_body) {
                    Ok(findings) => {
                        for finding in findings {
                            planned.diagnostics.push(MergeDiagnostic {
                                code: finding.code,
                                message: finding.message,
                                target: Some(target_path.clone()),
                                requirement: finding.requirement,
                                scenario: finding.scenario,
                            });
                        }
                    },
                    Err(failure) => {
                        refusals.push(Refusal {
                            target: target_path.clone(),
                            reason: RefusalReason::ValidatorFailed {
                                extension: validator.name.clone(),
                                failure,
                            },
                        });
                        extension_failed = true;
                        break;
                    },
                }
            }
            if extension_failed {
                continue;
            }
        }
        if planned.skipped {
            if strict && !planned.diagnostics.is_empty() {
                refusals.push(Refusal {
                    target: target_path.clone(),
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
                target: target_path.clone(),
                reason: RefusalReason::StrictDiagnostics(planned.diagnostics),
            });
            continue;
        }
        // Refine the clean-proceed placeholder against the planned
        // body for the write/unchanged decision.
        let status = match &target {
            TargetRead::Absent => TargetStatus::NotMerged,
            TargetRead::Body(body) => {
                classify_target_body(body, &planned.new_body, change_id)
            },
            TargetRead::NonFile => TargetStatus::NonFile,
        };
        if let TargetStatus::OwnedByOtherChange(previous_owner) = &status {
            report.successions.push(Succession {
                target: target_path.clone(),
                previous_owner: previous_owner.clone(),
            });
        }
        if status == TargetStatus::Current {
            report.warnings.extend(planned.warnings);
            report.diagnostics.extend(planned.diagnostics);
            report.unchanged.push(target_path.clone());
            continue;
        }
        report.warnings.extend(planned.warnings);
        report.diagnostics.extend(planned.diagnostics);
        // Stamp the PLANNED body (rebuilt for surgical documents),
        // never the raw delta note.
        let stamped = provenance::stamp(
            &planned.new_body,
            change_id,
            notebook,
            &document.source_note,
        );
        writes.push((target_path.clone(), stamped));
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
