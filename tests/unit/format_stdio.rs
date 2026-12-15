//! Storage-format seam stdio boundary: the extension wire protocol over
//! real subprocesses, validator planning semantics, and merge
//! integration through registered extensions.
//!
//! Generated fixture scripts run mediated through the installed
//! interpreter (`/bin/sh` with the script path as data), so a
//! just-written script inode never meets execve. Direct execution
//! of a configured path stays covered by the checked-in,
//! never-rewritten `tests/fixtures/extension_protocol.sh`
//! dispatcher. Subprocess fixtures run shell scripts written to
//! the scratch area, so they are Unix-gated like the other
//! process-spawning tests in this tree.

//! Every item in this module is Unix-only; the whole module is
//! gated so Windows builds never see the shell fixtures.
#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use nbspec::extension::{
    ExtensionRegistry, ParserExtension, ValidatorExtension,
};
use nbspec::merging::{
    MergeError, MergeReport, merge_documents, merge_documents_with_structure,
};
use nbspec::provenance;
use nbspec::rendering::RenderedDocument;

fn unique_temp_root(label: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        "{label}-{}-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::SeqCst),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    PathBuf::from(".auxiliary/temporary/tests").join(unique)
}

/// Serializes tests that spawn real subprocesses: hermetic
/// fixtures are per-thread unique, but the spawn storm of a
/// full-suite run has tripped intermittent interpreter
/// startup flakes, so these tests never run concurrently.
/// Poison is ignored on purpose: a failed holder must not
/// cascade into unrelated tests.
#[allow(dead_code)]
fn extension_spawn_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::OnceLock;
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(unix)]
fn write_fixture(root: &Path, name: &str, response: &str) -> String {
    // One-shot stdio fixture: reads the request line, echoes the
    // canned protocol response. Single-quoted: canned JSON never
    // contains single quotes.
    let path = root.join(name);
    fs::write(
        &path,
        format!("#!/bin/sh\nread -r request\nprintf '%s\\n' '{response}'\n"),
    )
    .unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).unwrap();
    path.to_string_lossy().into_owned()
}

/// Runs a generated fixture script mediated through the
/// installed interpreter: the script travels as data, never as
/// the exec target, so a just-written inode can never meet
/// execve (the ETXTBSY trigger class). Direct execution of a
/// configured path stays covered separately by the checked-in
/// `tests/fixtures/extension_protocol.sh` dispatcher, which is
/// never rewritten.
#[cfg(unix)]
fn shell_command(script: &str) -> Vec<String> {
    vec!["/bin/sh".to_string(), script.to_string()]
}

#[cfg(unix)]
fn document(name: &str, content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: format!("specifications/{name}.md"),
        target_path: Some(format!("documentation/specifications/{name}.md")),
        source_note: format!("proposals/add-demo/specifications/{name}.md"),
        content: content.to_string(),
    }
}

#[cfg(unix)]
fn seed_target(root: &Path, name: &str, body: &str) {
    let path = root.join(format!("documentation/specifications/{name}.md"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        provenance::stamp(
            body,
            "add-prior",
            "home",
            "proposals/add-prior/x.md",
        ),
    )
    .unwrap();
}

/// Canonical user-global grant for the fixture project root:
/// preflight snapshots this once before any launch.
#[cfg(unix)]
fn granted_trust(root: &Path) -> nbspec::structure_binding::TrustSnapshot {
    let allowed = vec![root.to_path_buf()];
    nbspec::structure_binding::snapshot_trust(&allowed, root)
}

/// Merges through the structure-bound production path with a
/// named parser selected by the specifications binding, under a
/// granted trust snapshot: parser mechanics prove through the same
/// preflight as profile-bound drivers. Declarations name a profile
/// only (never a driver directly), per the ideas note.
#[cfg(unix)]
fn merge_with_parser(
    documents: &[RenderedDocument],
    root: &Path,
    force: bool,
    strict: bool,
    extensions: &ExtensionRegistry,
    parser: &str,
) -> Result<MergeReport, MergeError> {
    let mut structure = nbspec::structures::default_structure();
    let profile_id = format!("{parser}-profile");
    structure
        .storage_profiles
        .push(nbspec::structures::StorageProfileDecl {
            id: profile_id.clone(),
            driver: parser.to_string(),
            arguments: std::collections::HashMap::new(),
        });
    let artifact = structure
        .artifacts
        .iter_mut()
        .find(|artifact| artifact.class_id == "specifications")
        .expect("default structure carries specifications");
    artifact.storage.profile = Some(profile_id.clone());
    let part = structure
        .proposal_parts
        .iter_mut()
        .find(|part| part.class_id == "specifications")
        .expect("default specifications part");
    part.storage.profile = Some(profile_id);
    let trust = granted_trust(root);
    merge_documents_with_structure(
        documents, root, "add-demo", "home", None, None, force, strict,
        extensions, &structure, &trust,
    )
}

#[test]
#[cfg(unix)]
fn parser_extension_round_trips_units_over_stdio() {
    let _spawn_guard = extension_spawn_lock();
    // Direct execution of a configured path, against the
    // checked-in dispatcher that is never rewritten (so no
    // write-then-exec trigger exists by construction).
    let script = "tests/fixtures/extension_protocol.sh".to_string();
    let extension = ParserExtension::new("fixture".to_string(), vec![script]);
    let units = extension
        .parse_target_units("# alpha\n\nBody.\n")
        .expect("fixture parses units");
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].name, "Alpha");
    assert_eq!(units[0].start_line, 5);
}

