//! Storage-format binding helpers shared by merge and the
//! representation-consuming read surfaces: the extension
//! registry, per-side parser binding through merge preflight,
//! lazy registry loading, and survey kind bindings/counting.

use std::path::Path;

use crate::extension::{
    ExtensionRegistry, ParserExtension, ValidatorExtension,
};

use super::OperationError;

// ── extension registry and storage binding helpers ─────────────────

/// Builds the third-party extension registry from the flat registry
/// files (`validators.toml`, `storage-drivers.toml`) in the
/// user-global and project configuration directories. Entries merge
/// by name with the project layer winning; project-layer entries are
/// also reported separately so the caller refuses them without an
/// explicit user-global trust grant before any planning rather than
/// silently ignoring them. Authored proposal content never selects
/// executables: only registered commands run.
pub(crate) fn extension_registry(
    configuration: &crate::configuration::Configuration,
    project_root: &std::path::Path,
) -> Result<(ExtensionRegistry, Vec<String>), OperationError> {
    fn canonical(path: &std::path::Path) -> std::path::PathBuf {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    }
    let trusted = {
        let root = canonical(project_root);
        configuration
            .trusted_projects
            .iter()
            .any(|allowed| canonical(allowed) == root)
    };
    let sources = crate::configuration::load_registry_sources(
        &configuration.project_directory,
        configuration.global_directory.as_deref(),
    )?;
    let mut untrusted: Vec<String> = sources
        .project_validators
        .iter()
        .map(|registration| format!("validator {}", registration.name))
        .chain(
            sources
                .project_parsers
                .iter()
                .map(|registration| format!("parser {}", registration.name)),
        )
        .collect();
    untrusted.sort();
    if trusted {
        untrusted.clear();
    }
    let registry = ExtensionRegistry {
        parsers: sources
            .parsers
            .into_iter()
            .map(|registration| {
                (
                    registration.name.clone(),
                    ParserExtension::new(
                        registration.name,
                        registration.command,
                    ),
                )
            })
            .collect(),
        validators: sources
            .validators
            .into_iter()
            .map(|registration| {
                ValidatorExtension::new(
                    registration.name,
                    registration.command,
                )
            })
            .collect(),
    };
    Ok((registry, untrusted))
}

/// Snapshots the user-global trust grant for one run from the
/// loaded configuration, exactly as merge materialization does.
pub(crate) fn trust_snapshot(
    configuration: &crate::configuration::Configuration,
    project_root: &Path,
) -> crate::structure_binding::TrustSnapshot {
    crate::structure_binding::snapshot_trust(
        &configuration.trusted_projects,
        project_root,
    )
}

/// Formats one binding refusal for a read surface: the same facts
/// merge planning reports, without merge-only remedy suffixes.
fn refusal_message(reason: &crate::merge_refusals::RefusalReason) -> String {
    use crate::merge_refusals::RefusalReason;
    match reason {
        RefusalReason::ParserFailed { extension, failure } => {
            format!("parser {extension} could not be bound ({failure})")
        },
        RefusalReason::UntrustedExtensions(names) => format!(
            "extension(s) {} require a user-global trust grant \
             (trusted_projects); nothing was launched",
            names.join(", ")
        ),
        RefusalReason::UnresolvableBinding(message) => message.clone(),
        other => other.to_string(),
    }
}

/// Binds one storage side through the shared merge preflight: a
/// `None` driver binds natively, a selected driver must be
/// registered and granted with a launchable invocation. Refusals
/// name the document label and launch nothing.
pub(crate) fn bind_storage_side(
    extensions: &ExtensionRegistry,
    trust: &crate::structure_binding::TrustSnapshot,
    driver: Option<String>,
    arguments: &std::collections::HashMap<String, String>,
    label: &str,
) -> Result<Option<ParserExtension>, String> {
    let mut refusals = Vec::new();
    match crate::merge_plan::bind_parser(
        extensions,
        trust,
        driver,
        arguments,
        label,
        &mut refusals,
    ) {
        Some(parser) => Ok(parser),
        None => Err(refusals
            .into_iter()
            .next()
            .map(|refusal| refusal_message(&refusal.reason))
            .unwrap_or_else(|| "storage binding refused".to_string())),
    }
}

