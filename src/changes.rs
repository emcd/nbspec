//! Change namespace conventions and the meta note control plane.
//!
//! Each change lives in its project notebook under a deterministic
//! folder namespace `proposals/<change-id>/` containing a `proposal`
//! note, a `meta` control-plane note, a `work` todo note, and one
//! subfolder per structure-bound artifact with a nested notebook
//! location (for the default structure: `specifications/`,
//! `designs/`, and `decisions/`). The meta note holds a JSON object
//! recording the change's identity, status lifecycle, structure
//! selection, and the repository commits produced by
//! repository-writing transitions.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Top-level notebook folder holding all changes.
pub const PROPOSALS_FOLDER: &str = "proposals";

/// Note name of the per-change proposal document.
pub const PROPOSAL_NOTE: &str = "summary";

/// Note name of the per-change JSON control plane.
pub const META_NOTE: &str = "RECORD";

/// Note name of the per-change todo checklist.
pub const WORK_NOTE: &str = "tasks";

/// Version of the meta note format written by this crate.
pub const RECORD_FORMAT_VERSION: u32 = 1;

/// Errors from namespace and meta note handling.
#[derive(Debug, Error)]
pub enum ChangeError {
    #[error(
        "invalid proposal id: {0} (expected kebab-case: lowercase alphanumerics and hyphens)"
    )]
    InvalidChangeId(String),

    #[error("invalid status transition: {0} -> {1}")]
    InvalidTransition(ChangeStatus, ChangeStatus),

    #[error("meta note parse failure: {0}")]
    MetaParse(String),

    #[error("meta note serialization failure: {0}")]
    Json(#[from] serde_json::Error),
}

/// Validates a change id: kebab-case lowercase alphanumerics.
///
/// # Errors
///
/// Returns [`ChangeError::InvalidChangeId`] for empty ids, uppercase or
/// non-alphanumeric characters, and leading, trailing, or doubled
/// hyphens.
pub fn validate_change_id(proposal_id: &str) -> Result<(), ChangeError> {
    let valid = !proposal_id.is_empty()
        && !proposal_id.starts_with('-')
        && !proposal_id.ends_with('-')
        && !proposal_id.contains("--")
        && proposal_id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(())
    } else {
        Err(ChangeError::InvalidChangeId(proposal_id.to_string()))
    }
}

/// Returns the notebook folder holding a change: `proposals/<change-id>`.
pub fn change_folder(proposal_id: &str) -> String {
    format!("{PROPOSALS_FOLDER}/{proposal_id}")
}

/// Reports whether note content goes beyond its title heading and
/// scaffold placeholder comment — i.e. whether an artifact note has
/// been authored since `nbspec create` scaffolded it.
pub fn note_has_authored_content(content: &str) -> bool {
    content.lines().any(|line| {
        let trimmed = line.trim();
        let scaffold = trimmed.is_empty()
            || trimmed.starts_with('#')
            || (trimmed.starts_with("<!--") && trimmed.ends_with("-->"));
        !scaffold
    })
}

/// Returns the title text of the first H1 heading outside fenced code
/// blocks and HTML comments, at column zero. Returns `None` when no
/// H1 is found. Recognizes backtick and tilde fences (length-aware),
/// multi-line HTML comments, and tab-separated ATX headings.
pub fn first_h1_title(content: &str) -> Option<String> {
    scan_for_heading(content, 1, |_| true)
}

/// Checks whether content contains a `## <section>` heading outside
/// fenced code blocks and HTML comments, at column zero. Matched
/// case-insensitively. Scans every H2 so a required section that
/// follows another H2 still validates.
pub fn has_h2_section(content: &str, section: &str) -> bool {
    scan_for_heading(content, 2, |title| title.eq_ignore_ascii_case(section))
        .is_some()
}

