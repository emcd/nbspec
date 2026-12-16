//! Merge refusal taxonomy: one refusal per unmergeable target.
//!
//! Every refusal is fail-closed against `--force` except the review
//! gate (loudly overridable) and target-state refusals (drift,
//! unmanaged, foreign ownership). Planning collects refusals across
//! every target and writes nothing when any exist, so a refused
//! merge modifies nothing.

use crate::delta_apply::MergeDiagnostic;
use crate::extension::ExtensionFailure;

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
    /// The work gate is unsatisfied: the change's work note has
    /// unchecked items, is malformed/ambiguous, or otherwise cannot
    /// establish completion. The payload describes the state.
    /// Policy, not integrity: `--force` overrides it, loudly.
    WorkGate(String),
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
    /// Project registry files declare extensions (or select a
    /// parser) without an explicit user trust grant. The project must
    /// be named in the user-global `trusted_projects` allowlist, or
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
    /// A proposal part pairs with an artifact under a different
    /// contract: pairing requires one shared contract, so differing
    /// contracts refuse as a mismatched pairing before any write.
    /// Never force-overridable.
    MismatchedPairing(String),
    /// A binding that validated at load fails to resolve at plan or
    /// merge time: the whole change refuses with no target written,
    /// no archive published, and no retirement. Never
    /// force-overridable.
    UnresolvableBinding(String),
    /// A delta names a section the applicable contract does not
    /// declare: planning refuses with a dangling-address diagnostic
    /// and writes nothing. Never force-overridable.
    DanglingAddress(String),
    /// A validator bound to the artifact's contract reported
    /// findings under a refusal-severity contract: content validation
    /// refuses without any flag. Advisory-severity findings only
    /// refuse under `--strict` (see `StrictDiagnostics`); a
    /// contract-level refusal is never demoted. Never
    /// force-overridable.
    ContractFindings {
        /// Contract whose validation profile demands refusal.
        contract: String,
        /// Findings reported against the planned merged output.
        diagnostics: Vec<MergeDiagnostic>,
    },
    /// The derived kebab-case target is absent, but its
    /// underscore-stem counterpart exists carrying provenance from
    /// another change: creating the derived target from ADDED
    /// content would twin the durable document. Migration is an
    /// explicit git rename of the counterpart (provenance headers
    /// unchanged), never an automatic retarget. Never
    /// force-overridable.
    UnmigratedCounterpart {
        /// Repository-relative counterpart path.
        counterpart: String,
        /// Owning change named by the counterpart's provenance.
        owner: String,
    },
    /// A native Markdown target still carries a structural
    /// delta-operation container (`## ADDED Requirements` and
    /// kin) instead of the normalized `## Requirements` container.
    /// Its blocks are not addressable merge state; interpreting
    /// the delta against the invisible blocks could twin ADDED
    /// content or silently no-op REMOVED removals. Detection is
    /// structural-heading-only (fenced lookalikes are prose) and
    /// never reads the legacy blocks as state. Correct the
    /// container and re-stamp provenance to proceed. Never
    /// force-overridable.
    UnsupportedTargetShape(String),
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
            RefusalReason::ForeignDrifted(proposal_id) => write!(
                formatter,
                "owned by change {proposal_id} and drifted from its recorded \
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
            RefusalReason::WorkGate(state) => write!(
                formatter,
                "work gate unsatisfied: {state}; check off the remaining \
                 work items, or rerun with --force to override the gate"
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
                "project registry entries declare extension(s) {} without an explicit user trust grant; name this project in user-global trusted_projects to run them, or remove the registrations (--force does not override)",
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
            RefusalReason::MismatchedPairing(message) => write!(
                formatter,
                "mismatched pairing: {message} (--force does not override)"
            ),
            RefusalReason::UnresolvableBinding(message) => write!(
                formatter,
                "unresolvable binding: {message} (--force does not override)"
            ),
            RefusalReason::DanglingAddress(message) => write!(
                formatter,
                "dangling address: {message} (--force does not override)"
            ),
            RefusalReason::UnmigratedCounterpart { counterpart, owner } => {
                write!(
                    formatter,
                    "unmigrated counterpart {counterpart} (owned by change \
                 {owner}) holds this document under its underscore-stem \
                 name; rename it to the derived target in git and re-run \
                 instead of creating a second target (--force does not \
                 override)"
                )
            },
            RefusalReason::UnsupportedTargetShape(shape) => write!(
                formatter,
                "unsupported target shape: {shape} (--force does not \
                 override; correct the container to `## Requirements` \
                 and re-stamp provenance)"
            ),
            RefusalReason::ContractFindings {
                contract,
                diagnostics,
            } => {
                let detail = diagnostics
                    .iter()
                    .map(|diagnostic| {
                        format!("[{}] {}", diagnostic.code, diagnostic.message)
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                write!(
                    formatter,
                    "content validation under contract {contract} refuses {count} finding(s): {detail} (--force does not override)",
                    count = diagnostics.len(),
                )
            },
        }
    }
}
