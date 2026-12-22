//! Survey: read-only across-notebook overview and archives views.
//! Composes validate listing/enumeration, confined verdict reads,
//! strict work capture, and validation checks. Writes nothing.

use std::collections::HashSet;
use std::path::Path;

use jiff::Timestamp;
use nb_api::NbClient;
use serde_json::{Value, json};

use crate::interpretations::{PrimaryUnitDescriptor, primary_unit_descriptor};
use crate::merge_targets::probe_confined_directory;
use crate::operations::helpers::{
    CapturedWork, KindBinding, capture_work_note, captured_work,
    count_kind_units, kind_bindings,
};
use crate::reviews::{
    GateEvaluation, KNOWN_GATES, MERGE_GATE, evaluate_gate,
    read_verdicts_confined, reviewer_positions,
};
use crate::structure_layout::contract_for;
use crate::validation::validate_change;

use super::context::{project_root, resolve_notebook_name};
use super::validate::{enumerate_durable_documents, list_proposal_candidates};
use super::{OperationError, OperationOutcome, OperationResult};

const BAR_WIDTH: usize = 20;

/// Terminal statuses (classified first, sorted last).
const TERMINAL_STATUSES: [&str; 3] = ["archived", "superseded", "abandoned"];

/// Which survey view to render.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SurveyView {
    #[default]
    Overview,
    Archives,
}

/// Dispatches one survey view (see [`survey_archives`]).
pub async fn survey(
    client: &NbClient,
    notebook: Option<&str>,
    view: SurveyView,
) -> OperationResult {
    match view {
        SurveyView::Overview => survey_overview(client, notebook).await,
        SurveyView::Archives => survey_archives(notebook),
    }
}

/// Renders the archives view (configuration load only: no
/// structure resolution, no notebook access; best-effort label).
fn survey_archives(notebook: Option<&str>) -> OperationResult {
    let root = project_root();
    let configuration = crate::configuration::load_configuration(&root)?;
    let label = notebook
        .map(str::to_string)
        .or_else(nb_api::derive_git_notebook_name);
    let (completed, completed_error) =
        completed_changes(&root, &configuration);
    let mut text = match &label {
        Some(name) => format!("Survey archives of notebook {name}\n"),
        None => "Survey archives\n".to_string(),
    };
    text.push_str(&"─".repeat(64));
    let noun = pluralize(completed.len(), "proposal");
    text.push_str(&format!("\n● {} completed {noun}\n", completed.len()));
    if let Some(error) = &completed_error {
        text.push_str(&format!("(unavailable: {})\n", first_line(error)));
    }
    if completed.is_empty() && completed_error.is_none() {
        text.push_str("(none)\n");
    }
    for id in &completed {
        text.push_str(&format!("● {id}\n"));
    }
    let structured = json!({
        "notebook": label,
        "completed": completed,
        "completed_error": completed_error,
    });
    Ok(OperationOutcome::new(text, structured))
}

/// Renders the overview; per-entry failures are rows, and only
/// bar failures (resolution/config/structure/root) pre-report.
async fn survey_overview(
    client: &NbClient,
    notebook: Option<&str>,
) -> OperationResult {
    let notebook_name = resolve_notebook_name(notebook)?;
    let root = project_root();
    let configuration = crate::configuration::load_configuration(&root)?;
    let structure =
        crate::structures::resolve_structure(None, &configuration)?;
    let now = Timestamp::now();
    // Proposal entries: confined candidate listing, then a
    // confined RECORD precheck before the shared context loader
    // reads anything (the loader's own rendering confinement
    // applies inside the namespace from there).
    let listing = list_proposal_candidates(client, notebook, true).await?;
    // One resolved namespace for enumeration and every entry
    // load below: canonicalize the listing's notebook root once
    // and derive each candidate path from it, so checks and reads
    // cannot observe different roots.
    let notebook_root = match &listing.notebook_root {
        Some(root) => Some(root.canonicalize().map_err(|error| {
            OperationError::InvalidArgument(format!(
                "cannot resolve notebook root {}: {error}",
                root.display()
            ))
        })?),
        None => None,
    };
    let mut entries: Vec<ProposalEntry> = listing
        .errors
        .into_iter()
        .map(|error| ProposalEntry::error(error.id, error.message))
        .collect();
    for name in &listing.names {
        entries.push(proposal_entry(
            notebook_root.as_ref(),
            &configuration,
            &notebook_name,
            name,
        ));
    }
    sort_proposals(&mut entries);
    let bindings = kind_bindings(&configuration, &root, &structure);
    let inventory = inventory(&root, &structure, &bindings);
    let counts =
        SurveyCounts::summarize(&entries, &inventory, &structure, &bindings);
    let text = render_text(
        &notebook_name,
        &counts,
        &entries,
        &inventory,
        &structure,
        now,
    );
    let structured =
        structured_payload(&notebook_name, &counts, &entries, &inventory);
    Ok(OperationOutcome::new(text, structured))
}

