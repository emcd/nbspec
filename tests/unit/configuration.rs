use std::fs;
use std::path::PathBuf;

use approots::Environment;
use nbspec::configuration::{
    CONFIGURATION_DIR_ENV, DeclaredEnv, PROJECT_CONFIGURATION_DIR_DEFAULT,
    SETTINGS_FILE, SettingsDocument, declared_env_state,
    resolve_configuration,
};

fn abs(path: &std::path::Path) -> PathBuf {
    std::path::absolute(path).unwrap()
}

fn present_snapshot(value: &str) -> Environment {
    Environment::empty().with(CONFIGURATION_DIR_ENV, value.to_string())
}

const TEMP_TEST_ROOT: &str = ".auxiliary/temporary/tests";

fn unique_temp_root(label: &str) -> PathBuf {
    let unique = format!(
        "{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    PathBuf::from(TEMP_TEST_ROOT).join(unique)
}

#[test]
fn configuration_defaults_when_no_files_present() {
    let root = unique_temp_root("configuration-defaults");
    fs::create_dir_all(&root).unwrap();
    let configuration = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &Environment::empty(),
        None,
    )
    .unwrap();
    assert_eq!(configuration.schema, None);
    assert_eq!(
        configuration.project_directory,
        abs(&root).join(PROJECT_CONFIGURATION_DIR_DEFAULT)
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn project_settings_override_global_settings() {
    let root = unique_temp_root("configuration-layering");
    let project_dir = root.join(PROJECT_CONFIGURATION_DIR_DEFAULT);
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(
        project_dir.join(SETTINGS_FILE),
        "schema = \"from-project\"\n",
    )
    .unwrap();
    let global = SettingsDocument {
        schema: Some("from-global".to_string()),
        ..SettingsDocument::default()
    };
    let configuration =
        resolve_configuration(&root, global, &Environment::empty(), None)
            .unwrap();
    assert_eq!(configuration.schema.as_deref(), Some("from-project"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn global_settings_apply_when_project_is_silent() {
    let root = unique_temp_root("configuration-global");
    fs::create_dir_all(&root).unwrap();
    let global = SettingsDocument {
        schema: Some("from-global".to_string()),
        ..SettingsDocument::default()
    };
    let configuration =
        resolve_configuration(&root, global, &Environment::empty(), None)
            .unwrap();
    assert_eq!(configuration.schema.as_deref(), Some("from-global"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn archives_default_enabled_at_default_directory() {
    let root = unique_temp_root("configuration-archives-default");
    fs::create_dir_all(&root).unwrap();
    let configuration = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &Environment::empty(),
        None,
    )
    .unwrap();
    assert!(configuration.archives);
    assert_eq!(
        configuration.archive_directory,
        PathBuf::from("documentation/archives")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn project_settings_disable_and_relocate_archives() {
    let root = unique_temp_root("configuration-archives-project");
    let project_dir = root.join(PROJECT_CONFIGURATION_DIR_DEFAULT);
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(
        project_dir.join(SETTINGS_FILE),
        "archives = false\narchive_directory = \"records/archives\"\n",
    )
    .unwrap();
    let configuration = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &Environment::empty(),
        None,
    )
    .unwrap();
    assert!(!configuration.archives);
    assert_eq!(
        configuration.archive_directory,
        PathBuf::from("records/archives")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn escaping_archive_directory_is_invalid() {
    use nbspec::configuration::ConfigurationError;
    let root = unique_temp_root("configuration-archive-escape");
    let project_dir = root.join(PROJECT_CONFIGURATION_DIR_DEFAULT);
    fs::create_dir_all(&project_dir).unwrap();
    for directory in ["/tmp/nbspec-escape", "../../outside"] {
        fs::write(
            project_dir.join(SETTINGS_FILE),
            format!("archive_directory = \"{directory}\"\n"),
        )
        .unwrap();
        let error = resolve_configuration(
            &root,
            SettingsDocument::default(),
            &Environment::empty(),
            None,
        )
        .unwrap_err();
        assert!(
            matches!(error, ConfigurationError::Invalid(_)),
            "directory: {directory}"
        );
        assert!(error.to_string().contains("archive_directory"));
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn escaping_global_archive_directory_is_invalid() {
    use nbspec::configuration::ConfigurationError;
    let root = unique_temp_root("configuration-archive-escape-global");
    fs::create_dir_all(&root).unwrap();
    let global = SettingsDocument {
        archive_directory: Some(PathBuf::from("/var/archives")),
        ..SettingsDocument::default()
    };
    let error =
        resolve_configuration(&root, global, &Environment::empty(), None)
            .unwrap_err();
    assert!(matches!(error, ConfigurationError::Invalid(_)));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn environment_override_relocates_project_directory() {
    let root = unique_temp_root("configuration-env");
    let relocated = root.join("elsewhere/nbspec");
    fs::create_dir_all(&relocated).unwrap();
    fs::write(relocated.join(SETTINGS_FILE), "schema = \"relocated\"\n")
        .unwrap();
    let snapshot = present_snapshot("elsewhere/nbspec");
    let configuration = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &snapshot,
        None,
    )
    .unwrap();
    assert_eq!(configuration.schema.as_deref(), Some("relocated"));
    assert_eq!(
        configuration.project_directory,
        abs(&root).join("elsewhere/nbspec")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn global_setting_relocates_project_directory_below_environment() {
    let root = unique_temp_root("configuration-precedence");
    let from_global = root.join("global-choice");
    let from_env = root.join("env-choice");
    fs::create_dir_all(&from_global).unwrap();
    fs::create_dir_all(&from_env).unwrap();
    fs::write(from_global.join(SETTINGS_FILE), "schema = \"global-dir\"\n")
        .unwrap();
    fs::write(from_env.join(SETTINGS_FILE), "schema = \"env-dir\"\n").unwrap();
    let global = SettingsDocument {
        project_configuration_directory: Some(PathBuf::from("global-choice")),
        ..SettingsDocument::default()
    };

    let without_env = resolve_configuration(
        &root,
        global.clone(),
        &Environment::empty(),
        None,
    )
    .unwrap();
    assert_eq!(without_env.schema.as_deref(), Some("global-dir"));

    let snapshot = present_snapshot("env-choice");
    let with_env =
        resolve_configuration(&root, global, &snapshot, None).unwrap();
    assert_eq!(with_env.schema.as_deref(), Some("env-dir"));

    fs::remove_dir_all(&root).unwrap();
}

/// Absolute roots resolve through approots; the temporary base is
/// absolute by construction, so these tests exercise the declared
/// tiers rather than the relative-root legacy path.
fn unique_absolute_temp_root(label: &str) -> PathBuf {
    let unique = format!(
        "{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    std::env::temp_dir().join("nbspec-approots").join(unique)
}

#[test]
fn absolute_default_composes_conventional_local_directory() {
    let root = unique_absolute_temp_root("approots-default");
    assert!(root.is_absolute());
    fs::create_dir_all(&root).unwrap();
    let configuration = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &Environment::empty(),
        None,
    )
    .unwrap();
    assert_eq!(
        configuration.project_directory,
        root.join(PROJECT_CONFIGURATION_DIR_DEFAULT)
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn absolute_setting_resolves_relative_against_project_root() {
    let root = unique_absolute_temp_root("approots-setting");
    let setting = root.join("custom/nbspec");
    fs::create_dir_all(&setting).unwrap();
    fs::write(setting.join(SETTINGS_FILE), "schema = \"setting\"\n").unwrap();
    let global = SettingsDocument {
        project_configuration_directory: Some(PathBuf::from("custom/nbspec")),
        ..SettingsDocument::default()
    };
    let configuration =
        resolve_configuration(&root, global, &Environment::empty(), None)
            .unwrap();
    assert_eq!(configuration.project_directory, setting);
    assert_eq!(configuration.schema.as_deref(), Some("setting"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn absolute_explicit_environment_beats_setting() {
    let root = unique_absolute_temp_root("approots-precedence");
    let from_env = root.join("env-choice");
    let from_setting = root.join("setting-choice");
    fs::create_dir_all(&from_env).unwrap();
    fs::create_dir_all(&from_setting).unwrap();
    fs::write(from_env.join(SETTINGS_FILE), "schema = \"env-dir\"\n").unwrap();
    fs::write(
        from_setting.join(SETTINGS_FILE),
        "schema = \"setting-dir\"\n",
    )
    .unwrap();
    let global = SettingsDocument {
        project_configuration_directory: Some(from_setting),
        ..SettingsDocument::default()
    };
    let snapshot = present_snapshot("env-choice");
    let configuration =
        resolve_configuration(&root, global, &snapshot, None).unwrap();
    assert_eq!(configuration.project_directory, from_env);
    assert_eq!(configuration.schema.as_deref(), Some("env-dir"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn absolute_explicit_absolute_directory_is_literal() {
    let root = unique_absolute_temp_root("approots-literal");
    let elsewhere = unique_absolute_temp_root("approots-elsewhere");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let snapshot = present_snapshot(&elsewhere.to_string_lossy());
    let configuration = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &snapshot,
        None,
    )
    .unwrap();
    assert_eq!(configuration.project_directory, elsewhere);
    fs::remove_dir_all(&root).unwrap();
    fs::remove_dir_all(&elsewhere).unwrap();
}

#[test]
fn absolute_empty_explicit_directory_is_refused() {
    let root = unique_absolute_temp_root("approots-empty");
    fs::create_dir_all(&root).unwrap();
    let snapshot = present_snapshot("");
    let error = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &snapshot,
        None,
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            nbspec::configuration::ConfigurationError::Location(_)
        ),
        "empty explicit directory must be a typed location refusal, not a silent join: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn absolute_empty_file_setting_is_refused() {
    let root = unique_absolute_temp_root("approots-empty-setting");
    fs::create_dir_all(&root).unwrap();
    let global = SettingsDocument {
        project_configuration_directory: Some(PathBuf::from("")),
        ..SettingsDocument::default()
    };
    let error =
        resolve_configuration(&root, global, &Environment::empty(), None)
            .unwrap_err();
    assert!(
        matches!(
            error,
            nbspec::configuration::ConfigurationError::Location(_)
        ),
        "empty file setting must be a typed location refusal on absolute starts: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn relative_empty_file_setting_is_refused() {
    let root = unique_temp_root("configuration-empty-setting");
    fs::create_dir_all(&root).unwrap();
    let global = SettingsDocument {
        project_configuration_directory: Some(PathBuf::from("")),
        ..SettingsDocument::default()
    };
    let error =
        resolve_configuration(&root, global, &Environment::empty(), None)
            .unwrap_err();
    assert!(
        matches!(
            error,
            nbspec::configuration::ConfigurationError::Location(_)
        ),
        "empty file setting must refuse on relativized roots too: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn relative_empty_declared_env_is_refused() {
    let root = unique_temp_root("configuration-empty-explicit");
    fs::create_dir_all(&root).unwrap();
    let snapshot = present_snapshot("");
    let error = resolve_configuration(
        &root,
        SettingsDocument::default(),
        &snapshot,
        None,
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            nbspec::configuration::ConfigurationError::Location(_)
        ),
        "empty declared env must refuse on relativized roots too: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn declared_env_state_derives_from_one_capture() {
    assert_eq!(
        declared_env_state(&Environment::empty(), CONFIGURATION_DIR_ENV),
        DeclaredEnv::Absent
    );
    assert_eq!(
        declared_env_state(
            &Environment::empty().with(CONFIGURATION_DIR_ENV, ""),
            CONFIGURATION_DIR_ENV
        ),
        DeclaredEnv::Empty
    );
    assert_eq!(
        declared_env_state(
            &Environment::empty().with(CONFIGURATION_DIR_ENV, "/tmp/x"),
            CONFIGURATION_DIR_ENV
        ),
        DeclaredEnv::Present
    );
    // Snapshot names match case-sensitively on every platform.
    assert_eq!(
        declared_env_state(
            &Environment::empty().with("nbspec_config_dir", "/tmp/x"),
            CONFIGURATION_DIR_ENV
        ),
        DeclaredEnv::Absent
    );
}

#[test]
fn registry_files_layer_with_project_winning_by_name() {
    use nbspec::configuration::load_registry_sources;
    // Availability comes from flat registry files, not settings:
    // user-global and project layers merge by name with the project
    // layer winning, and the project layer is reported separately so
    // the merge path can enforce the user-global trust grant.
    let root = unique_temp_root("configuration-registries");
    let project_dir = root.join(PROJECT_CONFIGURATION_DIR_DEFAULT);
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(
        project_dir.join("validators.toml"),
        "[[entries]]\nname = \"shared-vet\"\ncommand = [\"project-vet\", \"--stdio\"]\n\n[[entries]]\nname = \"project-vet\"\ncommand = [\"project-vet\", \"--stdio\"]\n",
    )
    .unwrap();
    fs::write(
        project_dir.join("storage-drivers.toml"),
        "[[entries]]\nname = \"project-parse\"\ncommand = [\"project-parse\"]\n",
    )
    .unwrap();
    // A real global layer beside the settings file: the shared
    // name collides and the project command must win, while the
    // global-only entry still merges in.
    let global_dir = root.join("global/nbspec");
    fs::create_dir_all(&global_dir).unwrap();
    fs::write(
        global_dir.join("validators.toml"),
        "[[entries]]\nname = \"shared-vet\"\ncommand = [\"global-vet\", \"--stdio\"]\n\n[[entries]]\nname = \"global-vet\"\ncommand = [\"global-vet\"]\n",
    )
    .unwrap();
    let sources =
        load_registry_sources(&project_dir, Some(&global_dir)).unwrap();
    let names: Vec<&str> = sources
        .validators
        .iter()
        .map(|registration| registration.name.as_str())
        .collect();
    assert_eq!(names, vec!["global-vet", "project-vet", "shared-vet"]);
    let project_names: Vec<&str> = sources
        .project_validators
        .iter()
        .map(|registration| registration.name.as_str())
        .collect();
    assert_eq!(project_names, vec!["shared-vet", "project-vet"]);
    let parser_names: Vec<&str> = sources
        .parsers
        .iter()
        .map(|registration| registration.name.as_str())
        .collect();
    assert_eq!(parser_names, vec!["project-parse"]);
    let shared = sources
        .validators
        .iter()
        .find(|registration| registration.name == "shared-vet")
        .expect("shared validator present");
    assert_eq!(
        shared.command,
        vec!["project-vet", "--stdio"],
        "project layer wins the shared name over the global layer"
    );
    assert!(
        sources
            .validators
            .iter()
            .any(|registration| registration.name == "global-vet"),
        "global-only entry still merges in"
    );
    assert!(
        sources
            .project_parsers
            .iter()
            .any(|registration| { registration.name == "project-parse" })
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn missing_registry_files_contribute_nothing() {
    use nbspec::configuration::load_registry_sources;
    let root = unique_temp_root("configuration-registries-absent");
    fs::create_dir_all(&root).unwrap();
    let sources = load_registry_sources(&root, None).unwrap();
    assert!(sources.validators.is_empty());
    assert!(sources.parsers.is_empty());
    assert!(sources.project_validators.is_empty());
    assert!(sources.project_parsers.is_empty());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn malformed_registry_files_refuse_fail_closed() {
    use nbspec::configuration::load_registry_sources;
    let root = unique_temp_root("configuration-registries-broken");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("validators.toml"), "not = [valid toml\n").unwrap();
    assert!(load_registry_sources(&root, None).is_err());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn settings_directory_projects_windows_and_plain_layouts() {
    use approots::{Provenance, ResolvedRoot};
    use nbspec::configuration::settings_directory;
    let root = ResolvedRoot {
        path: PathBuf::from("/x/nbspec"),
        provenance: Provenance::SysvarUserDirectory,
    };
    // Windows layout: registries bind beside the settings file
    // under config/, never one level up at the unsuffixed root.
    assert_eq!(
        settings_directory(&root, &["config", "general.toml"]),
        Some(PathBuf::from("/x/nbspec/config"))
    );
    assert_eq!(
        settings_directory(&root, &["general.toml"]),
        Some(PathBuf::from("/x/nbspec"))
    );
}
