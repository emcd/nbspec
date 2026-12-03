//! Windows confinement for third-party extension subprocesses.
//!
//! Pattern provenance: mirrors the reviewed mcp-revolver process
//! layer (private Job Object established atomically at spawn via
//! `STARTUPINFOEXW`, handle-anchored bounded teardown, strict
//! executable pinning). Deliberate local deltas: nbspec keeps its
//! synchronous threaded stdio (the Job-scope kill guarantees every
//! pipe writer dies, so the bounded reader/writer threads always
//! unblock within the unified deadline) and resolves bare program
//! names through an explicit `PATH` scan with PE verification
//! instead of requiring absolute paths at registration.
//!
//! Every rejection ground of the earlier `taskkill` fallback is
//! closed by construction: no killer binary (handle-only
//! teardown), no unbounded waits (single unified deadline over
//! transfer, response, and exit), no discarded failures (typed
//! errors), no numeric-PID identity (kernel `OwnedHandle`s held
//! open for the whole invocation), and no detached I/O left
//! standing (the Job kill breaks every pipe before threads join;
//! a thread still blocked past the deadline is detached rather
//! than stalling the verdict).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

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
use std::sync::{Mutex, PoisonError, mpsc};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, GENERIC_WRITE, HANDLE, HANDLE_FLAG_INHERIT,
    INVALID_HANDLE_VALUE, SetHandleInformation, WAIT_OBJECT_0,
};
#[cfg(windows)]
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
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
use windows_sys::Win32::System::Pipes::CreatePipe;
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

#[cfg(not(windows))]
use crate::extension::ExtensionFailure;
#[cfg(windows)]
use crate::extension::{
    ExtensionFailure, MAX_FRAME_BYTES, WireRequest, WireResponse,
};

/// Process-wide lock held continuously from marking the first
/// child stdio handle inheritable through `CreateProcessW` and
/// closing every parent copy of those handles on both success
/// and every error path. Without it a concurrent spawn could
/// inherit a sibling's pipe write end, and the Job kill would no
/// longer unblock the reader thread.
#[cfg(windows)]
static INHERIT_SPAWN_LOCK: Mutex<()> = Mutex::new(());

/// Reports whether `raw` starts with a Windows drive prefix
/// (`C:`). Pure byte logic; unit-tested on every platform.
pub fn has_windows_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Reports whether `raw` is an ambiguous drive-relative
/// (`C:app.exe`) or root-relative (`\dir\app.exe`) path that
/// depends on ambient per-drive state. Refused at spawn.
pub fn is_ambiguous_windows_relative_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if has_windows_drive_prefix(raw) {
        return !matches!(bytes.get(2), Some(b'\\' | b'/'));
    }
    if matches!(bytes.first(), Some(b'\\' | b'/')) {
        // UNC / verbatim / device paths begin with two separators.
        return !matches!(bytes.get(1), Some(b'\\' | b'/'));
    }
    false
}

/// Reports whether `raw` is strictly absolute (drive-anchored
/// `C:\...` or UNC `\\server\share...`).
pub fn is_strictly_absolute_windows_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if has_windows_drive_prefix(raw) {
        return matches!(bytes.get(2), Some(b'\\' | b'/'));
    }
    bytes.len() > 2
        && matches!(bytes[0], b'\\' | b'/')
        && matches!(bytes[1], b'\\' | b'/')
}

/// Script and shortcut extensions that never resolve as primary
/// executables: invoke through an interpreter `.exe` instead.
/// `PATHEXT` is never consulted.
pub const DISALLOWED_WINDOWS_EXTENSIONS: &[&str] =
    &["bat", "cmd", "pif", "ps1", "vbs", "js"];

/// Normalizes a bare Windows command name to the single `.exe`
/// filename probed in `PATH`. Refuses script/shortcut extensions
/// and any other explicit non-`.exe` extension.
pub fn resolve_windows_bare_candidate_name(
    command: &str,
) -> Result<String, ExtensionFailure> {
    let refused = |reason: String| ExtensionFailure::Start(reason);
    if let Some(ext) = Path::new(command).extension().and_then(OsStr::to_str) {
        if ext.eq_ignore_ascii_case("exe") {
            return Ok(command.to_string());
        }
        return Err(refused(format!(
            "{command}: Windows extensions must be native PE '.exe' \
             binaries; '.{ext}' files are not supported (invoke via an \
             interpreter .exe instead)"
        )));
    }
    Ok(format!("{command}.exe"))
}

