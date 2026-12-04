//! Windows confinement for third-party extension subprocesses.
//!
//! Pattern provenance: mirrors the reviewed mcp-revolver process
//! layer (private Job Object established atomically at spawn via
//! `STARTUPINFOEXW`, handle-anchored bounded teardown, strict
//! executable pinning). Deliberate local deltas: nbspec keeps its
//! synchronous threaded stdio with an independently cancellable
//! pipe reader (deadline-polled, never blocked indefinitely, so
//! even an out-of-Job pipe holder cannot wedge the verdict), and
//! resolves bare program names through an explicit `PATH` scan
//! with PE verification instead of requiring absolute paths at
//! registration.
//!
//! Every rejection ground of the earlier `taskkill` fallback is
//! closed by construction: no killer binary (handle-only
//! teardown), no unbounded waits (single unified deadline over
//! transfer, response, and exit, with bounded lock acquisition
//! counted inside it), no discarded failures (typed errors;
//! teardown and thread-join outcomes are verdicts, never
//! dropped), no numeric-PID identity (kernel `OwnedHandle`s held
//! open for the whole invocation), and no detached I/O left
//! standing (the reader is deadline-polled; threads join with a
//! bound and their outcomes are preserved).

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::fs::File;
#[cfg(windows)]
use std::mem::{size_of, zeroed};
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, OwnedHandle};
#[cfg(windows)]
use std::ptr::null_mut;
#[cfg(windows)]
use std::sync::mpsc;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::extension_windows_resolve::resolve_windows_executable;
#[cfg(windows)]
use crate::extension_windows_spawn::{
    spawn_windows_extension, stage_request_stdin,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, GetLastError, WAIT_OBJECT_0,
};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::{
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JobObjectBasicAccountingInformation, QueryInformationJobObject,
    TerminateJobObject,
};
#[cfg(windows)]
use windows_sys::Win32::System::Pipes::PeekNamedPipe;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, WaitForSingleObject,
};

#[cfg(windows)]
use crate::extension::{
    ExtensionFailure, MAX_FRAME_BYTES, WireRequest, WireResponse,
};

/// Kernel-anchored ownership of one extension child: the direct
/// process handle plus the private Job handle, both held open
/// for the whole invocation so numeric IDs can never be
/// recycled underneath us. `terminated` records the single
/// `TerminateJobObject` and `terminate_ok` its outcome (or that
/// no kill was needed); the exit code is observed, never
/// signalled by.
#[cfg(windows)]
pub(crate) struct WindowsChild {
    process: Option<OwnedHandle>,
    job: Option<OwnedHandle>,
    terminated: bool,
    terminate_ok: bool,
    exit_code: Option<u32>,
}

