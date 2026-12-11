//! Third-party format extensions: parsers and validators over stdio.
//!
//! Built-in Markdown parsing stays in-process and native. Anything
//! else arrives as a user-registered executable speaking a
//! versioned, framed JSON protocol over stdio. Authored proposal
//! content never selects executables: registration lives in
//! user-controlled configuration (or test fixtures) only.
//!
//! Wire shape: one JSON request object per invocation on stdin;
//! one JSON response value on stdout followed by end of stream.
//! Trailing non-whitespace after the first value is malformed.
//!
//! - Request: `{"protocol":"nbspec-ext/1","op":...,"document":...}`
//! - Parser response: `{"protocol":"nbspec-ext/1","units":[...]}` or
//!   `{"protocol":"nbspec-ext/1","delta":{...}}`
//! - Validator response: `{"protocol":"nbspec-ext/1","findings":[...]}`
//!
//! A parser that fails to start, times out, returns malformed
//! output, or speaks another protocol version aborts planning
//! before any write. A validator that does the same refuses
//! fail-closed: a failed check never counts as passing.

use std::collections::HashMap;
#[cfg(not(windows))]
use std::io::Read;
#[cfg(not(windows))]
use std::process::{Command, Stdio};
#[cfg(not(windows))]
use std::sync::mpsc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::format::{
    DeltaPlan, DocumentFrame, MarkdownFormat, StorageFormat, TargetUnit,
};
use crate::grammar::{Rename, Requirement};

/// Wire protocol version spoken on every request and response.
pub const PROTOCOL_VERSION: &str = "nbspec-ext/1";

/// How long an extension subprocess may run before it counts as
/// timed out.
pub const EXTENSION_TIMEOUT: Duration = Duration::from_secs(30);

/// A user-registered parser executable: program plus arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParserExtension {
    /// Extension name for diagnostics and registration lookup.
    pub name: String,
    /// Program plus arguments; the document travels over stdin.
    pub command: Vec<String>,
    /// Bound for request transfer, response, and process exit.
    /// Defaults to [`EXTENSION_TIMEOUT`]; tests inject shorter
    /// values.
    pub timeout: Duration,
}

impl ParserExtension {
    /// Registers a parser with the default timeout.
    pub fn new(name: String, command: Vec<String>) -> Self {
        Self {
            name,
            command,
            timeout: EXTENSION_TIMEOUT,
        }
    }
}

/// A user-registered validator executable: program plus arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatorExtension {
    /// Extension name for diagnostics and registration lookup.
    pub name: String,
    /// Program plus arguments; the document travels over stdin.
    pub command: Vec<String>,
    /// Bound for request transfer, response, and process exit.
    /// Defaults to [`EXTENSION_TIMEOUT`]; tests inject shorter
    /// values.
    pub timeout: Duration,
}

impl ValidatorExtension {
    /// Registers a validator with the default timeout.
    pub fn new(name: String, command: Vec<String>) -> Self {
        Self {
            name,
            command,
            timeout: EXTENSION_TIMEOUT,
        }
    }
}

/// Resolves an effective subprocess invocation: the registered base
/// command plus resolved configuration arguments as sorted
/// `--key=value` pairs. Keys sort so identical configurations always
/// produce byte-identical invocations; an empty argument map leaves
/// the base command untouched. Arguments cross into the subprocess as
/// documented invocation arguments under the preflight-snapped grant;
/// the v1 wire itself still carries only protocol, op, and document.
pub fn resolve_invocation(
    base: &[String],
    args: &HashMap<String, String>,
) -> Vec<String> {
    let mut invocation = base.to_vec();
    let mut keys: Vec<&String> = args.keys().collect();
    keys.sort();
    for key in keys {
        invocation.push(format!("--{key}={}", args[key]));
    }
    invocation
}

/// One validator finding: the same shape as a merge diagnostic
/// minus the merge target, which the merger fills in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorFinding {
    /// Stable diagnostic code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
    /// Affected requirement name, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    /// Affected scenario name, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
}

