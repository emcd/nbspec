# Nbspec Instructions

Nbspec is the workflow for changes that touch normative specifications
or introduce new ones. The notebook is the source of truth for
proposals; the repository receives only durable documents at merge
time (specifications, designs, decisions, archives). The upstream
`openspec` CLI appears only as an optional, version-pinned CI
conformance oracle scoped to grammar-level fixtures — it never holds
in-flight proposals.

## Applicability

| Change | Workflow |
|---|---|
| Correct README, AGENTS, procedures, or agent guidance | Direct edit |
| Document existing behavior outside normative specifications | Direct edit |
| Routine implementation, refactor, or bug fix that does not alter a specification | Direct edit |
| Modify an existing normative specification, including editorial changes | Nbspec |
| Add a specification for a substantial codebase change | Nbspec |
| Continue work already covered by an active proposal | Update that proposal; do not create another |
| Operator explicitly requests a proposal | Nbspec |

"Substantial codebase change" includes: introducing a new public
capability or contract (a new API, a new CLI verb, a new config
option); breaking a backward-compatible contract; changing the
architecture or migrating between architectures; security or
performance work that touches the implementation surface. Trivial
implementation, refactor, or bug-fix code changes that do not
touch a specification are not substantial; they belong to row 3
(direct edit). When in doubt, ask the operator before creating a
proposal.

Any content edit to a merged normative specification changes its hash
and affects provenance. Use Nbspec for both semantic and editorial
specification changes so merge ownership and provenance remain
coherent. Do not treat `nbspec merge --force` as the routine path for
specification maintenance.

## Lifecycle (brief)

A change proceeds: author in the notebook → validate → record a
proposal review checkpoint approving verdict → implement → record an
implementation review checkpoint approving verdict → merge. The
runtime exposes one tool-enforced gate: `nbspec merge` refuses
without a current approving verdict (no verdict, stale approval,
outstanding revise, or unparseable verdict note). Recording both
verdicts in the right order — proposal review checkpoint before
implementation, implementation review checkpoint after — is operator
discipline; the runtime cannot enforce the sequencing. The Nbspec
CLI implementation is the source of truth for runtime enforcement;
this file is the procedure reference, not the implementation.

## Process discipline

- **Implementation does not start until a proposal review
  checkpoint approving verdict is recorded.** The first
  `nbspec review --verdict approve` binds to the proposal-stage
  rendered content. Implementation before the proposal review
  checkpoint violates procedural ordering — only durable-document
  edits mechanically stale a recorded verdict. The runtime
  cannot distinguish procedural freshness from content
  freshness, so a stale proposal-checkpoint verdict is the
  agent's responsibility to detect and re-record.

- **`work` tasks are updated as implementation progresses.** The
  work note is the live execution record. Mark each task `[x]`
  as it completes, not all at once at the end. Reviewers and the
  operator use `nbspec display status <proposal-id>` to check progress
  during review; tasks not marked are tasks not done.

- **`nbspec merge` runs only after a fresh implementation review
  checkpoint approving verdict is recorded.** When implementation
  leaves durable docs unchanged, the aggregate is unchanged and
  `nbspec merge` would transfer identical content — the runtime
  gate does not catch the procedural-freshness gap. Recording a
  fresh implementation review checkpoint is operator discipline
  confirming the implementation still matches the approved
  durable docs.
- **Retire through `nbspec merge`, not around it.** Only the
  merge verb publishes the change archive and deletes the
  proposal namespace in one snapshot-bound transaction. Landing
  durable content by direct git merge bypasses retirement and
  strands the namespace; if a direct merge is ever required,
  deleting the merged proposal namespace is part of landing, not
  follow-up.

- **The `work` note does not include meta-tasks.** No "update the
  work todo", "archive the proposal after merge", or
  "nbspec merge the change" tasks. The work note tracks the change
  being made (what the implementation does), not the lifecycle of
  the proposal itself (the lifecycle is the Nbspec CLI's
  responsibility). Meta-tasks duplicate tooling mechanics and
  bloat the live tracker.

## CLI surface

- `nbspec create <proposal-id>` — scaffold a notebook change namespace.
- `nbspec add|modify|remove|rename|edit --document <tree-path>
  --unit <exact-name>` — block-addressed authoring verbs over
  differential documents: bodies are target-form, the verb
  encodes delta form and runs existence/coherence/exact-effect
  checks before writing through one transaction. See
  `documentation/usage/authoring-verbs.md`.
- `nbspec display status [--include-contents] <proposal-id>` — show
  change state and artifacts; `nbspec display instructions
  <proposal-id> <proposal-part-class-id>` — print the authoring
  instruction for one proposal part; `nbspec display differences
  [--document <tree-path>] [--unit <unit-name>] [--names-only]
  <proposal-id>` — report the proposal's differential unit
  breakdown through bound storage formats.