/// One proposal row of the survey: either a load failure carrying
/// only its id and error text, or a fully derived entry.
#[derive(Default)]
struct ProposalEntry {
    proposal_id: String,
    error: Option<String>,
    title: Option<String>,
    status: Option<String>,
    structure: Option<String>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
    work: Option<WorkData>,
    work_error: Option<String>,
    valid: Option<bool>,
    diagnostic_count: Option<usize>,
    gates: Vec<GateEntry>,
}

impl ProposalEntry {
    fn error(proposal_id: String, message: String) -> Self {
        Self {
            proposal_id,
            error: Some(message),
            ..Self::default()
        }
    }

    /// Task percent (counted checklists only; others count 0).
    fn percent(&self) -> usize {
        match &self.work {
            Some(WorkData::Counted { complete, total }) => {
                task_percent(*complete, *total)
            },
            _ => 0,
        }
    }

    /// Merge-gate work eligibility: no work error, and verified
    /// absence or zero unchecked counted items.
    fn work_clear(&self) -> bool {
        if self.work_error.is_some() {
            return false;
        }
        match &self.work {
            Some(WorkData::Missing) => true,
            Some(WorkData::Counted { complete, total }) => complete >= total,
            None => false,
        }
    }

    fn gate_status(&self, gate: &str) -> Option<&str> {
        self.gates
            .iter()
            .find(|entry| entry.gate == gate)
            .map(|entry| entry.status.as_str())
    }

    /// Actionable tier 0-6 (errors, revise, stale, ready,
    /// awaiting, remaining, terminal-last). Terminal status is
    /// classified first but sorts last.
    fn tier(&self) -> u8 {
        if self.error.is_some() {
            return 0;
        }
        if self
            .status
            .as_deref()
            .is_some_and(|status| TERMINAL_STATUSES.contains(&status))
        {
            return 6;
        }
        let ready = self.valid == Some(true) && self.work_clear();
        match self.gate_status(MERGE_GATE) {
            Some("revise-outstanding") => 1,
            Some("stale") => 2,
            Some("current") if ready => 3,
            Some("absent") if ready => 4,
            _ => 5,
        }
    }
}

enum WorkData {
    Missing,
    Counted { complete: usize, total: usize },
}

struct GateEntry {
    gate: String,
    status: String,
    reviewer: Option<String>,
    error: Option<String>,
}

/// Builds one proposal entry, or an error entry when the proposal
/// cannot be loaded under confinement.
fn proposal_entry(
    notebook_root: Option<&std::path::PathBuf>,
    configuration: &crate::configuration::Configuration,
    notebook_name: &str,
    name: &str,
) -> ProposalEntry {
    let Some(notebook_root) = notebook_root else {
        return ProposalEntry::error(
            name.to_string(),
            format!("notebook is absent; proposal {name} cannot be loaded"),
        );
    };
    // One resolved namespace (stable-tree contract): the
    // canonical listing root, the confined loader's canonical
    // checks, rendering's namespace gate, strict work capture,
    // and confined verdict reads all derive from paths under
    // that root as inspected.
    let context = match crate::operations::context::load_change_context_at(
        notebook_root,
        configuration,
        notebook_name,
        name,
        true,
    ) {
        Ok(context) => context,
        Err(source) => {
            return ProposalEntry::error(name.to_string(), source.to_string());
        },
    };
    let metadata = &context.metadata;
    let diagnostics = validate_change(
        &context.documents,
        &context.structure,
        &context.folder,
    );
    let diagnostic_count = diagnostics.len();
    let (work, work_error) =
        match capture_work_note(&context.change_directory, None) {
            Ok(capture) => match captured_work(&capture) {
                CapturedWork::Absent => (Some(WorkData::Missing), None),
                CapturedWork::Ready(checklist) => {
                    let (complete, total) = checklist.progress();
                    (Some(WorkData::Counted { complete, total }), None)
                },
                CapturedWork::Problem(cause) => (None, Some(cause)),
            },
            Err(source) => (None, Some(source.to_string())),
        };
    let gates = gate_entries(&context.change_directory, &context.documents);
    ProposalEntry {
        proposal_id: name.to_string(),
        error: None,
        title: metadata.title.clone(),
        status: Some(metadata.status.to_string()),
        structure: Some(metadata.structure.clone()),
        created_at: Some(metadata.created_at),
        updated_at: Some(metadata.updated_at),
        work,
        work_error,
        valid: Some(diagnostic_count == 0),
        diagnostic_count: Some(diagnostic_count),
        gates,
    }
}

