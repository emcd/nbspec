# Survey

Bare `nbspec survey` (no target, no options) prints the
whole-notebook overview. It is read-only: it writes nothing and
creates no notebook.

The report opens with summary counts — active proposals,
completed changes, durable documents per artifact kind with
requirement totals, and overall task progress — then lists:

- **Active proposals**, actionable-first: load errors, then
  proposals with an outstanding revise verdict, stale approvals,
  ready-to-merge (current gate, valid, no unchecked work),
  awaiting review (no verdict, valid, no unchecked work), then
  remaining work in progress, and terminal-status proposals
  last. Each entry shows lifecycle status, a progress bar with
  task counts, validation state, gate status (`current`,
  `stale`, `revise-outstanding`, `absent`, or `unreadable`), and
  a humanized age. Work progress uses the same strict checklist
  capture as the merge gate: a missing tasks note, a malformed
  one, and a counted one are distinguished, never conflated.
- **Durable documents**: every document enumerated from the
  configured structure's storage locations, grouped by artifact
  kind. Requirement counts (delta-specification kinds only)
  come from the same target parser validation uses; other kinds
  carry no count. Unreadable or external-parser documents are
  error rows, excluded from counts.
- **Completed changes**: the stems of archives in the
  configured archive directory, sorted by proposal id.

A proposal that cannot be loaded is an error entry; the survey
continues and still exits successfully. Proposal reads are
confined without following links: a symlinked proposals
directory, proposal folder, RECORD note, or verdict path is
refused as an error or unreadable entry and contributes no
external content. An absent notebook reports zero proposals
(CLI and library operation; the MCP server still refuses a
missing notebook at startup, before any tool is callable).

```sh
nbspec survey
```

Text uses structural Unicode (rules, bullets, progress bars)
identically piped or on a terminal; there is no color styling.
The structured payload carries typed fields — counts,
per-proposal title/status/timestamps/work/valid/gates, per-kind
durable summaries, the inventory rows, and the completed list —
so MCP clients never parse the text.

MCP: the `survey` tool takes no arguments; unknown arguments
refuse.
