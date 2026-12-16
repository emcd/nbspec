//! Structure bindings: pairing, storage, and trust resolution.
//!
//! Resolves each document's contract binding, per-side effective
//! storage configurations, durable targets from storage locations
//! templates, and the user-global trust snapshot. Pure resolution:
//! no subprocess ever runs here.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::configuration::confinement_violation;

use super::structures::{
    ArtifactDecl, ContractDecl, PartMode, ProposalPartDecl, StorageRef,
    Structure, StructureError,
};

/// Substitutes `{proposal-id}` and `{artifact-id}` placeholders in a
/// location template. Refuses unresolved tokens (any remaining
/// `{...}`), uncontained destinations, and empty results before any
/// planning.
pub fn substitute_placeholders(
    template: &str,
    proposal_id: &str,
    artifact_id: &str,
) -> Result<String, StructureError> {
    let resolved = template
        .replace("{proposal-id}", proposal_id)
        .replace("{artifact-id}", artifact_id);
    if let Some(token) = find_unresolved_token(&resolved) {
        return Err(StructureError::Invalid(format!(
            "location template {template:?} carries unresolved token {token:?}; \
             only {{proposal-id}} and {{artifact-id}} are bound"
        )));
    }
    if resolved.is_empty() {
        return Err(StructureError::Invalid(format!(
            "location template {template:?} resolves to an empty path"
        )));
    }
    if let Some(detail) = confinement_violation(&resolved) {
        return Err(StructureError::Invalid(format!(
            "resolved location {resolved:?} {detail}"
        )));
    }
    Ok(resolved)
}

fn find_unresolved_token(resolved: &str) -> Option<String> {
    let open = resolved.find('{')?;
    let after = &resolved[open..];
    if let Some(close) = after.find('}') {
        return Some(after[..=close].to_string());
    }
    Some(after.to_string())
}