/// Derives per-gate status over the confined verdict read. An
/// unreadable verdict namespace makes every gate unreadable with
/// the error text and no reviewer data.
fn gate_entries(
    change_directory: &Path,
    documents: &[crate::rendering::RenderedDocument],
) -> Vec<GateEntry> {
    let verdicts = match read_verdicts_confined(change_directory) {
        Ok(verdicts) => verdicts,
        Err(error) => {
            let message = error.to_string();
            return KNOWN_GATES
                .iter()
                .map(|gate| GateEntry {
                    gate: (*gate).to_string(),
                    status: "unreadable".to_string(),
                    reviewer: None,
                    error: Some(message.clone()),
                })
                .collect();
        },
    };
    let current_hash = crate::rendering::aggregate_content_hash(documents);
    KNOWN_GATES
        .iter()
        .map(|gate| {
            let positions = reviewer_positions(&verdicts, gate, &current_hash);
            let (status, reviewer) =
                gate_status_of(&evaluate_gate(&positions));
            GateEntry {
                gate: (*gate).to_string(),
                status: status.to_string(),
                reviewer,
                error: None,
            }
        })
        .collect()
}

/// Maps a gate evaluation to its survey status token and the
/// evaluated reviewer (none for an absent gate).
pub fn gate_status_of(
    evaluation: &GateEvaluation<'_>,
) -> (&'static str, Option<String>) {
    fn name(verdict: &crate::reviews::Verdict) -> String {
        verdict.record.reviewer.clone()
    }
    match evaluation {
        GateEvaluation::Satisfied(verdict) => ("current", Some(name(verdict))),
        GateEvaluation::StaleApproval(verdict) => {
            ("stale", Some(name(verdict)))
        },
        GateEvaluation::ReviseOutstanding(verdict) => {
            ("revise-outstanding", Some(name(verdict)))
        },
        GateEvaluation::NoVerdict => ("absent", None),
    }
}

/// Orders entries actionable-first (tier, percent, updated_at, id).
fn sort_proposals(entries: &mut [ProposalEntry]) {
    entries.sort_by(|left, right| {
        let tier = left.tier().cmp(&right.tier());
        if tier != std::cmp::Ordering::Equal {
            return tier;
        }
        if left.tier() == 0 || left.tier() == 6 {
            return left.proposal_id.cmp(&right.proposal_id);
        }
        left.percent()
            .cmp(&right.percent())
            .then_with(|| left.updated_at.cmp(&right.updated_at))
            .then_with(|| left.proposal_id.cmp(&right.proposal_id))
    });
}

/// One inventory row: counted, presence, or error entry.
struct InventoryEntry {
    artifact_index: usize,
    class_id: Option<String>,
    artifact_id: Option<String>,
    path: String,
    units: Option<usize>,
    unit_name: Option<String>,
    error: Option<String>,
    /// Indices this error incompletes (ambiguous matches).
    affected: Vec<usize>,
}

/// Per-kind artifact counts over error-free entries.
struct KindSummary {
    class_id: String,
    documents: usize,
    units: Option<usize>,
    unit_name: Option<String>,
}

