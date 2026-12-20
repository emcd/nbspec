//! Layered nbspec configuration.
//!
//! Settings are TOML and layer, lowest to highest precedence: embedded
//! defaults, the user-global settings file (`general.toml` under the
//! platform configuration directory, e.g. `~/.config/nbspec/` on XDG
//! systems), and the per-project settings file
//! (`.auxiliary/configuration/nbspec/general.toml` by default). The
//! per-project directory is relocatable via the `NBSPEC_CONFIG_DIR`
//! environment variable or the user-global
//! `project_configuration_directory` setting; relative paths resolve
//! against the project root. Named structures live beside the project
//! settings under `structures/<name>.toml` (one file per structure,
//! filename is the id). Missing files yield
//! defaults; unknown keys are ignored for forward compatibility.
//!
//! Directory resolution is [`approots`]-backed: relative project roots
//! are absolutized against the current directory at this boundary, the
//! global file comes from a user-tier-only resolver chain (site tier
//! supplies nothing to the global layer), the `NBSPEC_CONFIG_DIR`
//! override is validated from one captured environment snapshot, and
//! the default is the local root composition. Per-value
//! `project.or(global)` merge and archive confinement stay nbspec-owned.

use std::path::{Path, PathBuf};

use approots::{
    DirectoryClass, EntrySource, Environment, LocalStructure, Provenance,
    ResolutionError, ResolvedRoot, Resolver, ResolverEntry, local_root,
};
use serde::Deserialize;
use thiserror::Error;

/// Default repository-relative directory holding nbspec configuration.
pub const PROJECT_CONFIGURATION_DIR_DEFAULT: &str =
    ".auxiliary/configuration/nbspec";

/// Environment variable relocating the per-project configuration
/// directory.
pub const CONFIGURATION_DIR_ENV: &str = "NBSPEC_CONFIG_DIR";

/// Settings file name at every layer.
pub const SETTINGS_FILE: &str = "general.toml";

/// Default repository-relative directory receiving change archives.
pub const ARCHIVE_DIR_DEFAULT: &str = "documentation/archives";

/// Errors from configuration loading.
#[derive(Debug, Error)]
pub enum ConfigurationError {
    #[error("configuration parse failure: {0}")]
    Parse(#[from] toml::de::Error),

    #[error("configuration invalid: {0}")]
    Invalid(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("configuration location failure: {0}")]
    Location(#[from] approots::ResolutionError),
}

/// Reports why a path would escape its confining root, or `None`
/// for confined relative paths. Shared by configuration and schema
/// validation for every path that anchors a repository or scratch
/// write: rejects empty, absolute, parent-directory,
/// current-directory, backslash, and drive-prefixed values.
pub(crate) fn confinement_violation(path: &str) -> Option<&'static str> {
    if path.is_empty() {
        return Some("is empty");
    }
    if path.contains('\\') {
        return Some("contains a backslash");
    }
    let parsed = Path::new(path);
    if parsed.is_absolute() || path.starts_with('/') {
        return Some("is absolute; paths must stay inside their root");
    }
    for component in parsed.components() {
        match component {
            std::path::Component::Normal(_) => {},
            std::path::Component::ParentDir => {
                return Some("contains a parent-directory component");
            },
            std::path::Component::CurDir => {
                return Some("contains a current-directory component");
            },
            std::path::Component::RootDir
            | std::path::Component::Prefix(_) => {
                return Some("is absolute; paths must stay inside their root");
            },
        }
    }
    // Reject Windows drive prefixes even when parsing on Unix, where
    // "c:" is a normal component.
    if path.split('/').any(|segment| segment.contains(':')) {
        return Some("contains a drive or scheme prefix");
    }
    None
}

/// One user-registered third-party extension: a name plus the
/// program and arguments nbspec spawns over stdio. Registration
/// lives in user-controlled configuration only; authored proposal
/// content never selects executables.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ExtensionRegistration {
    /// Extension name for diagnostics and registration lookup.
    #[serde(default)]
    pub name: String,
    /// Program plus arguments; documents travel over stdin.
    #[serde(default)]
    pub command: Vec<String>,
}