pub(crate) fn is_kebab_case(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
        && !value.contains('_')
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Parses and validates one structure document.
pub fn parse_structure(content: &str) -> Result<Structure, StructureError> {
    let structure: Structure = toml::from_str(content)?;
    validate_structure(&structure)?;
    Ok(structure)
}

fn validate_structure(structure: &Structure) -> Result<(), StructureError> {
    if !is_kebab_case(&structure.name) {
        return Err(StructureError::Invalid(format!(
            "structure name {:?} is not kebab-case",
            structure.name
        )));
    }
    let mut artifact_ids: HashSet<&str> = HashSet::new();
    for artifact in &structure.artifacts {
        if !is_kebab_case(&artifact.class_id) {
            return Err(StructureError::Invalid(format!(
                "artifact id {:?} is not kebab-case",
                artifact.class_id
            )));
        }
        if !artifact_ids.insert(artifact.class_id.as_str()) {
            return Err(StructureError::Invalid(format!(
                "duplicate artifact id: {}",
                artifact.class_id
            )));
        }
        if let Some(location) = artifact.storage.location.as_deref() {
            // Durable targets need substitution and confinement
            // only: enumeration restrictions (directory placement,
            // filename prefixes) are notebook-only, since durable
            // writes resolve through substitution without walking.
            validate_durable_template(location)?;
            if !location.contains("{artifact-id}") {
                return Err(StructureError::Invalid(format!(
                    "artifact {} storage location names no \
                     {{artifact-id}}: destinations must bind the artifact",
                    artifact.class_id
                )));
            }
        }
        // Explicit storage media must select a backend: artifacts
        // resolve in the repository filesystem; anything else
        // refuses. Absent medium is implicit (filesystem).
        if let Some(medium) = artifact.storage.medium.as_deref()
            && medium != "filesystem"
        {
            return Err(StructureError::Invalid(format!(
                "artifact {} names unsupported storage medium {medium:?}; expected \"filesystem\" or absent",
                artifact.class_id
            )));
        }
        for dependency in &artifact.requires {
            if !structure
                .artifacts
                .iter()
                .any(|other| other.class_id == *dependency)
            {
                return Err(StructureError::Invalid(format!(
                    "artifact {} requires unknown artifact {dependency}",
                    artifact.class_id
                )));
            }
        }
    }
    let mut part_ids: HashSet<&str> = HashSet::new();
    for part in &structure.proposal_parts {
        if !is_kebab_case(&part.class_id) {
            return Err(StructureError::Invalid(format!(
                "proposal-part id {:?} is not kebab-case",
                part.class_id
            )));
        }
        if !part_ids.insert(part.class_id.as_str()) {
            return Err(StructureError::Invalid(format!(
                "duplicate proposal-part id: {}",
                part.class_id
            )));
        }
        let Some(location) = part.storage.location.as_deref() else {
            return Err(StructureError::Invalid(format!(
                "proposal-part {} names no storage location",
                part.class_id
            )));
        };
        validate_template_placeholders(location)?;
        // Deferred template references are form-checked at load
        // (templates/ ships no files in this slice): names must be
        // kebab-case when present.
        if let Some(template) = part.template.as_deref()
            && !is_kebab_case(template)
        {
            return Err(StructureError::Invalid(format!(
                "proposal-part {} names non-kebab-case template {template:?}",
                part.class_id
            )));
        }
        // Explicit storage media must select a backend: notebook
        // parts resolve in the notebook; anything else refuses.
        // Absent medium is implicit (notebook).
        if let Some(medium) = part.storage.medium.as_deref()
            && medium != "notebook"
        {
            return Err(StructureError::Invalid(format!(
                "proposal-part {} names unsupported storage medium {medium:?}; expected \"notebook\" or absent",
                part.class_id
            )));
        }
    }
    let mut contract_ids: HashSet<&str> = HashSet::new();
    for contract in &structure.contracts {
        if !is_kebab_case(&contract.id) {
            return Err(StructureError::Invalid(format!(
                "contract id {:?} is not kebab-case",
                contract.id
            )));
        }
        if !contract_ids.insert(contract.id.as_str()) {
            return Err(StructureError::Invalid(format!(
                "duplicate contract id: {}",
                contract.id
            )));
        }
    }
    for artifact in &structure.artifacts {
        if !contract_ids.contains(artifact.contract.as_str()) {
            return Err(StructureError::Invalid(format!(
                "artifact {} references unknown contract {}",
                artifact.class_id, artifact.contract
            )));
        }
        let source = artifact.source.as_deref().unwrap_or(&artifact.class_id);
        let paired = structure
            .proposal_parts
            .iter()
            .find(|part| part.class_id == source);
        let Some(part) = paired else {
            return Err(StructureError::Invalid(format!(
                "artifact {} names unknown source proposal-part {source}",
                artifact.class_id
            )));
        };
        // Every valid artifact pairs with a proposal part (the source
        // resolved above), so guidance is load-checked here: a paired
        // artifact without instruction would leave its part unauthorable.
        if artifact
            .instruction
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            return Err(StructureError::Invalid(format!(
                "artifact {} declares no authoring instruction; paired \
                 artifacts must declare guidance",
                artifact.class_id
            )));
        }
        // A paired differential without a durable location could never
        // apply: refusing at load beats silently archiving and
        // retiring an unapplied differential.
        if part.mode == PartMode::Differential
            && artifact.storage.location.is_none()
        {
            return Err(StructureError::Invalid(format!(
                "artifact {} pairs a differential part but declares no \
                 storage location; differentials need a durable binding",
                artifact.class_id
            )));
        }
    }
    for part in &structure.proposal_parts {
        if !contract_ids.contains(part.contract.as_str()) {
            return Err(StructureError::Invalid(format!(
                "proposal-part {} references unknown contract {}",
                part.class_id, part.contract
            )));
        }
    }
    // Every differential part needs a durable binding: a differential part
    // no artifact sources can never apply surgically, so it refuses
    // at load rather than silently archiving differentials. Integral
    // parts may stand alone as archive-only content.
    for part in &structure.proposal_parts {
        let sources = structure
            .artifacts
            .iter()
            .filter(|artifact| {
                artifact.source.as_deref().unwrap_or(&artifact.class_id)
                    == part.class_id
            })
            .count();
        // One part binds at most one artifact: shared sources would
        // leave pairing ambiguous.
        if sources > 1 {
            return Err(StructureError::Invalid(format!(
                "proposal-part {} is sourced by {sources} artifacts; at \
                 most one artifact may source a part",
                part.class_id
            )));
        }
        if sources == 0 && part.mode == PartMode::Differential {
            return Err(StructureError::Invalid(format!(
                "proposal-part {} declares differential mode but no \
                 artifact sources it; differentials need a durable binding",
                part.class_id
            )));
        }
    }
    let mut profile_ids: HashSet<&str> = HashSet::new();
    for profile in &structure.storage_profiles {
        if !is_kebab_case(&profile.id) {
            return Err(StructureError::Invalid(format!(
                "storage-profile id {:?} is not kebab-case",
                profile.id
            )));
        }
        if !profile_ids.insert(profile.id.as_str()) {
            return Err(StructureError::Invalid(format!(
                "duplicate storage-profile id: {}",
                profile.id
            )));
        }
        if !is_kebab_case(&profile.driver) {
            return Err(StructureError::Invalid(format!(
                "storage-profile {} names non-kebab-case driver {:?}",
                profile.id, profile.driver
            )));
        }
    }
    for artifact in &structure.artifacts {
        if let Some(profile) = artifact.storage.profile.as_deref()
            && !profile_ids.contains(profile)
        {
            return Err(StructureError::Invalid(format!(
                "artifact {} references unknown storage profile {profile}",
                artifact.class_id
            )));
        }
    }
    for part in &structure.proposal_parts {
        if let Some(profile) = part.storage.profile.as_deref()
            && !profile_ids.contains(profile)
        {
            return Err(StructureError::Invalid(format!(
                "proposal-part {} references unknown storage profile \
                 {profile}",
                part.class_id
            )));
        }
    }
    detect_artifact_cycles(structure)?;
    Ok(())
}

