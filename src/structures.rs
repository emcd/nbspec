//! Section manifests and document-kind templates: structures as binder.
//!
//! Replaces the workflow schema mechanism (`schemata`) with structure
//! declarations. A structure binds artifact-side declarations (durable
//! documents in the repository) to proposal-side declarations (delta or
//! carried notes in the notebook) through named content contracts.
//!
//! Vocabulary: storage format names how bytes parse (MIME-typed slot),
//! content interpretation names what a document means, and a contract
//! binds one interpretation to validation (structural-only checks, or
//! structural checks plus one external validator with configuration).
//! File paths resolve from bindings; block addresses resolve from
//! contracts. Neither side names the other side's paths.
//!
//! Layout: `structures/` holds one file per structure (filename is the
//! id) with `[[artifacts]]`, `[[proposal-parts]]`, `[[contracts]]`,
//! and `[[storage-profiles]]` tables; `templates/` holds content
//! files (none ship in this slice); `validators.toml` and
//! `storage-drivers.toml` are flat registries.
//! All TOML keys are kebab-case throughout.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::Deserialize;
use thiserror::Error;

use super::structure_binding::is_kebab_case;
pub use super::structure_binding::parse_structure;

/// Name of the embedded default structure. New changes record this
/// name; it resolves without any configuration file.
pub const STRUCTURE_NAME_DEFAULT: &str = "nbspec-default";

/// Declared application mode for one side of a binding. Planning never
/// sniffs content to decide: mode is declared per part, artifacts are
/// always integral.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum PartMode {
    /// Carried as content (an abstract or summary): archives or
    /// materializes whole, never applies surgically.
    Integral,
    /// Applied surgically through the normal merge path.
    Differential,
}

/// One artifact-side declaration: a durable document class in the
/// repository. Declares its own storage location, profile,
/// interpretation, and paired proposal part — never a proposal-side
/// location.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactDecl {
    /// Artifact class id (design, specification — not an instance id).
    #[serde(rename = "class-id")]
    pub class_id: String,
    /// Paired proposal-part class id (the `source` the artifact is
    /// created or modified from). Defaults to the artifact's own id;
    /// the pairing is declared data here, never inferred by callers.
    #[serde(default)]
    pub source: Option<String>,
    /// Storage indirection: named profile plus durable location
    /// (see `[[storage-profiles]]`). A missing location means
    /// archive-only: the document archives without persisting.
    #[serde(default)]
    pub storage: StorageRef,
    /// Content contract id (interpretation plus validation).
    pub contract: String,
    /// Artifact ids that must be authored first.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Whether a change must author this artifact to pass validation.
    /// Defaults to optional; the default structure marks proposal and
    /// specifications required.
    #[serde(default)]
    pub required: bool,
    /// Whether the artifact may be omitted from a change (default
    /// closed: omission refuses unless explicitly allowed here).
    #[serde(default)]
    pub omissible: bool,
    /// Authoring guidance surfaced to agents.
    #[serde(default)]
    pub instruction: Option<String>,
    /// Human-readable summary.
    #[serde(default)]
    pub description: Option<String>,
}

/// One proposal-side declaration: a delta or carried note class in
/// the notebook. Declares its own storage location, profile,
/// interpretation, and mode — never a filesystem destination.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalPartDecl {
    /// Proposal-part class id (the `source` an artifact is created or
    /// modified from).
    #[serde(rename = "class-id")]
    pub class_id: String,
    /// Declared application mode: integral (carried as content)
    /// or differential (applied surgically).
    #[serde(default = "default_part_mode")]
    pub mode: PartMode,
    /// Storage indirection: named profile plus notebook location.
    #[serde(default)]
    pub storage: StorageRef,
    /// Content template name under `templates/` (none ship in this
    /// slice); resolved for scaffolding guidance only.
    #[serde(default)]
    pub template: Option<String>,
    /// Content contract id shared with the paired artifact side.
    pub contract: String,
    /// Whether this part may be omitted (default closed).
    #[serde(default)]
    pub omissible: bool,
}

fn default_part_mode() -> PartMode {
    PartMode::Integral
}

