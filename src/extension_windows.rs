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
use std::ffi::OsStr;
#[cfg(windows)]
use std::path::Path;

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::fs::File;
#[cfg(windows)]
use std::io;
#[cfg(windows)]
use std::mem::{align_of, size_of, zeroed};
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::io::{
    AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle,
};
#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use std::sync::{Mutex, mpsc};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::extension_windows_resolve::{
    build_windows_command_line, resolve_windows_executable,
};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_INSUFFICIENT_BUFFER, GENERIC_READ, GENERIC_WRITE,
    GetLastError, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    SetHandleInformation, WAIT_OBJECT_0,
};
#[cfg(windows)]
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
#[cfg(windows)]
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

#[cfg(windows)]
use crate::extension::{
    ExtensionFailure, MAX_FRAME_BYTES, WireRequest, WireResponse,
};

/// Process-wide spawn serialisation for Windows: every in-crate
/// child spawn (extension workers and git helpers alike) holds
/// this across its native `CreateProcessW` so no sibling spawn
/// can interleave another spawn's inheritable-handle window.
/// `HANDLE_LIST` alone only constrains what OUR child inherits;
/// the lock contains what OTHER concurrent spawns inherit from
/// us while our child ends are briefly inheritable.
#[cfg(windows)]
static INHERIT_SPAWN_LOCK: Mutex<()> = Mutex::new(());

/// Holds [`INHERIT_SPAWN_LOCK`] until `deadline` for one native
/// spawn. Callers keep the guard across `CreateProcessW` (or
/// `Command::spawn`) and drop it immediately after: guards are
/// spawn-only, never held across waits. A wedged holder fails
/// the acquisition with `Timeout` instead of queueing behind it
/// forever.
#[cfg(windows)]
pub(crate) fn acquire_spawn_lock_until(
    deadline: Instant,
) -> Result<std::sync::MutexGuard<'static, ()>, ExtensionFailure> {
    loop {
        match INHERIT_SPAWN_LOCK.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => {
                return Ok(poisoned.into_inner());
            },
            Err(std::sync::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(ExtensionFailure::Timeout);
                }
                std::thread::sleep(Duration::from_millis(1));
            },
        }
    }
}

/// Bound for acquiring the spawn lock outside the extension
/// invocation path (which carries its own deadline): spawns are
/// microsecond-scale under the lock, so anything slower means a
/// wedged holder and the operation fails closed instead of
/// queueing behind it forever.
#[cfg(windows)]
pub(crate) const SPAWN_LOCK_WAIT_BOUND: Duration = Duration::from_secs(30);

/// Runs a fully-configured `Command` to completion while holding
/// the spawn lock only across the spawn instant: the guard drops
/// before `wait_with_output`, so a slow child never blocks other
/// spawns. Stdout/stderr are piped and captured like
/// `Command::output`, and stdin is explicitly nulled (git
/// plumbing never reads stdin). A lock wait past the bound fails as a timeout error instead of queueing forever.
#[cfg(windows)]
pub(crate) fn run_locked(
    mut command: std::process::Command,
) -> std::io::Result<std::process::Output> {
    use std::process::Stdio;
    // Explicit null stdin: matches `Command::output` semantics
    // for git plumbing (which never reads stdin) and keeps an
    // unrelated inheritable stdin out of every spawned child.
    command.stdin(Stdio::null());
    let child = {
        let _spawn_guard =
            acquire_spawn_lock_until(Instant::now() + SPAWN_LOCK_WAIT_BOUND)
                .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "spawn lock wait timed out",
                )
            })?;
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?
    };
    child.wait_with_output()
}

/// 16-byte-aligned backing storage satisfying Win32
/// pointer/struct alignment on both x86_64 and aarch64.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
#[cfg(windows)]
struct AlignedAttrBlock([u8; 16]);

/// RAII Win32 `PROC_THREAD_ATTRIBUTE_LIST` over explicitly
/// aligned storage. Never cast a `Vec<u8>` directly: alignment
/// is load-bearing on ARM64.
#[cfg(windows)]
struct ProcThreadAttrList {
    buf: Vec<AlignedAttrBlock>,
    initialized: bool,
}