/// Summary counts; active/progress exclude error and terminal
/// entries, kind counts exclude inventory error entries.
struct SurveyCounts {
    active_proposals: usize,
    tasks_complete: usize,
    tasks_total: usize,
    kinds: Vec<KindSummary>,
}

impl SurveyCounts {
    fn summarize(
        entries: &[ProposalEntry],
        inventory: &[InventoryEntry],
        structure: &crate::structures::Structure,
        bindings: &[KindBinding],
    ) -> Self {
        let mut active = 0;
        let mut tasks_complete = 0;
        let mut tasks_total = 0;
        for entry in entries {
            if entry.error.is_some() {
                continue;
            }
            if entry
                .status
                .as_deref()
                .is_some_and(|status| TERMINAL_STATUSES.contains(&status))
            {
                continue;
            }
            active += 1;
            if let Some(WorkData::Counted { complete, total }) = entry.work {
                tasks_complete += complete;
                tasks_total += total;
            }
        }
        let kinds = kind_summaries(inventory, structure, bindings);
        Self {
            active_proposals: active,
            tasks_complete,
            tasks_total,
            kinds,
        }
    }

    fn tasks_percent(&self) -> usize {
        task_percent(self.tasks_complete, self.tasks_total)
    }
}

fn unit_descriptor(
    structure: &crate::structures::Structure,
    artifact: &crate::structures::ArtifactDecl,
) -> Option<PrimaryUnitDescriptor> {
    contract_for(structure, &artifact.contract)
        .and_then(|contract| primary_unit_descriptor(&contract.interpretation))
}

fn kind_summaries(
    inventory: &[InventoryEntry],
    structure: &crate::structures::Structure,
    bindings: &[crate::operations::helpers::KindBinding],
) -> Vec<KindSummary> {
    structure
        .artifacts
        .iter()
        .enumerate()
        .filter(|(_, artifact)| artifact.storage.location.is_some())
        .map(|(index, artifact)| {
            let mut documents = 0;
            let mut units = 0usize;
            for entry in inventory {
                if entry.artifact_index == index && entry.error.is_none() {
                    documents += 1;
                    units += entry.units.unwrap_or(0);
                }
            }
            // Totals claim only complete censuses; successful
            // rows keep their counts under a null total.
            let (units, unit_name) = match &bindings[index] {
                KindBinding::Presence => (None, None),
                KindBinding::Failed { descriptor, .. } => {
                    (None, Some(descriptor.unit_name.to_string()))
                },
                KindBinding::Countable { descriptor, .. } => {
                    let incomplete = inventory.iter().any(|entry| {
                        entry.error.is_some()
                            && (entry.artifact_index == index
                                || entry.affected.contains(&index))
                    });
                    let total = if incomplete { None } else { Some(units) };
                    (total, Some(descriptor.unit_name.to_string()))
                },
            };
            KindSummary {
                class_id: artifact.class_id.clone(),
                documents,
                units,
                unit_name,
            }
        })
        .collect()
}

