//! Command-line interface definitions.
//!
//! Declares the argument grammar and terminal failure presentation;
//! command execution lives in [`crate::operations`] for the proposal
//! verbs and in [`crate::mcp`] for the `serve mcp` subcommand. All
//! change verbs are flat verbs operating on a proposal, mirroring the
//! tool vocabulary the MCP surface exposes.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

use crate::operations::OperationError;
use crate::reviews::VerdictValue;

/// Formats a failed operation for the terminal. A validation failure
/// prints its report verbatim — a summary line followed by
/// `note:line: [artifact] message` diagnostic lines that agents
/// parse — while every other failure carries an `Error:` banner.
pub fn failure_report(error: &OperationError) -> String {
    match error {
        OperationError::Invalid(failure) => failure.to_string(),
        OperationError::BulkInvalid(failure) => failure.to_string(),
        OperationError::ImportFailed { outcome, .. } => {
            // Even on import failure, surface the complete plan output so
            // callers see the per-entry writes, refusals, and structured
            // payload that the review contract promises.
            format!("{}\nError: import failed", outcome.text)
        },
        other => format!("Error: {other}"),
    }
}

/// Notebook-first spec-driven development.
#[derive(Debug, Parser)]
#[command(name = "nbspec", version, about)]
pub struct Cli {
    /// Notebook holding project proposals (defaults to a Git-derived name).
    #[arg(long, global = true)]
    pub notebook: Option<String>,

    #[command(subcommand)]
    pub command: Command,
}