#[cfg(windows)]
impl WindowsChild {
    /// Binds an already-created process and its private Job into
    /// supervised ownership. Called immediately after
    /// `CreateProcessW` returns, before the primary thread is
    /// resumed.
    pub(crate) fn new(process: OwnedHandle, job: OwnedHandle) -> Self {
        Self {
            process: Some(process),
            job: Some(job),
            terminated: false,
            terminate_ok: false,
            exit_code: None,
        }
    }
    /// Non-reaping liveness probe: signalled plus a readable
    /// exit code means exited. Never blocks, never reaps.
    fn poll_exit(&self) -> Option<u32> {
        let process = self.process.as_ref()?;
        // SAFETY: `process` is a valid owned process handle.
        let waited =
            unsafe { WaitForSingleObject(process.as_raw_handle(), 0) };
        if waited != WAIT_OBJECT_0 {
            return None;
        }
        let mut code: u32 = 0;
        // SAFETY: Signalled process; reading its exit code.
        let ok =
            unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) };
        if ok == 0 { None } else { Some(code) }
    }

    /// Best-effort Job-empty probe. Query failure reads as
    /// non-empty (conservative: teardown kills first).
    fn job_is_empty(&self) -> bool {
        let Some(job) = self.job.as_ref() else {
            return true;
        };
        // SAFETY: Plain-old-data accounting block of exact size.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION =
            unsafe { zeroed() };
        // SAFETY: `job` is a valid owned Job handle.
        let ok = unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION)
                    .cast::<c_void>(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            )
        };
        ok != 0 && info.ActiveProcesses == 0
    }

    /// Single Job-scope kill covering the direct child and every
    /// descendant (even grandchildren of an already-exited
    /// leader). Idempotent; returns whether the kill was issued
    /// successfully — or was unnecessary because the Job already
    /// reads empty. A failed kill is never silent: callers treat
    /// it as unconfirmable cleanup.
    pub(crate) fn terminate_job(&mut self) -> bool {
        if self.terminated {
            return self.terminate_ok;
        }
        self.terminated = true;
        let Some(job) = self.job.as_ref() else {
            self.terminate_ok = true;
            return true;
        };
        if self.job_is_empty() {
            self.terminate_ok = true;
            return true;
        }
        // SAFETY: `job` is our private owned Job handle.
        let ok = unsafe { TerminateJobObject(job.as_raw_handle(), 1) } != 0;
        self.terminate_ok = ok;
        ok
    }

    /// Bounded teardown under `deadline`: graceful exit poll
    /// (80% of remaining budget), one Job-scope kill, leader
    /// reap, then Job-empty confirmation from the same budget.
    /// Every uncertain outcome is a Timeout, never a clean
    /// verdict: a failed kill, an unreaped leader, or an
    /// unconfirmed tree at the deadline all refuse fail-closed.
    /// Stragglers past the budget die via `KILL_ON_JOB_CLOSE`
    /// when our Job handle closes.
    fn teardown_bounded(
        &mut self,
        deadline: Instant,
    ) -> Result<u32, ExtensionFailure> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let graceful_until = Instant::now() + remaining.mul_f64(0.8);
        loop {
            if let Some(code) = self.poll_exit() {
                self.exit_code = Some(code);
                break;
            }
            let now = Instant::now();
            if now >= graceful_until || now >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if !self.terminate_job() {
            return Err(ExtensionFailure::Timeout);
        }
        loop {
            if let Some(code) = self.poll_exit() {
                self.exit_code = Some(code);
                break;
            }
            if Instant::now() >= deadline {
                return Err(ExtensionFailure::Timeout);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        while !self.job_is_empty() {
            if Instant::now() >= deadline {
                return Err(ExtensionFailure::Timeout);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(self.exit_code.expect("exit observed above"))
    }
}

#[cfg(windows)]
impl Drop for WindowsChild {
    fn drop(&mut self) {
        // Abrupt-drop backstop only: one scope kill, no waiting
        // (no synchronous exit proof is claimed here). Handle
        // closes reap; the Job close kills stragglers.
        self.terminate_job();
    }
}

/// Bounded thread join. Returns `Ok` only when the thread
/// finished cleanly; an unfinished thread at the deadline is an
/// explicit Timeout (the caller folds it into its verdict), and
/// a panicked thread is a hard Start error — never silently
/// detached and never silently swallowed.
#[cfg(windows)]
fn join_bounded(
    handle: std::thread::JoinHandle<()>,
    deadline: Instant,
) -> Result<(), ExtensionFailure> {
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            return Err(ExtensionFailure::Timeout);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.join().map_err(|_| {
        ExtensionFailure::Start("extension worker thread panicked".to_string())
    })?;
    Ok(())
}

/// Parses exactly one JSON response value from `buf`, then
/// requires end of stream: anything but trailing whitespace
/// after the value is malformed. Mirrors the Unix framing in
/// `extension::invoke` (kept side by side so neither platform
/// drifts the wire contract alone).
#[cfg(windows)]
fn parse_response_frame(
    buf: &[u8],
    op: &'static str,
) -> Result<WireResponse, ExtensionFailure> {
    if buf.len() > MAX_FRAME_BYTES as usize {
        return Err(ExtensionFailure::Malformed(format!(
            "response frame exceeds {MAX_FRAME_BYTES} bytes"
        )));
    }
    let mut stream = serde_json::Deserializer::from_slice(buf).into_iter();
    let response: WireResponse = match stream.next() {
        None => {
            return Err(ExtensionFailure::Malformed(
                "empty stdout".to_string(),
            ));
        },
        Some(result) => result.map_err(|source| {
            ExtensionFailure::Malformed(format!("invalid JSON: {source}"))
        })?,
    };
    let rest = &buf[stream.byte_offset()..];
    if rest.iter().any(|byte| !byte.is_ascii_whitespace()) {
        return Err(ExtensionFailure::Malformed(
            "trailing output after response".to_string(),
        ));
    }
    if response.protocol != crate::extension::PROTOCOL_VERSION {
        return Err(ExtensionFailure::Protocol(format!(
            "expected {}, got {}",
            crate::extension::PROTOCOL_VERSION,
            response.protocol
        )));
    }
    match op {
        "parse_target_units" if response.units.is_none() => {
            return Err(ExtensionFailure::Malformed(
                "response missing `units`".to_string(),
            ));
        },
        "parse_delta" if response.delta.is_none() => {
            return Err(ExtensionFailure::Malformed(
                "response missing `delta`".to_string(),
            ));
        },
        "check" if response.findings.is_none() => {
            return Err(ExtensionFailure::Malformed(
                "response missing `findings`".to_string(),
            ));
        },
        _ => {},
    }
    Ok(response)
}

/// Reads one bounded response frame with independently
/// cancellable I/O: the pipe is polled with `PeekNamedPipe`
/// (never a blocking read), so the deadline alone decides — even
/// a pipe held open past it by an out-of-Job inheritor cannot
/// wedge the worker. EOF is a zero-byte read or a broken pipe;
/// anything past the cap is malformed. `pub` so the
/// out-of-Job-holder regression test exercises this exact
/// primitive; `invoke_windows` shares it rather than duplicating
/// the frame loop.
#[cfg(windows)]
pub fn read_response_frame(
    reader: File,
    deadline: Instant,
) -> Result<Vec<u8>, ExtensionFailure> {
    use std::io::Read as _;
    let mut reader = reader;
    // SAFETY: `GetLastError` is always safe.
    let mut buf = Vec::new();
    loop {
        if Instant::now() >= deadline {
            return Err(ExtensionFailure::Timeout);
        }
        if buf.len() as u64 > MAX_FRAME_BYTES {
            return Err(ExtensionFailure::Malformed(format!(
                "response frame exceeds {MAX_FRAME_BYTES} bytes"
            )));
        }
        // SAFETY: `reader` is a valid owned pipe handle; a NULL
        // buffer with zero length only queries availability.
        let mut available: u32 = 0;
        let peeked = unsafe {
            PeekNamedPipe(
                reader.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        };
        if peeked == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_BROKEN_PIPE {
                // All writers dead: frame ends here.
                return Ok(buf);
            }
            return Err(ExtensionFailure::Malformed(format!(
                "unreadable stdout: pipe peek failed ({err})"
            )));
        }
        if available == 0 {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        // Single read of at most what peek reported: it returns
        // available bytes without blocking for more (single
        // reader, so the count cannot shrink underneath us).
        let take = (available as usize).min(8 * 1024);
        let mut chunk = vec![0u8; take];
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(buf),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(source) => {
                return Err(ExtensionFailure::Malformed(format!(
                    "unreadable stdout: {source}"
                )));
            },
        }
    }
}

/// Runs `command` under a private Job Object with piped `stdin`
/// / `stdout` (`stderr` to `NUL`), framing exactly one JSON
/// response value from `stdout` — all under one `timeout`
/// deadline covering transfer, response, and exit. Staging is
/// synchronous fail-fast setup performed before the
/// deadline-bounded phase begins, so no separate staging budget
/// is needed. The reader is
/// independently cancellable (deadline-polled, never blocked),
/// so no pipe holder can wedge the verdict; every failure path
/// still reaps through the guard drop. Windows counterpart of
/// `extension::invoke`.
#[cfg(windows)]
pub(crate) fn invoke_windows(
    command: &[String],
    op: &'static str,
    request: &WireRequest<'_>,
    timeout: Duration,
) -> Result<WireResponse, ExtensionFailure> {
    let (program, arguments) = command
        .split_first()
        .ok_or_else(|| ExtensionFailure::Start("empty command".to_string()))?;
    let executable = resolve_windows_executable(program)?;
    // The deadline starts before the first lock acquisition so
    // the spawn-lock wait counts against it instead of running
    // unbounded in front of it.
    let deadline = Instant::now() + timeout;
    let payload = serde_json::to_string(request).expect("request serializes");
    // Staged to an effectively anonymous temp file before
    // spawn: exclusive create, restrictive sharing,
    // delete-on-close, and the same rewound handle goes straight
    // to the child — no writer thread exists, so a non-reading
    // child can never strand one on pipe backpressure (the mirror
    // of the reader hazard). Staging is synchronous fail-fast
    // setup before the deadline-bounded phase begins.
    let (stdin, _staged_path) = stage_request_stdin(payload.as_bytes())?;
    let spawned =
        spawn_windows_extension(&executable, arguments, stdin, deadline)?;
    let mut child = spawned.child;
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let stdout = spawned.stdout_read;
    let (frame_done, frame_wait) = mpsc::channel();
    let reader_join = std::thread::spawn(move || {
        // Independently cancellable frame read: the pump polls
        // with a deadline instead of blocking, so no pipe holder
        // — in-Job or out — can wedge this worker.
        let outcome = read_response_frame(stdout, deadline);
        let _ = frame_done.send(outcome);
    });
    // Frame first; the wait phase always runs afterwards so the
    // Job kill precedes every thread join (terminate-before-join
    // ordering: a pipe held by a descendant breaks on kill).
    let framed = (|| {
        let buf = frame_wait
            .recv_timeout(remaining())
            .map_err(|_| ExtensionFailure::Timeout)??;
        parse_response_frame(&buf, op)
    })();
    let exit = child.teardown_bounded(deadline);
    // The join runs on every path (bounded by the same
    // deadline), and its outcome is preserved: a panicked or
    // unfinished reader on an otherwise clean run is a hard
    // error, never a silent detach. On the Timeout paths the
    // verdict below is already Timeout.
    let joined = join_bounded(reader_join, deadline);
    let response = framed?;
    let code = exit?;
    joined?;
    if code != 0 {
        return Err(ExtensionFailure::Exit(format!(
            "process exited with status {code}; findings require a \
             successful response and exit"
        )));
    }
    Ok(response)
}
