//! Third-party format extensions: parsers and validators over stdio.
//!
//! Built-in Markdown parsing stays in-process and native. Anything
//! else arrives as a user-registered executable speaking a
//! versioned, framed JSON protocol over stdio. Authored proposal
//! content never selects executables: registration lives in
//! user-controlled configuration (or test fixtures) only.
//!
//! Wire shape (both directions, one JSON object per line):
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
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::format::{
    DeltaPlan, DocumentFrame, Format, MarkdownFormat, TargetUnit,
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

/// Registry of third-party extensions. Native Markdown needs no
/// entry: it stays in-process. Empty by default; user
/// configuration (or test fixtures) populate it.
#[derive(Clone, Debug, Default)]
pub struct ExtensionRegistry {
    /// Named parser extensions for non-native formats.
    pub parsers: HashMap<String, ParserExtension>,
    /// Enabled validator extensions, run against every planned
    /// document in registration order.
    pub validators: Vec<ValidatorExtension>,
    /// Default parser format naming a registered parser. `None`
    /// selects native Markdown. A name is not a command, so either
    /// configuration layer may set it; unknown names refuse
    /// fail-closed.
    pub default_format: Option<String>,
}

impl ExtensionRegistry {
    /// A registry with no third-party extensions: Markdown only.
    pub fn native() -> Self {
        Self::default()
    }
}

#[derive(Serialize)]
struct WireRequest<'a> {
    protocol: &'static str,
    op: &'static str,
    document: &'a str,
}

#[derive(Deserialize)]
struct WireResponse {
    protocol: String,
    units: Option<Vec<TargetUnit>>,
    delta: Option<WireDelta>,
    findings: Option<Vec<ValidatorFinding>>,
}

#[derive(Deserialize)]
struct WireDelta {
    #[serde(default)]
    added: Vec<Requirement>,
    #[serde(default)]
    modified: Vec<Requirement>,
    #[serde(default)]
    removed: Vec<String>,
    #[serde(default)]
    renamed: Vec<Rename>,
}

/// Runs `command` with a request on stdin, reads exactly one JSON
/// response line, requires end-of-stream (no trailing frames),
/// then waits for process exit — all under one `timeout`
/// deadline covering transfer, response, and exit. Cleans up
/// (kill plus reap) on timeout so a hung extension can never
/// wedge a merge; late pipe workers find closed ends and exit
/// on their own.
///
/// Transfer errors refuse: a child that closes stdin without
/// reading never saw the request. A non-zero exit refuses even
/// with well-formed output: findings ride a successful response
/// and exit, and the protocol defines no status-code contract.
/// The operation's payload must be present (an empty list is
/// fine); a version-only or wrong-operation response is
/// malformed.
fn invoke(
    command: &[String],
    op: &'static str,
    request: &WireRequest<'_>,
    timeout: Duration,
) -> Result<WireResponse, ExtensionFailure> {
    use std::time::Instant;
    let (program, arguments) = command
        .split_first()
        .ok_or_else(|| ExtensionFailure::Start("empty command".to_string()))?;
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|source| {
            ExtensionFailure::Start(format!("{program}: {source}"))
        })?;
    let deadline = Instant::now() + timeout;
    let remaining = || deadline.saturating_duration_since(Instant::now());
    let fail_timeout = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
        ExtensionFailure::Timeout
    };
    let payload = serde_json::to_string(request).expect("request serializes");
    let mut stdin = child.stdin.take().expect("piped stdin");
    let (writer_done, writer_wait) = mpsc::channel();
    std::thread::spawn(move || {
        let transferred = writeln!(stdin, "{payload}")
            .map(|_| ())
            .map_err(|source| format!("request transfer failed: {source}"));
        let _ = writer_done.send(transferred);
        // stdin drops here: the child sees EOF after the request.
    });
    let stdout = child.stdout.take().expect("piped stdout");
    let (frame_done, frame_wait) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        let mut line = String::new();
        let outcome = lines.next().map_or(Ok(()), |result| {
            result.map(|first| {
                line.push_str(&first);
            })
        });
        // Exactly one frame: anything after the first line —
        // including a second line that never arrives before EOF —
        // resolves here. EOF (None) is clean; a second line is
        // trailing output and malformed.
        let trailing = match outcome {
            Err(source) => Err(format!("unreadable stdout: {source}")),
            Ok(()) => match lines.next() {
                None => Ok(()),
                Some(Ok(_)) => {
                    Err("trailing output after response".to_string())
                },
                Some(Err(source)) => {
                    Err(format!("unreadable stdout: {source}"))
                },
            },
        };
        let _ = frame_done.send((trailing, line));
    });
    writer_wait
        .recv_timeout(remaining())
        .map_err(|_| fail_timeout(&mut child))?
        .map_err(ExtensionFailure::Malformed)?;
    let (trailing, line) = frame_wait
        .recv_timeout(remaining())
        .map_err(|_| fail_timeout(&mut child))?;
    trailing.map_err(ExtensionFailure::Malformed)?;
    loop {
        match child.try_wait().map_err(|source| {
            ExtensionFailure::Start(format!("wait failed: {source}"))
        })? {
            Some(status) => {
                if !status.success() {
                    return Err(ExtensionFailure::Exit(status.to_string()));
                }
                break;
            },
            None => {
                if Instant::now() >= deadline {
                    return Err(fail_timeout(&mut child));
                }
                std::thread::sleep(Duration::from_millis(10));
            },
        }
    }
    if line.trim().is_empty() {
        return Err(ExtensionFailure::Malformed("empty stdout".to_string()));
    }
    let response: WireResponse =
        serde_json::from_str(line.trim()).map_err(|source| {
            ExtensionFailure::Malformed(format!("invalid JSON: {source}"))
        })?;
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