/// Reports the content state of a `## <section>`: `None` when no
/// such heading exists outside fenced code blocks and HTML comments
/// (matched case-insensitively, at column zero), `Some(true)` when
/// the section holds at least one authored line before the next
/// heading of level 1 or 2 (or end of content), and `Some(false)`
/// when the section is present but empty. Fenced lines count as
/// authored content; blank lines, subheadings alone, and HTML
/// comments do not.
pub fn h2_section_content(content: &str, section: &str) -> Option<bool> {
    let mut ctx = MdContext::Normal;
    let mut found = false;
    for line in content.lines() {
        match classify_line(&mut ctx, line) {
            LineVisibility::InFence => {
                if found && !line.trim().is_empty() {
                    return Some(true);
                }
            },
            LineVisibility::Hidden => {},
            LineVisibility::Visible => {
                if let Some(title) = parse_atx_heading(line, 2) {
                    if title.eq_ignore_ascii_case(section) {
                        if found {
                            return Some(false);
                        }
                        found = true;
                    } else if found {
                        return Some(false);
                    }
                    continue;
                }
                if parse_atx_heading(line, 1).is_some() {
                    if found {
                        return Some(false);
                    }
                    continue;
                }
                if found && is_authored_line(line) {
                    return Some(true);
                }
            },
        }
    }
    if found { Some(false) } else { None }
}

/// Whether a line counts as authored content: non-blank, not a
/// heading, and not a single-line HTML comment. Mirrors the
/// scaffold test in [`note_has_authored_content`].
fn is_authored_line(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty()
        && !trimmed.starts_with('#')
        && !(trimmed.starts_with("<!--") && trimmed.ends_with("-->"))
}

/// Markdown context state for heading scanning.
#[derive(Clone, Copy)]
enum MdContext {
    Normal,
    InBacktickFence(usize),
    InTildeFence(usize),
    InHtmlComment,
}

/// Fence classification for one line.
enum FenceLine {
    NotFence,
    Opening(usize),
    Closing(usize),
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

fn classify_fence(line: &str, marker: char) -> FenceLine {
    let spaces = leading_spaces(line);
    if spaces > 3 {
        return FenceLine::NotFence;
    }
    let rest = &line[spaces..];
    if !rest.starts_with(marker) {
        return FenceLine::NotFence;
    }
    let len = rest.chars().take_while(|&c| c == marker).count();
    if len < 3 {
        return FenceLine::NotFence;
    }
    // A line with markers but nothing after (except spaces) can close
    // a fence. It can also open one — the caller resolves context.
    if rest[len..].trim().is_empty() {
        FenceLine::Closing(len)
    } else {
        FenceLine::Opening(len)
    }
}

/// Parses an ATX heading at column zero for the given level.
/// Requires at least one space or tab after the `#` markers.
fn parse_atx_heading(line: &str, target_level: usize) -> Option<String> {
    if !line.starts_with('#') {
        return None;
    }
    let level = line.chars().take_while(|&c| c == '#').count();
    if level != target_level {
        return None;
    }
    let after = &line[level..];
    let next = after.chars().next()?;
    if !matches!(next, ' ' | '\t') {
        return None;
    }
    Some(after.trim_start_matches([' ', '\t']).trim().to_string())
}

/// How a line relates to the Markdown context machine: visible in
/// normal flow, inside a fenced code block, or hidden (HTML
/// comment lines and fence delimiters in normal flow classify as
/// fence lines once they open a block).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineVisibility {
    Visible,
    InFence,
    Hidden,
}

