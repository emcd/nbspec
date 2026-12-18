//! Notebook store-selection parity through the public entry
//! points: with distinguishable same-name notebooks in two
//! stores, an explicit `NB_DIR` must outrank a conflicting rc
//! assignment (0.4.6 precedence) on both the CLI and the MCP
//! server, while rc-only (`NBRC_PATH`) and default-store
//! resolution keep working without executing the rc.

use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{Value, json};

use super::harness::Fixture;
use super::lifecycle::{commit_notebook, nbspec, stderr_of, stdout_of};
use super::mcp_client::McpHarness;

fn build_command(
    fixture: &Fixture,
    overrides: &[(&str, Option<&str>)],
    arguments: &[&str],
) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nbspec"));
    fixture.configure_std(&mut command);
    for (key, value) in overrides {
        match value {
            Some(text) => {
                command.env(key, text);
            },
            None => {
                command.env_remove(key);
            },
        }
    }
    command
        .env("NBSPEC_CONFIG_DIR", fixture.configuration_directory())
        .args(["--notebook", fixture.notebook()])
        .args(arguments);
    command
}

fn run_with_env(
    fixture: &Fixture,
    overrides: &[(&str, Option<&str>)],
    arguments: &[&str],
) -> Output {
    commit_notebook(fixture);
    build_command(fixture, overrides, arguments)
        .output()
        .unwrap()
}

/// Like [`run_with_env`] but fails the test if the spawned
/// binary does not finish within a bounded deadline — a store
/// decision that wrongly opens a FIFO rc path blocks its probe
/// read forever, which an unbounded spawn would hide as a hang.
/// The child is polled on the calling thread and killed and
/// reaped on timeout, so a hung binary never leaks.
fn run_with_timeout(
    fixture: &Fixture,
    overrides: &[(&str, Option<&str>)],
    arguments: &[&str],
) -> Output {
    use std::io::Read;
    use std::process::Stdio;

    commit_notebook(fixture);
    let mut command = build_command(fixture, overrides, arguments);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn nbspec");
    let mut stdout_pipe = child.stdout.take().expect("stdout pipe");
    let mut stderr_pipe = child.stderr.take().expect("stderr pipe");
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        match child.try_wait().expect("poll spawned nbspec") {
            Some(status) => {
                let stdout = stdout_thread.join().unwrap();
                let stderr = stderr_thread.join().unwrap();
                return Output {
                    status,
                    stdout,
                    stderr,
                };
            },
            None if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            },
            None => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                panic!(
                    "spawned nbspec hung past the deadline (rc FIFO opened?)"
                );
            },
        }
    }
}

fn assert_display_found(fixture: &Fixture, output: &Output, id: &str) {
    assert!(
        output.status.success(),
        "display {id} (notebook {}) must succeed: {}",
        fixture.notebook(),
        stderr_of(output)
    );
    assert!(
        stdout_of(output).contains(id),
        "display output must name {id}: {}",
        stdout_of(output)
    );
}

fn assert_display_not_found(output: &Output, notebook: &str, id: &str) {
    let _ = notebook;
    assert!(!output.status.success(), "{}", stdout_of(output));
    // A namespace absent from an existing notebook surfaces the
    // selector not-found from the metadata load (pre-existing
    // display behavior); the distinguishing evidence is failure
    // naming the requested proposal, never a successful render.
    let combined = format!("{}{}", stdout_of(output), stderr_of(output));
    assert!(
        combined.contains("not found") && combined.contains(id),
        "expected not-found outcome naming {id}: {combined}"
    );
}

/// Seeds store A (the fixture notebook) with `add-alpha` and a
/// second store B holding a same-name notebook with `add-beta`,
/// plus an rc file assigning store B. Returns each store path
/// and the rc file path.
fn seed_stores(fixture: &Fixture) -> (PathBuf, PathBuf) {
    let created =
        nbspec(fixture, &["create", "add-alpha", "--title", "Alpha"]);
    assert!(created.status.success(), "{}", stderr_of(&created));

    let store_b = fixture.notebook_path().parent().unwrap().join("store-b");
    std::fs::create_dir_all(&store_b).unwrap();
    let created_b = run_with_env(
        fixture,
        &[
            ("NB_DIR", Some(store_b.to_str().unwrap())),
            ("NBRC_PATH", None),
        ],
        &["create", "add-beta", "--title", "Beta"],
    );
    assert!(created_b.status.success(), "{}", stderr_of(&created_b));
    assert!(
        store_b
            .join(fixture.notebook())
            .join("proposals/add-beta")
            .is_dir(),
        "seed must land add-beta in store B"
    );

    let rc_file = fixture.project_root().join("store-test.nbrc");
    std::fs::write(&rc_file, format!("NB_DIR={}\n", store_b.display()))
        .unwrap();
    (store_b, rc_file)
}