/// Top-level nbspec commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Creates a proposal namespace in the project notebook.
    Create {
        /// Proposal identifier (becomes the folder name under `proposals/`).
        proposal_id: String,

        /// Human-readable proposal title.
        #[arg(long)]
        title: Option<String>,
    },

    /// Adds one differential entry for a unit absent from its
    /// durable target. The body is the full target-form unit;
    /// the verb encodes the delta form and checks existence and
    /// coherence before writing.
    Add {
        #[command(flatten)]
        args: AuthoringVerbArgs,
    },

    /// Modifies one differential entry for a unit present in its
    /// durable target, with the full target-form replacement body.
    Modify {
        #[command(flatten)]
        args: AuthoringVerbArgs,
    },

    /// Removes one unit present in its durable target, recording
    /// a REMOVED entry with optional rationale prose.
    Remove {
        #[command(flatten)]
        args: AuthoringVerbArgs,
    },

    /// Renames one unit present in its durable target, recording
    /// a FROM:/TO: pair; `--to` names the destination.
    Rename {
        #[command(flatten)]
        args: AuthoringVerbArgs,
    },

    /// Replaces the contents of one existing delta entry in
    /// place: a target-form body for added/modified/removed
    /// entries, or `--to` for a renamed entry's destination.
    Edit {
        #[command(flatten)]
        args: AuthoringVerbArgs,
    },

    /// Displays a proposal through a required view subcommand:
    /// `status` reports proposal state, `instructions` prints the
    /// authoring guidance for one proposal part, `differences`
    /// reports the proposal's differential unit breakdown.
    Display {
        #[command(subcommand)]
        view: DisplayView,
    },

    /// Renders a proposal to a scratch workspace for review.
    Render {
        /// Proposal identifier (notebook folder under `proposals/`).
        proposal_id: String,

        /// Emits one complete-change unified diff (every rendered
        /// document, plus synthesized tasks) without writing any
        /// scratch tree. Differential parts show the applied
        /// result through their bound storage format (external
        /// parsers launch only under the trust grant, after
        /// whole-operation preflight); unbound parts refuse the
        /// whole diff.
        #[arg(long)]
        diff: bool,
    },

    /// Transfers a proposal's durable artifacts into the repository.
    Merge {
        /// Proposal identifier (notebook folder under `proposals/`).
        proposal_id: String,

        /// Overwrites merge targets that drifted since the last merge.
        #[arg(long)]
        force: bool,

        /// Promotes every preflight merge diagnostic to a refusal.
        #[arg(long)]
        strict: bool,
    },

    /// Surveys the whole notebook. Bare (or `overview`) reports
    /// active proposals with gate, work, and validation state in
    /// actionable-first order plus the artifacts inventory with
    /// primary-unit counts; `archives` lists completed proposals
    /// from the configured archive directory. Read-only.
    Survey {
        #[command(subcommand)]
        view: Option<SurveyView>,
    },

    /// Validates proposals and/or durable artifacts against
    /// their structures. With a target subcommand, validates that
    /// collection (or one proposal); bare, both collections.
    Validate {
        #[command(subcommand)]
        view: Option<ValidateView>,
    },

    /// Records a review verdict binding the proposal's current content.
    ///
    /// The verdict binds the aggregate content hash of the proposal's
    /// full rendered artifact set: any subsequent edit stales it.
    /// Each verdict is one immutable note under the proposal's
    /// verdicts/ subfolder; recording never modifies existing
    /// verdicts and never transitions proposal lifecycle.
    Review {
        /// Proposal identifier (notebook folder under `proposals/`).
        proposal_id: String,

        /// Review gate the verdict addresses.
        #[arg(long, default_value = "merge")]
        gate: String,

        /// Verdict value.
        #[arg(long, value_enum)]
        verdict: VerdictArg,

        /// Comment content, e.g. a findings note selector. Taken
        /// literally — no value is a stdin or file marker. A comment
        /// (from here or --comment-file) is REQUIRED for a revise
        /// verdict; optional for approve.
        #[arg(long, conflicts_with = "comment_file")]
        comment: Option<String>,

        /// File to read the comment from; pass - to read standard
        /// input instead. CLI-only affordance: the MCP tool takes
        /// only the literal comment string.
        #[arg(long)]
        comment_file: Option<String>,

        /// Reviewer identity; defaults to Git user.name. An explicit
        /// empty value is refused, never treated as absence.
        #[arg(long)]
        reviewer: Option<String>,
    },

    /// Brings a filesystem OpenSpec-style proposal tree into the
    /// notebook-resident model.
    ///
    /// Walks `<root>` for active proposal trees
    /// (`<root>/<change-id>/{proposal.md,specs/<cap>/spec.md,
    /// design.md,tasks.md,decisions/<adr>.md}`) and legacy archive
    /// trees (`<root>/openspec/changes/archive/<change-id>/...`).
    /// Active trees are emitted as `ActiveWrite` entries with a
    /// `paused` status: the v0.3.0 execute arm is a no-op that
    /// leaves the source filesystem tree untouched, pending an
    /// NbApi 0.3 notebook transaction/checkpoint primitive. Legacy
    /// archives become deterministic
    /// `documentation/archives/<change-id>.tar.zst` archives. All
    /// refusals are collected before any write.
    Import {
        /// Filesystem root to scan for proposal trees.
        root: PathBuf,

        /// Emit the plan only; do not write notes or archives and
        /// do not delete the source filesystem tree.
        #[arg(long)]
        dry_run: bool,

        /// Authorize deletion of the source filesystem tree after
        /// a clean round-trip proof. Refused absent a clean proof.
        #[arg(long)]
        delete_original: bool,

        /// Skip active proposal tree detection (default: detect
        /// both). In v0.3.0 the active execute arm is a no-op;
        /// this flag emits a `Skip` entry instead of a paused
        /// `ActiveWrite` entry for each detected active tree.
        #[arg(long)]
        no_active: bool,

        /// Skip legacy archive tree ingestion (default: ingest both).
        #[arg(long)]
        no_archives: bool,
    },

    /// Writes a notebook proposal back out as a filesystem OpenSpec
    /// tree.
    ///
    /// Inverse of `import`: walks the notebook proposal and writes
    /// `<target>/<proposal-id>/{proposal.md,specs/<cap>/spec.md,
    /// design.md,tasks.md,decisions/<adr>.md}`. The `tasks` todo
    /// note is reconstructed as `tasks.md`; verdicts do not export.
    /// Refuses to overwrite an existing target unless `--overwrite`
    /// is given.
    Export {
        /// Proposal identifier (notebook folder under `proposals/`).
        proposal_id: String,

        /// Filesystem directory under which to write the proposal tree.
        target: PathBuf,

        /// Emit the plan only; do not write the filesystem tree.
        #[arg(long)]
        dry_run: bool,

        /// Overwrite an existing `<target>/<change-id>/` filesystem
        /// tree without refusing.
        #[arg(long)]
        overwrite: bool,
    },

    /// Runs a long-running service exposed by nbspec.
    ///
    /// Long-running protocol servers nest under this verb so they
    /// share the parent binary's release artifact, configuration
    /// surface, and operator help output (`nbspec --help`). v0.2.0
    /// ships the `mcp` service; later cycles may add others.
    Serve {
        #[command(subcommand)]
        service: ServeService,
    },
}

