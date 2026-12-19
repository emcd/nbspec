# Survey

`nbspec survey` comes in two views. Both are read-only: they
write nothing and create no notebook.

**Overview** (bare `survey`, or explicit `survey overview`):
the whole-notebook dashboard. Summary counts (active
proposals, per-kind artifact counts with primary-unit totals,
overall task progress), then:

- **Active proposals**, actionable-first: load errors, then
  proposals with an outstanding revise verdict, stale approvals,
  ready-to-merge (current gate, valid, no unchecked work),
  awaiting review (no verdict, valid, no unchecked work), then
  remaining work in progress, and terminal-status proposals
  last. Error and terminal rows stay listed but are excluded
  from the active count and overall progress. Each entry shows
  lifecycle status, a progress bar with task counts, validation
  state, gate status (`current`, `stale`, `revise-outstanding`,
  `absent`, or `unreadable`), and a humanized age. Work progress
  uses the same strict checklist capture as the merge gate: a
  missing tasks note, a malformed one, and a counted one are
  distinguished, never conflated.
- **Artifacts**: every document enumerated from the configured
  structure's storage locations, grouped by artifact kind.
  Kinds whose content interpretation declares primary units
  (today only specifications, counting requirements) show unit
  counts from the native storage format; other kinds carry no
  count. Unreadable or external-parser documents are error
  rows, excluded from counts.

The overview reports no completed proposals in any form. A
proposal that cannot be loaded is an error entry; the survey
continues and still exits successfully. Proposal reads are
confined without following links against the tree as inspected:
a symlinked proposals directory, proposal folder, RECORD note,
or verdict path is refused as an error or unreadable entry and
contributes no external content (concurrent namespace mutation
during the read is outside the contract). An absent notebook
reports zero proposals (CLI and library operation; the MCP
server still refuses a missing notebook at startup, before any
tool is callable).

**Archives** (`survey archives`): completed proposals from the
configured archive directory, sorted by proposal id. This view
is repository-only: it loads configuration (a lexically
escaping `archive_directory` still fails pre-report) but
resolves no structure and accesses no notebook, so a broken
configured structure cannot block it and an unavailable
notebook name never fails it (the structured `notebook` label
is then null). Runtime archive failures — escaping or
unlistable directories, symlinked occupants — surface as an
unavailable line (`completed_error` in structured data) while
valid stems still list.

```sh
nbspec survey
nbspec survey overview
nbspec survey archives
```

Text uses structural Unicode (rules, bullets, progress bars)
identically piped or on a terminal; there is no color styling.
The overview structured payload carries typed fields — counts,
per-proposal title/status/timestamps/work/valid/gates,
per-kind artifact summaries with unit counts and unit names,
and the inventory rows. The archives payload carries exactly
`notebook`, `completed`, and `completed_error`.

MCP: the `survey` tool takes `view` (`overview` default —
omitted or explicit — or `archives`); unknown values, explicit
nulls, and unknown fields refuse.