#[tokio::test]
async fn rc_assignment_overrides_explicit_nb_dir_on_cli_and_mcp() {
    let fixture = Fixture::new();
    let (store_b, rc_file) = seed_stores(&fixture);
    let rc_text = rc_file.to_str().unwrap();
    // Resolver-default precedence (real `nb` semantics): the
    // fixture environment exports NB_DIR=<store A>, but a
    // declarative rc assignment to store B overrides the seed.
    let overrides: &[(&str, Option<&str>)] = &[("NBRC_PATH", Some(rc_text))];

    let beta =
        run_with_env(&fixture, overrides, &["display", "status", "add-beta"]);
    assert_display_found(&fixture, &beta, "add-beta");
    let alpha =
        run_with_env(&fixture, overrides, &["display", "status", "add-alpha"]);
    assert_display_not_found(&alpha, fixture.notebook(), "add-alpha");

    // The precedence change covers writes too: a create under
    // the conflicting environment lands only in store B.
    let written = run_with_env(
        &fixture,
        overrides,
        &["create", "add-delta", "--title", "Delta"],
    );
    assert!(written.status.success(), "{}", stderr_of(&written));
    assert!(
        store_b
            .join(fixture.notebook())
            .join("proposals/add-delta")
            .is_dir(),
        "conflicting create must land in the rc-selected store B"
    );
    assert!(
        !fixture.notebook_path().join("proposals/add-delta").exists(),
        "conflicting create must not land in the seeded store A"
    );

    // The MCP server constructs its client through the same
    // shared configuration and must select the same store.
    let mut harness =
        McpHarness::spawn_with_overrides(&fixture, overrides).await;
    let response = harness
        .call_tool(
            "display",
            json!({"view": "status", "proposal_id": "add-beta"})
                .as_object()
                .cloned()
                .expect("display args object"),
        )
        .await;
    let result = response.get("result").expect("result");
    assert!(
        result.get("isError").and_then(Value::as_bool) != Some(true),
        "add-beta must resolve through the MCP server: {response}"
    );

    let response = harness
        .call_tool(
            "display",
            json!({"view": "status", "proposal_id": "add-alpha"})
                .as_object()
                .cloned()
                .expect("display args object"),
        )
        .await;
    let result = response.get("result").expect("result");
    assert_eq!(
        result.get("isError").and_then(Value::as_bool),
        Some(true),
        "add-alpha must not resolve through the MCP server: {response}"
    );
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("not found") && text.contains("add-alpha"),
        "MCP outcome must name the missing proposal: {text}"
    );
}

#[test]
fn rc_only_and_default_store_resolution_on_cli() {
    let fixture = Fixture::new();
    let (_store_b, rc_file) = seed_stores(&fixture);
    let rc_text = rc_file.to_str().unwrap();

    // rc-only: NB_DIR unset, custom NBRC_PATH assigns store B.
    let rc_only: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", Some(rc_text))];
    let beta =
        run_with_env(&fixture, rc_only, &["display", "status", "add-beta"]);
    assert_display_found(&fixture, &beta, "add-beta");
    let alpha =
        run_with_env(&fixture, rc_only, &["display", "status", "add-alpha"]);
    assert_display_not_found(&alpha, fixture.notebook(), "add-alpha");

    // Baseline rejects a nonempty relative custom NBRC_PATH
    // (validation before read); that rejection is preserved.
    let relative_rc: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", Some("store-test.nbrc"))];
    let rejected = run_with_env(
        &fixture,
        relative_rc,
        &["display", "status", "add-beta"],
    );
    assert!(!rejected.status.success(), "{}", stdout_of(&rejected));
    let combined = format!("{}{}", stdout_of(&rejected), stderr_of(&rejected));
    assert!(
        combined.contains("NBRC_PATH") && combined.contains("absolute"),
        "relative custom rc must be refused by name: {combined}"
    );
}

