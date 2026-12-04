//! Windows extension-confinement coverage: pure path/quoting/PE
//! logic runs on every platform; native spawn tests run only on
//! Windows via PowerShell fixtures (honest skip when `pwsh` is
//! absent, mirroring the `flock` pattern on Linux).

use std::path::PathBuf;

use nbspec::extension_windows_resolve::{
    build_windows_command_line, has_windows_drive_prefix,
    is_ambiguous_windows_relative_path, is_strictly_absolute_windows_path,
    quote_windows_arg, resolve_windows_bare_candidate_name,
    search_startup_path, verify_windows_pe_file,
};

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

#[test]
fn windows_quote_arg_vectors() {
    // MSVC / CommandLineToArgvW rules: empty quotes, bare words
    // pass through, interior quotes double their backslashes.
    assert_eq!(quote_windows_arg(""), "\"\"");
    assert_eq!(quote_windows_arg("plain"), "plain");
    assert_eq!(quote_windows_arg("hello world"), "\"hello world\"");
    assert_eq!(quote_windows_arg("a\"b"), "\"a\\\"b\"");
    // No metacharacters: passes through untouched, including a
    // trailing backslash (quoting only doubles backslashes
    // inside quotes).
    assert_eq!(quote_windows_arg("C:\\path\\"), "C:\\path\\");
    assert_eq!(
        quote_windows_arg("C:\\path with\\trailing\\"),
        "\"C:\\path with\\trailing\\\\\""
    );
    assert_eq!(
        quote_windows_arg("say \"hi\" now"),
        "\"say \\\"hi\\\" now\""
    );
}

#[test]
fn windows_command_line_quotes_argv0_and_args() {
    let line = build_windows_command_line(
        "C:\\Program Files\\vet\\vet.exe",
        &["-NoProfile".to_string(), "two words".to_string()],
    );
    assert_eq!(
        line,
        "\"C:\\Program Files\\vet\\vet.exe\" -NoProfile \"two words\""
    );
}

#[test]
fn windows_path_classification() {
    assert!(has_windows_drive_prefix("C:foo"));
    assert!(has_windows_drive_prefix("c:\\x"));
    assert!(!has_windows_drive_prefix("\\\\server\\share"));
    assert!(!has_windows_drive_prefix("relative"));

    assert!(is_ambiguous_windows_relative_path("C:foo.exe"));
    assert!(is_ambiguous_windows_relative_path("\\dir\\app.exe"));
    assert!(!is_ambiguous_windows_relative_path("C:\\dir\\app.exe"));
    assert!(!is_ambiguous_windows_relative_path(
        "\\\\server\\share\\app.exe"
    ));
    assert!(!is_ambiguous_windows_relative_path("bare"));
    assert!(!is_ambiguous_windows_relative_path("sub\\dir\\app.exe"));

    assert!(is_strictly_absolute_windows_path("C:\\dir\\app.exe"));
    assert!(is_strictly_absolute_windows_path("C:/dir/app.exe"));
    assert!(is_strictly_absolute_windows_path(
        "\\\\server\\share\\a.exe"
    ));
    assert!(!is_strictly_absolute_windows_path("C:foo.exe"));
    assert!(!is_strictly_absolute_windows_path("\\rooted.exe"));
    assert!(!is_strictly_absolute_windows_path("bare.exe"));
}

#[test]
fn windows_bare_candidate_mapping() {
    assert_eq!(
        resolve_windows_bare_candidate_name("vet").unwrap(),
        "vet.exe"
    );
    assert_eq!(
        resolve_windows_bare_candidate_name("vet.exe").unwrap(),
        "vet.exe"
    );
    assert_eq!(
        resolve_windows_bare_candidate_name("VET.EXE").unwrap(),
        "VET.EXE"
    );
    for script in ["vet.bat", "vet.cmd", "vet.ps1", "vet.vbs", "vet.js"] {
        assert!(
            resolve_windows_bare_candidate_name(script).is_err(),
            "{script} refuses"
        );
    }
    // Explicit non-exe extensions refuse rather than probing a
    // synthesized double extension.
    assert!(resolve_windows_bare_candidate_name("vet.com").is_err());
}