/// One storage-side reference: named profile plus location template.
/// Declared per artifact and per part under their `[storage]` tables.
/// The profile bundles the driver with its arguments; the location
/// binds `{proposal-id}` and `{artifact-id}` placeholders. Medium is
/// implicit (filesystem for artifacts, notebook for parts) unless
/// stated.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageRef {
    /// Named storage profile id (see `[[storage-profiles]]`).
    /// `None` selects native handling.
    #[serde(default)]
    pub profile: Option<String>,
    /// Location template with `{proposal-id}` and `{artifact-id}`
    /// placeholders. `None` on the artifact side means archive-only.
    #[serde(default)]
    pub location: Option<String>,
    /// Storage medium (implicit default when absent; accepted for
    /// forward compatibility with the ideas note).
    #[serde(default)]
    pub medium: Option<String>,
}

/// One named storage profile: a reusable driver bundle. Profiles
/// name the parser driver and its arguments once; artifacts and
/// parts reference them instead of repeating driver configuration.
/// Profiles list availability of named configurations only — the
/// driver itself must still be registered, and execution still
/// requires the user-global grant. Argument values coerce to
/// strings (so the ideas sketch `heading-level = 2` reads as
/// `"2"`); effective invocations render them as `--key=value`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageProfileDecl {
    /// Profile id, referenced by `[storage]` profile fields.
    pub id: String,
    /// Parser driver name (must name a registered parser).
    pub driver: String,
    /// Driver arguments (profile-only; declarations name a profile,
    /// never driver arguments directly).
    #[serde(default, deserialize_with = "deserialize_string_map")]
    pub arguments: HashMap<String, String>,
}

/// One named content contract: an interpretation made checkable.
/// Structural-only contracts need no subprocess and no trust grant;
/// external contracts name one validator plus its configuration and
/// run through the single subprocess protocol under the grant.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractDecl {
    /// Contract id (the interpretation-contract binding).
    pub id: String,
    /// Human-readable interpretation name (the slot, never an
    /// occupant list). Optional: contracts name no shipped occupant;
    /// specific interpretations ship in follow-ups.
    #[serde(default)]
    pub interpretation: String,
    /// External validator name when present; absent means
    /// structural-only (native structural checks, no subprocess).
    #[serde(default)]
    pub validator: Option<String>,
    /// Contract arguments: required and accepted sections plus any
    /// additional validator configuration. Only documented invocation
    /// arguments cross into a subprocess.
    #[serde(default)]
    pub arguments: ContractArguments,
    /// Default severity for findings under this contract.
    #[serde(default = "default_severity")]
    pub severity: String,
}

/// Contract arguments table: `require` names sections that must
/// appear, `accept` names sections that may be addressed, and any
/// additional keys carry validator-specific configuration. Extra
/// values coerce to strings (numeric/boolean literals read as their
/// text form).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractArguments {
    /// Sections that must appear in validated documents.
    #[serde(default)]
    pub require: Vec<String>,
    /// Sections that may be addressed (empty means the contract
    /// declares no addressable block kinds beyond structural units).
    #[serde(default)]
    pub accept: Vec<String>,
    /// Additional validator configuration (stays native-side; only
    /// documented invocation arguments cross into a subprocess).
    #[serde(
        default,
        flatten,
        deserialize_with = "deserialize_string_map_flatten"
    )]
    pub extra: HashMap<String, String>,
}

/// Coercible scalar for string-valued argument maps: TOML permits
/// numeric and boolean literals where the ideas sketch writes
/// `heading-level = 2`; they read as their text form.
#[derive(Deserialize)]
#[serde(untagged)]
enum StringCoercible {
    String(String),
    Integer(i64),
    Float(f64),
    Bool(bool),
}

impl From<StringCoercible> for String {
    fn from(value: StringCoercible) -> Self {
        match value {
            StringCoercible::String(text) => text,
            StringCoercible::Integer(number) => number.to_string(),
            StringCoercible::Float(number) => number.to_string(),
            StringCoercible::Bool(flag) => flag.to_string(),
        }
    }
}

fn deserialize_string_map<'de, D>(
    deserializer: D,
) -> Result<HashMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw: HashMap<String, StringCoercible> =
        HashMap::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .map(|(key, value)| (key, String::from(value)))
        .collect())
}

fn deserialize_string_map_flatten<'de, D>(
    deserializer: D,
) -> Result<HashMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_string_map(deserializer)
}

fn default_severity() -> String {
    "advisory".to_string()
}