/// Builds the inventory from shared confined enumeration (a census,
/// not validation): counted through bound formats, per-document errors.
fn inventory(
    root: &Path,
    structure: &crate::structures::Structure,
    bindings: &[crate::operations::helpers::KindBinding],
) -> Vec<InventoryEntry> {
    let (documents, errors) = enumerate_durable_documents(root, structure);
    let mut entries: Vec<InventoryEntry> = errors
        .into_iter()
        .map(|error| InventoryEntry {
            artifact_index: error.artifact_index,
            class_id: error.class_id,
            artifact_id: None,
            path: error.id,
            units: None,
            unit_name: None,
            error: Some(error.message),
            affected: error.affected_indices.clone(),
        })
        .collect();
    for document in &documents {
        let artifact = &structure.artifacts[document.artifact_index];
        let error_entry = |message: String| InventoryEntry {
            artifact_index: document.artifact_index,
            class_id: Some(document.class_id.clone()),
            artifact_id: Some(document.artifact_id.clone()),
            path: document.path.clone(),
            units: None,
            unit_name: None,
            error: Some(message),
            affected: Vec::new(),
        };
        if contract_for(structure, &artifact.contract).is_none() {
            entries.push(error_entry(format!(
                "artifact {} references unknown contract {}",
                artifact.class_id, artifact.contract
            )));
            continue;
        };
        let binding = &bindings[document.artifact_index];
        if let Some(message) = binding.failure_message() {
            entries.push(error_entry(message.to_string()));
            continue;
        }
        match std::fs::read_to_string(&document.absolute) {
            Ok(content) => match count_kind_units(binding, &content) {
                Ok(units) => entries.push(InventoryEntry {
                    artifact_index: document.artifact_index,
                    class_id: Some(document.class_id.clone()),
                    artifact_id: Some(document.artifact_id.clone()),
                    path: document.path.clone(),
                    units,
                    unit_name: binding
                        .descriptor()
                        .filter(|_| units.is_some())
                        .map(|descriptor| descriptor.unit_name.to_string()),
                    error: None,
                    affected: Vec::new(),
                }),
                Err(message) => entries.push(error_entry(message)),
            },
            Err(error) => {
                entries.push(error_entry(format!(
                    "cannot read artifact document: {error}"
                )));
            },
        }
    }
    sort_inventory(&mut entries, structure);
    entries
}
fn sort_inventory(
    entries: &mut [InventoryEntry],
    structure: &crate::structures::Structure,
) {
    let unit_kinds: HashSet<usize> = structure
        .artifacts
        .iter()
        .enumerate()
        .filter(|(_, artifact)| unit_descriptor(structure, artifact).is_some())
        .map(|(index, _)| index)
        .collect();
    entries.sort_by(|left, right| {
        left.artifact_index
            .cmp(&right.artifact_index)
            .then_with(|| match (&left.error, &right.error) {
                (None, Some(_)) => std::cmp::Ordering::Less,
                (Some(_), None) => std::cmp::Ordering::Greater,
                (Some(_), Some(_)) => left.path.cmp(&right.path),
                (None, None) => {
                    if unit_kinds.contains(&left.artifact_index) {
                        right
                            .units
                            .unwrap_or(0)
                            .cmp(&left.units.unwrap_or(0))
                            .then_with(|| left.path.cmp(&right.path))
                    } else {
                        left.path.cmp(&right.path)
                    }
                },
            })
    });
}

/// Enumerates completed proposals under confinement. Lexically
/// escaping configured directories are refused by configuration
/// loading before this runs; runtime failures and symlinked
/// occupants are `completed_error` outcomes.
fn completed_changes(
    root: &Path,
    configuration: &crate::configuration::Configuration,
) -> (Vec<String>, Option<String>) {
    let dir_rel = configuration
        .archive_directory
        .to_string_lossy()
        .into_owned();
    let absolute = match probe_confined_directory(root, &dir_rel) {
        Ok(Some(absolute)) => absolute,
        Ok(None) => return (Vec::new(), None),
        Err(error) => {
            return (
                Vec::new(),
                Some(format!("cannot list archive directory: {error}")),
            );
        },
    };
    let read = match std::fs::read_dir(&absolute) {
        Ok(read) => read,
        Err(error) => {
            return (
                Vec::new(),
                Some(format!("cannot list archive directory: {error}")),
            );
        },
    };
    let mut stems: Vec<String> = Vec::new();
    let mut symlinked: Vec<String> = Vec::new();
    for entry in read {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                return (
                    Vec::new(),
                    Some(format!("cannot list archive directory: {error}")),
                );
            },
        };
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = file_name
            .strip_suffix(".tar.zst")
            .filter(|stem| !stem.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        match std::fs::symlink_metadata(entry.path()) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                symlinked.push(file_name);
            },
            Ok(metadata) if metadata.is_file() => stems.push(stem),
            Ok(_) => {},
            Err(error) => {
                return (
                    Vec::new(),
                    Some(format!(
                        "cannot inspect archive entry {file_name}: {error}"
                    )),
                );
            },
        }
    }
    stems.sort();
    symlinked.sort();
    let error = (!symlinked.is_empty()).then(|| {
        format!("symlinked archive entries: {}", symlinked.join(", "))
    });
    (stems, error)
}

/// Integer floor percent of complete over total; 0 when total
/// is 0.
pub fn task_percent(complete: usize, total: usize) -> usize {
    (complete * 100).checked_div(total).unwrap_or(0)
}