#[test]
#[cfg(unix)]
fn parser_extension_round_trips_delta_over_stdio() {
    let _spawn_guard = extension_spawn_lock();
    // Direct execution of a configured path: same checked-in
    // dispatcher, delta operation this time.
    let script = "tests/fixtures/extension_protocol.sh".to_string();
    let extension = ParserExtension::new("fixture".to_string(), vec![script]);
    let delta = extension
        .parse_delta("# alpha\n")
        .expect("fixture parses delta");
    assert_eq!(delta.added.len(), 1);
    assert_eq!(delta.added[0].name, "Gamma");
    assert!(delta.has_delta_content);
}

#[test]
#[cfg(unix)]
fn profile_arguments_reach_parser_subprocess() {
    // Profiles bundle the driver with its arguments; each side names
    // a profile only. The effective invocation crosses into the
    // subprocess as documented invocation arguments, sorted and
    // deterministic. Different profiles per side stay independent.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-profile-args");
    fs::create_dir_all(&root).unwrap();
    seed_target(
        &root,
        "alpha",
        "# alpha\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOld.\n",
    );
    let marker = root.join("parser-argv");
    let script_path = root.join("parse.sh");
    fs::write(
        &script_path,
        format!(
            "#!/bin/sh\nread -r request\necho \"$@\" >> '{}'\ncase \"$request\" in\n*parse_target_units*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"units\":[{{\"name\":\"Alpha\",\"raw\":\"### Requirement: Alpha\\nOld.\\n\",\"scenarios\":[],\"start_line\":5,\"end_line\":6}}]}}' ;;\n*parse_delta*) printf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"delta\":{{\"added\":[{{\"name\":\"Beta\",\"raw\":\"### Requirement: Beta\\nNew.\\n\",\"scenarios\":[],\"line\":5}}],\"modified\":[],\"removed\":[],\"renamed\":[]}}}}' ;;\nesac\n",
            marker.display(),
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions =
            fs::metadata(&script_path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script_path, permissions).unwrap();
    }
    let script = script_path.to_string_lossy().into_owned();
    let mut structure = nbspec::structures::default_structure();
    structure
        .storage_profiles
        .push(nbspec::structures::StorageProfileDecl {
            id: "headings-two".to_string(),
            driver: "headings".to_string(),
            arguments: [
                ("unit-anchor".to_string(), "heading".to_string()),
                ("heading-level".to_string(), "2".to_string()),
            ]
            .into_iter()
            .collect(),
        });
    structure
        .storage_profiles
        .push(nbspec::structures::StorageProfileDecl {
            id: "headings-three".to_string(),
            driver: "headings".to_string(),
            arguments: [
                ("unit-anchor".to_string(), "heading".to_string()),
                ("heading-level".to_string(), "3".to_string()),
            ]
            .into_iter()
            .collect(),
        });
    let artifact = structure
        .artifacts
        .iter_mut()
        .find(|artifact| artifact.class_id == "specifications")
        .expect("default structure carries specifications");
    artifact.storage.profile = Some("headings-three".to_string());
    let part = structure
        .proposal_parts
        .iter_mut()
        .find(|part| part.class_id == "specifications")
        .expect("default structure carries a specifications part");
    part.storage.profile = Some("headings-two".to_string());
    let parser =
        ParserExtension::new("headings".to_string(), shell_command(&script));
    let report = merge_documents_with_structure(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Beta\nNew.\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        None,
        false,
        false,
        &ExtensionRegistry {
            parsers: [("headings".to_string(), parser)]
                .into_iter()
                .collect(),
            validators: vec![],
        },
        &structure,
        &granted_trust(&root),
    )
    .expect("profile-driven merge applies");
    assert_eq!(report.written.len(), 1);
    let body =
        fs::read_to_string(root.join("documentation/specifications/alpha.md"))
            .unwrap();
    assert!(
        body.contains("### Requirement: Beta"),
        "delta applied: {body}"
    );
    // Each side parses with its own effective configuration: the
    // delta parse carries the profile arguments while the target
    // parse carries the artifact's explicit override. Nothing is
    // silently dropped to the other side's values.
    let invocations = fs::read_to_string(&marker).unwrap();
    let mut lines: Vec<&str> = invocations.lines().collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        vec![
            "--heading-level=2 --unit-anchor=heading",
            "--heading-level=3 --unit-anchor=heading",
        ],
        "each side reaches the subprocess with its own effective invocation: {invocations:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_protocol_mismatch_refuses() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-protocol-mismatch");
    fs::create_dir_all(&root).unwrap();
    let response =
        serde_json::json!({"protocol": "nbspec-ext/0", "units": []})
            .to_string();
    let script = write_fixture(&root, "parser.sh", &response);
    let extension =
        ParserExtension::new("stale".to_string(), shell_command(&script));
    let error = extension.parse_target_units("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Protocol(_)),
        "old protocol refuses: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn rename_preserves_slot_body_and_sibling_scope() {
    // Rename in one document keeps its slot, body, and nested
    // content; a same-named unit in another document is untouched.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-rename-scoping");
    fs::create_dir_all(&root).unwrap();
    let doc1 = "# alpha\n\n## Requirements\n\n### Requirement: Alpha\nBody one.\n\n#### Scenario: Keeps\n- **WHEN** x\n- **THEN** y\n\n### Requirement: Beta\nBody two.\n";
    let doc2 =
        "# beta\n\n## Requirements\n\n### Requirement: Alpha\nOther body.\n";
    seed_target(&root, "alpha", doc1);
    seed_target(&root, "beta", doc2);
    let renaming = "# alpha\n\n## RENAMED Requirements\n\n- FROM: `### Requirement: Alpha`\n- TO: `### Requirement: Alpha2`\n";
    let noop_beta = "# beta\n\n## ADDED Requirements\n\n### Requirement: Alpha\nOther body.\n";
    let report = merge_documents(
        &[document("alpha", renaming), document("beta", noop_beta)],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .expect("rename applies");
    assert_eq!(
        report.written.len(),
        2,
        "rename writes; beta re-stamps under clean succession"
    );
    let target_of = |name: &str| {
        root.join(format!("documentation/specifications/{name}.md"))
    };
    let merged = fs::read_to_string(target_of("alpha")).unwrap();
    let renamed_at = merged.find("### Requirement: Alpha2").expect("renamed");
    let beta_at = merged.find("### Requirement: Beta").expect("sibling");
    assert!(
        renamed_at < beta_at,
        "renamed unit keeps its slot: {merged}"
    );
    assert!(merged.contains("Body one."), "body intact: {merged}");
    assert!(
        merged.contains("#### Scenario: Keeps"),
        "nested content intact: {merged}"
    );
    assert!(
        !merged.contains("### Requirement: Alpha\n"),
        "old header gone: {merged}"
    );
    let other = fs::read_to_string(target_of("beta")).unwrap();
    assert!(
        other.contains("### Requirement: Alpha\nOther body."),
        "same-named unit in the other document untouched: {other}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_nonzero_exit_refuses_despite_valid_json() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-exit-status");
    fs::create_dir_all(&root).unwrap();
    // Well-formed findings followed by a failed exit: no status
    // contract exists, so the response cannot be trusted.
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 3\n",
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let extension = ValidatorExtension::new(
        "vet".to_string(),
        shell_command(&script.to_string_lossy()),
    );
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Exit(_)),
        "non-zero exit refuses: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_missing_payload_refuses_as_malformed() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-missing-payload");
    fs::create_dir_all(&root).unwrap();
    // Version-only response answers no operation.
    let script =
        write_fixture(&root, "vet.sh", r##"{"protocol":"nbspec-ext/1"}"##);
    let extension =
        ValidatorExtension::new("vet".to_string(), shell_command(&script));
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Malformed(_)),
        "missing findings refuse: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_timeout_is_enforced() {
    use std::time::Duration;
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-timeout");
    fs::create_dir_all(&root).unwrap();
    let script = write_fixture(
        &root,
        "hang.sh",
        r##"{"protocol": "nbspec-ext/1", "units": []}"##,
    );
    // Fixture that sleeps instead of responding: rewrite to hang.
    std::fs::write(&script, "#!/bin/sh\nread -r request\nsleep 30\n").unwrap();
    let mut extension =
        ParserExtension::new("hang".to_string(), shell_command(&script));
    extension.timeout = Duration::from_millis(200);
    let error = extension.parse_target_units("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "stalled subprocess times out: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn extension_trailing_output_refuses() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-trailing");
    fs::create_dir_all(&root).unwrap();
    // Well-formed frame followed by a second line: the protocol is
    // one frame per invocation.
    let script = root.join("trail.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let extension = ValidatorExtension::new(
        "trail".to_string(),
        shell_command(&script.to_string_lossy()),
    );
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Malformed(_)),
        "trailing frames refuse: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn external_plan_incoherence_refuses_before_application() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-plan-coherence");
    fs::create_dir_all(&root).unwrap();
    seed_target(&root, "alpha", "# alpha\n\n## ADDED Requirements\n");
    // Fixture returns the same requirement under ADDED and
    // MODIFIED: cross-section conflict the native gate would
    // refuse, and the external plan must face the same bar. The
    // legacy global default selects the parser through the granted
    // preflight.
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "delta": {"added": [{"name": "X", "raw": "### Requirement: X\nA.\n", "scenarios": [], "line": 5}], "modified": [{"name": "X", "raw": "### Requirement: X\nM.\n", "scenarios": [], "line": 6}], "removed": [], "renamed": []}}).to_string();
    let script = write_fixture(&root, "delta.sh", &response);
    let parser =
        ParserExtension::new("fixture".to_string(), shell_command(&script));
    let error = merge_with_parser(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: X\nA.\n",
        )],
        &root,
        false,
        false,
        &ExtensionRegistry {
            parsers: [("fixture".to_string(), parser)].into_iter().collect(),
            validators: vec![],
        },
        "fixture",
    )
    .unwrap_err();
    assert!(
        matches!(error, nbspec::merging::MergeError::Refused { .. }),
        "incoherent external plan refuses: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn overlapping_spans_refuse_before_application() {
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-overlap");
    fs::create_dir_all(&root).unwrap();
    let response = serde_json::json!({"protocol": "nbspec-ext/1", "units": [{"name": "A", "raw": "### Requirement: A\nOne.\n", "scenarios": [], "start_line": 5, "end_line": 8}, {"name": "B", "raw": "### Requirement: B\nTwo.\n", "scenarios": [], "start_line": 7, "end_line": 9}]}).to_string();
    let script = write_fixture(&root, "units.sh", &response);
    let parser =
        ParserExtension::new("fixture".to_string(), shell_command(&script));
    seed_target(&root, "alpha", "# alpha\n\n## ADDED Requirements\n");
    let error = merge_with_parser(
        &[document(
            "alpha",
            "# alpha\n\n## ADDED Requirements\n\n### Requirement: Gamma\nNew.\n",
        )],
        &root,
        false,
        false,
        &ExtensionRegistry {
            parsers: [("fixture".to_string(), parser)]
                .into_iter()
                .collect(),
            validators: vec![],
        },
        "fixture",
    )
    .unwrap_err();
    assert!(
        matches!(error, nbspec::merging::MergeError::Refused { .. }),
        "overlapping spans refuse: {error:?}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn adjacent_units_with_blank_seam_and_unterminated_tail_merge_cleanly() {
    // The reviewer's exact adjacency case: the first unit ends on
    // a blank line and the second runs to EOF without a trailing
    // newline. Removing both must complete without indexing past
    // the rebuilt body, whatever the seam blank does.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-adjacent-seams");
    fs::create_dir_all(&root).unwrap();
    seed_target(
        &root,
        "alpha",
        "# alpha\n\n## Requirements\n\n### Requirement: Gone\nOld.\n\n### Requirement: AlsoGone\nOld too.",
    );
    let report = merge_documents(
        &[document(
            "alpha",
            "# alpha\n\n## REMOVED Requirements\n\n### Requirement: Gone\n\n### Requirement: AlsoGone\n",
        )],
        &root,
        "add-demo",
        "home",
        None,
        false,
        false,
        &ExtensionRegistry::native(),
    )
    .expect("adjacent removals merge");
    assert_eq!(report.written.len(), 1);
    let body =
        fs::read_to_string(root.join("documentation/specifications/alpha.md"))
            .unwrap();
    assert!(!body.contains("Gone"), "both units removed: {body}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn descendant_holding_the_pipe_does_not_wedge_merge() {
    // The direct child answers and exits, but a backgrounded
    // grandchild keeps stdout open: the frame is complete but no
    // EOF arrives, so the unified deadline decides, not the
    // descendant. The verdict must arrive promptly rather than
    // waiting for it.
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-descendant-pipe");
    fs::create_dir_all(&root).unwrap();
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\n( sleep 2 ) &\nprintf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 0\n",
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        shell_command(&script.to_string_lossy()),
    );
    extension.timeout = std::time::Duration::from_millis(300);
    let started = std::time::Instant::now();
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "open pipe after the frame times out: {error:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "the verdict never waits for the descendant"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(target_os = "linux")]
fn descendant_pipe_holders_die_with_the_request() {
    // Process-scope cleanup, proved with a lock: the grandchild
    // holds an exclusive flock while sleeping. A prompt Timeout
    // followed by an acquirable lock proves the group kill
    // reclaimed the pipe holder instead of stranding it. Requires
    // flock(1); skips honestly without it.
    if std::process::Command::new("flock")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: flock(1) unavailable; cannot prove holder death");
        return;
    }
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-descendant-kill");
    fs::create_dir_all(&root).unwrap();
    let lock = root.join("pipe.lock");
    let started_path = root.join("holder-started");
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nread -r request\n( flock \"{lock}\" -c \"touch \"{started}\" ; sleep 30\" ) &\nprintf '%s\\n' '{{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}}'\nexit 0\n",
            lock = lock.display(),
            started = started_path.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        shell_command(&script.to_string_lossy()),
    );
    extension.timeout = std::time::Duration::from_millis(300);
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "open pipe after the frame times out: {error:?}"
    );
    // The holder must have started (it is the only remaining pipe
    // writer), and then it must die with the request's scope.
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !started_path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "pipe holder never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let probe = std::process::Command::new("flock")
            .arg("-n")
            .arg(&lock)
            .arg("true")
            .status();
        if probe.map(|status| status.success()).unwrap_or(false) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "descendant survived the group kill"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(target_os = "linux")]
