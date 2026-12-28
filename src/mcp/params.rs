//! Tool argument structs for the MCP server.
//!
//! Each struct derives `Deserialize` (so rmcp can deserialize MCP tool
//! arguments), `JsonSchema` (so rmcp can publish the JSON schema to
//! clients), and `Default` (so an empty arg object is treated as
//! "no overrides"). `#[serde(deny_unknown_fields)]` mirrors the
//! strictness policy of the existing CLI: silent acceptance of
//! unknown keys is rejected, so a misspelled parameter surfaces as
//! a schema-validation error rather than a confusing runtime
//! misbehavior.
//!
//! Per-tool notebook overrides are intentionally absent: the
//! specification pins notebook resolution to the server lifetime
//! (startup `--notebook` wins; otherwise git-derived), so exposing a
//! `notebook` parameter on each tool would invite callers to override
//! a value that the server has committed to ignore.

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer, de};

use crate::reviews::VerdictValue;

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    /// Proposal identifier (becomes the folder name under `proposals/`).
    pub proposal_id: String,

    /// Human-readable change title.
    #[serde(default)]
    #[schemars(with = "String")]
    pub title: Option<String>,
}

/// Arguments shared by the five block-addressed authoring
/// tools (`add`, `modify`, `remove`, `rename`, `edit`). Presence
/// is tracked with [`Supplied`] so explicit nulls refuse as
/// untyped rather than reading as omission; the body is a
/// literal string on this transport (no file source).
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AuthoringArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    pub proposal_id: String,

    /// Differential document by rendered tree path; required.
    #[serde(default)]
    pub document: Supplied<String>,

    /// Primary unit by exact name; required.
    #[serde(default)]
    pub unit: Supplied<String>,

    /// Target-form unit body as a literal string. Required for
    /// `add`/`modify`, optional rationale for `remove`, refused
    /// for `rename`.
    #[serde(default)]
    pub body: Supplied<String>,

    /// Destination unit name for `rename` (and `edit` of a
    /// renamed entry); refused elsewhere.
    #[serde(default)]
    pub to: Supplied<String>,
}

/// Display view selector for the MCP `display` tool. Mirrors the
/// CLI `nbspec display` subcommands; omitted means `status`.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq,
)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayViewArg {
    /// Change status summary (the default view).
    #[default]
    Status,
    /// Authoring instruction for one proposal part.
    Instructions,
    /// Differential unit breakdown of the proposal.
    Differences,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisplayArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    pub proposal_id: String,

    /// Display view: `status` (default) or `instructions`.
    #[serde(default)]
    pub view: Supplied<DisplayViewArg>,

    /// Status view only: includes artifact note contents and
    /// folder listings. Supplying it (even false or null) with the
    /// instructions view refuses rather than being ignored.
    #[serde(default)]
    pub include_contents: Supplied<bool>,

    /// Instructions view only: the proposal-part class-id to
    /// instruct on. Required there; refused on the status view in
    /// any supplied form, null included.
    #[serde(default)]
    pub part_id: Supplied<String>,

    /// Differences view only: narrows to one participating
    /// document by tree path. Refused on other views in any
    /// supplied form, null included.
    #[serde(default)]
    pub document: Supplied<String>,

    /// Differences view only: selects one unit by exact name.
    /// Refused on other views in any supplied form, null included.
    #[serde(default)]
    pub unit: Supplied<String>,

    /// Differences view only: names-only trimming. Refused on
    /// other views in any supplied form, null included.
    #[serde(default)]
    pub names_only: Supplied<bool>,
}

/// A tool argument that is omittable but typed when supplied.
/// `Option<Option<T>>` cannot express this: serde reads an
/// explicit JSON null as the outer `None`, collapsing presence
/// into omission. `Supplied` keeps the three states apart —
/// field absent, explicit null, or a typed value — so handlers
/// can refuse untyped input instead of ignoring it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Supplied<T> {
    /// The field was not supplied.
    #[default]
    Absent,
    /// The field was supplied as JSON null.
    Null,
    /// The field was supplied with a typed value.
    Value(T),
}

impl<'de, T> Deserialize<'de> for Supplied<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct SuppliedVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T> de::Visitor<'de> for SuppliedVisitor<T>
        where
            T: Deserialize<'de>,
        {
            type Value = Supplied<T>;

            fn expecting(
                &self,
                formatter: &mut std::fmt::Formatter<'_>,
            ) -> std::fmt::Result {
                formatter.write_str("a value or null")
            }

            fn visit_none<E>(self) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(Supplied::Null)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(Supplied::Null)
            }

            fn visit_some<D>(
                self,
                deserializer: D,
            ) -> Result<Self::Value, D::Error>
            where
                D: Deserializer<'de>,
            {
                T::deserialize(deserializer).map(Supplied::Value)
            }
        }

        deserializer
            .deserialize_option(SuppliedVisitor(std::marker::PhantomData))
    }
}