/// Directory portion of a location template: everything up to the
/// last `/`. May contain `{proposal-id}`; never `{artifact-id}`
/// (enforced at load). Empty for root-level fixed notes.
pub fn template_directory(template: &str) -> &str {
    match template.rfind('/') {
        Some(slash) => &template[..slash],
        None => "",
    }
}

/// Filename suffix following the first `{artifact-id}`: for
/// instance `.md`. Empty for fixed-note templates without the
/// placeholder.
pub fn template_suffix(template: &str) -> &str {
    match template.find("{artifact-id}") {
        Some(position) => &template[position + "{artifact-id}".len()..],
        None => "",
    }
}

/// Substitutes `{proposal-id}` in a template-derived notebook
/// segment and checks notebook confinement (relative, no escapes,
/// no backslashes). Directory segments never bind `{artifact-id}`,
/// so a leftover placeholder here is rejected rather than dropped.
pub fn resolve_notebook_segment(
    segment: &str,
    proposal_id: &str,
) -> Result<String, StructureError> {
    if segment.is_empty() {
        return Ok(String::new());
    }
    let resolved = segment.replace("{proposal-id}", proposal_id);
    if resolved.contains('{') {
        return Err(StructureError::Invalid(format!(
            "notebook location {segment:?} has an unbound placeholder \
             after proposal resolution"
        )));
    }
    if let Some(detail) = confinement_violation(&resolved) {
        return Err(StructureError::Invalid(format!(
            "resolved notebook location {resolved:?} {detail}"
        )));
    }
    Ok(resolved)
}

/// Resolves one rendered document's binding: a paired artifact
/// with its source part and shared contract, or an unpaired
/// integral part archiving as content through its own template
/// and contract. Unpaired differential parts cannot occur (refused
/// at load); anything else is unresolvable.
pub fn resolve_doc_binding<'a>(
    structure: &'a Structure,
    artifact_id: &str,
) -> Result<
    (
        Option<&'a ArtifactDecl>,
        &'a ProposalPartDecl,
        &'a ContractDecl,
    ),
    StructureError,
> {
    if let Ok((part, artifact, contract)) =
        resolve_pairing(structure, artifact_id)
    {
        return Ok((Some(artifact), part, contract));
    }
    let part = structure
        .proposal_parts
        .iter()
        .find(|part| part.class_id == artifact_id)
        .ok_or_else(|| {
            StructureError::UnresolvableBinding(format!(
                "artifact {artifact_id} is not declared in structure {}",
                structure.name
            ))
        })?;
    if part.mode != PartMode::Integral {
        return Err(StructureError::UnresolvableBinding(format!(
            "proposal-part {} declares differential mode but no artifact \
             sources it; differentials need a durable binding",
            part.class_id
        )));
    }
    let contract = structure
        .contracts
        .iter()
        .find(|contract| contract.id == part.contract)
        .ok_or_else(|| {
            StructureError::Invalid(format!(
                "contract {} is not declared",
                part.contract
            ))
        })?;
    Ok((None, part, contract))
}