#[cfg(windows)]
impl ProcThreadAttrList {
    fn new(attribute_count: u32) -> Result<Self, ExtensionFailure> {
        const {
            assert!(
                align_of::<AlignedAttrBlock>() >= align_of::<*mut c_void>()
            );
            assert!(align_of::<AlignedAttrBlock>() >= align_of::<usize>());
        }
        let mut size: usize = 0;
        // SAFETY: Querying required byte size for `attribute_count`.
        let _ = unsafe {
            InitializeProcThreadAttributeList(
                null_mut(),
                attribute_count,
                0,
                &mut size,
            )
        };
        let last_err = io::Error::last_os_error();
        if size == 0
            || last_err.raw_os_error()
                != Some(ERROR_INSUFFICIENT_BUFFER as i32)
        {
            return Err(ExtensionFailure::Start(format!(
                "InitializeProcThreadAttributeList size query failed: \
                 {last_err}"
            )));
        }
        let blocks = size.div_ceil(size_of::<AlignedAttrBlock>());
        let mut buf = vec![AlignedAttrBlock([0u8; 16]); blocks];
        let mut capacity = blocks * size_of::<AlignedAttrBlock>();
        // SAFETY: `buf` is 16-byte aligned (compile-time asserted)
        // with `capacity >= size` writable bytes.
        let ok = unsafe {
            InitializeProcThreadAttributeList(
                buf.as_mut_ptr().cast::<c_void>()
                    as LPPROC_THREAD_ATTRIBUTE_LIST,
                attribute_count,
                0,
                &mut capacity,
            )
        };
        if ok == 0 {
            return Err(ExtensionFailure::Start(format!(
                "InitializeProcThreadAttributeList failed: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(Self {
            buf,
            initialized: true,
        })
    }

    fn as_mut_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buf.as_mut_ptr().cast::<c_void>() as LPPROC_THREAD_ATTRIBUTE_LIST
    }

    fn update_attribute<T>(
        &mut self,
        attribute: usize,
        values: &mut [T],
    ) -> Result<(), ExtensionFailure> {
        // SAFETY: `self` is initialized and `values` outlives
        // `CreateProcessW` and `self`.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                self.as_mut_ptr(),
                0,
                attribute,
                values.as_mut_ptr().cast::<c_void>(),
                size_of_val(values),
                null_mut(),
                null(),
            )
        };
        if ok == 0 {
            return Err(ExtensionFailure::Start(format!(
                "UpdateProcThreadAttribute failed: {}",
                io::Error::last_os_error()
            )));
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for ProcThreadAttrList {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: `buf` holds an initialized attribute list.
            unsafe {
                DeleteProcThreadAttributeList(self.as_mut_ptr());
            }
        }
    }
}

/// Creates a private, non-inheritable Job Object with
/// `KILL_ON_JOB_CLOSE` and zero breakaway flags. Never exposed,
/// duplicated, or placed in the handle inheritance list.
#[cfg(windows)]
fn create_private_job_object() -> Result<OwnedHandle, ExtensionFailure> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 0,
    };
    // SAFETY: Creating an unnamed private Job with no inheritance.
    let raw_job = unsafe { CreateJobObjectW(&sa, null()) };
    if raw_job.is_null() {
        return Err(ExtensionFailure::Start(format!(
            "CreateJobObjectW failed: {}",
            io::Error::last_os_error()
        )));
    }
    // SAFETY: `CreateJobObjectW` returned a valid owned handle.
    let job = unsafe { OwnedHandle::from_raw_handle(raw_job) };
    // SAFETY: Plain-old-data limit block of exact size.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `job` is a valid owned Job handle.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION)
                .cast::<c_void>(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(ExtensionFailure::Start(format!(
            "SetInformationJobObject(KILL_ON_JOB_CLOSE) failed: {}",
            io::Error::last_os_error()
        )));
    }
    Ok(job)
}

/// Creates one anonymous pipe with both ends non-inheritable;
/// the caller flips exactly the child end inside the spawn lock.
/// Stdout only: stdin travels by file (see `open_request_read`),
/// so no writer thread can wedge on pipe backpressure.
#[cfg(windows)]
fn create_anon_pipe() -> Result<(OwnedHandle, OwnedHandle), ExtensionFailure> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 0,
    };
    let mut read: HANDLE = null_mut();
    let mut write: HANDLE = null_mut();
    // SAFETY: Out-params receive valid owned handles on success.
    let ok = unsafe { CreatePipe(&mut read, &mut write, &sa, 0) };
    if ok == 0 || read.is_null() || write.is_null() {
        return Err(ExtensionFailure::Start(format!(
            "CreatePipe failed: {}",
            io::Error::last_os_error()
        )));
    }
    // SAFETY: `CreatePipe` succeeded with valid owned handles.
    Ok((unsafe { OwnedHandle::from_raw_handle(read) }, unsafe {
        OwnedHandle::from_raw_handle(write)
    }))
}