/// Scans `path_var` startup `PATH` entries for `probe`, skipping
/// ambiguous entries. Empty entries resolve against `cwd`.
/// Returns the first regular-file candidate; PE verification
/// happens at the spawn step, not here.
pub fn search_startup_path(
    probe: &str,
    path_var: &OsStr,
    cwd: &Path,
) -> Option<PathBuf> {
    use std::env::split_paths;
    for dir in split_paths(path_var) {
        if !dir.as_os_str().is_empty()
            && is_ambiguous_windows_relative_path(&dir.to_string_lossy())
        {
            continue;
        }
        let base = if dir.as_os_str().is_empty() {
            cwd.to_path_buf()
        } else if dir.is_absolute() {
            dir
        } else {
            cwd.join(dir)
        };
        let candidate = base.join(probe);
        if candidate.is_absolute() && candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Verifies `path` is a regular file with a valid PE header
/// (`MZ` plus `PE\0\0` at `e_lfanew`). Fail-closed: every
/// unreadable, truncated, or non-PE file refuses before spawn.
pub fn verify_windows_pe_file(
    display: &str,
    path: &Path,
) -> Result<(), ExtensionFailure> {
    let refused = |detail: String| {
        ExtensionFailure::Start(format!("{display}: {detail}"))
    };
    let metadata = std::fs::metadata(path).map_err(|source| {
        refused(format!("cannot stat executable: {source}"))
    })?;
    if !metadata.is_file() {
        return Err(refused("not a regular file".to_string()));
    }
    if metadata.len() < 64 {
        return Err(refused("too small to be a PE binary".to_string()));
    }
    let bytes = std::fs::read(path).map_err(|source| {
        refused(format!("cannot read executable: {source}"))
    })?;
    if bytes.len() < 64 || &bytes[0..2] != b"MZ" {
        return Err(refused("missing MZ header".to_string()));
    }
    let e_lfanew = u32::from_le_bytes(
        bytes[0x3c..0x40].try_into().expect("sliced above"),
    ) as usize;
    if e_lfanew > bytes.len().saturating_sub(4) || e_lfanew > 16 * 1024 * 1024
    {
        return Err(refused("bad e_lfanew".to_string()));
    }
    if &bytes[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        return Err(refused("missing PE signature".to_string()));
    }
    Ok(())
}

/// Resolves a registered program to a verified absolute PE path:
/// absolute paths verify directly, ambiguous relative paths
/// refuse, separator-bearing paths resolve against the current
/// directory, and bare names scan startup `PATH`.
pub fn resolve_windows_executable(
    program: &str,
) -> Result<PathBuf, ExtensionFailure> {
    if is_strictly_absolute_windows_path(program) {
        let path = PathBuf::from(program);
        verify_windows_pe_file(program, &path)?;
        return Ok(path);
    }
    if is_ambiguous_windows_relative_path(program) {
        return Err(ExtensionFailure::Start(format!(
            "{program}: drive-relative and root-relative paths are \
             refused; use an absolute path or a bare name"
        )));
    }
    if program.contains(['/', '\\']) {
        let cwd = std::env::current_dir().map_err(|source| {
            ExtensionFailure::Start(format!("cannot read cwd: {source}"))
        })?;
        let path = cwd.join(program);
        verify_windows_pe_file(program, &path)?;
        return Ok(path);
    }
    let probe = resolve_windows_bare_candidate_name(program)?;
    let path_var = std::env::var_os("PATH").ok_or_else(|| {
        ExtensionFailure::Start(format!(
            "{program}: bare command cannot be resolved without PATH"
        ))
    })?;
    let cwd = std::env::current_dir().map_err(|source| {
        ExtensionFailure::Start(format!("cannot read cwd: {source}"))
    })?;
    let path =
        search_startup_path(&probe, &path_var, &cwd).ok_or_else(|| {
            ExtensionFailure::Start(format!(
                "{program}: executable not found in PATH"
            ))
        })?;
    verify_windows_pe_file(program, &path)?;
    Ok(path)
}

/// Quotes one argument with MSVC / `CommandLineToArgvW` rules.
/// Pure logic; unit-tested on every platform.
pub fn quote_windows_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_string();
    }
    let needs_quotes = arg.chars().any(|ch| {
        matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0B' | '\x0C' | '"')
    });
    if !needs_quotes {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            out.push(ch);
            backslashes = 0;
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Builds the full `lpCommandLine` (`argv[0]` plus arguments)
/// with MSVC quoting.
pub fn build_windows_command_line(
    executable: &str,
    args: &[String],
) -> String {
    let mut cmd = quote_windows_arg(executable);
    for arg in args {
        cmd.push(' ');
        cmd.push_str(&quote_windows_arg(arg));
    }
    cmd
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
/// `TerminateJobObject`; the exit code is observed, never
/// signalled by.
#[cfg(windows)]
struct WindowsChild {
    process: Option<OwnedHandle>,
    job: Option<OwnedHandle>,
    terminated: bool,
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
    /// leader). Idempotent; skipped only when already issued.
    fn terminate_once(&mut self) {
        if self.terminated {
            return;
        }
        self.terminated = true;
        if let Some(job) = self.job.as_ref() {
            // SAFETY: `job` is our private owned Job handle.
            let _ = unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
        }
    }

    /// Bounded teardown under `deadline`: graceful exit poll
    /// (80% of remaining budget), one Job-scope kill, leader
    /// reap, then best-effort Job-empty confirmation from the
    /// same budget. Stragglers past the budget die via
    /// `KILL_ON_JOB_CLOSE` when our Job handle closes.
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
        if !self.job_is_empty() {
            self.terminate_once();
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
                break;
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
        self.terminate_once();
    }
}

/// The parent ends of the child stdio pipes plus the
/// process/Job ownership. Pipes travel into the I/O threads;
/// the child handle stays for the bounded wait.
#[cfg(windows)]
struct SpawnedWindows {
    child: WindowsChild,
    stdin_write: File,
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
    let (stdin_read, stdin_write) = create_anon_pipe()?;
    let (stdout_read, stdout_write) = create_anon_pipe()?;
    let stderr_sink = open_nul_write()?;

    // Hold the spawn lock from the first inherit flip through
    // CreateProcessW and closing every parent copy of the child
    // ends on both success and every error path.
    let created = {
        let _spawn_guard = INHERIT_SPAWN_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        mark_inheritable(stdin_read.as_raw_handle())?;
        mark_inheritable(stdout_write.as_raw_handle())?;
        mark_inheritable(stderr_sink.as_raw_handle())?;

        let mut inherit_list: Vec<HANDLE> = vec![
            stdin_read.as_raw_handle(),
            stdout_write.as_raw_handle(),
            stderr_sink.as_raw_handle(),
        ];
        let mut job_list: [HANDLE; 1] = [job.as_raw_handle()];

        // Two attributes: stdio-only handle whitelist plus the
        // atomic Job assignment (zero pre-assignment window).
        // A Job-incompatible parent (or OS refusal) fails
        // closed here with no fallback spawn.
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
        startup.StartupInfo.hStdInput = stdin_read.as_raw_handle();
        startup.StartupInfo.hStdOutput = stdout_write.as_raw_handle();
        startup.StartupInfo.hStdError = stderr_sink.as_raw_handle();
        startup.lpAttributeList = attrs.as_mut_ptr();

        // SAFETY: Plain-old-data process block.
        let mut proc_info: PROCESS_INFORMATION = unsafe { zeroed() };
        // Ambient environment and cwd inherit (`NULL`); the child
        // is born suspended so ownership binds before it runs.
        // SAFETY: All wide buffers, handle lists, and `startup`
        // stay valid across the call; client ends drop below
        // while the lock is still held.
        let ok = unsafe {
            CreateProcessW(
                app_wide.as_ptr(),
                cmd_wide.as_mut_ptr(),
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
            return Err(failed(format!(
                "CreateProcessW failed (atomic Job launch refused): {}",
                io::Error::last_os_error()
            )));
        }
        // SAFETY: Success returned valid owned handles.
        let process =
            unsafe { OwnedHandle::from_raw_handle(proc_info.hProcess) };
        // SAFETY: Same for the primary thread handle.
        let thread =
            unsafe { OwnedHandle::from_raw_handle(proc_info.hThread) };
        drop(stderr_sink);
        drop(stdout_write);
        drop(stdin_read);
        (process, thread)
    };

    let mut child = WindowsChild {
        process: Some(created.0),
        job: Some(job),
        terminated: false,
        exit_code: None,
    };
    // SAFETY: `thread` is the valid owned primary thread handle
    // of our suspended child.
    let resumed = unsafe { ResumeThread(created.1.as_raw_handle()) };
    if resumed == u32::MAX {
        child.terminate_once();
        return Err(failed(format!(
            "ResumeThread failed: {}",
            io::Error::last_os_error()
        )));
    }
    // Parent ends travel into the I/O threads; the NUL sink is
    // fully owned by the child now.
    // SAFETY: Pipe ends created by `CreatePipe` above.
    let stdin_write =
        unsafe { File::from_raw_handle(stdin_write.into_raw_handle()) };
    // SAFETY: Same.
    let stdout_read =
        unsafe { File::from_raw_handle(stdout_read.into_raw_handle()) };
    Ok(SpawnedWindows {
        child,
        stdin_write,
        stdout_read,
    })
}

/// Joins `handle` within `deadline`; on expiry the thread is
/// detached (it always unblocks once the Job kill breaks the
/// pipes) rather than stalling the verdict.
#[cfg(windows)]
fn join_bounded(handle: std::thread::JoinHandle<()>, deadline: Instant) {
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = handle.join();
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

/// Runs `command` under a private Job Object with piped `stdin`
/// / `stdout` (`stderr` to `NUL`), framing exactly one JSON
/// response value from `stdout` — all under one `timeout`
/// deadline covering transfer, response, and exit. Terminate
/// runs before I/O threads join, so no detached pipe can wedge
/// the verdict; every failure path still reaps through the
/// guard drop. Windows counterpart of `extension::invoke`.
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
    let spawned = spawn_windows_extension(&executable, arguments)?;
    let mut child = spawned.child;
    let deadline = Instant::now() + timeout;
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let payload = serde_json::to_string(request).expect("request serializes");
    let mut stdin = spawned.stdin_write;
    let (writer_done, writer_wait) = mpsc::channel();
    let writer_join = std::thread::spawn(move || {
        use std::io::Write as _;
        let transferred = writeln!(stdin, "{payload}")
            .map(|_| ())
            .map_err(|source| format!("request transfer failed: {source}"));
        let _ = writer_done.send(transferred);
        // stdin drops here: the child sees EOF after the request.
    });
    let stdout = spawned.stdout_read;
    let (frame_done, frame_wait) = mpsc::channel();
    let reader_join = std::thread::spawn(move || {
        use std::io::Read as _;
        // Bounded read: at most one frame plus one byte. Hitting
        // the cap is itself malformed — the cap is a limit, never
        // a synthetic EOF.
        let mut capped = stdout.take(MAX_FRAME_BYTES + 1);
        let mut buf = Vec::new();
        let outcome = capped.read_to_end(&mut buf).map(|_| buf);
        let _ = frame_done.send(outcome);
    });
    // Frame first; the wait phase always runs afterwards so the
    // Job kill precedes every thread join (terminate-before-join
    // ordering: a pipe held by a descendant breaks on kill).
    let framed = (|| {
        let transferred = writer_wait
            .recv_timeout(remaining())
            .map_err(|_| ExtensionFailure::Timeout)?;
        transferred.map_err(ExtensionFailure::Malformed)?;
        let received = frame_wait
            .recv_timeout(remaining())
            .map_err(|_| ExtensionFailure::Timeout)?;
        let buf = received.map_err(|source: std::io::Error| {
            ExtensionFailure::Malformed(format!("unreadable stdout: {source}"))
        })?;
        parse_response_frame(&buf, op)
    })();
    let exit = child.teardown_bounded(deadline);
    join_bounded(writer_join, deadline);
    join_bounded(reader_join, deadline);
    let response = framed?;
    let code = exit?;
    if code != 0 {
        return Err(ExtensionFailure::Exit(format!(
            "process exited with status {code}; findings require a \
             successful response and exit"
        )));
    }
    Ok(response)
}