/// Why an extension invocation failed. Every variant refuses
/// before any repository effect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtensionFailure {
    /// The program could not be started.
    Start(String),
    /// Request transfer, response, and process exit exceeded
    /// [`EXTENSION_TIMEOUT`].
    Timeout,
    /// Output was unreadable, empty, or violated the framing or
    /// payload contract.
    Malformed(String),
    /// The response spoke another protocol version.
    Protocol(String),
    /// The process exited unsuccessfully. Findings ride a
    /// successful response and exit; the protocol defines no
    /// status-code contract, so any other exit refuses.
    Exit(String),
}

impl std::fmt::Display for ExtensionFailure {
    fn fmt(
        &self,
        formatter: &mut std::fmt::Formatter<'_>,
    ) -> std::fmt::Result {
        match self {
            ExtensionFailure::Start(detail) => {
                write!(formatter, "failed to start ({detail})")
            },
            ExtensionFailure::Timeout => {
                write!(formatter, "timed out after 30s")
            },
            ExtensionFailure::Exit(detail) => write!(
                formatter,
                "exited unsuccessfully ({detail}); findings require a successful response and exit"
            ),
            ExtensionFailure::Malformed(detail) => {
                write!(formatter, "malformed output ({detail})")
            },
            ExtensionFailure::Protocol(detail) => {
                write!(formatter, "protocol mismatch ({detail})")
            },
        }
    }
}

/// Registry of third-party extensions, assembled from the flat
/// registry files (`validators.toml`, `storage-drivers.toml`) with
/// project entries winning by name. Native Markdown needs no entry:
/// it stays in-process. Empty by default; user configuration (or
/// test fixtures) populate it. Structure bindings select which
/// registered extensions run; nothing runs merely by being
/// registered.
#[derive(Clone, Debug, Default)]
pub struct ExtensionRegistry {
    /// Named parser extensions for non-native formats.
    pub parsers: HashMap<String, ParserExtension>,
    /// Named validator extensions, run only when a contract binds
    /// them.
    pub validators: Vec<ValidatorExtension>,
}

impl ExtensionRegistry {
    /// A registry with no third-party extensions: Markdown only.
    pub fn native() -> Self {
        Self::default()
    }
}

#[derive(Serialize)]
pub(crate) struct WireRequest<'a> {
    pub(crate) protocol: &'static str,
    pub(crate) op: &'static str,
    pub(crate) document: &'a str,
}

#[derive(Deserialize)]
pub(crate) struct WireResponse {
    pub(crate) protocol: String,
    pub(crate) units: Option<Vec<TargetUnit>>,
    pub(crate) delta: Option<WireDelta>,
    pub(crate) findings: Option<Vec<ValidatorFinding>>,
}

#[derive(Deserialize)]
pub(crate) struct WireDelta {
    #[serde(default)]
    pub(crate) added: Vec<Requirement>,
    #[serde(default)]
    pub(crate) modified: Vec<Requirement>,
    #[serde(default)]
    pub(crate) removed: Vec<String>,
    #[serde(default)]
    pub(crate) renamed: Vec<Rename>,
}

/// Runs `command` with a request on stdin and frames exactly one
/// JSON response value from stdout, then waits for process exit —
/// all under one `timeout` deadline covering transfer, response,
/// and exit. The request travels as a staged temp file (see
/// [`stage_request_stdin`]), so no writer thread can wedge on
/// backpressure; stdout stays piped with a bounded reader.
/// Staging is synchronous fail-fast setup performed before the
/// deadline-bounded phase begins, so no separate staging budget
/// is needed: the deadline governs spawn, transfer, response,
/// and exit. Cleans up (kill plus reap) on timeout via guard drop, so no
/// failure path leaves a process behind: worker threads own no
/// handles the guard does not close, and a descendant-held pipe
/// resolves by the same deadline rather than wedging the merge.
///
/// The frame is size-bounded well below memory pressure: anything
/// past the cap refuses without treating the cap as stream EOF.
/// Transfer errors refuse: a child that closes stdin without
/// reading never saw the request. A non-zero exit refuses even
/// with well-formed output: findings ride a successful response
/// and exit, and the protocol defines no status-code contract.
/// The operation's payload must be present (an empty list is
/// fine); a version-only or wrong-operation response is
/// malformed.
/// Maximum response frame: one line, bounded so untrusted
/// extensions cannot grow memory without limit. Structured
/// responses carry parsed units and findings, never document
/// bodies, so real output stays far below this. Shared with the
/// Windows invocation path so neither platform drifts the cap.
pub(crate) const MAX_FRAME_BYTES: u64 = 8 * 1024 * 1024;