/// Effective storage selection for one proposal part on its own
/// (unpaired archive-only content): the part's profile only.
pub fn resolve_part_storage(
    structure: &Structure,
    part: &ProposalPartDecl,
) -> Result<(Option<String>, HashMap<String, String>), StructureError> {
    resolve_side_storage(structure, &part.storage)
}
/// Effective storage selection for one declaration side: the driver
/// name (when any) plus its merged arguments. A named profile
/// supplies both; explicit per-declaration values beat profile values
/// on conflicts, and an explicit driver that disagrees with the
/// profile driver refuses — the selection must name one driver.
/// Load-time template and dependency validation, kept beside the
/// Validates one notebook location template's static shape:
/// confined to its root (relative, no parent escapes, no backslashes
/// or drive prefixes), non-empty, and only the supported
/// `{proposal-id}` and `{artifact-id}` placeholders. Placeholders
/// expand to relative values, so they never redeem an absolute or
/// escaping literal: those refuse here, not at use.
/// `{artifact-id}` may only appear in the filename portion (never in
/// a directory: instance-scoped directories cannot be enumerated or
/// scaffolded), and a template that names it must live under a
/// non-empty directory — a change-root glob would sweep
/// control-plane notes into the artifact. The filename must start
/// with the placeholder: literal prefixes before it (for example
/// `spec-{artifact-id}.md`) are refused at load, so scaffold,
/// render, and target resolution share one directory-plus-suffix
/// rule instead of disagreeing downstream. Anything else is an
/// unsupported form refused at load rather than dropped silently
/// downstream.
fn validate_template_placeholders(
    template: &str,
) -> Result<(), StructureError> {
    validate_template_tokens(template)?;
    if template.matches("{artifact-id}").count() > 1 {
        return Err(StructureError::Invalid(format!(
            "location template {template:?} binds {{artifact-id}} more \
             than once"
        )));
    }
    if template.contains("{artifact-id}") {
        // Instance files live under a real directory: the filename
        // portion (after the last slash) must bind the artifact, and
        // the directory portion must not — instance directories can
        // be neither enumerated nor scaffolded, and a change-root
        // glob would sweep control-plane notes into the artifact.
        match template.rfind('/') {
            Some(slash) => {
                let (directory, file) = template.split_at(slash + 1);
                if !file.contains("{artifact-id}") {
                    return Err(StructureError::Invalid(format!(
                        "location template {template:?} binds \
                         {{artifact-id}} outside the filename"
                    )));
                }
                if !file.starts_with("{artifact-id}") {
                    return Err(StructureError::Invalid(format!(
                        "location template {template:?} carries a literal \
                         prefix before {{artifact-id}}: notebook templates \
                         must start the filename with {{artifact-id}} so \
                         scaffold, render, and target resolution agree"
                    )));
                }
                if directory[..directory.len() - 1].contains("{artifact-id}") {
                    return Err(StructureError::Invalid(format!(
                        "location template {template:?} binds \
                         {{artifact-id}} in its directory: instance \
                         directories cannot be enumerated"
                    )));
                }
            },
            None => {
                return Err(StructureError::Invalid(format!(
                    "location template {template:?} binds \
                     {{artifact-id}} without a directory: instance \
                     files need a directory"
                )));
            },
        }
    }
    Ok(())
}

/// Validates one durable storage location template: substitution
/// and confinement only. Durable writes resolve through
/// substitution without walking a namespace, so directory placement
/// and filename prefixes — enumeration concerns — are allowed here.
/// Rejects empty, backslash, absolute/escaping, unsupported tokens,
/// and repeated bindings; the required `{artifact-id}` itself is
/// checked by the caller with its artifact-naming diagnostic.
fn validate_durable_template(template: &str) -> Result<(), StructureError> {
    validate_template_tokens(template)?;
    if template.matches("{artifact-id}").count() > 1 {
        return Err(StructureError::Invalid(format!(
            "location template {template:?} binds {{artifact-id}} more \
             than once"
        )));
    }
    Ok(())
}

/// Shared token and confinement shape for location templates:
/// non-empty, no backslash, confined relative literal, only the
/// supported `{proposal-id}` and `{artifact-id}` placeholders.
fn validate_template_tokens(template: &str) -> Result<(), StructureError> {
    if template.is_empty() {
        return Err(StructureError::Invalid(
            "location template is empty".to_string(),
        ));
    }
    if template.contains('\\') {
        return Err(StructureError::Invalid(format!(
            "location template {template:?} contains a backslash"
        )));
    }
    if let Some(detail) = confinement_violation(template) {
        return Err(StructureError::Invalid(format!(
            "location template {template:?} {detail}"
        )));
    }
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open..];
        let Some(close) = after.find('}') else {
            return Err(StructureError::Invalid(format!(
                "location template {template:?} has an unclosed token"
            )));
        };
        let token = &after[..=close];
        if token != "{proposal-id}" && token != "{artifact-id}" {
            return Err(StructureError::Invalid(format!(
                "location template {template:?} names unsupported \
                 placeholder {token:?}: only {{proposal-id}} and \
                 {{artifact-id}} are bound"
            )));
        }
        rest = &after[close + 1..];
    }
    Ok(())
}