/// One structure: the single binding site governing each artifact's
/// paths, dependencies, and targets. Exactly one declaration governs
/// each artifact, with no second declaration to contradict it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Structure {
    /// Structure id (the slugified filename).
    pub name: String,
    /// Structure format version.
    pub version: u32,
    /// Human-readable summary.
    #[serde(default)]
    pub description: String,
    /// Artifact-side inventory in declaration order.
    #[serde(default)]
    pub artifacts: Vec<ArtifactDecl>,
    /// Proposal-side declarations.
    #[serde(default, rename = "proposal-parts")]
    pub proposal_parts: Vec<ProposalPartDecl>,
    /// Named content contracts reusable across projects.
    #[serde(default)]
    pub contracts: Vec<ContractDecl>,
    /// Named storage profiles reusable across artifacts and parts.
    #[serde(default, rename = "storage-profiles")]
    pub storage_profiles: Vec<StorageProfileDecl>,
}

/// One flat registry entry: an available executable (validators list
/// validators, storage drivers list parsers). Registries list
/// availability only; they never grant trust.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryEntry {
    /// Registered name referenced by structures.
    pub name: String,
    /// Program plus arguments; documents travel over stdin.
    #[serde(default)]
    pub command: Vec<String>,
}

/// Errors from structure parsing, resolution, and binding.
#[derive(Debug, Error)]
pub enum StructureError {
    #[error("structure not found: {0}")]
    NotFound(String),

    #[error("structure parse failure: {0}")]
    Parse(#[from] toml::de::Error),

    #[error("structure invalid: {0}")]
    Invalid(String),

    #[error("binding unresolvable: {0}")]
    UnresolvableBinding(String),

    #[error("mismatched pairing: {0}")]
    MismatchedPairing(String),

    #[error("dangling address: {0}")]
    DanglingAddress(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

// ── embedded default structure ────

const STRUCTURE_TOML_DEFAULT: &str =
    include_str!("../data/structures/default.toml");

static STRUCTURE_DEFAULT: LazyLock<Structure> = LazyLock::new(|| {
    parse_structure(STRUCTURE_TOML_DEFAULT)
        .expect("embedded default structure is valid")
});

/// Returns the embedded default structure: the nbspec-default
/// artifact set (proposal, specifications, designs, decisions) with
/// identical behavior to the original workflow, proven with
/// structural-only contracts only.
pub fn default_structure() -> Structure {
    STRUCTURE_DEFAULT.clone()
}

/// Resolves the structure for a change: an explicit name, then the
/// project configuration, then the embedded default. Unknown persisted
/// names refuse with a diagnostic naming the name, before any
/// planning. Named structures load from one file per structure,
/// `structures/<name>.toml` under the resolved project configuration
/// directory, where the filename stem is the id.
pub fn resolve_structure(
    explicit: Option<&str>,
    configuration: &crate::configuration::Configuration,
) -> Result<Structure, StructureError> {
    let name = explicit
        .or(configuration.schema.as_deref())
        .unwrap_or(STRUCTURE_NAME_DEFAULT);
    // The selector becomes a filesystem name: reject anything that is
    // not a plain kebab-case id before joining or reading, so the
    // checked file's internal name is never the boundary.
    if !is_kebab_case(name) {
        return Err(StructureError::Invalid(format!(
            "invalid structure selector {name:?}: expected kebab-case"
        )));
    }
    if name == STRUCTURE_NAME_DEFAULT {
        return Ok(default_structure());
    }
    let path = configuration
        .project_directory
        .join("structures")
        .join(format!("{name}.toml"));
    if !path.is_file() {
        return Err(StructureError::NotFound(name.to_string()));
    }
    let content = std::fs::read_to_string(&path)?;
    let structure = parse_structure(&content)?;
    // The filename is the id: a name mismatch means the binding site
    // is ambiguous, so refuse rather than guess.
    if structure.name != name {
        return Err(StructureError::Invalid(format!(
            "structure file names {:?} but lives at {name}.toml",
            structure.name
        )));
    }
    Ok(structure)
}

/// Parses a flat registry document (`validators.toml`,
/// `storage-drivers.toml`): one `[[entries]]` table per available
/// executable. Registries list availability only and never grant.
pub fn parse_registry(
    content: &str,
) -> Result<Vec<RegistryEntry>, StructureError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RegistryDocument {
        #[serde(default)]
        entries: Vec<RegistryEntry>,
    }
    let document: RegistryDocument = toml::from_str(content)?;
    let mut seen: HashSet<&str> = HashSet::new();
    for entry in &document.entries {
        if !is_kebab_case(&entry.name) {
            return Err(StructureError::Invalid(format!(
                "registry entry {:?} is not kebab-case",
                entry.name
            )));
        }
        if !seen.insert(entry.name.as_str()) {
            return Err(StructureError::Invalid(format!(
                "duplicate registry entry: {}",
                entry.name
            )));
        }
    }
    Ok(document.entries)
}