/// Shared arguments of the block-addressed authoring verbs.
/// The per-verb body/to matrix is enforced by the operation:
/// `add`/`modify` require a body, `remove` accepts an optional
/// rationale body, `rename` requires `--to` and refuses a body,
/// and `edit` takes a body or `--to` by entry kind.
#[derive(Debug, Args)]
pub struct AuthoringVerbArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    #[arg(value_name = "proposal-id")]
    pub proposal_id: String,

    /// Differential document by rendered tree path (for example
    /// `specifications/widget.md`).
    #[arg(long)]
    pub document: String,

    /// Primary unit by exact name.
    #[arg(long)]
    pub unit: String,

    /// Unit body as literal text. Mutually exclusive with
    /// `--body-file`.
    #[arg(long, conflicts_with = "body_file")]
    pub body: Option<String>,

    /// Read the unit body from this file instead (`-` reads
    /// standard input). CLI-only; the MCP tools take a literal
    /// body string.
    #[arg(long = "body-file")]
    pub body_file: Option<String>,

    /// Destination unit name for `rename` (and for `edit` of a
    /// renamed entry).
    #[arg(long)]
    pub to: Option<String>,
}

/// Views of `nbspec survey`. Bare `survey` (or the explicit
/// `overview` subcommand) denotes the whole-notebook overview;
/// `archives` lists completed proposals only.
#[derive(Debug, Subcommand)]
pub enum SurveyView {
    /// Whole-notebook overview: active proposals and the
    /// artifacts inventory. Equivalent to bare `survey`.
    Overview,

    /// Completed proposals from the configured archive
    /// directory, sorted by proposal id.
    Archives,
}

/// Views of `nbspec display`. The view is required: there is no
/// bare display form.
#[derive(Debug, Subcommand)]
pub enum DisplayView {
    /// Reports proposal status: RECORD summary, artifact readiness,
    /// tasks progress, review state, and drift.
    Status {
        /// Includes artifact note contents and folder listings.
        #[arg(long)]
        include_contents: bool,

        /// Proposal identifier (notebook folder under `proposals/`).
        #[arg(value_name = "proposal-id")]
        proposal_id: String,
    },

    /// Prints the authoring instruction declared for one proposal
    /// part in the proposal's resolved structure.
    Instructions {
        /// Proposal identifier (notebook folder under `proposals/`).
        #[arg(value_name = "proposal-id")]
        proposal_id: String,

        /// Proposal-part class-id to instruct on.
        #[arg(value_name = "proposal-part-class-id")]
        proposal_part_class_id: String,
    },

    /// Reports the proposal's differential breakdown: per
    /// participating document, the added, modified, removed, and
    /// renamed units its bound storage format parses.
    Differences {
        /// Narrow to one participating document by tree path.
        #[arg(long)]
        document: Option<String>,

        /// Select one unit by exact name.
        #[arg(long)]
        unit: Option<String>,

        /// List operations and unit names only, without unit text.
        #[arg(long)]
        names_only: bool,

        /// Proposal identifier (notebook folder under `proposals/`).
        #[arg(value_name = "proposal-id")]
        proposal_id: String,
    },
}

/// Targets of `nbspec validate`. Bare `validate` (no subcommand)
/// sweeps both collections.
#[derive(Debug, Subcommand)]
pub enum ValidateView {
    /// Validates one proposal against the OpenSpec grammar and its
    /// structure. Exits zero with a one-line summary when valid;
    /// otherwise exits nonzero with diagnostics in
    /// `note:line: [artifact] message` form.
    Proposal {
        /// Proposal identifier (notebook folder under `proposals/`).
        #[arg(value_name = "proposal-id")]
        proposal_id: String,
    },

    /// Sweeps every proposal namespace in the notebook.
    Proposals,

    /// Sweeps durable artifact documents at the configured
    /// structure's storage locations.
    Artifacts,
}

/// Verdict values accepted by `nbspec review --verdict`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum VerdictArg {
    Approve,
    Revise,
}

impl From<VerdictArg> for VerdictValue {
    fn from(value: VerdictArg) -> Self {
        match value {
            VerdictArg::Approve => VerdictValue::Approve,
            VerdictArg::Revise => VerdictValue::Revise,
        }
    }
}

/// Long-running services exposed by `nbspec serve`.
#[derive(Debug, Subcommand)]
pub enum ServeService {
    /// Runs the Model Context Protocol server on stdio. Wraps the
    /// same operations library the proposal verbs dispatch to and
    /// exposes one MCP tool per CLI verb.
    Mcp,
}