fn detect_artifact_cycles(
    structure: &Structure,
) -> Result<(), StructureError> {
    let count = structure.artifacts.len();
    let mut indices: HashMap<&str, usize> = HashMap::new();
    for (index, artifact) in structure.artifacts.iter().enumerate() {
        indices.insert(artifact.class_id.as_str(), index);
    }
    let mut in_degree = vec![0usize; count];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (index, artifact) in structure.artifacts.iter().enumerate() {
        for dependency in &artifact.requires {
            let dependency_index = indices[dependency.as_str()];
            in_degree[index] += 1;
            dependents[dependency_index].push(index);
        }
    }
    let mut queue: Vec<usize> =
        (0..count).filter(|&index| in_degree[index] == 0).collect();
    let mut processed = 0;
    while let Some(index) = queue.pop() {
        processed += 1;
        for &dependent in &dependents[index] {
            in_degree[dependent] -= 1;
            if in_degree[dependent] == 0 {
                queue.push(dependent);
            }
        }
    }
    if processed != count {
        return Err(StructureError::Invalid(
            "dependency cycle among artifacts".to_string(),
        ));
    }
    Ok(())
}

fn resolve_side_storage(
    structure: &Structure,
    storage: &StorageRef,
) -> Result<(Option<String>, HashMap<String, String>), StructureError> {
    let Some(profile_name) = storage.profile.as_deref() else {
        return Ok((None, HashMap::new()));
    };
    let profile = structure
        .storage_profiles
        .iter()
        .find(|profile| profile.id == profile_name)
        .ok_or_else(|| {
            StructureError::Invalid(format!(
                "unknown storage profile {profile_name}"
            ))
        })?;
    Ok((Some(profile.driver.clone()), profile.arguments.clone()))
}

/// Effective storage selection for one bound artifact: the driver
/// name (when any) plus its profile arguments.
pub fn resolve_artifact_storage(
    structure: &Structure,
    artifact: &ArtifactDecl,
) -> Result<(Option<String>, HashMap<String, String>), StructureError> {
    resolve_side_storage(structure, &artifact.storage)
}