/// Reports a two-side driver conflict: both sides selecting
/// drivers that disagree cannot parse one document coherently.
/// One-sided selection is never a conflict (the other side binds
/// natively).
pub(crate) fn storage_driver_conflict(
    part_driver: &Option<String>,
    artifact_driver: &Option<String>,
) -> Option<String> {
    match (part_driver, artifact_driver) {
        (Some(part), Some(artifact)) if part != artifact => Some(format!(
            "artifact and part select different storage drivers \
             ({artifact} vs {part}); dual-format parsing is not supported"
        )),
        _ => None,
    }
}

/// One artifact kind's survey-counting binding: presence kinds
/// never bind or parse; unit-bearing kinds count through the
/// native format when no driver is selected and through the
/// bound parser otherwise; a failed binding errors every matched
/// document of the kind and nulls its total.
#[derive(Clone)]
pub(crate) enum KindBinding {
    /// The interpretation declares no primary units.
    Presence,
    /// Units count through `parser` (`None` selects the native
    /// in-process counter), named by the descriptor.
    Countable {
        /// The interpretation's primary-unit declaration.
        descriptor: crate::interpretations::PrimaryUnitDescriptor,
        /// Bound parser when the artifact selects a driver.
        parser: Option<ParserExtension>,
        /// Native counting uses the section grammar (designs)
        /// instead of the requirement grammar.
        section_grammar: bool,
    },
    /// The kind's parser could not be bound; the message names
    /// the binding failure for each matched document.
    Failed {
        /// The interpretation's primary-unit declaration.
        descriptor: crate::interpretations::PrimaryUnitDescriptor,
        /// Why the binding failed (nothing was launched).
        message: String,
    },
}

impl KindBinding {
    /// The declared primary-unit descriptor, when the kind's
    /// interpretation declares primary units.
    pub(crate) fn descriptor(
        &self,
    ) -> Option<crate::interpretations::PrimaryUnitDescriptor> {
        match self {
            KindBinding::Presence => None,
            KindBinding::Countable { descriptor, .. } => Some(*descriptor),
            KindBinding::Failed { descriptor, .. } => Some(*descriptor),
        }
    }

    /// The binding failure message for matched documents, when
    /// the kind's parser could not be bound.
    pub(crate) fn failure_message(&self) -> Option<&str> {
        match self {
            KindBinding::Failed { message, .. } => Some(message),
            _ => None,
        }
    }
}