impl<T> JsonSchema for Supplied<T>
where
    T: JsonSchema,
{
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        T::schema_id()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        T::json_schema(generator)
    }
}

/// Validate target selector for the MCP `validate` tool.
/// Mirrors the CLI `nbspec validate` subcommands; omitted
/// (with no proposal_id) sweeps both collections.
#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum ValidateTargetArg {
    /// Validate one change (requires proposal_id).
    Proposal,
    /// Sweep every change namespace in the notebook.
    Proposals,
    /// Sweep durable artifact documents.
    Artifacts,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidateArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    /// Required with target `proposal`; refused with any other
    /// target or with target omitted.
    #[serde(default)]
    pub proposal_id: Supplied<String>,

    /// Validation target: `proposal`, `proposals`, or
    /// `artifacts`. Omittable, but typed when supplied.
    #[serde(default)]
    pub target: Supplied<ValidateTargetArg>,
}

/// Survey view selector for the MCP `survey` tool. Mirrors the
/// CLI `nbspec survey` subcommands; omitted means `overview`.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq,
)]
#[serde(rename_all = "kebab-case")]
pub enum SurveyViewArg {
    /// Whole-notebook overview (the default view).
    #[default]
    Overview,
    /// Completed proposals from the configured archive directory.
    Archives,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SurveyArgs {
    /// Survey view: `overview` (default) or `archives`.
    /// Omittable, but typed when supplied.
    #[serde(default)]
    pub view: Supplied<SurveyViewArg>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    pub proposal_id: String,

    /// Emits one complete-change unified diff (every rendered
    /// document, plus synthesized tasks) rather than the rendered
    /// file tree, and writes no scratch tree. Matches `nbspec
    /// render --diff`; differential parts show the applied result
    /// through their bound storage format (external parsers launch
    /// only under the trust grant, after whole-operation
    /// preflight; unbound parts refuse the whole diff), and the
    /// diff pipes cleanly into review tooling such as difit.
    #[serde(default)]
    pub diff: bool,
}

fn merge_gate() -> String {
    crate::reviews::MERGE_GATE.to_string()
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    pub proposal_id: String,

    /// Review gate the verdict addresses; defaults to `merge`, the
    /// only slice-1 gate.
    #[serde(default = "merge_gate")]
    pub gate: String,

    /// Verdict value: `approve` or `revise`.
    pub verdict: VerdictValue,

    /// Comment, e.g. a findings note selector. REQUIRED for a revise
    /// verdict; optional for approve. Recorded verbatim.
    #[serde(default)]
    #[schemars(with = "String")]
    pub comment: Option<String>,

    /// Reviewer identity; defaults to Git user.name. An explicit
    /// empty value is refused, never treated as absence.
    #[serde(default)]
    #[schemars(with = "String")]
    pub reviewer: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    pub proposal_id: String,

    /// Overwrites merge targets that drifted since the last merge.
    /// Overrides target-state refusals (drift, unmanaged, foreign
    /// ownership) but never delta incoherence, dangling names, or
    /// non-file occupants. Force adopts an unmanaged surgical base
    /// only with addressable blocks. ADDED collisions against
    /// drifted text resolve delta-wins under force; hash-valid
    /// collisions refuse regardless. Force never bypasses strict.
    #[serde(default)]
    pub force: bool,

    /// Promotes every preflight merge diagnostic (already-removed,
    /// vacuous skips, ignored Purpose, ScenarioDropped drops, ADDED
    /// overwrite notices) to a planning-time refusal before any
    /// target write, archive publication, or namespace retirement.
    /// Retention and status notices stay outside strict scope.
    #[serde(default)]
    pub strict: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportArgs {
    /// Filesystem root to scan for change trees.
    pub root: std::path::PathBuf,

    /// Emit the plan only; do not write notes or archives and do
    /// not delete the source filesystem tree.
    #[serde(default)]
    pub dry_run: bool,

    /// Authorize deletion of the source filesystem tree after a
    /// clean round-trip proof. Refused absent a clean proof.
    #[serde(default)]
    pub delete_original: bool,

    /// Skip active change tree detection (default: detect both).
    /// In v0.3.0 the active execute arm is a no-op; this flag
    /// emits a `Skip` entry instead of a paused `ActiveWrite`
    /// entry for each detected active tree.
    #[serde(default)]
    pub no_active: bool,

    /// Skip legacy archive tree ingestion (default: ingest both).
    #[serde(default)]
    pub no_archives: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportArgs {
    /// Proposal identifier (notebook folder under `proposals/`).
    pub proposal_id: String,

    /// Filesystem directory under which to write the change tree.
    pub target: std::path::PathBuf,

    /// Emit the plan only; do not write the filesystem tree.
    #[serde(default)]
    pub dry_run: bool,

    /// Overwrite an existing `<target>/<change-id>/` filesystem
    /// tree without refusing.
    #[serde(default)]
    pub overwrite: bool,
}