/// Advances the context machine over one line and reports its
/// visibility. Fence delimiter lines are `InFence`; a stray closing
/// delimiter in normal flow opens a block, preserving the scanner
/// behavior heading detection has always had.
fn classify_line(ctx: &mut MdContext, line: &str) -> LineVisibility {
    match ctx {
        MdContext::InBacktickFence(open_len) => {
            if let FenceLine::Closing(close_len) = classify_fence(line, '`')
                && close_len >= *open_len
            {
                *ctx = MdContext::Normal;
            }
            LineVisibility::InFence
        },
        MdContext::InTildeFence(open_len) => {
            if let FenceLine::Closing(close_len) = classify_fence(line, '~')
                && close_len >= *open_len
            {
                *ctx = MdContext::Normal;
            }
            LineVisibility::InFence
        },
        MdContext::InHtmlComment => {
            if line.contains("-->") {
                *ctx = MdContext::Normal;
            }
            LineVisibility::Hidden
        },
        MdContext::Normal => {
            match classify_fence(line, '`') {
                FenceLine::Opening(len) | FenceLine::Closing(len) => {
                    *ctx = MdContext::InBacktickFence(len);
                    return LineVisibility::InFence;
                },
                FenceLine::NotFence => {},
            }
            match classify_fence(line, '~') {
                FenceLine::Opening(len) | FenceLine::Closing(len) => {
                    *ctx = MdContext::InTildeFence(len);
                    return LineVisibility::InFence;
                },
                FenceLine::NotFence => {},
            }
            let trimmed = line.trim_start();
            if trimmed.starts_with("<!--") {
                if !trimmed.contains("-->") {
                    *ctx = MdContext::InHtmlComment;
                }
                return LineVisibility::Hidden;
            }
            LineVisibility::Visible
        },
    }
}

/// Scans content for an ATX heading at `target_level` outside fenced
/// code blocks and HTML comments. Returns the title text of the first
/// match for which `accept` returns true, preserving scanner state
/// across non-matching headings of the same level.
fn scan_for_heading(
    content: &str,
    target_level: usize,
    mut accept: impl FnMut(&str) -> bool,
) -> Option<String> {
    let mut ctx = MdContext::Normal;
    for line in content.lines() {
        if classify_line(&mut ctx, line) != LineVisibility::Visible {
            continue;
        }
        if let Some(title) = parse_atx_heading(line, target_level)
            && accept(&title)
        {
            return Some(title);
        }
    }
    None
}

/// Change lifecycle status.
///
/// The main progression is `draft -> approved -> implemented ->
/// archived`, one step at a time. Any main state may move to the side
/// states `blocked`, `superseded`, or `abandoned`; `blocked` may return
/// to any main state. `archived`, `superseded`, and `abandoned` are
/// terminal.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeStatus {
    Draft,
    Approved,
    Implemented,
    Archived,
    Blocked,
    Superseded,
    Abandoned,
}

impl ChangeStatus {
    /// Reports whether the lifecycle permits moving to `next`.
    pub fn permits_transition(self, next: ChangeStatus) -> bool {
        use ChangeStatus::*;
        if self == next {
            return false;
        }
        match self {
            Draft => {
                matches!(next, Approved | Blocked | Superseded | Abandoned)
            },
            Approved => {
                matches!(next, Implemented | Blocked | Superseded | Abandoned)
            },
            Implemented => {
                matches!(next, Archived | Blocked | Superseded | Abandoned)
            },
            Blocked => {
                matches!(next, Draft | Approved | Implemented | Archived)
            },
            Archived | Superseded | Abandoned => false,
        }
    }
}

impl std::fmt::Display for ChangeStatus {
    fn fmt(
        &self,
        formatter: &mut std::fmt::Formatter<'_>,
    ) -> std::fmt::Result {
        let name = match self {
            ChangeStatus::Draft => "draft",
            ChangeStatus::Approved => "approved",
            ChangeStatus::Implemented => "implemented",
            ChangeStatus::Archived => "archived",
            ChangeStatus::Blocked => "blocked",
            ChangeStatus::Superseded => "superseded",
            ChangeStatus::Abandoned => "abandoned",
        };
        formatter.write_str(name)
    }
}

/// A repository commit recorded at a repository-writing transition.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct RepositoryCommit {
    /// Status current when the commit was recorded.
    pub status: ChangeStatus,
    /// Commit SHA in the project repository.
    pub commit: String,
    /// Recording time.
    pub recorded_at: Timestamp,
}