fn silent_holder_dies_on_no_reply_timeout() {
    // No-reply cleanup, proved with a lock: the grandchild holds
    // an exclusive flock while the direct child hangs without
    // ever answering. A prompt Timeout followed by an acquirable
    // lock proves the scope kill reclaimed the silent holder —
    // the no-output sibling of the descendant-pipe kill test.
    // Requires flock(1); skips honestly without it.
    if std::process::Command::new("flock")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: flock(1) unavailable; cannot prove holder death");
        return;
    }
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-no-reply-kill");
    fs::create_dir_all(&root).unwrap();
    let lock = root.join("silent.lock");
    let started_path = root.join("holder-started");
    let script = root.join("vet.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nread -r request\n( flock \"{lock}\" -c \"touch \"{started}\" ; sleep 30\" ) &\nsleep 30\n",
            lock = lock.display(),
            started = started_path.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        shell_command(&script.to_string_lossy()),
    );
    extension.timeout = std::time::Duration::from_millis(300);
    let started = std::time::Instant::now();
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "silent hang times out: {error:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the verdict never waits for the silent holder"
    );
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !started_path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "silent holder never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let probe = std::process::Command::new("flock")
            .arg("-n")
            .arg(&lock)
            .arg("true")
            .status();
        if probe.map(|status| status.success()).unwrap_or(false) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "silent holder survived the scope kill"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(unix)]