/// Raw contents of one `general.toml` settings file.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SettingsDocument {
    /// Structure name for changes that do not name one in their
    /// meta note.
    #[serde(default)]
    pub schema: Option<String>,

    /// Per-project configuration directory. Meaningful in the
    /// user-global file; relative paths resolve against the project
    /// root.
    #[serde(default)]
    pub project_configuration_directory: Option<PathBuf>,

    /// Scratch directory for rendered change trees. Relative paths
    /// resolve against the project root; unset selects the platform
    /// cache directory.
    #[serde(default)]
    pub scratch_directory: Option<PathBuf>,

    /// Whether merge writes a change archive (default: enabled).
    #[serde(default)]
    pub archives: Option<bool>,

    /// Directory receiving merge-time change archives. Relative
    /// paths are repository-relative.
    #[serde(default)]
    pub archive_directory: Option<PathBuf>,

    /// Explicitly authorized projects whose repository-local
    /// registry entries may run. Honored ONLY from user-global
    /// settings: a repository must never self-authorize its own
    /// executables. Empty by default.
    #[serde(default)]
    pub trusted_projects: Vec<PathBuf>,
}

/// Resolved configuration after layering.
#[derive(Clone, Debug)]
pub struct Configuration {
    /// Structure name for changes that do not name one. `None`
    /// selects the embedded default structure.
    pub schema: Option<String>,

    /// Project configuration directory holding the settings file,
    /// the `structures/` subdirectory, and the flat registries.
    pub project_directory: PathBuf,

    /// Scratch directory for rendered change trees. `None` selects
    /// the platform cache directory.
    pub scratch_directory: Option<PathBuf>,

    /// Whether merge writes a change archive.
    pub archives: bool,

    /// Directory receiving merge-time change archives. Relative
    /// paths are repository-relative.
    pub archive_directory: PathBuf,

    /// Explicitly authorized projects whose repository-local
    /// registry entries may run. Sourced ONLY from user-global
    /// settings: a repository must never self-authorize. Compared by
    /// canonicalized absolute path; empty by default.
    pub trusted_projects: Vec<PathBuf>,

    /// The one resolved user-global directory (when a user-tier
    /// root resolves) that settings, registries, and the trust
    /// allowlist all derive from within an operation. `None`
    /// when no user-tier root resolves (site tier never supplies
    /// this layer).
    pub global_directory: Option<PathBuf>,
}

/// Legacy `directories::ProjectDirs::from("", "", "nbspec")` layout
/// segments beneath the approots platform root. Only Windows nests an
/// extra class word (`config` for settings, `cache` for renders);
/// Linux and macOS address the application directory directly.
/// Preserved verbatim: existing user files must not move silently.
#[cfg(windows)]
const PLATFORM_CONFIG_SUFFIX: &[&str] = &["config", SETTINGS_FILE];
#[cfg(not(windows))]
const PLATFORM_CONFIG_SUFFIX: &[&str] = &[SETTINGS_FILE];

/// State of the declared configuration-directory environment
/// variable within one captured environment snapshot. Only the
/// state is derived by nbspec code: the value itself is consumed
/// by the declared-only resolver from the same snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclaredEnv {
    /// The variable is absent from the capture.
    Absent,
    /// The variable is present with an empty value.
    Empty,
    /// The variable is present with a non-empty value.
    Present,
}

/// Derives the declared-variable state from one captured
/// environment snapshot using only public snapshot operations
/// (equality against `without(name)` clones; the snapshot getter
/// is crate-private upstream). Names match case-sensitively on
/// every platform under snapshot semantics, including Windows.
pub fn declared_env_state(snapshot: &Environment, name: &str) -> DeclaredEnv {
    let stripped = snapshot.clone().without(name);
    if stripped == *snapshot {
        DeclaredEnv::Absent
    } else if stripped.with(name, std::ffi::OsString::new()) == *snapshot {
        DeclaredEnv::Empty
    } else {
        DeclaredEnv::Present
    }
}