- `nbspec survey` — read-only whole-notebook overview:
  actionable-first proposal entries (gate, work, validation,
  age) and the artifacts inventory with primary-unit counts.
  `nbspec survey archives` lists completed proposals from the
  configured archive directory (repository-only; no notebook or
  structure reads).
- `nbspec merge <proposal-id>` — transfer durable documents with
  provenance and drift protection.
- `nbspec render <proposal-id>` — deterministic scratch-tree render.
- `nbspec review <proposal-id>` — record a verdict against a rendered set.
- `nbspec validate proposal <proposal-id>` — OpenSpec grammar
  validation for one change with note-level diagnostics;
  `validate proposals` sweeps every change, `validate artifacts`
  sweeps durable documents, bare `validate` sweeps both.
- `nbspec import <path>` (v0.3.0) — filesystem → notebook
  change interchange. Active change trees are detected and
  emitted as `ActiveWrite` entries with a `paused` status: the
  v0.3.0 execute arm is a no-op that leaves the source
  filesystem tree untouched, pending an NbApi 0.3 notebook
  transaction/checkpoint primitive. Legacy archive trees become
  deterministic `documentation/archives/<proposal-id>.tar.zst`
  archives (the v0.3.0 default write path).
- `nbspec export <proposal-id> <path>` (v0.3.0) — notebook →
  filesystem change interchange.
- `nbspec serve mcp` — start the MCP server (one tool per CLI verb).

## MCP surface

`nbspec serve mcp` exposes one MCP tool per CLI verb. Tool descriptions
in the server schema carry the same conventions as this file; parameters
mirror the CLI flags (with the leading `--` dropped). Notebook context
is resolved by the server from the agent's working directory plus an
optional `--notebook` parameter.

## Terminology (OpenSpec to nbspec)

Terms differ between OpenSpec and nbspec; map them deliberately:

| OpenSpec | Nbspec |
|---|---|
| change (whole proposal folder) | proposal — the collection under `proposals/<proposal-id>/` |
| proposal (the `proposal.md` document) | summary — the introduction part (class-id `summary` in the default structure, file `summary.md`) |
| artifact | proposal part when authoring (what you write in the notebook); artifact when durable (the repository document class it pairs with) |
| delta spec / delta | change entry — the differential specifications note applying operations to one durable document |
| schema | structure |
| tasks.md | tasks todo note (`tasks.todo.md`) |

Existing namespaces migrate mechanically: rename `meta.md`
to `RECORD.md` (JSON keys `proposal_id`, `record_version`,
`structure`), `proposal.md` to `summary.md`, and
`work.todo.md` to `tasks.todo.md` (title `tasks`), resolving
the prior effective checklist first; mixed layouts refuse
at load. Published archives keep their historical formats
for retired lookup.

Two kinds of template also differ: a **location template** is an
interpolant-bearing path pattern in a storage location
(`{proposal-id}`, `{artifact-id}` placeholders), while a **content
template** is a skeleton document an author starts from. Content
templates ship none today; location templates derive all layout.

## Conventions

- Change IDs are kebab-case, verb-led (`add-`, `update-`, `remove-`,
  `refactor-`).
- Every requirement uses SHALL/MUST and carries at least one
  `#### Scenario:` (exactly four hashtags).
- Specifications describe the world after the change; only narrative
  remembers the world before it. Never reference a superseded
  feature, mechanism, or name in a requirement or scenario: once
  the delta applies, the reference dangles for every future reader.
  Record supersession, rationale, and history in the proposal and
  design notes instead.
- The `openspec/` directory is a bootstrap-only artifact (managed by
  agentsmgr; slated for removal in section 6.2 of the foundation
  change). New proposals never land there; the `openspec` CLI runs
  only in scratch fixture trees for grammar-level conformance checks.
- For rough ideas and early-stage proposals, use the notebook
  `ideas/` folder with the `#task-proposal` tag; convert to a formal
  proposal via `nbspec create` when ready for review.

## Authoring workflow

Treat Nbspec proposals like code: `nbspec display status <proposal-id>`
is the review surface (notebook content with state, work progress, and
per-artifact readiness). For filesystem-tooling reviewers,
`nbspec render <proposal-id>` emits a deterministic scratch tree and
`nbspec render <proposal-id> --diff` emits a complete proposal diff
without writing a scratch tree — it includes proposal content and
synthesized work tasks when present, and differential parts
show the applied result through their bound storage formats
(operations applied in memory; external parsers launch only
under the trust grant after whole-operation preflight, and
unbound parts refuse the diff). Both are suitable
for tools like `difit` (the rendered
output lives in a scratch workspace and does not land in git
history, so `git show` does not apply). Authors amend the change via notebook edits; merge happens
via the project's documented workflow.