/// A stdio-backed [`Format`]: units and deltas come from the
/// parser subprocess (validated for structure before use);
/// syntax-adjacent behavior (coherence, normalization, masking,
/// framing, reheadering, granularity) delegates to
/// [`MarkdownFormat`], so this bridge covers Markdown-syntax
/// content parsed out of process. A genuinely foreign syntax
/// implements [`Format`] directly instead.
pub struct ExtensionFormat<'a> {
    parser: &'a ParserExtension,
}

impl<'a> ExtensionFormat<'a> {
    /// Binds a registered parser as a [`Format`].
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
    /// them: names are non-empty, spans are sane, ordered, and
    /// non-overlapping inside the actual line model, and exact
    /// duplicates refuse here rather than indexing out of bounds
    /// downstream.
    fn validate_units(
        &self,
        document: &str,
        units: Vec<TargetUnit>,
    ) -> Result<Vec<TargetUnit>, NamedFailure> {
        let lines = document.split('\n').count();
        let mut seen = std::collections::HashSet::new();
        let mut previous_end = 0;
        for unit in &units {
            if unit.name.is_empty() {
                return Err(self.named(ExtensionFailure::Malformed(
                    "unit with empty name".to_string(),
                )));
            }
            if unit.start_line < 1
                || unit.end_line < unit.start_line
                || unit.end_line > lines
            {
                return Err(self.named(ExtensionFailure::Malformed(format!(
                    "unit {:?} has span {}..{} outside a {lines}-line document",
                    unit.name, unit.start_line, unit.end_line
                ))));
            }
            if unit.start_line <= previous_end {
                return Err(self.named(ExtensionFailure::Malformed(format!(
                    "unit {:?} overlaps or precedes the previous unit",
                    unit.name
                ))));
            }
            previous_end = unit.end_line;
            if !seen.insert(unit.name.clone()) {
                return Err(self.named(ExtensionFailure::Malformed(format!(
                    "duplicate unit {:?}",
                    unit.name
                ))));
            }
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

impl<'a> Format for ExtensionFormat<'a> {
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

    fn has_delta_content(&self, content: &str) -> bool {
        MarkdownFormat.has_delta_content(content)
    }

    fn reheader_unit(&self, name: &str) -> String {
        MarkdownFormat.reheader_unit(name)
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