/// Loads layered configuration for a project: the user-global settings
/// file, the `NBSPEC_CONFIG_DIR` environment override, and the
/// per-project settings file.
///
/// The process environment is captured once as a caller-supplied
/// snapshot; the declared variable's state is derived from that
/// capture and the same snapshot is passed through
/// [`resolve_configuration`], which itself never touches ambient
/// environment — injected inputs stay deterministic. A
/// set-but-empty declared variable refuses on every root shape.
/// The user-global root resolves through a user-tier-only chain
/// with live-provider derivation (no snapshot assigned), and that
/// one bound root drives the settings document, registries, and
/// trust allowlist for the operation.
///
/// # Errors
///
/// Returns [`ConfigurationError::Parse`] for malformed TOML,
/// [`ConfigurationError::Location`] for unresolvable locations, and
/// [`ConfigurationError::Io`] for unreadable files.
pub fn load_configuration(
    project_root: &Path,
) -> Result<Configuration, ConfigurationError> {
    // Absolutize before any approots resolution (spec order).
    let project_root = std::path::absolute(project_root)?;
    let snapshot = Environment::from_process();
    let global_root = user_global_root();
    let global = match global_settings_path(global_root.as_ref()) {
        Some(path) => load_settings_document(&path)?,
        None => SettingsDocument::default(),
    };
    let global_directory = global_root
        .as_ref()
        .and_then(|root| settings_directory(root, PLATFORM_CONFIG_SUFFIX));
    resolve_configuration(&project_root, global, &snapshot, global_directory)
}

/// Projects a resolved global root to its settings directory:
/// the parent of the settings file joined through validated
/// appendages. On Windows the suffix nests under `config/`, so
/// registries and grants bind beside the settings file, never
/// one level up at the unsuffixed root.
pub fn settings_directory(
    root: &ResolvedRoot,
    suffix: &[&str],
) -> Option<PathBuf> {
    let settings = root.join(suffix).ok()?;
    settings.path.parent().map(Path::to_path_buf)
}

/// Resolves the user-global root through a chain containing only
/// the user-directory entry, with live-provider derivation (no
/// assigned snapshot): site-tier platform resolution can never
/// supply the global layer, and existing user settings sources
/// (passwd-database and known-folder fallbacks) are preserved.
fn user_global_root() -> Option<ResolvedRoot> {
    user_global_root_with_environment(None)
}

/// The user-global root resolution with an optional supplied
/// environment. Production passes `None` (live-provider
/// derivation); tests inject a snapshot to simulate tier
/// layouts deterministically.
fn user_global_root_with_environment(
    environment: Option<&Environment>,
) -> Option<ResolvedRoot> {
    let mut resolver =
        Resolver::new("nbspec").ok()?.assign_resolver_entries(vec![
            ResolverEntry::new(EntrySource::UserDirectory),
        ]);
    if let Some(environment) = environment {
        resolver = resolver.assign_environment(environment.clone());
    }
    resolver
        .resolve(DirectoryClass::Configuration, None, None)
        .ok()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn simulated_site_tier_supplies_no_user_global_root() {
        let base = std::env::temp_dir()
            .join(format!("nbspec-user-root-pin-{}", std::process::id()));
        let user_home = base.join("home");
        let site_dirs = base.join("site");
        std::fs::create_dir_all(&user_home).unwrap();
        std::fs::create_dir_all(&site_dirs).unwrap();
        // Root-selection pin only (settings/registries/grants
        // end-to-end pins live in tests/config_env.rs). Site-only
        // layout: no user config home in the snapshot, site dirs
        // offering a global file — chain omits site.
        let site_only = Environment::empty()
            .with("XDG_CONFIG_DIRS", site_dirs.to_string_lossy().into_owned());
        assert_eq!(user_global_root_with_environment(Some(&site_only)), None);
        // User tier present: resolves under the user home, never
        // the site dirs.
        let with_user = site_only.with(
            "XDG_CONFIG_HOME",
            user_home.join(".config").to_string_lossy().into_owned(),
        );
        let root = user_global_root_with_environment(Some(&with_user))
            .expect("user root resolves");
        assert_eq!(root.path, user_home.join(".config").join("nbspec"));
        assert_eq!(root.provenance, Provenance::SysvarUserDirectory);
        std::fs::remove_dir_all(&base).unwrap();
    }
}