/// Resolves the contract binding for one artifact through its
/// declared `source` proposal part. Pairing requires one shared
/// contract: differing contracts refuse as a mismatched pairing
/// before any write, and merged-output validation is owned by the
/// artifact side in all cases. The part is found through the
/// artifact's declared source, never by id coincidence.
pub fn resolve_pairing<'a>(
    structure: &'a Structure,
    artifact_id: &str,
) -> Result<
    (&'a ProposalPartDecl, &'a ArtifactDecl, &'a ContractDecl),
    StructureError,
> {
    let artifact = structure
        .artifacts
        .iter()
        .find(|artifact| artifact.class_id == artifact_id)
        .ok_or_else(|| {
            StructureError::UnresolvableBinding(format!(
                "artifact {artifact_id} is not declared in structure {}",
                structure.name
            ))
        })?;
    let source = artifact.source.as_deref().unwrap_or(&artifact.class_id);
    let part = structure
        .proposal_parts
        .iter()
        .find(|part| part.class_id == source)
        .ok_or_else(|| {
            StructureError::UnresolvableBinding(format!(
                "proposal-part {source} paired from artifact \
                 {artifact_id} is not declared in structure {}",
                structure.name
            ))
        })?;
    if part.contract != artifact.contract {
        return Err(StructureError::MismatchedPairing(format!(
            "proposal-part {} references contract {} but artifact \
             {artifact_id} references contract {}; pairing requires one \
             shared contract",
            part.class_id, part.contract, artifact.contract
        )));
    }
    let contract = structure
        .contracts
        .iter()
        .find(|contract| contract.id == artifact.contract)
        .ok_or_else(|| {
            StructureError::Invalid(format!(
                "contract {} is not declared",
                artifact.contract
            ))
        })?;
    Ok((part, artifact, contract))
}

/// Reports the declared application mode for one artifact's binding:
/// the paired proposal part's mode. Planning never sniffs content.
pub fn part_mode(
    structure: &Structure,
    artifact_id: &str,
) -> Result<PartMode, StructureError> {
    resolve_pairing(structure, artifact_id).map(|(part, _, _)| part.mode)
}

/// Resolves one document's durable target from its binding: the
/// artifact storage location with `{proposal-id}` bound to the
/// change id and `{artifact-id}` bound to the document's
/// artifact-relative stem. The stem inverts the notebook-side tree
/// path through the part storage location (substituted directory
/// prefix and declared filename suffix); the durable location then
/// resolves with that stem. The resolved location must stay
/// confined; placeholder-bearing templates are checked here against
/// real values rather than at load.
pub fn resolve_artifact_target(
    structure: &Structure,
    artifact_id: &str,
    proposal_id: &str,
    tree_path: &str,
) -> Result<String, StructureError> {
    let (part, artifact, _) = resolve_pairing(structure, artifact_id)?;
    let template = artifact.storage.location.as_deref().ok_or_else(|| {
        StructureError::UnresolvableBinding(format!(
            "artifact {artifact_id} declares no storage location"
        ))
    })?;
    let part_location = part.storage.location.as_deref().ok_or_else(|| {
        StructureError::Invalid(format!(
            "proposal-part {} names no storage location",
            part.class_id
        ))
    })?;
    // Templates without an `{artifact-id}` placeholder resolve
    // directly; others bind the tree path's artifact-relative stem
    // between the part location's directory prefix and filename
    // suffix.
    let stem = if template.contains("{artifact-id}") {
        let raw_prefix =
            part_location.split("{artifact-id}").next().unwrap_or("");
        let prefix = raw_prefix.replace("{proposal-id}", proposal_id);
        let suffix = template_suffix(part_location)
            .replace("{proposal-id}", proposal_id);
        tree_path
            .strip_prefix(prefix.as_str())
            .and_then(|rest| rest.strip_suffix(suffix.as_str()))
            .ok_or_else(|| {
                StructureError::UnresolvableBinding(format!(
                    "tree path {tree_path:?} does not resolve under part {} \
                     location {:?}",
                    part.class_id, part_location
                ))
            })?
    } else {
        ""
    };
    let resolved = substitute_placeholders(template, proposal_id, stem)?;
    if let Some(detail) = confinement_violation(&resolved) {
        return Err(StructureError::Invalid(format!(
            "resolved location {resolved:?} {detail}"
        )));
    }
    Ok(resolved)
}

/// Checks a delta address against its contract: a delta naming a
/// section the applicable contract does not declare refuses with a
/// dangling-address diagnostic and writes nothing. Structural-only
/// contracts with an empty allowlist accept any structurally parsed
/// unit (the parser is the authority); contracts with a non-empty
/// allowlist restrict addresses to the declared sections.
pub fn check_address_against_contract(
    contract: &ContractDecl,
    address: &str,
) -> Result<(), StructureError> {
    if contract.arguments.accept.is_empty() {
        return Ok(());
    }
    let wanted = address.to_lowercase();
    if contract
        .arguments
        .accept
        .iter()
        .any(|allowed| allowed.to_lowercase() == wanted)
    {
        return Ok(());
    }
    Err(StructureError::DanglingAddress(format!(
        "delta addresses section {address:?} which contract {} does not \
         declare (allowed: {})",
        contract.id,
        contract.arguments.accept.join(", ")
    )))
}

/// Effective trust decision for one run. The user-global allowlist
/// authorizes the canonical project identity; project configuration
/// selects executables and arguments but never grants trust to
/// itself. The snapshot governs the whole run; live revocation is
/// deferred, not specified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustSnapshot {
    /// Whether the canonical project identity was granted at preflight.
    pub granted: bool,
    /// Canonical project root the grant was checked against.
    pub project_root: PathBuf,
}

/// Snapshots the user-global grant for the canonical project
/// identity before any extension launch. Project-local trust lists
/// are ignored: only the user-global allowlist grants.
pub fn snapshot_trust(
    trusted_projects: &[PathBuf],
    project_root: &std::path::Path,
) -> TrustSnapshot {
    fn canonical(path: &std::path::Path) -> PathBuf {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    }
    let root = canonical(project_root);
    let granted = trusted_projects
        .iter()
        .any(|allowed| canonical(allowed) == root);
    TrustSnapshot {
        granted,
        project_root: root,
    }
}