/// Lexical relative path from `from` to `to` (both absolute),
/// for exercising cwd-relative store selection.
fn relative_to(from: &std::path::Path, to: &std::path::Path) -> PathBuf {
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let common = from_parts
        .iter()
        .zip(&to_parts)
        .take_while(|(left, right)| left == right)
        .count();
    let mut relative = PathBuf::new();
    for _ in common..from_parts.len() {
        relative.push("..");
    }
    for part in &to_parts[common..] {
        relative.push(part.as_os_str());
    }
    relative
}

#[tokio::test]
async fn relative_explicit_nb_dir_selects_store_on_cli_and_mcp() {
    let fixture = Fixture::new();
    let (store_b, _rc_file) = seed_stores(&fixture);
    let relative = relative_to(fixture.project_root(), &store_b);
    assert!(
        relative.is_relative(),
        "seed relative store path must stay relative: {relative:?}"
    );
    let relative_text = relative.to_str().unwrap();
    let overrides: &[(&str, Option<&str>)] =
        &[("NB_DIR", Some(relative_text)), ("NBRC_PATH", None)];

    let beta =
        run_with_env(&fixture, overrides, &["display", "status", "add-beta"]);
    assert_display_found(&fixture, &beta, "add-beta");
    let alpha =
        run_with_env(&fixture, overrides, &["display", "status", "add-alpha"]);
    assert_display_not_found(&alpha, fixture.notebook(), "add-alpha");

    let mut harness =
        McpHarness::spawn_with_overrides(&fixture, overrides).await;
    let response = harness
        .call_tool(
            "display",
            json!({"view": "status", "proposal_id": "add-beta"})
                .as_object()
                .cloned()
                .expect("display args object"),
        )
        .await;
    let result = response.get("result").expect("result");
    assert!(
        result.get("isError").and_then(Value::as_bool) != Some(true),
        "relative NB_DIR must resolve add-beta through MCP: {response}"
    );
}

#[test]
fn relative_fifo_rc_rejected_before_any_read() {
    let fixture = Fixture::new();
    seed_stores(&fixture);
    let fifo = fixture.project_root().join("order.fifo");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success(), "mkfifo failed");

    // A relative custom rc is rejected before any read, FIFO or
    // otherwise, with NB_DIR unset (opening it would block).
    let relative_fifo: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", Some("order.fifo"))];
    let rejected = run_with_timeout(
        &fixture,
        relative_fifo,
        &["display", "status", "add-alpha"],
    );
    assert!(!rejected.status.success(), "{}", stdout_of(&rejected));
    let combined = format!("{}{}", stdout_of(&rejected), stderr_of(&rejected));
    assert!(
        combined.contains("NBRC_PATH") && combined.contains("absolute"),
        "relative FIFO rc must be refused before read: {combined}"
    );
}

#[tokio::test]
async fn active_fifo_rc_is_consumed_once_at_mcp_startup() {
    use std::io::Write;

    let fixture = Fixture::new();
    let (_store_b, _rc_file) = seed_stores(&fixture);
    // Seed a ready notebook in the default store.
    std::fs::create_dir_all(fixture.home_dir().join(".nb")).unwrap();
    let default_only: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", None)];
    let created = run_with_env(
        &fixture,
        default_only,
        &["create", "add-gamma", "--title", "Gamma"],
    );
    assert!(created.status.success(), "{}", stderr_of(&created));

    // One-shot rc source: a FIFO whose single writer supplies
    // one plain assignment and closes. Any second consumer
    // would block forever; startup must consume it exactly once
    // (by the resolver, not by an app-level probe).
    let fifo = fixture.project_root().join("active.fifo");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success(), "mkfifo failed");
    let assignment =
        format!("NB_DIR={}\n", fixture.home_dir().join(".nb").display());
    let writer_path = fifo.clone();
    std::thread::spawn(move || {
        let mut file = std::fs::File::create(&writer_path).unwrap();
        file.write_all(assignment.as_bytes()).unwrap();
    });

    let fifo_text = fifo.to_str().unwrap();
    let overrides: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", Some(fifo_text))];
    let mut harness =
        McpHarness::spawn_uninitialized_with_overrides(&fixture, overrides)
            .await;
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        harness.initialize(),
    )
    .await
    .expect("MCP initialize must complete on one-shot FIFO rc");
}