/// Layers configuration sources into a resolved [`Configuration`].
/// Exposed so tests can inject the user-global document and
/// environment override explicitly.
///
/// This function never reads ambient environment: production passes
/// the one captured snapshot and its derived declared state in,
/// tests pass explicit snapshots/states. Relative project roots
/// are absolutized against the current directory first, so one
/// approots-backed path serves every root shape; a set-but-empty
/// declared variable refuses here as well as at capture time.
/// Precedence is explicit override, then file setting, then the
/// conventional local default.
///
/// # Errors
///
/// Returns [`ConfigurationError::Parse`] for malformed TOML,
/// [`ConfigurationError::Location`] for unresolvable locations,
/// [`ConfigurationError::Io`] for unreadable files, and
/// [`ConfigurationError::Invalid`] for an `archive_directory` that
/// would escape the repository.
pub fn resolve_configuration(
    project_root: &Path,
    global: SettingsDocument,
    snapshot: &Environment,
    global_directory: Option<PathBuf>,
) -> Result<Configuration, ConfigurationError> {
    let project_root = std::path::absolute(project_root)?;
    // State is derived here from the one snapshot, so tier
    // selection and validation can never disagree.
    let declared = declared_env_state(snapshot, CONFIGURATION_DIR_ENV);
    if declared == DeclaredEnv::Empty {
        return Err(ResolutionError::EmptyPath.into());
    }
    let directory =
        resolve_project_directory(&project_root, &global, snapshot, declared)?;
    let project = load_settings_document(&directory.join(SETTINGS_FILE))?;
    let scratch_directory = project
        .scratch_directory
        .or(global.scratch_directory)
        .map(|scratch| {
            if scratch.is_absolute() {
                scratch
            } else {
                project_root.join(scratch)
            }
        });
    let archive_directory = project
        .archive_directory
        .or(global.archive_directory)
        .unwrap_or_else(|| PathBuf::from(ARCHIVE_DIR_DEFAULT));
    // Archives are documented as repository-resident (and LFS
    // candidates), so the directory must stay inside the repository —
    // the same confinement schema paths receive. The scratch
    // directory is exempt by design: its default already lives
    // outside the repository, in the platform temporary root.
    if let Some(detail) =
        confinement_violation(&archive_directory.to_string_lossy())
    {
        return Err(ConfigurationError::Invalid(format!(
            "archive_directory {archive_directory:?} {detail}"
        )));
    }
    Ok(Configuration {
        schema: project.schema.or(global.schema),
        project_directory: directory,
        scratch_directory,
        archives: project.archives.or(global.archives).unwrap_or(true),
        archive_directory,
        // Sourced ONLY from the user-global file: a repository
        // must never self-authorize its own executables. The
        // project-layer value is ignored entirely.
        trusted_projects: global.trusted_projects,
        global_directory,
    })
}

/// Resolves the project configuration directory: declared
/// environment (from the one snapshot, validated by the resolver
/// at reach), then the user-global file setting (explicit tier),
/// then the conventional local composition. The root is already
/// absolutized by the caller.
fn resolve_project_directory(
    project_root: &Path,
    global: &SettingsDocument,
    snapshot: &Environment,
    declared: DeclaredEnv,
) -> Result<PathBuf, ConfigurationError> {
    if declared == DeclaredEnv::Present {
        // Declared-only chain: no platform fallback can mask a
        // present declared value, and the resolver consumes the
        // same snapshot the state was derived from.
        let resolver = Resolver::new("nbspec")?
            .env_directory(
                DirectoryClass::Configuration,
                CONFIGURATION_DIR_ENV,
            )
            .assign_environment(snapshot.clone())
            .assign_resolver_entries(vec![ResolverEntry::new(
                EntrySource::AppvarDirectory,
            )]);
        return Ok(resolver
            .resolve(DirectoryClass::Configuration, None, Some(project_root))?
            .path);
    }
    let resolver = Resolver::new("nbspec")?;
    if let Some(setting) = &global.project_configuration_directory {
        return Ok(resolver
            .resolve(
                DirectoryClass::Configuration,
                Some(setting),
                Some(project_root),
            )?
            .path);
    }
    Ok(local_root(
        &ResolvedRoot {
            path: project_root.to_path_buf(),
            provenance: Provenance::ExplicitBase,
        },
        DirectoryClass::Configuration,
        "nbspec",
        &LocalStructure::default(),
    )?
    .path)
}