fn registered_parser_adjacent_spans_merge_cleanly() {
    // The reviewer's exact case through a registered parser: the
    // first unit ends on the separator blank and the second runs
    // to EOF without a trailing newline. External spans flow
    // through planning into the same guarded recompose, so the
    // double removal applies instead of panicking — and writes.
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("format-fixture-adjacent");
    fs::create_dir_all(&root).unwrap();
    seed_target(
        &root,
        "alpha",
        "# alpha\n\n## Requirements\n\n### Requirement: Gone\nOld.\n\n### Requirement: AlsoGone\nOld too.",
    );
    let script = root.join("parse.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nread -r request\ncase \"$request\" in\n*parse_target_units*) printf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"units\":[{\"name\":\"Gone\",\"raw\":\"### Requirement: Gone\\nOld.\\n\",\"scenarios\":[],\"start_line\":5,\"end_line\":7},{\"name\":\"AlsoGone\",\"raw\":\"### Requirement: AlsoGone\\nOld too.\",\"scenarios\":[],\"start_line\":8,\"end_line\":9}]}' ;;\n*parse_delta*) printf '%s\\n' '{\"protocol\":\"nbspec-ext/1\",\"delta\":{\"added\":[],\"modified\":[],\"removed\":[\"Gone\",\"AlsoGone\"],\"renamed\":[]}}' ;;\nesac\n",
    )
    .unwrap();
    fn chmod_x(path: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions = std::fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions).unwrap();
    }
    chmod_x(&script);
    let parser = ParserExtension::new(
        "adj".to_string(),
        shell_command(&script.to_string_lossy()),
    );
    let mut parsers = HashMap::new();
    parsers.insert("adj".to_string(), parser);
    // The legacy global default selects the parser through the
    // granted preflight; external spans then flow into the guarded
    // recompose.
    let report = merge_with_parser(
        &[document(
            "alpha",
            "# alpha\n\n## REMOVED Requirements\n\n### Requirement: Gone\n\n### Requirement: AlsoGone\n",
        )],
        &root,
        false,
        false,
        &ExtensionRegistry {
            parsers,
            validators: vec![],
        },
        "adj",
    )
    .expect("adjacent external spans merge");
    assert_eq!(report.written.len(), 1);
    let target = root.join("documentation/specifications/alpha.md");
    let body = std::fs::read_to_string(target).unwrap();
    assert!(
        !body.contains("Gone") && !body.contains("AlsoGone"),
        "both units removed: {body}"
    );
    fs::remove_dir_all(&root).unwrap();
}
/// Stdin mirror of the held-pipe regression tests: a megabyte
/// request against a child that never reads must time out
/// promptly. Stdin travels by staged file, never by pipe, so no
/// writer thread exists to wedge on backpressure.
#[test]
#[cfg(unix)]
fn extension_big_request_never_read_times_out() {
    use std::time::Duration;
    let _spawn_guard = extension_spawn_lock();
    let root = unique_temp_root("format-big-request");
    fs::create_dir_all(&root).unwrap();
    let script = write_fixture(&root, "hang.sh", "noop");
    // Never reads stdin, just sleeps past the deadline.
    std::fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
    let mut extension =
        ParserExtension::new("hang".to_string(), shell_command(&script));
    extension.timeout = Duration::from_secs(5);
    let big_document = format!("# alpha\n\n{}\n", "x".repeat(1024 * 1024));
    let started = std::time::Instant::now();
    let error = extension.parse_target_units(&big_document).unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "unread megabyte request times out instead of wedging: {error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "the verdict never waits out the sleeper"
    );
    fs::remove_dir_all(&root).unwrap();
}

/// Targeted privacy check: a staged request file must be
/// nameless from the start — exclusive `O_CREAT|O_EXCL` with
/// owner-only bits, unlinked before any byte is written, so no
/// failure path can leave named payload on disk. The open
/// description still reads back exactly what was staged.
#[test]
#[cfg(target_os = "linux")]
fn staged_request_leaves_no_named_file() {
    use std::os::unix::io::AsRawFd as _;
    let (mut staged, path) =
        nbspec::extension::stage_request_stdin("# probe\n")
            .expect("stage request");
    let mut content = String::new();
    use std::io::Read as _;
    staged
        .read_to_string(&mut content)
        .expect("read back through the open description");
    assert_eq!(content, "# probe\n\n");
    assert!(
        std::fs::File::open(&path).is_err(),
        "staged request must not be reopenable by path"
    );
    let link =
        std::fs::read_link(format!("/proc/self/fd/{}", staged.as_raw_fd()))
            .expect("fd link readable");
    assert!(
        link.to_string_lossy().ends_with(" (deleted)"),
        "staged file is nameless: {}",
        link.display()
    );
}
