//! Authoring verbs over external storage formats: static
//! format-pair preflight launch pins and granted target reads.

use std::path::Path;

use super::authoring_verbs::{RETRY_BODY, delta_note, write_body};
use super::harness::Fixture;
use super::lifecycle::{nbspec, stderr_of};

// ── External format-pair preflight ─────────────────────────────

pub(super) fn write_custom(fixture: &Fixture, name: &str, structure: &str) {
    let config_dir = fixture.configuration_directory();
    let structures = config_dir.join("structures");
    std::fs::create_dir_all(&structures).unwrap();
    std::fs::write(structures.join(format!("{name}.toml")), structure)
        .unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(
        config_dir.join("general.toml"),
        format!("schema = \"{name}\"\n"),
    )
    .unwrap();
}

#[cfg(target_os = "linux")]
fn global_settings_path(fixture: &Fixture) -> Option<std::path::PathBuf> {
    let home = fixture.home_dir();
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let path = base.join("nbspec").join("general.toml");
    path.starts_with(home).then_some(path)
}

#[cfg(target_os = "macos")]
fn global_settings_path(fixture: &Fixture) -> Option<std::path::PathBuf> {
    let path = fixture
        .home_dir()
        .join("Library/Application Support/nbspec/general.toml");
    path.starts_with(fixture.home_dir()).then(|| path)
}

fn write_global_file(fixture: &Fixture, name: &str, body: &str) -> Option<()> {
    let global = global_settings_path(fixture)?;
    let directory = global.parent().unwrap();
    std::fs::create_dir_all(directory).unwrap();
    std::fs::write(directory.join(name), body).unwrap();
    Some(())
}

fn write_logging_parser(fixture: &Fixture, log: &Path) -> String {
    let script = fixture.project_root().join("parse-target.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf 'args=%s\\n' \"$*\" >> \"{}\"\nread -r request\nprintf 'req=%s\\n' \"$request\" >> \"{}\"\ncase \"$request\" in\n*parse_target_units*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"units\":[{{\"name\":\"Existing\",\"raw\":\"### Requirement: Existing\\\\n\",\"scenarios\":[],\"start_line\":1,\"end_line\":1}}]}}' ;;\n*parse_delta*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"delta\":{{\"added\":[],\"modified\":[],\"removed\":[],\"renamed\":[]}}}}' ;;\nesac\n",
            log.to_string_lossy(),
            log.to_string_lossy()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions =
            std::fs::metadata(&script).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&script, permissions).unwrap();
    }
    script.to_string_lossy().into_owned()
}

const MIXED_STRUCTURE: &str = "\
name = \"mixchain\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"summary\"