/// Resolves every located artifact kind's counting binding in
/// declaration order. Registries load lazily, only when a
/// unit-bearing kind selects a driver, so presence kinds and
/// native kinds never consult registry files; a registry load
/// failure fails only the external kinds that needed it.
pub(crate) fn kind_bindings(
    configuration: &crate::configuration::Configuration,
    root: &Path,
    structure: &crate::structures::Structure,
) -> Vec<KindBinding> {
    use crate::interpretations::primary_unit_descriptor;
    use crate::structure_binding::resolve_artifact_storage;
    use crate::structure_layout::contract_for;

    let mut bindings = Vec::with_capacity(structure.artifacts.len());
    let mut registry: Option<(
        ExtensionRegistry,
        crate::structure_binding::TrustSnapshot,
    )> = None;
    let mut registry_error: Option<String> = None;
    for artifact in &structure.artifacts {
        let contract = contract_for(structure, &artifact.contract);
        let descriptor = contract.and_then(|contract| {
            primary_unit_descriptor(&contract.interpretation)
        });
        let section_grammar = contract.is_some_and(|contract| {
            contract.interpretation
                == crate::interpretations::DESIGN_INTERPRETATION
        });
        let Some(descriptor) = descriptor else {
            bindings.push(KindBinding::Presence);
            continue;
        };
        if artifact.storage.location.is_none() {
            bindings.push(KindBinding::Presence);
            continue;
        }
        let (driver, arguments) =
            match resolve_artifact_storage(structure, artifact) {
                Ok(selection) => selection,
                Err(error) => {
                    bindings.push(KindBinding::Failed {
                        descriptor,
                        message: error.to_string(),
                    });
                    continue;
                },
            };
        let Some(driver) = driver else {
            bindings.push(KindBinding::Countable {
                descriptor,
                parser: None,
                section_grammar,
            });
            continue;
        };
        if registry.is_none() && registry_error.is_none() {
            match extension_registry(configuration, root) {
                Ok((extensions, _)) => {
                    let trust = trust_snapshot(configuration, root);
                    registry = Some((extensions, trust));
                },
                Err(error) => registry_error = Some(error.to_string()),
            }
        }
        if let Some(message) = &registry_error {
            bindings.push(KindBinding::Failed {
                descriptor,
                message: message.clone(),
            });
            continue;
        }
        let (extensions, trust) = registry.as_ref().expect("loaded above");
        match bind_storage_side(
            extensions,
            trust,
            Some(driver),
            &arguments,
            &artifact.class_id,
        ) {
            Ok(parser) => bindings.push(KindBinding::Countable {
                descriptor,
                parser,
                section_grammar,
            }),
            Err(message) => bindings.push(KindBinding::Failed {
                descriptor,
                message,
            }),
        }
    }
    bindings
}

/// Counts one document's primary units through its kind binding:
/// `Ok(None)` for presence kinds, `Ok(Some(count))` for counted
/// documents (native census counter or bound parser), `Err` when
/// the bound format rejects the document.
pub(crate) fn count_kind_units(
    binding: &KindBinding,
    content: &str,
) -> Result<Option<usize>, String> {
    use crate::format::{MarkdownFormat, StorageFormat};
    match binding {
        KindBinding::Presence => Ok(None),
        KindBinding::Failed { message, .. } => Err(message.clone()),
        KindBinding::Countable {
            parser: None,
            section_grammar,
            ..
        } => {
            if *section_grammar {
                Ok(crate::format::MarkdownSectionFormat
                    .primary_unit_count(content))
            } else {
                Ok(MarkdownFormat.primary_unit_count(content))
            }
        },
        KindBinding::Countable {
            parser: Some(parser),
            ..
        } => {
            let format = crate::extension::ExtensionFormat::new(parser);
            format
                .parse_target_units(content)
                .map(|units| Some(units.len()))
                .map_err(|named| {
                    format!("{}: {}", named.extension, named.failure)
                })
        },
    }
}

/// Lazily loaded extension registry shared across one operation:
/// the first participating document that selects a driver loads
/// it (once, snapshot for the run), so earlier native documents
/// fail or pass on their own facts before any registry error is
/// attributed — and then to that first external document.
#[derive(Default)]
pub(crate) struct LazyRegistry {
    inner: Option<
        Result<
            (ExtensionRegistry, crate::structure_binding::TrustSnapshot),
            String,
        >,
    >,
}

impl LazyRegistry {
    /// Returns the loaded registry and trust snapshot, loading
    /// them on first use. A load failure is cached and reported
    /// verbatim to every later caller (each attributing it to
    /// its own document).
    pub(crate) fn get(
        &mut self,
        configuration: &crate::configuration::Configuration,
        root: &Path,
    ) -> Result<
        &(ExtensionRegistry, crate::structure_binding::TrustSnapshot),
        String,
    > {
        if self.inner.is_none() {
            self.inner = Some(match extension_registry(configuration, root) {
                Ok((extensions, _)) => {
                    Ok((extensions, trust_snapshot(configuration, root)))
                },
                Err(error) => {
                    Err(format!("cannot load extension registry: {error}"))
                },
            });
        }
        match self.inner.as_ref().expect("just loaded") {
            Ok(loaded) => Ok(loaded),
            Err(message) => Err(message.clone()),
        }
    }
}