/// The JSON control plane stored in a change's `meta` note.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct ChangeMetadata {
    /// Meta note format version.
    pub record_version: u32,
    /// Change identifier (the namespace folder name).
    pub proposal_id: String,
    /// Human-readable title.
    pub title: Option<String>,
    /// Lifecycle status.
    pub status: ChangeStatus,
    /// Structure name resolved for this change.
    pub structure: String,
    /// Source notebook holding the change.
    pub notebook: String,
    /// Creation time.
    pub created_at: Timestamp,
    /// Last update time.
    pub updated_at: Timestamp,
    /// Commits recorded at repository-writing transitions.
    #[serde(default)]
    pub repository_commits: Vec<RepositoryCommit>,
}

impl ChangeMetadata {
    /// Creates metadata for a new draft change stamped with the
    /// current time.
    ///
    /// # Errors
    ///
    /// Returns [`ChangeError::InvalidChangeId`] for non-kebab-case ids.
    pub fn new(
        proposal_id: &str,
        title: Option<&str>,
        structure: &str,
        notebook: &str,
    ) -> Result<Self, ChangeError> {
        validate_change_id(proposal_id)?;
        let now = Timestamp::now();
        Ok(Self {
            record_version: RECORD_FORMAT_VERSION,
            proposal_id: proposal_id.to_string(),
            title: title.map(String::from),
            status: ChangeStatus::Draft,
            structure: structure.to_string(),
            notebook: notebook.to_string(),
            created_at: now,
            updated_at: now,
            repository_commits: Vec::new(),
        })
    }

    /// Moves the change to `next` and refreshes `updated_at`.
    ///
    /// # Errors
    ///
    /// Returns [`ChangeError::InvalidTransition`] when the lifecycle
    /// does not permit the move.
    pub fn transition(
        &mut self,
        next: ChangeStatus,
    ) -> Result<(), ChangeError> {
        if !self.status.permits_transition(next) {
            return Err(ChangeError::InvalidTransition(self.status, next));
        }
        self.status = next;
        self.updated_at = Timestamp::now();
        Ok(())
    }

    /// Records a repository commit produced by a repository-writing
    /// operation and refreshes `updated_at`.
    pub fn record_commit(&mut self, commit: &str) {
        let now = Timestamp::now();
        self.repository_commits.push(RepositoryCommit {
            status: self.status,
            commit: commit.to_string(),
            recorded_at: now,
        });
        self.updated_at = now;
    }
}

/// Renders metadata as meta note content: a fenced JSON block, which
/// survives note titling and renders legibly in notebook tooling.
///
/// # Errors
///
/// Returns [`ChangeError::Json`] when serialization fails.
pub fn render_meta_note(
    metadata: &ChangeMetadata,
) -> Result<String, ChangeError> {
    let json = serde_json::to_string_pretty(metadata)?;
    Ok(format!("```json\n{json}\n```\n"))
}

/// Parses metadata from meta note content: either a bare JSON object
/// or the first fenced JSON block.
///
/// # Errors
///
/// Returns [`ChangeError::MetaParse`] when no JSON object is found and
/// [`ChangeError::Json`] when the JSON does not match the meta format.
pub fn parse_meta_note(content: &str) -> Result<ChangeMetadata, ChangeError> {
    let trimmed = content.trim();
    if trimmed.starts_with('{') {
        return Ok(serde_json::from_str(trimmed)?);
    }
    let json = extract_fenced_json(content).ok_or_else(|| {
        ChangeError::MetaParse("no JSON object found in meta note".to_string())
    })?;
    Ok(serde_json::from_str(json)?)
}

fn extract_fenced_json(content: &str) -> Option<&str> {
    let mut fence_body_start: Option<usize> = None;
    let mut offset = 0;
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim();
        match fence_body_start {
            None => {
                if let Some(language) = trimmed.strip_prefix("```")
                    && (language.trim().is_empty()
                        || language.trim() == "json")
                {
                    fence_body_start = Some(offset + line.len());
                }
            },
            Some(start) => {
                if trimmed == "```" {
                    return Some(&content[start..offset]);
                }
            },
        }
        offset += line.len();
    }
    None
}