[[contracts]]
id = \"design-contract\"
interpretation = \"openspec-design\"
arguments.require = [\"Context\", \"Decisions\"]

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[storage-profiles]]
id = \"target-profile\"
driver = \"mdx\"
arguments = { side = \"target\" }

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"designs\"
instruction = \"Write demo guidance.\"
source = \"designs\"
contract = \"design-contract\"
required = true
storage.location = \"documentation/designs/{artifact-id}.md\"
storage.profile = \"target-profile\"

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"specs\"
contract = \"spec-contract\"
required = true
storage.location = \"documentation/specifications/{artifact-id}.md\"
storage.profile = \"target-profile\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"designs\"
storage.location = \"designs/{artifact-id}.md\"
mode = \"differential\"
contract = \"design-contract\"

[[proposal-parts]]
class-id = \"specs\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"
";

fn prepare_external(
    fixture: &Fixture,
    structure: &str,
    schema: &str,
) -> Option<std::path::PathBuf> {
    write_custom(fixture, schema, structure);
    let log = fixture.project_root().join("parser.log");
    let script = write_logging_parser(fixture, &log);
    let global = global_settings_path(fixture)?;
    std::fs::create_dir_all(global.parent().unwrap()).unwrap();
    std::fs::write(
        &global,
        format!(
            "trusted_projects = [\"{}\"]\n",
            fixture.project_root().display()
        ),
    )
    .unwrap();
    write_global_file(
        fixture,
        "storage-drivers.toml",
        &format!(
            "[[entries]]\nname = \"mdx\"\ncommand = [\"/bin/sh\", \"{script}\"]\n"
        ),
    )?;
    let created =
        nbspec(fixture, &["create", "ext-authoring", "--title", "Demo"]);
    assert!(created.status.success(), "{}", stderr_of(&created));
    Some(log)
}

#[test]
fn mixed_section_pair_refuses_with_empty_launch_log() {
    let fixture = Fixture::new();
    let Some(log) = prepare_external(&fixture, MIXED_STRUCTURE, "mixchain")
    else {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    };
    let body = write_body(&fixture, "ctx.md", "## Context\n\nSome context.\n");
    let refused = nbspec(
        &fixture,
        &[
            "add",
            "ext-authoring",
            "--document",
            "designs/living.md",
            "--unit",
            "Context",
            "--body-file",
            &body,
        ],
    );
    assert!(!refused.status.success(), "mixed section pair must refuse");
    assert!(
        stderr_of(&refused).contains("mixed"),
        "{}",
        stderr_of(&refused)
    );
    assert!(!log.exists(), "no parser launched before static refusal");
}

#[test]
fn requirement_external_target_reads_existence_under_grant() {
    let fixture = Fixture::new();
    let Some(log) = prepare_external(&fixture, MIXED_STRUCTURE, "mixchain")
    else {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    };
    // The logging parser reports one existing target unit.
    let spec_dir = fixture.project_root().join("documentation/specifications");
    std::fs::create_dir_all(&spec_dir).unwrap();
    std::fs::write(
        spec_dir.join("widget.md"),
        "<!-- nbspec: change=seed notebook=scratch note=proposals/seed/specifications/widget.md hash=sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa -->\n# widget\n\n## Requirements\n\n### Requirement: Existing\nThe system SHALL exist.\n",
    )
    .unwrap();
    let body = write_body(
        &fixture,
        "existing.md",
        "### Requirement: Existing\nThe system SHALL exist harder.\n\n#### Scenario: Baseline\n- **WHEN** loaded\n- **THEN** it exists\n",
    );
    let modified = nbspec(
        &fixture,
        &[
            "modify",
            "ext-authoring",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Existing",
            "--body-file",
            &body,
        ],
    );
    assert!(modified.status.success(), "{}", stderr_of(&modified));
    assert!(log.exists(), "target parser launched for existence read");
    let log_text = std::fs::read_to_string(&log).unwrap();
    assert!(
        log_text.contains("parse_target_units"),
        "parser saw a target-units request: {log_text}"
    );
    assert!(
        !log_text.contains("nbspec: change="),
        "provenance header stripped before parse: {log_text}"
    );
    assert!(
        log_text.contains("### Requirement: Existing"),
        "stripped body still carries the unit: {log_text}"
    );
    let args_line = log_text
        .lines()
        .find(|line| line.starts_with("args="))
        .expect("args recorded");
    assert!(
        args_line.contains("side"),
        "selected side argument passed to parser: {args_line}"
    );
    let note =
        delta_note(&fixture, "ext-authoring", "specifications/widget.md");
    assert!(note.contains("exist harder"), "{note}");
}

const DELTA_EXT_STRUCTURE: &str = "\
name = \"deltaext\"
version = 1

[[contracts]]
id = \"proposal-contract\"
interpretation = \"summary\"

[[contracts]]
id = \"spec-contract\"
interpretation = \"openspec-specification\"

[[storage-profiles]]
id = \"delta-profile\"
driver = \"mdx\"
arguments = { side = \"delta\" }

[[artifacts]]
class-id = \"proposal\"
instruction = \"Write demo guidance.\"
source = \"proposal\"
contract = \"proposal-contract\"
required = true

[[artifacts]]
class-id = \"specifications\"
instruction = \"Write demo guidance.\"
source = \"specs\"
contract = \"spec-contract\"
required = true
storage.location = \"documentation/specifications/{artifact-id}.md\"

[[proposal-parts]]
class-id = \"proposal\"
storage.location = \"summary.md\"
mode = \"integral\"
contract = \"proposal-contract\"

[[proposal-parts]]
class-id = \"specs\"
storage.location = \"specifications/{artifact-id}.md\"
mode = \"differential\"
contract = \"spec-contract\"
storage.profile = \"delta-profile\"
";

#[test]
fn external_delta_side_refuses_with_empty_launch_log() {
    let fixture = Fixture::new();
    let Some(log) =
        prepare_external(&fixture, DELTA_EXT_STRUCTURE, "deltaext")
    else {
        eprintln!("SKIP: global tier not sandboxable here");
        return;
    };
    let refused = nbspec(
        &fixture,
        &[
            "add",
            "ext-authoring",
            "--document",
            "specifications/widget.md",
            "--unit",
            "Widget retries",
            "--body",
            RETRY_BODY,
        ],
    );
    assert!(!refused.status.success(), "external delta side must refuse");
    assert!(
        stderr_of(&refused).contains("external"),
        "{}",
        stderr_of(&refused)
    );
    assert!(
        !log.exists(),
        "no parser launched for external delta refusal"
    );
}