/// Renders a `BAR_WIDTH`-character progress bar from block
/// characters (filled `█`, empty `░`); the fill is the integer
/// proportion of complete over total.
pub fn progress_bar(complete: usize, total: usize) -> String {
    let filled = (complete * BAR_WIDTH)
        .checked_div(total)
        .unwrap_or(0)
        .min(BAR_WIDTH);
    "█".repeat(filled) + &"░".repeat(BAR_WIDTH - filled)
}

/// Humanizes an age in seconds with its largest whole unit:
/// `just now`, minutes, hours, or days. Negative ages (clock
/// skew) read as `just now`.
pub fn humanize_age(seconds: i64) -> String {
    if seconds < 60 {
        "just now".to_string()
    } else if seconds < 3_600 {
        format!("{}m", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h", seconds / 3_600)
    } else {
        format!("{}d", seconds / 86_400)
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

fn pluralize(count: usize, singular: &str) -> String {
    if count == 1 {
        singular.to_string()
    } else {
        format!("{singular}s")
    }
}

fn render_text(
    notebook_name: &str,
    counts: &SurveyCounts,
    entries: &[ProposalEntry],
    inventory: &[InventoryEntry],
    structure: &crate::structures::Structure,
    now: Timestamp,
) -> String {
    let mut text = format!("Survey of notebook {notebook_name}\n");
    text.push_str(&"─".repeat(64));
    let proposal_noun = if counts.active_proposals == 1 {
        "proposal"
    } else {
        "proposals"
    };
    text.push_str(&format!(
        "\n● {} active {proposal_noun}\n",
        counts.active_proposals
    ));
    let kind_parts: Vec<String> = counts
        .kinds
        .iter()
        .map(|kind| match kind.units {
            Some(units) => {
                let noun = pluralize(
                    units,
                    kind.unit_name.as_deref().unwrap_or("unit"),
                );
                format!(
                    "{} {} ({units} {noun})",
                    kind.documents, kind.class_id
                )
            },
            None => format!("{} {}", kind.documents, kind.class_id),
        })
        .collect();
    text.push_str(&format!("● artifacts: {}\n", kind_parts.join(", ")));
    text.push_str(&format!(
        "● tasks {} of {} ({}%)\n",
        counts.tasks_complete,
        counts.tasks_total,
        counts.tasks_percent()
    ));
    text.push_str("\n## proposals\n");
    if entries.is_empty() {
        text.push_str("(none)\n");
    }
    for entry in entries {
        text.push_str(&render_proposal(entry, now));
    }

    text.push_str("\n## artifacts\n");
    render_inventory(&mut text, inventory, structure);
    text
}

fn render_proposal(entry: &ProposalEntry, now: Timestamp) -> String {
    if let Some(error) = &entry.error {
        return format!(
            "◉ {} — error: {}\n",
            entry.proposal_id,
            first_line(error)
        );
    }
    let title = entry.title.as_deref().unwrap_or("(untitled)");
    let status = entry.status.as_deref().unwrap_or("(unknown)");
    let work_text = match (&entry.work, &entry.work_error) {
        (Some(WorkData::Counted { complete, total }), _) => format!(
            "{} {} of {} tasks ({}%)",
            progress_bar(*complete, *total),
            complete,
            total,
            task_percent(*complete, *total)
        ),
        (Some(WorkData::Missing), _) => {
            format!("{} no tasks note", progress_bar(0, 0))
        },
        (None, Some(cause)) => {
            format!("tasks unreadable: {}", first_line(cause))
        },
        (None, None) => "tasks unknown".to_string(),
    };
    let valid_text = match entry.valid {
        Some(true) => "valid".to_string(),
        Some(false) => {
            let count = entry.diagnostic_count.unwrap_or(0);
            let noun = if count == 1 {
                "diagnostic"
            } else {
                "diagnostics"
            };
            format!("invalid ({count} {noun})")
        },
        None => "validation unknown".to_string(),
    };
    let gate_text = entry
        .gates
        .iter()
        .map(|gate| {
            let mut part = format!("{} {}", gate.gate, gate.status);
            if let Some(reviewer) = &gate.reviewer {
                part.push_str(&format!(" by {reviewer}"));
            }
            if let Some(error) = &gate.error {
                part.push_str(&format!(": {}", first_line(error)));
            }
            part
        })
        .collect::<Vec<_>>()
        .join("; ");
    let age = entry
        .updated_at
        .map(|updated| {
            humanize_age(now.as_second().saturating_sub(updated.as_second()))
        })
        .unwrap_or_else(|| "just now".to_string());
    format!(
        "◉ {} — {title} ({status}) · {work_text} · {valid_text} · \
         gate {gate_text} · age {age}\n",
        entry.proposal_id
    )
}

fn render_inventory(
    text: &mut String,
    inventory: &[InventoryEntry],
    structure: &crate::structures::Structure,
) {
    let mut printed_any = false;
    for (index, artifact) in structure.artifacts.iter().enumerate() {
        if artifact.storage.location.is_none() {
            continue;
        }
        let group: Vec<&InventoryEntry> = inventory
            .iter()
            .filter(|entry| entry.artifact_index == index)
            .collect();
        if group.is_empty() {
            continue;
        }
        printed_any = true;
        text.push_str(&format!("\n### {}\n", artifact.class_id));
        for entry in group {
            if let Some(error) = &entry.error {
                text.push_str(&format!(
                    "▪ {} — error: {}\n",
                    entry.path,
                    first_line(error)
                ));
            } else if let Some(units) = entry.units {
                let noun = pluralize(
                    units,
                    entry.unit_name.as_deref().unwrap_or("unit"),
                );
                text.push_str(&format!(
                    "▪ {} — {} {noun} — {}\n",
                    entry.artifact_id.as_deref().unwrap_or_default(),
                    units,
                    entry.path
                ));
            } else {
                text.push_str(&format!(
                    "▪ {} — {}\n",
                    entry.artifact_id.as_deref().unwrap_or_default(),
                    entry.path
                ));
            }
        }
    }
    if !printed_any {
        text.push_str("(none)\n");
    }
}

fn structured_payload(
    notebook_name: &str,
    counts: &SurveyCounts,
    entries: &[ProposalEntry],
    inventory: &[InventoryEntry],
) -> Value {
    let proposals: Vec<Value> = entries.iter().map(proposal_json).collect();
    let artifact_kinds: Vec<Value> = counts
        .kinds
        .iter()
        .map(|kind| {
            json!({
                "class_id": kind.class_id,
                "documents": kind.documents,
                "units": kind.units,
                "unit_name": kind.unit_name,
            })
        })
        .collect();
    let inventory_json: Vec<Value> = inventory
        .iter()
        .map(|entry| {
            json!({
                "class_id": entry.class_id,
                "artifact_id": entry.artifact_id,
                "path": entry.path,
                "units": entry.units,
                "unit_name": entry.unit_name,
                "error": entry.error,
            })
        })
        .collect();
    json!({
        "notebook": notebook_name,
        "counts": {
            "active_proposals": counts.active_proposals,
            "tasks": {
                "complete": counts.tasks_complete,
                "total": counts.tasks_total,
                "percent": counts.tasks_percent(),
            },
        },
        "proposals": proposals,
        "artifact_kinds": artifact_kinds,
        "inventory": inventory_json,
    })
}

fn proposal_json(entry: &ProposalEntry) -> Value {
    let work = match &entry.work {
        Some(WorkData::Counted { complete, total }) => json!({
            "complete": complete,
            "total": total,
            "percent": task_percent(*complete, *total),
        }),
        Some(WorkData::Missing) => json!({
            "complete": 0,
            "total": 0,
            "percent": 0,
            "missing": true,
        }),
        None => Value::Null,
    };
    let gates: Vec<Value> = entry
        .gates
        .iter()
        .map(|gate| {
            json!({
                "gate": gate.gate,
                "status": gate.status,
                "reviewer": gate.reviewer,
                "error": gate.error,
            })
        })
        .collect();
    json!({
        "proposal_id": entry.proposal_id,
        "title": entry.title,
        "status": entry.status,
        "structure": entry.structure,
        "created_at": entry.created_at.map(|time| time.to_string()),
        "updated_at": entry.updated_at.map(|time| time.to_string()),
        "work": work,
        "work_error": entry.work_error,
        "valid": entry.valid,
        "diagnostic_count": entry.diagnostic_count,
        "gates": gates,
        "error": entry.error,
    })
}
