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

use crate::format::{DeltaPlan, TargetUnit};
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
}

/// A user-registered validator executable: program plus arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatorExtension {
    /// Extension name for diagnostics and registration lookup.
    pub name: String,
    /// Program plus arguments; the document travels over stdin.
    pub command: Vec<String>,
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
    /// The program exceeded [`EXTENSION_TIMEOUT`].
    Timeout,
    /// Output was not a protocol-conformant response.
    Malformed(String),
    /// The response spoke another protocol version.
    Protocol(String),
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
    #[serde(default)]
    units: Vec<TargetUnit>,
    #[serde(default)]
    delta: Option<WireDelta>,
    #[serde(default)]
    findings: Vec<ValidatorFinding>,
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

/// Runs `command` with `request` on stdin and parses one JSON
/// response line from stdout. Carries the extension name for
/// failure attribution.
fn invoke(
    command: &[String],
    request: &WireRequest<'_>,
) -> Result<WireResponse, ExtensionFailure> {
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
    let payload = serde_json::to_string(request).expect("request serializes");
    let mut stdin = child.stdin.take().expect("piped stdin");
    let writer = std::thread::spawn(move || {
        let _ = writeln!(stdin, "{payload}");
    });
    let stdout = child.stdout.take().expect("piped stdout");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        let mut line = String::new();
        let outcome = lines.next().map_or(Ok(()), |result| {
            result.map(|first| {
                line.push_str(&first);
            })
        });
        let _ = sender.send((outcome, line));
    });
    let _ = writer.join();
    let (outcome, line) =
        receiver.recv_timeout(EXTENSION_TIMEOUT).map_err(|_| {
            let _ = child.kill();
            ExtensionFailure::Timeout
        })?;
    let _ = child.wait();
    outcome.map_err(|source| {
        ExtensionFailure::Malformed(format!("unreadable stdout: {source}"))
    })?;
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
        invoke(&self.command, &request).map(|response| response.units)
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
        invoke(&self.command, &request).map(|response| {
            let delta = response.delta.unwrap_or(WireDelta {
                added: Vec::new(),
                modified: Vec::new(),
                removed: Vec::new(),
                renamed: Vec::new(),
            });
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
        })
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
        invoke(&self.command, &request).map(|response| response.findings)
    }
}