/// Opens a staged request file for inheritable child-stdin
/// reads with full sharing (including delete, so our own
/// cleanup unlink succeeds even while the child — or an
/// accidental inheritor — still holds the handle).
#[cfg(windows)]
fn open_request_read(path: &Path) -> Result<OwnedHandle, ExtensionFailure> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Opening a staged request file we just wrote.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(ExtensionFailure::Start(format!(
            "request transfer failed: cannot stage stdin: {}",
            io::Error::last_os_error()
        )));
    }
    // SAFETY: `CreateFileW` returned a valid owned handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// Opens `NUL` for writing (child `stderr` sink).
#[cfg(windows)]
fn open_nul_write() -> Result<OwnedHandle, ExtensionFailure> {
    let nul: Vec<u16> = OsStr::new("NUL").encode_wide().chain([0]).collect();
    // SAFETY: Opening the well-known NUL device for writing.
    let raw = unsafe {
        CreateFileW(
            nul.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(ExtensionFailure::Start(format!(
            "CreateFileW(NUL) failed: {}",
            io::Error::last_os_error()
        )));
    }
    // SAFETY: `CreateFileW` returned a valid owned handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// Kernel-anchored ownership of one extension child: the direct
/// process handle plus the private Job handle, both held open
/// for the whole invocation so numeric IDs can never be
/// recycled underneath us. `terminated` records the single
/// `TerminateJobObject` and `terminate_ok` its outcome (or that
/// no kill was needed); the exit code is observed, never
/// signalled by.
#[cfg(windows)]
struct WindowsChild {
    process: Option<OwnedHandle>,
    job: Option<OwnedHandle>,
    terminated: bool,
    terminate_ok: bool,
    exit_code: Option<u32>,
}

#[cfg(windows)]
impl WindowsChild {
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
    fn terminate_job(&mut self) -> bool {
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

/// The parent ends of the child stdio pipes plus the
/// process/Job ownership. Pipes travel into the I/O threads;
/// the child handle stays for the bounded wait.
#[cfg(windows)]
struct SpawnedWindows {
    child: WindowsChild,
    stdout_read: File,
}

#[cfg(windows)]
fn mark_inheritable(handle: HANDLE) -> Result<(), ExtensionFailure> {
    // SAFETY: `handle` is a valid owned handle of this process.
    let ok = unsafe {
        SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)
    };
    if ok == 0 {
        return Err(ExtensionFailure::Start(format!(
            "SetHandleInformation(INHERIT) failed: {}",
            io::Error::last_os_error()
        )));
    }
    Ok(())
}

/// Creates the child process under the spawn lock: the client
/// pipe ends travel by value, so every parent copy closes
/// before the lock releases on both success and every error
/// path — a `?` here can never drop the lock while an
/// inheritable handle is still open.
#[cfg(windows)]
struct CreatedWindowsProcess {
    process: OwnedHandle,
    thread: OwnedHandle,
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn create_process_under_inherit_lock(
    app_name_wide: &[u16],
    cmd_line_wide: &mut [u16],
    job_handle: &OwnedHandle,
    client_stdin: OwnedHandle,
    client_stdout: OwnedHandle,
    client_stderr: OwnedHandle,
) -> Result<CreatedWindowsProcess, ExtensionFailure> {
    // All inheritable child ends are owned by this frame: every
    // `?` below drops them while the caller still holds the
    // spawn lock.
    let h_stdin = client_stdin.as_raw_handle();
    let h_stdout = client_stdout.as_raw_handle();
    let h_stderr = client_stderr.as_raw_handle();

    mark_inheritable(h_stdin)?;
    mark_inheritable(h_stdout)?;
    mark_inheritable(h_stderr)?;

    let mut inherit_list: Vec<HANDLE> = vec![h_stdin, h_stdout, h_stderr];
    let mut job_list: [HANDLE; 1] = [job_handle.as_raw_handle()];

    // Two attributes: stdio-only handle whitelist plus the
    // atomic Job assignment (zero pre-assignment window). A
    // Job-incompatible parent (or OS refusal) fails closed here
    // with no fallback spawn.
    let mut attrs = ProcThreadAttrList::new(2)?;
    attrs.update_attribute(
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
        &mut inherit_list,
    )?;
    attrs.update_attribute(
        PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
        &mut job_list,
    )?;

    // SAFETY: Plain-old-data startup block.
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = h_stdin;
    startup.StartupInfo.hStdOutput = h_stdout;
    startup.StartupInfo.hStdError = h_stderr;
    startup.lpAttributeList = attrs.as_mut_ptr();

    // SAFETY: Plain-old-data process block.
    let mut proc_info: PROCESS_INFORMATION = unsafe { zeroed() };
    // Ambient environment and cwd inherit (`NULL`); the child
    // is born suspended so ownership binds before it runs.
    // SAFETY: All wide buffers, handle lists, and `startup`
    // stay valid across the call; the client ends drop below
    // while the lock is still held.
    let ok = unsafe {
        CreateProcessW(
            app_name_wide.as_ptr(),
            cmd_line_wide.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED
                | CREATE_NEW_PROCESS_GROUP
                | EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT,
            null(),
            null(),
            &startup.StartupInfo,
            &mut proc_info,
        )
    };
    if ok == 0 {
        return Err(ExtensionFailure::Start(format!(
            "CreateProcessW failed (atomic Job launch refused): {}",
            io::Error::last_os_error()
        )));
    }
    // SAFETY: Success returned valid owned handles.
    let process = unsafe { OwnedHandle::from_raw_handle(proc_info.hProcess) };
    // SAFETY: Same for the primary thread handle.
    let thread = unsafe { OwnedHandle::from_raw_handle(proc_info.hThread) };
    drop(client_stderr);
    drop(client_stdout);
    drop(client_stdin);
    Ok(CreatedWindowsProcess { process, thread })
}

/// Spawns `executable` (absolute, PE-verified) with `args` under
/// a private Job Object assigned atomically inside
/// `CreateProcessW` (`JOB_LIST` + stdio-only `HANDLE_LIST`,
/// started suspended, resumed only after ownership binds).
/// `stdin` starts with the request writer; `stdout` feeds the
/// frame reader; `stderr` drains to `NUL`. Fail-closed with
/// typed errors and zero uncontained fallback.
#[cfg(windows)]
fn spawn_windows_extension(
    executable: &Path,
    args: &[String],
    request_path: &Path,
    deadline: Instant,
) -> Result<SpawnedWindows, ExtensionFailure> {
    let failed = |detail: String| ExtensionFailure::Start(detail);
    let app_wide: Vec<u16> = executable
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    if app_wide[..app_wide.len() - 1].contains(&0) {
        return Err(failed(
            "executable path must not contain NUL".to_string(),
        ));
    }
    let cmdline =
        build_windows_command_line(&executable.to_string_lossy(), args);
    let mut cmd_wide: Vec<u16> =
        cmdline.encode_utf16().chain(std::iter::once(0)).collect();
    if cmd_wide[..cmd_wide.len() - 1].contains(&0) {
        return Err(failed("command line must not contain NUL".to_string()));
    }

    let job = create_private_job_object()?;
    // Stdin travels by file: opened for the child, then
    // unlinked at once — content stays available through the
    // open description while the name can never leak or
    // collide. No writer thread exists, so a non-reading child
    // can never strand one on pipe backpressure.
    let stdin_read = open_request_read(request_path)?;
    let _ = std::fs::remove_file(request_path);
    let (stdout_read, stdout_write) = create_anon_pipe()?;
    let stderr_sink = open_nul_write()?;

    // Hold the spawn lock from the first inherit flip through
    // CreateProcessW and closing every parent copy of the child
    // ends on both success and every error path. The client ends
    // move into the inner call by value, so no error path can
    // drop the lock while an inheritable handle stays open.
    let created = {
        let _spawn_guard = acquire_spawn_lock_until(deadline)?;
        create_process_under_inherit_lock(
            &app_wide,
            &mut cmd_wide,
            &job,
            stdin_read,
            stdout_write,
            stderr_sink,
        )
    }?;

    let mut child = WindowsChild {
        process: Some(created.process),
        job: Some(job),
        terminated: false,
        terminate_ok: false,
        exit_code: None,
    };
    // SAFETY: `thread` is the valid owned primary thread handle
    // of our suspended child.
    let resumed = unsafe { ResumeThread(created.thread.as_raw_handle()) };
    if resumed == u32::MAX {
        child.terminate_job();
        return Err(failed(format!(
            "ResumeThread failed: {}",
            io::Error::last_os_error()
        )));
    }
    // Parent ends travel into the I/O threads; the NUL sink is
    // fully owned by the child now.
    // SAFETY: Pipe end created by `CreatePipe` above.
    let stdout_read =
        unsafe { File::from_raw_handle(stdout_read.into_raw_handle()) };
    Ok(SpawnedWindows { child, stdout_read })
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
/// deadline covering transfer, response, and exit. The reader is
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
    // Staged to a temp file before spawn: no writer thread
    // exists, so a non-reading child can never strand one on
    // pipe backpressure (the mirror of the reader hazard).
    let request_path = crate::extension::write_request_file(&payload)?;
    let spawned = spawn_windows_extension(
        &executable,
        arguments,
        &request_path,
        deadline,
    )?;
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