#[test]
fn windows_path_scan_finds_tools() {
    use std::env::join_paths;
    let root = unique_temp_root("windows-path-scan");
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let exe = tools.join("vet.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    // Portable entries only (absolute dirs); ambiguous Windows
    // entries are covered by the Windows-gated test below.
    let path_var = join_paths([tools.to_str().unwrap()]).unwrap();
    let cwd = std::env::current_dir().expect("absolute cwd");
    let found = search_startup_path("vet.exe", path_var.as_os_str(), &cwd)
        .expect("finds the tool");
    assert_eq!(found, cwd.join(&exe));
    assert!(
        search_startup_path(
            "missing.exe",
            path_var.as_os_str(),
            &std::env::current_dir().expect("absolute cwd")
        )
        .is_none()
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(windows)]
fn windows_path_scan_skips_ambiguous_entries() {
    use std::env::join_paths;
    let root = unique_temp_root("windows-path-ambiguous");
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let exe = tools.join("vet.exe");
    std::fs::write(&exe, b"MZ").unwrap();
    let path_var =
        join_paths(["C:relative", "\\rooted", tools.to_str().unwrap()])
            .unwrap();
    // The scan joins relative entries against the absolute
    // production-style cwd, exactly as resolve does at spawn.
    let cwd = std::env::current_dir().expect("absolute cwd");
    let found = search_startup_path("vet.exe", path_var.as_os_str(), &cwd)
        .expect("finds the tool past ambiguous entries");
    assert_eq!(found, cwd.join(&exe));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn windows_pe_verification_accepts_and_refuses() {
    let root = unique_temp_root("windows-pe-verify");
    std::fs::create_dir_all(&root).unwrap();
    let mut good = vec![0u8; 128];
    good[0..2].copy_from_slice(b"MZ");
    good[0x3c..0x40].copy_from_slice(&64u32.to_le_bytes());
    good[64..68].copy_from_slice(b"PE\0\0");
    let good_path = root.join("vet.exe");
    std::fs::write(&good_path, &good).unwrap();
    verify_windows_pe_file("vet", &good_path).expect("valid PE passes");

    let bad_path = root.join("bad.exe");
    std::fs::write(&bad_path, b"not a binary at all").unwrap();
    assert!(verify_windows_pe_file("bad", &bad_path).is_err());

    let truncated_path = root.join("short.exe");
    std::fs::write(&truncated_path, b"MZ").unwrap();
    assert!(verify_windows_pe_file("short", &truncated_path).is_err());

    let dir_path = root.join("dir.exe");
    std::fs::create_dir_all(&dir_path).unwrap();
    assert!(verify_windows_pe_file("dir", &dir_path).is_err());
    std::fs::remove_dir_all(&root).unwrap();
}

// ---------------------------------------------------------------------------
// Windows-native spawn tests (PowerShell fixtures).
// ---------------------------------------------------------------------------

/// Resolves a PowerShell host through the same strict path the
/// production spawn uses. Skips honestly when absent.
#[cfg(windows)]
fn find_pwsh() -> Option<String> {
    use nbspec::extension_windows_resolve::resolve_windows_executable;
    ["pwsh", "powershell"]
        .into_iter()
        .filter_map(|name| resolve_windows_executable(name).ok())
        .map(|path| path.to_string_lossy().into_owned())
        .next()
}

#[cfg(windows)]
fn write_ps1(root: &std::path::Path, name: &str, body: &str) -> String {
    let path = root.join(name);
    std::fs::write(&path, body).unwrap();
    path.to_string_lossy().into_owned()
}

#[cfg(windows)]
fn pick_free_port() -> u16 {
    let listener =
        std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.local_addr().expect("local addr").port()
}

#[cfg(windows)]
fn extension_spawn_lock() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::OnceLock;
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[test]
#[cfg(windows)]
fn windows_round_trip_over_stdio() {
    use nbspec::extension::ValidatorExtension;
    let Some(pwsh) = find_pwsh() else {
        eprintln!("SKIP: no pwsh/powershell on PATH");
        return;
    };
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("windows-round-trip");
    std::fs::create_dir_all(&root).unwrap();
    let script = write_ps1(
        &root,
        "vet.ps1",
        "$line = [Console]::In.ReadLine()\nWrite-Output '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 0\n",
    );
    let extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![
            pwsh,
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script,
        ],
    );
    let findings = extension.check("# alpha\n").expect("round trip works");
    assert!(findings.is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(windows)]
fn windows_silent_hang_times_out_with_reclamation() {
    use nbspec::extension::ValidatorExtension;
    let Some(pwsh) = find_pwsh() else {
        eprintln!("SKIP: no pwsh/powershell on PATH");
        return;
    };
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("windows-silent-hang");
    std::fs::create_dir_all(&root).unwrap();
    let port = pick_free_port();
    let started = root.join("holder-started");
    let script = write_ps1(
        &root,
        "hang.ps1",
        &format!(
            "$line = [Console]::In.ReadLine()\n\
             $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, {port})\n\
             $listener.Start()\n\
             New-Item -ItemType File -Path '{started}' | Out-Null\n\
             Start-Sleep -Seconds 60\n",
            started = started.display(),
        ),
    );
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![
            pwsh,
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script,
        ],
    );
    extension.timeout = std::time::Duration::from_secs(10);
    let started_at = std::time::Instant::now();
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "silent hang times out: {error:?}"
    );
    assert!(
        started_at.elapsed() < std::time::Duration::from_secs(30),
        "the verdict never waits out the sleeper"
    );
    // The holder must have bound the port, then died with the
    // Job scope: rebinding proves reclamation.
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !started.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "silent holder never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "silent holder survived the Job kill"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(windows)]
fn windows_descendant_holding_pipe_dies_with_request() {
    use nbspec::extension::ValidatorExtension;
    let Some(pwsh) = find_pwsh() else {
        eprintln!("SKIP: no pwsh/powershell on PATH");
        return;
    };
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("windows-descendant");
    std::fs::create_dir_all(&root).unwrap();
    let port = pick_free_port();
    let started = root.join("holder-started");
    let log = root.join("fixture.log");
    let grandchild = write_ps1(
        &root,
        "grandchild.ps1",
        &format!(
            // Bind first, marker after: the marker proves
            // readiness (a live grandchild holding the port), not
            // mere birth. Every step appends to the fixture log
            // so one run always yields the full causal chain.
            "Add-Content -Path '{log}' -Value 'grandchild-born'\n\
             try {{\n\
             $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, {port})\n\
             $listener.Start()\n\
             Add-Content -Path '{log}' -Value 'grandchild-bound'\n\
             }} catch {{\n\
             Add-Content -Path '{log}' -Value \"grandchild-bind-failed $_\"\n\
             exit 8\n\
             }}\n\
             New-Item -ItemType File -Path '{started}' | Out-Null\n\
             Start-Sleep -Seconds 60\n",
            started = started.display(),
            log = log.display(),
        ),
    );
    let script = write_ps1(
        &root,
        "vet.ps1",
        &format!(
            "Add-Content -Path '{log}' -Value 'script-started'\n\
             $line = [Console]::In.ReadLine()\n\
             Add-Content -Path '{log}' -Value 'script-read-request'\n\
             $pwsh = (Get-Command pwsh -ErrorAction SilentlyContinue).Source\n\
             if (-not $pwsh) {{ $pwsh = (Get-Command powershell).Source }}\n\
             Add-Content -Path '{log}' -Value \"script-pwsh=$pwsh\"\n\
             try {{\n\
             $cmdline = 'start /b \"\" \"' + $pwsh + '\" -NoProfile -ExecutionPolicy Bypass -File \"' + '{grandchild}' + '\"'\n\
             Add-Content -Path '{log}' -Value \"script-cmdline=$cmdline\"\n\
             cmd /c $cmdline\n\
             Add-Content -Path '{log}' -Value \"script-start-returned rc=$LASTEXITCODE\"\n\
             }} catch {{\n\
             Add-Content -Path '{log}' -Value \"script-start-failed $_\"\n\
             exit 7\n\
             }}\n\
             Write-Output '{{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}}'\n\
             Add-Content -Path '{log}' -Value 'script-frame-written'\n\
             exit 0\n",
            log = log.display(),
        ),
    );
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![
            pwsh,
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script,
        ],
    );
    extension.timeout = std::time::Duration::from_secs(20);
    let started_at = std::time::Instant::now();
    // The verdict must not depend on fixture timing: run the
    // check on a worker while this thread gates on fixture
    // readiness (marker plus a refused bind proves a live
    // grandchild holding the pipe BEFORE the verdict lands).
    // Missing tooling skips honestly; missing readiness FAILS —
    // a Timeout without a ready fixture would prove nothing
    // about descendant reclamation, and an early Ok would pass
    // vacuously.
    let check_handle =
        std::thread::spawn(move || extension.check("# alpha\n"));
    let ready_deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut ready = false;
    while std::time::Instant::now() < ready_deadline {
        let bound_elsewhere =
            std::net::TcpListener::bind(("127.0.0.1", port)).is_err();
        if started.exists() && bound_elsewhere {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let result = check_handle.join().expect("check thread panicked");
    let fixture_log =
        std::fs::read_to_string(&log).unwrap_or_else(|_| "<no log>".into());
    assert!(
        ready,
        "fixture never became ready within 30s; fixture log:\n{fixture_log}"
    );
    match result {
        Err(nbspec::extension::ExtensionFailure::Timeout) => {
            assert!(
                started_at.elapsed() < std::time::Duration::from_secs(90),
                "the verdict never waits out the sleeper"
            );
            let deadline =
                std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "descendant survived the Job kill; fixture log:\n{fixture_log}"
                );
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        },
        Err(other) => panic!(
            "expected Timeout, got {other:?}; fixture log:\n{fixture_log}"
        ),
        Ok(findings) => panic!(
            "expected Timeout (pipe held by the ready grandchild), got \
             Ok({findings:?}): its stdout was not inherited from the script; \
             fixture log:\n{fixture_log}"
        ),
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(windows)]
fn windows_nonzero_exit_refuses() {
    use nbspec::extension::ValidatorExtension;
    let Some(pwsh) = find_pwsh() else {
        eprintln!("SKIP: no pwsh/powershell on PATH");
        return;
    };
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("windows-exit-status");
    std::fs::create_dir_all(&root).unwrap();
    let script = write_ps1(
        &root,
        "vet.ps1",
        "$line = [Console]::In.ReadLine()\nWrite-Output '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 3\n",
    );
    let extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![
            pwsh,
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script,
        ],
    );
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Exit(_)),
        "non-zero exit refuses: {error:?}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
#[cfg(windows)]
fn windows_trailing_output_refuses() {
    use nbspec::extension::ValidatorExtension;
    let Some(pwsh) = find_pwsh() else {
        eprintln!("SKIP: no pwsh/powershell on PATH");
        return;
    };
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("windows-trailing");
    std::fs::create_dir_all(&root).unwrap();
    let script = write_ps1(
        &root,
        "vet.ps1",
        "$line = [Console]::In.ReadLine()\nWrite-Output '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nWrite-Output '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 0\n",
    );
    let extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![
            pwsh,
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script,
        ],
    );
    let error = extension.check("# alpha\n").unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Malformed(_)),
        "trailing frames refuse: {error:?}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Out-of-Job-holder regression test for the cancellable frame
/// reader: a pipe held open past the deadline by a writer this
/// Job will never kill must still time out promptly with the read
/// confirmed finished — never wedge a worker thread. The write
/// end stays open (simulating the inheriting outsider) while
/// only a fragment arrives, so a blocking reader would hang here
/// forever.
#[test]
#[cfg(windows)]
fn windows_held_pipe_cannot_wedge_frame_read() {
    use std::os::windows::io::FromRawHandle as _;
    let mut read_handle: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut write_handle: *mut std::ffi::c_void = std::ptr::null_mut();
    let sa = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<
            windows_sys::Win32::Security::SECURITY_ATTRIBUTES,
        >() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 0,
    };
    // SAFETY: out-params receive valid owned pipe handles.
    let ok = unsafe {
        windows_sys::Win32::System::Pipes::CreatePipe(
            &mut read_handle,
            &mut write_handle,
            &sa,
            0,
        )
    };
    assert_ne!(ok, 0, "CreatePipe succeeds");
    assert!(!read_handle.is_null() && !write_handle.is_null());
    // SAFETY: CreatePipe succeeded with valid owned handles.
    let reader = unsafe { std::fs::File::from_raw_handle(read_handle) };
    // SAFETY: same for the write end, held open for the test.
    let mut writer = unsafe { std::fs::File::from_raw_handle(write_handle) };
    use std::io::Write as _;
    // A fragment, never a complete value, then silence with the
    // write end held open: the only correct verdict is Timeout.
    writeln!(writer, "{{\"incomplete\": ").expect("write fragment");
    let started = std::time::Instant::now();
    let outcome = nbspec::extension_windows::read_response_frame(
        reader,
        started + std::time::Duration::from_millis(500),
    );
    assert!(
        matches!(outcome, Err(nbspec::extension::ExtensionFailure::Timeout)),
        "held-open pipe times out instead of wedging: {outcome:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the verdict arrives at the deadline, not at pipe close"
    );
    // The write end staying open here is the point: dropping it
    // would close the scenario this test pins down.
    std::mem::forget(writer);
}