/// Post-`issues/37` pins: these assert the authoritative
/// resolver rc outcomes (branch-swap landed upstream, lock at
/// 0.5.3) with no local probe on our side.
#[test]
fn missing_custom_rc_falls_through_to_default_store() {
    let fixture = Fixture::new();
    seed_stores(&fixture);
    std::fs::create_dir_all(fixture.home_dir().join(".nb")).unwrap();
    let absent_rc = fixture.project_root().join("no-such.nbrc");
    let absent_text = absent_rc.to_str().unwrap();
    let default_only: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", Some(absent_text))];
    let created = run_with_env(
        &fixture,
        default_only,
        &["create", "add-gamma", "--title", "Gamma"],
    );
    assert!(created.status.success(), "{}", stderr_of(&created));
    assert!(
        fixture
            .home_dir()
            .join(".nb")
            .join(fixture.notebook())
            .join("proposals/add-gamma")
            .is_dir(),
        "missing custom rc must fall through to ~/.nb"
    );
    let gamma = run_with_env(
        &fixture,
        default_only,
        &["display", "status", "add-gamma"],
    );
    assert_display_found(&fixture, &gamma, "add-gamma");
}

#[test]
fn invalid_active_rc_hard_errors() {
    let fixture = Fixture::new();
    seed_stores(&fixture);
    // Custom rc naming a directory: hard error, not fallback.
    let bad_rc = fixture.project_root().join("badrc.dir");
    std::fs::create_dir_all(&bad_rc).unwrap();
    let bad_text = bad_rc.to_str().unwrap();
    let bad_only: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", Some(bad_text))];
    let bad =
        run_with_env(&fixture, bad_only, &["display", "status", "add-beta"]);
    assert!(!bad.status.success(), "{}", stdout_of(&bad));
    let combined = format!("{}{}", stdout_of(&bad), stderr_of(&bad));
    assert!(
        combined.contains("badrc.dir"),
        "unreadable custom rc must refuse by path: {combined}"
    );
    // Default rc (~/.nbrc) as a directory: same hard error.
    let default_rc_dir = fixture.home_dir().join(".nbrc");
    std::fs::create_dir_all(&default_rc_dir).unwrap();
    let no_rc_override: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", None)];
    let bad_default = run_with_env(
        &fixture,
        no_rc_override,
        &["display", "status", "add-beta"],
    );
    assert!(!bad_default.status.success(), "{}", stdout_of(&bad_default));
    let combined =
        format!("{}{}", stdout_of(&bad_default), stderr_of(&bad_default));
    assert!(
        combined.contains(".nbrc"),
        "unreadable default rc must refuse by path: {combined}"
    );
    std::fs::remove_dir(&default_rc_dir).unwrap();
}

#[test]
fn malformed_fifo_rc_hard_errors_at_first_resolution() {
    use std::io::Write;

    let fixture = Fixture::new();
    seed_stores(&fixture);
    // Seed distinguishable fallback data: the same proposal id
    // in the default store, so a suppressed rc error falling
    // back to the default store would succeed and fail here for
    // the right reason (not for a missing notebook).
    std::fs::create_dir_all(fixture.home_dir().join(".nb")).unwrap();
    let default_only: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", None)];
    let seeded = run_with_env(
        &fixture,
        default_only,
        &["create", "add-alpha", "--title", "Fallback alpha"],
    );
    assert!(seeded.status.success(), "{}", stderr_of(&seeded));
    let fifo = fixture.project_root().join("malformed.fifo");
    let made = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success(), "mkfifo failed");
    let writer_path = fifo.clone();
    std::thread::spawn(move || {
        let mut file = std::fs::File::create(&writer_path).unwrap();
        file.write_all(&[0xff, 0xfe]).unwrap();
    });
    let fifo_text = fifo.to_str().unwrap();
    let overrides: &[(&str, Option<&str>)] =
        &[("NB_DIR", None), ("NBRC_PATH", Some(fifo_text))];
    let refused = run_with_timeout(
        &fixture,
        overrides,
        &["display", "status", "add-alpha"],
    );
    assert!(
        !refused.status.success(),
        "malformed one-shot rc must hard-error, not fall back: {}",
        stdout_of(&refused)
    );
    let combined = format!("{}{}", stdout_of(&refused), stderr_of(&refused));
    assert!(
        combined.contains("malformed.fifo"),
        "refusal must name the rc path: {combined}"
    );
    assert!(
        combined.contains("UTF-8"),
        "refusal must carry the invalid-data diagnostic: {combined}"
    );
}
