//! Windows process spawning under a private Job Object.
//!
//! How extension children come into being: the process-wide spawn
//! lock, the 16-byte-aligned attribute list, private Job creation,
//! anonymous pipes plus the staged request file, and the atomic
//! `CreateProcessW` association (`JOB_LIST` + stdio-only
//! `HANDLE_LIST`, started suspended, resumed only after ownership
//! binds). Supervision and the wire protocol live in the parent
//! `extension_windows` module, which calls `spawn_windows_extension`.

#[cfg(windows)]
use std::ffi::OsStr;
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
use std::path::Path;
#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::extension::ExtensionFailure;
#[cfg(windows)]
use crate::extension_windows::WindowsChild;
#[cfg(windows)]
use crate::extension_windows_resolve::build_windows_command_line;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, GENERIC_READ, GENERIC_WRITE, HANDLE,
    HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
};
#[cfg(windows)]
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_TEMPORARY,
    FILE_BEGIN, FILE_FLAG_DELETE_ON_CLOSE, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, INVALID_SET_FILE_POINTER, OPEN_EXISTING, SetFilePointer,
    WriteFile,
};
#[cfg(windows)]
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
#[cfg(windows)]
use windows_sys::Win32::System::Pipes::CreatePipe;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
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

/// Stages the request into an effectively anonymous temp file
/// and returns its open handle, rewound and ready to hand to
/// the child as stdin. Exclusive create-only open of a fresh
/// unique name (never truncates, never follows an existing
/// file) with NO sharing: while we hold the handle, no pathname
/// open — by us, the child, or anyone else — can succeed, so
/// the bytes are unreachable except through handles we
/// explicitly hand out. Delete-on-close removes the file with
/// the last close, so no failure path can leave a named payload
/// behind (there is no cleanup step to skip or fail). The
/// returned path is already delete-pending and MUST NOT be used
/// for I/O; it exists so tests can assert unopenability
/// directly. An out-of-lock inheritor would get only the handle
/// itself — subject to the same inheritable-handle window,
/// subject to the same inheritable-handle window, covered
/// in-crate by the spawn lock — and could neither reopen the
/// path nor prevent deletion. Stdin travels by file, never by
/// pipe, so no writer thread exists to wedge on backpressure.
/// Every failure refuses before any spawn.
#[cfg(windows)]
pub fn stage_request_stdin(
    payload: &[u8],
) -> Result<(OwnedHandle, std::path::PathBuf), ExtensionFailure> {
    use crate::extension::next_request_name;
    let mut content = Vec::with_capacity(payload.len() + 1);
    content.extend_from_slice(payload);
    content.push(b'\n');
    let path = std::env::temp_dir().join(next_request_name());
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Exclusive create-only open of a fresh unique
    // name; never truncates, never follows an existing file.
    // Zero sharing: the name cannot be reopened while held.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            CREATE_NEW,
            FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE,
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
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut written = 0;
    while written < content.len() {
        let mut count: u32 = 0;
        // SAFETY: `handle` is a valid owned file handle; the
        // buffer outlives the call.
        let ok = unsafe {
            WriteFile(
                handle.as_raw_handle(),
                content[written..].as_ptr().cast(),
                (content.len() - written).min(u32::MAX as usize) as u32,
                &mut count,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(ExtensionFailure::Start(format!(
                "request transfer failed: write error: {}",
                io::Error::last_os_error()
            )));
        }
        written += count as usize;
        if count == 0 {
            return Err(ExtensionFailure::Start(
                "request transfer failed: write stalled".to_string(),
            ));
        }
    }
    // SAFETY: Rewinding our own file handle to the start.
    let at = unsafe {
        SetFilePointer(handle.as_raw_handle(), 0, null_mut(), FILE_BEGIN)
    };
    if at == INVALID_SET_FILE_POINTER {
        return Err(ExtensionFailure::Start(format!(
            "request transfer failed: cannot rewind: {}",
            io::Error::last_os_error()
        )));
    }
    Ok((handle, path))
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

/// The parent ends of the child stdio pipes plus the
/// process/Job ownership. Pipes travel into the I/O threads;
/// the child handle stays for the bounded wait.
#[cfg(windows)]
pub(crate) struct SpawnedWindows {
    pub(crate) child: WindowsChild,
    pub(crate) stdout_read: File,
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
/// `stdin` is the staged request file, already open and rewound;
/// `stdout` feeds the frame reader; `stderr` drains to `NUL`.
/// Fail-closed with typed errors and zero uncontained fallback.
#[cfg(windows)]
pub(crate) fn spawn_windows_extension(
    executable: &Path,
    args: &[String],
    stdin_read: OwnedHandle,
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

    let mut child = WindowsChild::new(created.process, job);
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