/// Stdin mirror of the held-pipe reader test: a megabyte request
/// against a child that never reads must time out promptly.
/// Stdin travels by staged file, never by pipe, so no writer
/// thread exists to wedge on backpressure — this test locks in
/// that structural property rather than any particular timing.
#[test]
#[cfg(windows)]
fn windows_big_request_never_read_times_out() {
    use nbspec::extension::ValidatorExtension;
    let Some(pwsh) = find_pwsh() else {
        eprintln!("SKIP: no pwsh/powershell on PATH");
        return;
    };
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("windows-big-request");
    std::fs::create_dir_all(&root).unwrap();
    let script = write_ps1(&root, "hang.ps1", "Start-Sleep -Seconds 60\n");
    let mut extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![
            pwsh,
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script,
        ],
    );
    extension.timeout = std::time::Duration::from_secs(10);
    let big_document = format!("# alpha\n\n{}\n", "x".repeat(1024 * 1024));
    let started = std::time::Instant::now();
    let error = extension.check(&big_document).unwrap_err();
    assert!(
        matches!(error, nbspec::extension::ExtensionFailure::Timeout),
        "unread megabyte request times out instead of wedging: {error:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(30),
        "the verdict never waits out the sleeper"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Targeted privacy check: a staged request file must not be
/// reopenable by path — exclusive create, no sharing, and
/// delete-on-close mean the name is unusable from the moment it
/// exists, so document bytes are unreachable except through the
/// handed-out handle.
#[test]
#[cfg(windows)]
fn staged_request_is_unopenable_by_path() {
    let (staged, path) =
        nbspec::extension_windows_spawn::stage_request_stdin(b"# probe\n")
            .expect("stage request");
    // Hold the handle open exactly as production does while
    // asserting: no pathname open may succeed.
    let _keep_open = &staged;
    assert!(
        std::fs::File::open(&path).is_err(),
        "staged request must not be reopenable by path"
    );
}

/// Concurrent unrelated spawns must not wedge extension calls
/// or corrupt their verdicts: while several extensions run
/// sequentially, background threads spawn unrelated children as
/// fast as possible — some exiting immediately, some sleeping
/// with whatever they inherit held open. Whatever interleaving
/// lands inside the inheritable-handle window, every call must
/// terminate within its own budget with a fail-closed verdict:
/// `Ok` on a clean run, `Timeout` when a holder delays EOF. Any
/// other outcome (notably `Malformed` from garbled bytes, a
/// panic, or a hang) fails loudly, as does exceeding the budget.
///
/// What this proves and what it does not: it proves bounded,
/// fail-closed behavior under adversarial concurrent spawning —
/// an unrelated inheritor can delay (never wedge) a verdict and
/// can never silently corrupt one. It does not prove the
/// absence of inheritance itself, which no test can observe
/// from outside the inheriting process; absence is carried by
/// the spawn lock (in-crate spawns) plus fail-closed verdicts
/// (everything else). Unix needs no analog: Rust's std closes
/// non-stdio fds at spawn (CLOEXEC), so foreign spawns cannot
/// inherit extension pipes there at all.
#[test]
#[cfg(windows)]
fn windows_unrelated_spawns_never_wedge_extension_calls() {
    use nbspec::extension::ValidatorExtension;
    use std::sync::atomic::{AtomicBool, Ordering};
    let Some(pwsh) = find_pwsh() else {
        eprintln!("SKIP: no pwsh/powershell on PATH");
        return;
    };
    let _guard = extension_spawn_lock();
    let root = unique_temp_root("windows-chaos-spawn");
    std::fs::create_dir_all(&root).unwrap();
    let script = write_ps1(
        &root,
        "vet.ps1",
        "$line = [Console]::In.ReadLine()\nWrite-Output '{\"protocol\":\"nbspec-ext/1\",\"findings\":[]}'\nexit 0\n",
    );
    let extension = ValidatorExtension::new(
        "vet".to_string(),
        vec![
            pwsh,
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script,
        ],
    );
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let spawn_fast = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = std::process::Command::new("cmd")
                    .args(["/c", "exit", "0"])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        })
    };
    let spawn_sleepers = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                // Holds whatever it inherits open for ~2s, then
                // exits on its own: no cleanup tracking needed.
                let _ = std::process::Command::new("cmd")
                    .args(["/c", "timeout", "/t", "2", "/nobreak"])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        })
    };
    let mut clean = 0;
    let mut interrupted = 0;
    for _ in 0..6 {
        let mut probed = extension.clone();
        probed.timeout = std::time::Duration::from_secs(5);
        match probed.check("# alpha\n") {
            Ok(findings) => {
                assert!(
                    findings.is_empty(),
                    "clean run returns clean findings"
                );
                clean += 1;
            },
            Err(nbspec::extension::ExtensionFailure::Timeout) => {
                interrupted += 1;
            },
            Err(other) => {
                panic!("unexpected verdict under concurrent spawn: {other:?}")
            },
        }
    }
    stop.store(true, Ordering::Relaxed);
    spawn_fast.join().expect("fast spawner joins");
    spawn_sleepers.join().expect("sleeper spawner joins");
    eprintln!(
        "chaos: {clean} clean, {interrupted} interrupted by concurrent spawns"
    );
    std::fs::remove_dir_all(&root).unwrap();
}