/// Stages the serialized request into a uniquely-named temp
/// file and returns its open description plus its (already
/// unlinked) path, the handle rewound and ready to hand to the
/// child as stdin. The file is created exclusive (`create_new`,
/// never truncating) with owner-only permissions (`0o600`),
/// then unlinked BEFORE any byte is written: content stays
/// available through the open description while the name can
/// never leak, be swapped, or collide — and a cleanup failure
/// refuses before any payload reaches disk, so it can never
/// leave named payload behind. The returned path is already
/// gone and MUST NOT be used for I/O; it exists so tests can
/// assert unopenability directly. Stdin travels by file, never
/// by pipe, so no writer thread exists to wedge on
/// backpressure. Every failure path refuses before any spawn.
#[cfg(not(windows))]
pub fn stage_request_stdin(
    payload: &str,
) -> Result<(std::fs::File, std::path::PathBuf), ExtensionFailure> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let unique = next_request_name();
    let path = std::env::temp_dir().join(unique);
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .read(true)
        .mode(0o600)
        .open(&path)
        .map_err(|source| {
            ExtensionFailure::Start(format!(
                "request transfer failed: {source}"
            ))
        })?;
    // Unlink FIRST: from here on the file has no name, so even a
    // crash between here and spawn cannot leave named payload.
    if let Err(source) = std::fs::remove_file(&path) {
        return Err(ExtensionFailure::Start(format!(
            "request transfer cleanup failed: {source}"
        )));
    }
    use std::io::{Seek as _, Write as _};
    if file
        .write_all(payload.as_bytes())
        .and_then(|()| file.write_all(b"\n"))
        .is_err()
    {
        return Err(ExtensionFailure::Start(
            "request transfer failed: write error".into(),
        ));
    }
    if file.rewind().is_err() {
        return Err(ExtensionFailure::Start(
            "request transfer failed: cannot rewind".into(),
        ));
    }
    Ok((file, path))
}

/// Builds the unique temp-file name for one staged request.
/// Shared by both platforms' staging paths so names never
/// collide across concurrent invocations.
pub(crate) fn next_request_name() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    format!(
        "nbspec-ext-{}-{}-{}.request",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::SeqCst),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    )
}

/// Owns a spawned extension process and guarantees process-scope
/// cleanup: dropping the guard kills the whole process scope and
/// reaps the direct child, so descendants holding pipes die with
/// the request instead of stranding readers or leaking workers.
/// Every failure path funnels through the drop: transfer errors,
/// framing errors, timeouts, and refusal construction. The guard
/// is lifecycle-safe: once the wait loop observes the direct
/// child has exited (try_wait reaps it), the guard is disarmed
/// and drop never signals the old group again, so a recycled
/// group ID is never targeted — including on the normal success
/// path.
///
/// The reader consumes a bounded prefix and parses the first
/// complete JSON value from it. Pipe-closing order does not
/// matter: the main thread waits on channels with the deadline
/// (cancellable I/O — a lingering pipe only delays the verdict
/// up to the deadline, never beyond it), and the scope kill
/// closes every writer at once so the reader thread unblocks.
///
/// Unix-only: Windows routes through `extension_windows` (Job
/// Object scope established at spawn) instead of this guard.
#[cfg(not(windows))]
struct ChildGuard {
    child: Option<std::process::Child>,
    reaped: bool,
}

#[cfg(not(windows))]
impl ChildGuard {
    fn new(child: std::process::Child) -> Self {
        Self {
            child: Some(child),
            reaped: false,
        }
    }

    fn inner(&mut self) -> &mut std::process::Child {
        self.child.as_mut().expect("child taken")
    }

    /// Marks the direct child as already reaped via try_wait:
    /// drop must not signal the old process scope afterwards.
    fn mark_reaped(&mut self) {
        self.reaped = true;
    }