/// Returns the global settings file path beneath the one bound
/// user-global root, joining the platform suffix segments through
/// validated appendages.
fn global_settings_path(root: Option<&ResolvedRoot>) -> Option<PathBuf> {
    root.and_then(|root| root.join(PLATFORM_CONFIG_SUFFIX).ok())
        .map(|root| root.path)
}

/// Flat-file extension registries: validators and storage drivers
/// available to structure bindings. Entries merge by name with the
/// project layer winning; the project-layer lists are also returned
/// separately so callers can enforce the user-global trust grant
/// before planning anything.
#[derive(Clone, Debug, Default)]
pub struct RegistrySources {
    /// Effective validator registrations, project-wins by name.
    pub validators: Vec<ExtensionRegistration>,
    /// Effective storage-driver registrations, project-wins by name.
    pub parsers: Vec<ExtensionRegistration>,
    /// Project-layer validator registrations (for the trust check).
    pub project_validators: Vec<ExtensionRegistration>,
    /// Project-layer storage-driver registrations (for the trust
    /// check).
    pub project_parsers: Vec<ExtensionRegistration>,
}

/// Loads the flat registry files (`validators.toml` and
/// `storage-drivers.toml`) from the user-global configuration
/// directory and the project's configuration directory. Missing
/// files contribute nothing; malformed files refuse fail-closed.
/// Project-layer entries override same-named user-global ones.
///
/// # Errors
///
/// Returns [`ConfigurationError::Parse`] for malformed registry
/// files and [`ConfigurationError::Io`] for unreadable ones.
pub fn load_registry_sources(
    project_directory: &Path,
    global_directory: Option<&Path>,
) -> Result<RegistrySources, ConfigurationError> {
    use std::collections::HashMap;

    fn load_file(
        path: &Path,
    ) -> Result<Vec<ExtensionRegistration>, ConfigurationError> {
        use crate::structures::StructureError;
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let content = std::fs::read_to_string(path)?;
        let entries =
            crate::structures::parse_registry(&content).map_err(|error| {
                match error {
                    StructureError::Parse(error) => {
                        ConfigurationError::Parse(error)
                    },
                    error => ConfigurationError::Invalid(format!(
                        "registry {} invalid: {error}",
                        path.display()
                    )),
                }
            })?;
        Ok(entries
            .into_iter()
            .map(|entry| ExtensionRegistration {
                name: entry.name,
                command: entry.command,
            })
            .collect())
    }

    fn merged(
        global: Vec<ExtensionRegistration>,
        project: Vec<ExtensionRegistration>,
    ) -> Vec<ExtensionRegistration> {
        let mut by_name: HashMap<String, ExtensionRegistration> =
            HashMap::new();
        for entry in global {
            by_name.entry(entry.name.clone()).or_insert(entry);
        }
        for entry in project {
            by_name.insert(entry.name.clone(), entry);
        }
        let mut merged: Vec<ExtensionRegistration> =
            by_name.into_values().collect();
        merged.sort_by(|first, second| first.name.cmp(&second.name));
        merged
    }

    let mut global_validators = Vec::new();
    let mut global_parsers = Vec::new();
    if let Some(global) = global_directory {
        global_validators = load_file(&global.join("validators.toml"))?;
        global_parsers = load_file(&global.join("storage-drivers.toml"))?;
    }
    let project_validators =
        load_file(&project_directory.join("validators.toml"))?;
    let project_parsers =
        load_file(&project_directory.join("storage-drivers.toml"))?;
    Ok(RegistrySources {
        validators: merged(global_validators, project_validators.clone()),
        parsers: merged(global_parsers, project_parsers.clone()),
        project_validators,
        project_parsers,
    })
}

fn load_settings_document(
    path: &Path,
) -> Result<SettingsDocument, ConfigurationError> {
    if !path.is_file() {
        return Ok(SettingsDocument::default());
    }
    Ok(toml::from_str(&std::fs::read_to_string(path)?)?)
}