    /// Terminates the whole process scope: the direct child and
    /// any descendants it spawned (which otherwise inherit the
    /// pipes and keep them open). Best effort; failures are
    /// ignored because callers already have their verdict.
    /// Unix-only: the child is its own group leader (see spawn
    /// below), so a negative-pid kill reaches the whole tree
    /// including pipe-holding descendants. Windows routes
    /// through `extension_windows` Job-Object scope instead.
    fn kill_tree(child: &mut std::process::Child) {
        let _ =
            unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
        let _ = child.kill();
    }

    fn reap(&mut self) {
        if let Some(mut child) = self.child.take() {
            if self.reaped {
                // Direct child already reaped via try_wait:
                // never signal the old scope again.
                return;
            }
            Self::kill_tree(&mut child);
            let _ = child.wait();
        }
    }
}

#[cfg(not(windows))]
impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.reap();
    }
}

/// Windows entry point: Job-Object confinement established at
/// spawn with bounded teardown. See `extension_windows`.
#[cfg(windows)]
fn invoke(
    command: &[String],
    op: &'static str,
    request: &WireRequest<'_>,
    timeout: Duration,
) -> Result<WireResponse, ExtensionFailure> {
    crate::extension_windows::invoke_windows(command, op, request, timeout)
}

#[cfg(not(windows))]
fn invoke(
    command: &[String],
    op: &'static str,
    request: &WireRequest<'_>,
    timeout: Duration,
) -> Result<WireResponse, ExtensionFailure> {
    #[cfg(unix)]
    use std::os::unix::process::CommandExt as _;
    use std::time::Instant;
    let (program, arguments) = command
        .split_first()
        .ok_or_else(|| ExtensionFailure::Start("empty command".to_string()))?;
    // Own process group so the scope kill reaches the whole
    // tree, including pipe-holding descendants. (Windows takes
    // the `invoke` branch above: Job-Object scope at spawn.)
    let payload = serde_json::to_string(request).expect("request serializes");
    // The request is staged to an anonymous-feeling temp file
    // before spawn (exclusive create, owner-only, unlinked at
    // once); the child reads it as ordinary stdin. No writer
    // thread exists, so a non-reading child can never strand one.
    let (stdin, _staged_path) = stage_request_stdin(&payload)?;
    let mut spawn = Command::new(program);
    spawn
        .args(arguments)
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    spawn.process_group(0);
    let spawned = spawn.spawn().map_err(|source| {
        ExtensionFailure::Start(format!("{program}: {source}"))
    })?;
    let mut child = ChildGuard::new(spawned);
    let deadline = Instant::now() + timeout;
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let stdout = child.inner().stdout.take().expect("piped stdout");
    let (frame_done, frame_wait) = mpsc::channel();
    std::thread::spawn(move || {
        // Bounded read: at most one frame plus one byte. Hitting
        // the cap is itself malformed — the cap is a limit, never
        // a synthetic EOF — so a valid prefix padded past it can
        // never pass while trailing bytes go unread.
        let mut capped = stdout.take(MAX_FRAME_BYTES + 1);
        let mut buf = Vec::new();
        let outcome = capped.read_to_end(&mut buf).map(|_| buf);
        let _ = frame_done.send(outcome);
    });
    let received = frame_wait
        .recv_timeout(remaining())
        .map_err(|_| ExtensionFailure::Timeout)?;
    let buf = received.map_err(|source: std::io::Error| {
        ExtensionFailure::Malformed(format!("unreadable stdout: {source}"))
    })?;
    if buf.len() > MAX_FRAME_BYTES as usize {
        return Err(ExtensionFailure::Malformed(format!(
            "response frame exceeds {MAX_FRAME_BYTES} bytes"
        )));
    }
    // Frame exactly one JSON value, then require end of stream:
    // anything but trailing whitespace after the value is
    // trailing output and malformed. A missing trailing newline
    // is fine — EOF delimits the frame.
    let mut stream = serde_json::Deserializer::from_slice(&buf).into_iter();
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
    loop {
        match child.inner().try_wait().map_err(|source| {
            ExtensionFailure::Start(format!("wait failed: {source}"))
        })? {
            Some(status) => {
                // try_wait reaps the direct child: disarm the
                // guard so drop never signals the old scope
                // again (recycled group IDs stay untouched),
                // whether the exit was success or failure.
                child.mark_reaped();
                if !status.success() {
                    return Err(ExtensionFailure::Exit(status.to_string()));
                }
                break;
            },
            None => {
                if Instant::now() >= deadline {
                    return Err(ExtensionFailure::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            },
        }
    }
    if response.protocol != PROTOCOL_VERSION {
        return Err(ExtensionFailure::Protocol(format!(
            "expected {PROTOCOL_VERSION}, got {}",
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

impl ParserExtension {
    /// Parses target units through the extension subprocess.
    pub fn parse_target_units(
        &self,
        document: &str,
    ) -> Result<Vec<TargetUnit>, ExtensionFailure> {
        let request = WireRequest {
            protocol: PROTOCOL_VERSION,
            op: "parse_target_units",
            document,
        };
        invoke(&self.command, "parse_target_units", &request, self.timeout)
            .map(|response| response.units.expect("payload checked"))
    }

    /// Parses delta operations through the extension subprocess.
    pub fn parse_delta(
        &self,
        document: &str,
    ) -> Result<DeltaPlan, ExtensionFailure> {
        let request = WireRequest {
            protocol: PROTOCOL_VERSION,
            op: "parse_delta",
            document,
        };
        invoke(&self.command, "parse_delta", &request, self.timeout).map(
            |response| {
                let delta = response.delta.expect("payload checked");
                let has_delta_content = !delta.added.is_empty()
                    || !delta.modified.is_empty()
                    || !delta.removed.is_empty()
                    || !delta.renamed.is_empty();
                DeltaPlan {
                    added: delta.added,
                    modified: delta.modified,
                    removed: delta.removed,
                    renamed: delta.renamed,
                    has_delta_content,
                }
            },
        )
    }
}

impl ValidatorExtension {
    /// Checks a planned merged document through the extension
    /// subprocess, returning advisory findings. Any execution
    /// failure is an error, never an empty finding list.
    pub fn check(
        &self,
        document: &str,
    ) -> Result<Vec<ValidatorFinding>, ExtensionFailure> {
        let request = WireRequest {
            protocol: PROTOCOL_VERSION,
            op: "check",
            document,
        };
        invoke(&self.command, "check", &request, self.timeout)
            .map(|response| response.findings.expect("payload checked"))
    }
}

/// A parse failure attributed to the extension that produced
/// it. Planning surfaces this as a fail-closed refusal naming
/// the extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedFailure {
    /// Extension name for refusal attribution.
    pub extension: String,
    /// What went wrong.
    pub failure: ExtensionFailure,
}

/// A stdio-backed [`StorageFormat`]: units and deltas come from the
/// parser subprocess (validated for structure before use);
/// syntax-adjacent behavior (coherence, normalization, masking,
/// framing, reheadering, granularity) delegates to
/// [`MarkdownFormat`], so this bridge covers Markdown-syntax
/// content parsed out of process. A genuinely foreign syntax
/// implements [`StorageFormat`] directly instead.
pub struct ExtensionFormat<'a> {
    parser: &'a ParserExtension,
}

impl<'a> ExtensionFormat<'a> {
    /// Binds a registered parser as a [`StorageFormat`].
    pub fn new(parser: &'a ParserExtension) -> Self {
        Self { parser }
    }

    /// Attributes a parse failure to the bound parser.
    fn named(&self, failure: ExtensionFailure) -> NamedFailure {
        NamedFailure {
            extension: self.parser.name.clone(),
            failure,
        }
    }

    /// Validates subprocess-parsed units before planning uses
    /// them: names are non-empty and addressable, spans are sane
    /// against the actual line model, and sibling scopes are
    /// ordered and non-overlapping. Nested units are addressed by
    /// path (`Parent/Child`): every nested unit's parent path must
    /// exist as a unit, and the child's span must sit inside the
    /// parent's. Duplicates refuse here rather than indexing out
    /// of bounds downstream.
    fn validate_units(
        &self,
        document: &str,
        units: Vec<TargetUnit>,
    ) -> Result<Vec<TargetUnit>, NamedFailure> {
        let lines = document.split('\n').count();
        let malformed =
            |detail: String| self.named(ExtensionFailure::Malformed(detail));
        let mut seen: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut by_path: HashMap<&str, &TargetUnit> = HashMap::new();
        for unit in &units {
            if unit.name.is_empty() {
                return Err(malformed("unit with empty name".to_string()));
            }
            if unit.start_line < 1
                || unit.end_line < unit.start_line
                || unit.end_line > lines
            {
                return Err(malformed(format!(
                    "unit {:?} has span {}..{} outside a {lines}-line document",
                    unit.name, unit.start_line, unit.end_line
                )));
            }
            if !seen.insert(unit.name.clone()) {
                return Err(malformed(format!(
                    "duplicate unit {:?}",
                    unit.name
                )));
            }
            by_path.insert(unit.name.as_str(), unit);
        }
        for unit in &units {
            if let Some(slash) = unit.name.rfind('/') {
                let parent = &unit.name[..slash];
                match by_path.get(parent) {
                    None => {
                        return Err(malformed(format!(
                            "unit {:?} names missing parent {:?}",
                            unit.name, parent
                        )));
                    },
                    Some(container) => {
                        if unit.start_line < container.start_line
                            || unit.end_line > container.end_line
                        {
                            return Err(malformed(format!(
                                "unit {:?} escapes its parent {:?} span",
                                unit.name, parent
                            )));
                        }
                    },
                }
            }
        }
        let mut ends: HashMap<String, usize> = HashMap::new();
        for unit in &units {
            let scope = match unit.name.rfind('/') {
                Some(slash) => unit.name[..slash].to_string(),
                None => String::new(),
            };
            if let Some(previous) = ends.get(&scope)
                && unit.start_line <= *previous
            {
                return Err(malformed(format!(
                    "unit {:?} overlaps or precedes its sibling scope",
                    unit.name
                )));
            }
            ends.insert(scope, unit.end_line);
        }
        Ok(units)
    }

    /// Validates a subprocess-parsed delta: every operation names
    /// a non-empty unit, and the plan itself is coherent
    /// (duplicates, cross-section conflicts, rename cycles) under
    /// the format's equivalence relation.
    fn validate_delta(
        &self,
        delta: DeltaPlan,
    ) -> Result<DeltaPlan, NamedFailure> {
        let non_empty = |what: &str, name: &str| {
            if name.is_empty() {
                Err(ExtensionFailure::Malformed(format!(
                    "{what} with empty name"
                )))
            } else {
                Ok(())
            }
        };
        for req in delta.added.iter().chain(delta.modified.iter()) {
            non_empty("requirement", &req.name).map_err(|e| self.named(e))?;
            for scenario in &req.scenarios {
                non_empty("scenario", &scenario.name)
                    .map_err(|e| self.named(e))?;
            }
        }
        for name in &delta.removed {
            non_empty("removed requirement", name)
                .map_err(|e| self.named(e))?;
        }
        for rename in &delta.renamed {
            non_empty("rename source", &rename.from)
                .map_err(|e| self.named(e))?;
            non_empty("rename destination", &rename.to)
                .map_err(|e| self.named(e))?;
        }
        crate::format::check_plan_coherence(&delta, &|name| {
            MarkdownFormat.normalize_unit_name(name)
        })
        .map_err(|detail| self.named(ExtensionFailure::Malformed(detail)))?;
        Ok(delta)
    }
}

impl<'a> StorageFormat for ExtensionFormat<'a> {
    fn format_name(&self) -> &'static str {
        "extension"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        MarkdownFormat.normalize_unit_name(name)
    }

    fn parse_target_units(
        &self,
        content: &str,
    ) -> Result<Vec<TargetUnit>, NamedFailure> {
        let units = self
            .parser
            .parse_target_units(content)
            .map_err(|failure| self.named(failure))?;
        self.validate_units(content, units)
    }

    fn parse_delta(&self, content: &str) -> Result<DeltaPlan, NamedFailure> {
        let delta = self
            .parser
            .parse_delta(content)
            .map_err(|failure| self.named(failure))?;
        self.validate_delta(delta)
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        MarkdownFormat.check_delta_coherence(content)
    }

    fn reheader_unit(&self, name: &str, _current_header: &str) -> String {
        MarkdownFormat.reheader_unit(name, _current_header)
    }

    fn supports_nested_units(&self) -> bool {
        MarkdownFormat.supports_nested_units()
    }

    fn document_frame(&self, content: &str) -> DocumentFrame {
        MarkdownFormat.document_frame(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        MarkdownFormat.structural_mask(lines)
    }
}
