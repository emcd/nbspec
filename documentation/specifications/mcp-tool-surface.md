<!-- nbspec: change=refine-survey-output notebook=nbspec note=proposals/refine-survey-output/specifications/mcp_tool_surface.md hash=sha256:f829155e48e5daf04fbb74106d33f9eeb2efe54944e357e03c1a985ef3bfb586 -->
# mcp-tool-surface

## Requirements

### Requirement: Tool surface parity with the CLI
The system SHALL expose one MCP tool per CLI verb: `create`, `display`, `validate`, `render`, `merge`, `review`, `import`, `export`, and `survey`.

#### Scenario: Every CLI verb has a corresponding tool
- **WHEN** a client lists the server tools
- **THEN** it sees exactly the nine tools above, named identically to the CLI verbs (for example `create` or `survey`)
- **AND** the tool descriptions reference the corresponding CLI verb by name so a human reading tool metadata can map to the CLI

### Requirement: Entry point is `nbspec serve mcp`
The system SHALL be launched as a subcommand on the existing `nbspec` binary — `nbspec serve mcp` — rather than a separate `nbspec-mcp` binary. The subcommand SHALL inherit the global `--notebook` flag from the parent `nbspec` CLI.

#### Scenario: Operator starts the server from a project checkout
- **WHEN** an operator runs `nbspec serve mcp` inside a git repository
- **THEN** the server listens on stdio and serves the nine tools over the MCP protocol
- **AND** the inherited `--notebook` flag, when provided, takes precedence over the git-derived notebook name

#### Scenario: Single binary ships the MCP surface
- **WHEN** a release is published (for example `cargo install nbspec`)
- **THEN** the resulting binary exposes BOTH the existing CLI verbs (create, display, validate, render, merge, review, import, export, survey) AND the `serve mcp` subcommand on the same on-disk artifact
- **AND** there is no separately-installed `nbspec-mcp` binary to coordinate

### Requirement: Parameter parity with the CLI
The system SHALL accept the same parameter names and semantics
as the corresponding CLI verbs, except where the MCP transport
mandates a different shape (e.g., flags become boolean or string
parameters per MCP convention).

#### Scenario: `render` accepts a `diff` boolean parameter
- **WHEN** a client calls `render` with `diff: true`
- **THEN** the server returns git-format unified diff output
  rather than the rendered file tree, matching
  `nbspec render --diff`
- **AND** the parameter defaults to `false` when omitted

#### Scenario: `merge` accepts a `force` boolean parameter
- **WHEN** a client calls `merge` with `force: true`
- **THEN** the server overwrites drifted, unmanaged, or
  foreign-ownership targets, matching `nbspec merge --force`
- **AND** the parameter defaults to `false` when omitted
- **AND** `force` SHALL NOT override unsupported-delta refusals
  (MODIFIED / REMOVED / RENAMED) or non-file occupants; those
  remain hard refusals as in the CLI

#### Scenario: `display` accepts `view`, `include_contents`, and `part_id` parameters
- **WHEN** a client calls `display` with `view: "instructions"` and
  `part_id: "specifications"`
- **THEN** the server returns the instructions text and structured
  payload matching ``nbspec display instructions <proposal-id> specifications``
- **AND** the server SHALL NOT expose a `full` parameter
- **AND** when `view` is omitted it defaults to `"status"`, and
  `include_contents` defaults to `false` matching
  ``nbspec display status <proposal-id>``

#### Scenario: Instructions view without `part_id` refuses
- **WHEN** a client calls `display` with `view: "instructions"` and no
  `part_id`
- **THEN** the call refuses, naming the missing `part_id`, and no
  instructions output is produced

#### Scenario: `part_id` on the status view refuses
- **WHEN** a client calls `display` with a `part_id` and `view: "status"`
  or with `view` omitted
- **THEN** the call refuses as an incompatible argument rather
  than ignoring `part_id`

#### Scenario: `include_contents` on the instructions view refuses
- **WHEN** a client calls `display` with `view: "instructions"` and an
  explicitly supplied `include_contents`, `true` or `false`
- **THEN** the call refuses as an incompatible argument rather
  than ignoring `include_contents`

#### Scenario: Legacy `full` parameter is refused
- **WHEN** a client calls `display` with a `full` parameter
- **THEN** the call refuses; `full` is neither exposed in discovery
  nor silently ignored, so the removal is observable

#### Scenario: `validate` accepts `target` and `proposal_id` parameters
- **WHEN** a client calls `validate` with `target: "proposals"`
- **THEN** the server sweeps every proposal namespace and returns
  the sweep report matching ``validate proposals``
- **AND** when `target` is "proposal" it requires `proposal_id`
- **AND** supplying `proposal_id` with `target` "proposals",
  "artifacts", or omitted refuses as an incompatible argument
- **AND** explicit nulls for `target` or `proposal_id` refuse as
  untyped rather than reading as omission
- **AND** with `target` and `proposal_id` both omitted the call
  sweeps both collections (scope `all`)
- **AND** `{"change_id": "add-foo"}` alone refuses; the migration
  is `{"target": "proposal", "proposal_id": "add-foo"}`

### Requirement: Notebook resolution held per server lifetime
The system SHALL resolve the project notebook once at server
startup and hold that notebook name for the lifetime of the
process. There SHALL be no per-tool notebook override.

#### Scenario: Server starts in a project checkout
- **WHEN** the server is launched inside a git repository
- **THEN** the resolved notebook name is derived from the
  primary worktree's directory name (the same derivation the
  CLI uses via `nb_api::derive_git_notebook_name`)
- **AND** the resolved notebook name is logged once at startup
- **AND** every tool call uses the resolved name without
  re-deriving it
- **AND** the resolved notebook is the ONLY notebook the server
  uses for every tool call. Multi-notebook workflows require
  running multiple server instances with different startup
  configurations.

#### Scenario: Notebook resolution is not retried on failure
- **WHEN** the resolved notebook does not exist in `nb`
- **THEN** the server SHALL fail at startup with a clear error
  message naming the missing notebook, rather than repeatedly
  attempting resolution on each tool call

#### Scenario: Explicit startup configuration wins over derivation
- **WHEN** the server is launched with `notebook` configured
  via the server's startup arguments or configuration file
- **THEN** the explicit name is used regardless of the
  git-derived default
- **AND** the resolved name is logged so the operator can verify
  what the server is using

### Requirement: Tool return type is text plus structured data

The system SHALL return both a human-readable text block and a
machine-parseable structured payload for every tool call.

#### Scenario: Validate returns diagnostics as structured data

- **WHEN** a client calls `validate` and the proposal has
  violations
- **THEN** the response includes a `diagnostics` array where
  each entry is a serialized `nbspec::validation::Diagnostic`
  with fields `note` (notebook note path), `artifact_id`
  (schema artifact), `line` (one-indexed within the note,
  `null` for required-artifact and document-level failures),
  `message` (the violated rule, stated for humans and
  agents alike), and `code` (exactly one of two umbrella values:
  `invalid-storage-format` for storage-format failures or
  `invalid-content-interpretation` for content-interpretation
  failures), and `detail` (the specific machine-readable code
  from the producing layer's registry — format-owned codes under
  the storage umbrella, interpretation-owned codes under the
  interpretation umbrella), so clients can branch on `code` and
  refine on `detail` without parsing `message`
- **AND** the same human-readable data (`note`, `artifact_id`, `line`, `message`) appears in the text block, formatted
  exactly as `failure_report` produces it today, so existing
  log scrapers keep working
- **AND** the line field, when present, is one-indexed against
  the source note
- **AND** the code registries are federated: this surface owns only the two umbrella values, detail codes are owned by the producing format/interpretation registries, and extension parser/validator findings carry their own codes outside both umbrellas
- **AND** `code` and `detail` appear only in structured data: the
  text block carries neither interpolation and is byte-identical
  to the pre-code rendering

### Requirement: Complete-change diff from `render`

For `nbspec render --diff` and the MCP `render` tool with `diff: true`, the system SHALL emit a single git-format unified diff covering every document of the proposal. A document with a merge target SHALL diff against the current target body with provenance headers stripped, and SHALL be omitted when unchanged. A document without a merge target SHALL appear as a new file at `proposals/<proposal-id>/<tree path>`. When the proposal has a tasks note, a tasks document reconstructed from it exactly as `export` reconstructs `tasks.md` SHALL appear as `proposals/<proposal-id>/tasks.md`. Before returning a complete diff, the system SHALL check all emitted paths, including the synthesized tasks document, for collisions; duplicate paths SHALL produce a diagnostic naming the path, with no partial diff returned. For a native differential part, the diff SHALL compare the applied result — the target body after applying the delta's operations under the same confined target read, coherence, contract-address, and no-overwrite apply rules as native merge planning (built fresh against an absent target) — against the current target body. It does not enforce review, provenance ownership/drift, or strict policy, and SHALL NOT launch parsers or validators; a differential part requiring an external parser SHALL refuse the whole diff with an explicit diagnostic and no partial output. A differential document merge would skip against an absent target SHALL be omitted, and a delta that cannot apply coherently SHALL refuse likewise. Integral parts keep comparing rendered content against current targets. Documents SHALL be emitted in rendered order with the tasks document last. Diff mode SHALL compose and return its output without creating, replacing, or refreshing a scratch tree, even when the configured scratch directory is inside the repository; ordinary tree rendering is unchanged. The operation SHALL NOT modify the repository working tree.

#### Scenario: One command shows the complete proposal

- **WHEN** an operator runs `nbspec render --diff` for a proposal with an authored proposal note, a design note, a specification delta, and a tasks note — or a client calls the MCP `render` tool with `diff: true` for the same change
- **THEN** the output is one unified diff containing a `diff --git` section for the summary at `proposals/<proposal-id>/summary.md`, for the design and specification documents at their merge targets, and for the tasks at `proposals/<proposal-id>/tasks.md`
- **AND** no exported tree or second command is needed to see the whole change

#### Scenario: Target-less document appears as a new file

- **WHEN** a rendered document declares no merge target
- **THEN** its diff section shows `new file mode` from `/dev/null` at `proposals/<proposal-id>/<tree path>` with the document content as added lines

#### Scenario: Changed targets diff and unchanged targets are omitted

- **WHEN** a specification merge target exists with different body text and a design merge target already matches its rendered document
- **THEN** the specification section shows the applied result against the current target body with provenance headers stripped
- **AND** the applied result reflects the delta's operations — a MODIFIED block replaces only its own requirement text, ADDED blocks appear in place, REMOVED blocks are gone — rather than the raw delta note
- **AND** the design section is absent from the diff

#### Scenario: Incoherent differential refuses the diff

- **WHEN** a differential delta cannot apply coherently (for example a `MODIFIED` requirement with no matching target block, or incoherent delta sections)
- **THEN** the diff refuses with a diagnostic naming the failure
- **AND** no partial diff is returned

#### Scenario: External-parser differential refuses the diff

- **WHEN** a differential part's storage requires invoking an external parser or validator to apply
- **THEN** the diff refuses with a diagnostic naming that requirement
- **AND** no partial diff is returned and nothing is launched

#### Scenario: Absent tasks note omits the tasks document

- **WHEN** the proposal has no tasks note
- **THEN** no tasks document appears in the diff and the diff still covers every rendered document

#### Scenario: Diff mode is output-only and the working tree is untouched

- **WHEN** `render --diff` runs for a proposal with the scratch directory configured inside the repository and a scratch render already present there
- **THEN** the existing scratch render is preserved and no scratch tree is created, replaced, or refreshed
- **AND** no file under the repository root has been created, modified, or deleted by the operation
- **AND** ordinary (non-diff) rendering still writes its scratch tree as before

#### Scenario: Emitted-path collision refuses the whole diff

- **WHEN** a custom structure makes a durable target path duplicate a path emitted for a target-less document or the synthesized tasks document (or a part renders `tasks.md` where the synthesized tasks document also appears)
- **THEN** the operation fails with a diagnostic naming the duplicate path
- **AND** no partial diff is returned

### Requirement: Display splits into status and instructions views
The display verb SHALL require a view subcommand. The command
``display status [--include-contents] <proposal-id>`` SHALL report
the proposal status summary (RECORD summary, artifact readiness, work
progress, review state, and drift); note contents and folder
listings SHALL be included only when `--include-contents` is
given. The command
``display instructions <proposal-id> <proposal-part-class-id>``
SHALL print the authoring instruction declared for one proposal
part in the proposal's resolved structure, resolved through the
declared `source` pairing to the paired artifact. There SHALL be
no bare display form and no `--full` flag; the split is breaking
with no compatibility path. An unknown proposal-part class-id
SHALL refuse, naming the id. The instructions structured payload
SHALL carry `proposal_id`, `part_id`, `artifact_id`, `description`,
`instruction`, and `requires`, where `description` and `requires`
are values of the paired artifact declaration (`description` null
when the artifact declares none; `requires` the declared list,
empty when it declares none). When the selected part has no
paired artifact, `artifact_id` SHALL be null, `description` SHALL
be null, `instruction` SHALL be null, and `requires` SHALL be an
empty array, and the text output SHALL carry an explicit
no-instruction-declared notice. The status structured payload
SHALL keep its existing keys.

#### Scenario: Status view without contents
- **WHEN** an operator runs ``display status add-foo``
- **THEN** the output reports status, readiness, work, review, and
  drift without artifact note contents

#### Scenario: Status view with contents
- **WHEN** an operator runs ``display status --include-contents add-foo``
- **THEN** the status output additionally includes artifact note
  contents and folder listings

#### Scenario: Instructions view for a paired part
- **WHEN** an operator runs ``display instructions add-foo specifications``
- **THEN** the text output contains the instruction declared by
  the artifact paired with the specifications proposal part
- **AND** the structured payload names the part, its paired
  artifact, the artifact description, and the instruction text

#### Scenario: Instructions resolve through an explicit source pairing
- **WHEN** an artifact with class-id `specifications` declares
  `source: spec-parts`, the proposal part class-id is `spec-parts`, and
  an operator runs ``display instructions add-foo spec-parts``
- **THEN** the structured payload carries `part_id` `spec-parts` and
  `artifact_id` `specifications` with the `specifications` artifact
  instruction

#### Scenario: Instructions view refuses an unknown part
- **WHEN** an operator runs ``display instructions add-foo bogus``
- **THEN** the operation refuses, naming the unknown class-id

#### Scenario: Instructions view for an unpaired part
- **WHEN** an operator runs ``display instructions add-foo unpaired-part``
  and the resolved structure declares that part with no paired
  artifact pointing at it
- **THEN** the operation succeeds; the structured payload carries
  `part_id` `unpaired-part`, `artifact_id` null, `description` null,
  `instruction` null, and `requires` an empty array
- **AND** the text output carries a no-instruction-declared notice

#### Scenario: Paired artifact without a description
- **WHEN** the paired artifact declares no description and an
  operator runs the instructions view for its part
- **THEN** the structured `description` is null while the
  instruction text is still returned

### Requirement: Validate sweeps proposals and artifacts
The validate verb SHALL accept a target subcommand or none.
``validate proposal <proposal-id>`` SHALL validate one change
exactly as the single-change form does today, including its
failure report, structured payload, and exit semantics.
``validate proposals`` SHALL validate every proposal namespace
under ``proposals/`` in proposal-id order. ``validate artifacts``
SHALL validate every durable document enumerated from the
configured structure's artifact storage locations, in path
order, with reads confined to the project root; a storage
directory that does not exist contributes zero items.
Proposal candidates SHALL be selected as direct child
directories of ``proposals/`` whose names pass proposal-id
validation, before any meta load; a candidate with missing or
malformed meta is a failed item, never absence. Artifact
enumeration SHALL fail closed per binding: a storage location
containing ``{proposal-id}`` is unsupported for a targetless
sweep and yields one failed enumeration entry; a directory that
exists but cannot be listed, a match that is not a regular file
or escapes the project root, and a file matched by more than one
artifact binding each yield one failed enumeration entry.
Failed enumeration entries carry kind and id (the location
template, the ambiguous path, or ``proposals`` for the proposals
directory), count in the totals, and never reduce a sweep to a
successful zero: other items and, in bare mode, the other
collection SHALL still be reported. An artifact with no storage
location contributes zero items by definition, and failure to
load the configured structure itself is a hard error before any
report. Bare
``validate`` SHALL sweep proposals and artifacts together,
proposals first. A target is optional only where the targetless
invocation denotes the whole collection; validate is that case.
Each sweep item SHALL be reported valid, invalid (with
diagnostics), or error (load, parse, or enumeration failure
carrying its error text), and a failed item SHALL NOT stop the
sweep. The report SHALL open with a totals line of the form
``validate: <passed> passed, <failed> failed (<total> items)``,
list one line per item, and include diagnostics for invalid
items in the existing ``note:line: [artifact] message`` form,
with artifact diagnostics naming the repository-relative path.
The command SHALL exit successfully if and only if the failed
count is zero; an empty sweep succeeds with zero totals. Sweep
structured payloads SHALL carry `valid`, `scope` (`proposals`,
`artifacts`, or `all`), `total`, `passed`, `failed`, and
`results` entries carrying `kind`, `id`, `valid`, `diagnostics`,
and `error` (null when the item is valid). An artifact whose
contract binds an external validator SHALL count as a failed
item with an explicit error: the sweep SHALL NOT launch
validators and SHALL NOT pass such artifacts silently.
The same fail-closed rule applies when an artifact storage
profile requires an external parser, even if its contract binds
no external validator: such artifacts count as failed items
with an explicit error and no parser is launched. For
delta-specification artifacts the sweep SHALL follow the
standing native target-parser semantics (repeated
``## Requirements`` containers parse as the merge path parses
them): no container reports `missing-requirements-container`, a
present container with zero requirements reports
`empty-section`, and a document with no authored content
reports `empty-document` (delta-grammar scope only). Other
native interpretations are presence-only in v1: a document with
no authored content is a failed item carrying an error, not a
diagnostic. Documents that cannot be read as UTF-8 are failed
items carrying the read error; grammar diagnostics apply only
to successfully read documents.

#### Scenario: Proposals sweep reports mixed results and fails
- **WHEN** ``validate proposals`` runs over one valid and one
  invalid change
- **THEN** the report opens with totals showing one passed and
  one failed, lists both items, includes the invalid change
  diagnostics, and the command exits nonzero

#### Scenario: Load failure counts as a failed item and the sweep continues
- **WHEN** a swept proposal has an unparseable RECORD note and a
  later change is valid
- **THEN** the first item reports error with the load failure
  text, the second item is still reported, and the totals count
  one failed item

#### Scenario: Artifacts sweep checks durable specifications
- **WHEN** ``validate artifacts`` runs and a durable
  specification contains a requirement with no scenario
- **THEN** the item reports invalid with a `missing-scenario`
  diagnostic naming the repository-relative path

#### Scenario: Bare validate sweeps both collections
- **WHEN** bare ``validate`` runs with one proposal and one
  artifact document present
- **THEN** the results carry both kinds, proposals first, under
  scope `all`

#### Scenario: Empty sweep succeeds with zero totals
- **WHEN** ``validate proposals`` runs in a notebook with no
  proposal namespaces
- **THEN** the totals read zero passed, zero failed, zero items
  and the command exits successfully

#### Scenario: Single proposal validation keeps its payload
- **WHEN** ``validate proposal add-foo`` runs
- **THEN** the structured payload carries `valid`, `proposal_id`,
  `documents_checked`, and `structure` as the single-change form
  does today

#### Scenario: Failed artifacts inventory preserves proposal results
- **WHEN** bare ``validate`` runs and an artifacts storage
  directory exists but cannot be listed, while one proposal is valid
- **THEN** the report includes the valid proposal result and one
  failed enumeration entry, and the totals show a failure

#### Scenario: Unsupported location template fails enumeration
- **WHEN** a configured artifact location contains
  ``{proposal-id}``
- **THEN** the artifacts sweep reports one failed enumeration
  entry for that binding instead of silently contributing zero
  items

#### Scenario: Missing requirements container
- **WHEN** a durable specification has authored content but no
  ``## Requirements`` container
- **THEN** the item is invalid with detail
  `missing-requirements-container`

#### Scenario: Present but empty requirements container
- **WHEN** a durable specification has a ``## Requirements``
  container with zero requirements
- **THEN** the item is invalid with detail `empty-section`
  (repeated containers follow standing target-parser semantics)

#### Scenario: Empty durable specification document
- **WHEN** a durable specification file has no authored content
- **THEN** the item is invalid with detail `empty-document`

#### Scenario: Empty presence-only document fails as an error item
- **WHEN** a durable design document has no authored content
- **THEN** the item fails with an error entry and no diagnostic

#### Scenario: External parser artifact fails without execution
- **WHEN** an artifact storage profile selects an external
  parser driver
- **THEN** the item fails with an explicit error and no parser
  is launched

#### Scenario: Invalid UTF-8 artifact is an error item
- **WHEN** a durable document cannot be read as UTF-8
- **THEN** the item fails with the read error and carries no
  grammar diagnostics

### Requirement: Folder listings render typed entries

Folder listings in the status-with-contents display SHALL render one line per typed notebook entry — notes and folders together — in the form `[<selector>] <path>`, ordered lexically by path across both kinds. A folder scope that exists and holds no entries, or an absent folder scope in an existing notebook, SHALL render `(empty)`. A scope that exists but is not a directory, a failed listing, or an absent notebook SHALL NOT render `(empty)`; those cases follow the display unreadable path. Listing text is rendered by nbspec from typed entries; it is no longer passed through from the `nb` binary's own listing output.

#### Scenario: Listing renders selector and path per entry

- **WHEN** an operator runs ``display status --include-contents add-foo`` and a listed folder holds entries
- **THEN** each folder listing line carries the entry's selector in brackets followed by its path

#### Scenario: Mixed notes and folders render together in path order

- **WHEN** a listed folder holds both note files and subfolders
- **THEN** the listing interleaves note and folder lines ordered lexically by path, with no kind dropped

#### Scenario: Folders-only scope lists folders rather than empty

- **WHEN** a listed folder holds only subfolders and no note files
- **THEN** the listing renders the folder entries instead of `(empty)`

#### Scenario: Empty or absent folder renders (empty)

- **WHEN** the status-with-contents view lists a folder that holds no entries or does not exist
- **THEN** the listing renders `(empty)` rather than failing

#### Scenario: Non-directory scope is unreadable, not empty

- **WHEN** a listed path exists as a regular file instead of a folder
- **THEN** the display reports the listing as unreadable rather than `(empty)`

#### Scenario: Absent notebook does not render empty

- **WHEN** folder listings are classified against a notebook that does not exist
- **THEN** the listing follows the unreadable path rather than rendering `(empty)`

### Requirement: Survey verb and tool report the whole notebook
The survey SHALL be available as the bare CLI verb `nbspec survey` (the overview, with no target and no options), the CLI subcommand `nbspec survey archives`, the CLI subcommand `nbspec survey overview` is equivalent to bare `nbspec survey`, and the MCP tool `survey` with a `view` parameter: omitted or explicit `overview` selects the overview, `archives` selects the archives view, any other supplied value refuses, an explicit null refuses as untyped, and unknown arguments refuse. Both views are read-only: they SHALL NOT create a notebook, folder, or note, SHALL NOT write to the repository working tree, and SHALL NOT create or refresh a scratch tree. The overview text SHALL open with summary counts (active proposal count, per-kind artifact counts, and overall task progress over proposals with task data), then SHALL report active proposals, then the artifacts inventory. The overview SHALL NOT report completed proposals in any form: no list, no count, and no archive-directory error. The archives text SHALL list completed proposals and SHALL surface any archive enumeration failure as its unavailable line. The active proposal count SHALL count loaded proposals whose lifecycle status is not terminal (error entries and terminal entries are reported in the proposals list but excluded from the active count), overall task progress SHALL sum counted and valid-empty checklists over loaded non-terminal proposals only (error entries, terminal entries, missing checklists, and work-error rows contribute nothing), and inventory counts SHALL include only error-free entries. The proposals list SHALL include error and terminal rows; exclusion from counts SHALL NOT remove them from the list. The commands SHALL exit successfully whenever a report was produced, even when individual entries carry errors or invalid state; failure boundaries are per view: for the overview, notebook-name resolution failure, configured-structure load failure, and notebook-root access failures other than absence SHALL fail before any report, while proposals-directory enumeration failures (a root that exists but cannot be listed, is not a directory, or is a symlink) SHALL remain report error entries, never operation failures; for archives, configuration loading (including lexical archive-directory confinement) SHALL fail before any report exactly as for the overview, but structure resolution SHALL NOT be performed and no notebook root SHALL be accessed, so a broken configured structure cannot block the archives listing, the overview never inspects the archive directory at runtime, and runtime archive failures surface only as `completed_error` in the archives view. An absent notebook SHALL contribute zero proposal entries to the overview and SHALL NOT be created, while the artifacts inventory is still reported and the archives view still lists repository archives. The archives view never accesses the notebook: its `notebook` field is the supplied name when given (the CLI flag, or the MCP startup notebook), else the Git-derived name when derivable, else null, and an unavailable notebook name never fails the archives view; the overview `notebook` field is always the resolved name because resolution failure there is a pre-report error. The MCP server startup contract is unchanged: a server started against a missing notebook refuses at startup before any tool is callable, so the absent-notebook success case is reached through the CLI or the shared operation, or through a survey on a server already started whose notebook subsequently disappears. The overview structured payload SHALL carry `notebook`, `counts` (`active_proposals` and `tasks`), `proposals` (in report order), `artifact_kinds`, and `inventory`. The archives structured payload SHALL carry `notebook` (string, or null when no name is supplied or derivable on the CLI; always the startup notebook via MCP), `completed`, and `completed_error` (null on success). Text rendering for both views SHALL use structural Unicode (section rules, bullet markers, and progress bars drawn from block characters) identically whether output is piped or attached to a terminal, and SHALL NOT depend on terminal detection or styling codes. Completed proposals SHALL be the stems of regular `*.tar.zst` files in the configured archive directory, confined under the project root without following links and sorted ascending by proposal id; an absent archive directory contributes zero. A lexically escaping configured archive directory remains a configuration failure before any report, as today; `completed_error` is reserved for configuration-allowed paths whose on-disk inspection or enumeration fails at runtime (a symlinked or otherwise escaping on-disk directory, a non-directory occupant, or an unlistable directory), yielding an empty list. A symlinked `*.tar.zst` occupant is excluded and named in `completed_error` while other stems are still listed; when several occupants are symlinked, the single `completed_error` SHALL name them all in ascending order so the field is deterministic.

#### Scenario: Bare survey reports proposals and artifacts
- **WHEN** an operator runs bare ``nbspec survey`` — or a client calls the MCP `survey` tool with no view — in a notebook holding one proposal, with durable artifacts present
- **THEN** the text opens with summary counts naming the proposal count and per-kind artifact counts
- **AND** the report then lists the proposal entry and the artifacts inventory grouped by kind
- **AND** the structured payload carries the same sections as typed data

#### Scenario: Bare survey omits completed proposals
- **WHEN** archives exist in the configured archive directory and the bare overview runs
- **THEN** neither the text nor the structured payload names the completed proposals, their count, or any archive error
- **AND** the completed list is available only from the archives view

#### Scenario: Archives view lists completed proposals
- **WHEN** an operator runs ``nbspec survey archives`` — or a client calls the MCP `survey` tool with `view: "archives"`
- **THEN** the text lists every completed proposal id from the configured archive directory
- **AND** the structured payload carries `completed` and `completed_error` and no proposal or inventory sections

#### Scenario: Survey writes nothing
- **WHEN** a survey runs in a notebook whose notebook directory is absent
- **THEN** no notebook directory, note, scratch tree, or repository file is created, modified, or deleted
- **AND** the outcome still succeeds with zero proposal entries

#### Scenario: Failed entries do not fail the survey
- **WHEN** one proposal cannot be loaded and one artifact document cannot be read
- **THEN** the survey still reports the remaining proposals and artifacts, with error entries for the failures
- **AND** the command exits successfully

#### Scenario: Missing notebook refuses at MCP startup but succeeds on the CLI
- **WHEN** an MCP server is started against a notebook that does not exist
- **THEN** startup refuses naming the missing notebook and no tool, including `survey`, is callable
- **AND** the CLI survey in the same situation succeeds with zero proposal entries, as does a survey on a server already started whose notebook subsequently disappears

#### Scenario: Archives view needs neither notebook name nor valid structure
- **WHEN** the CLI archives view runs outside a Git repository with no `--notebook` flag and a broken configured structure
- **THEN** it succeeds with a null `notebook`, a null-free completed list from the repository archives, and no structure load
- **AND** the overview in the same setup fails before any report

#### Scenario: Proposals enumeration failure is a row, not an operation failure
- **WHEN** the proposals directory exists but cannot be listed while one durable artifact is present
- **THEN** the overview carries a proposals enumeration error entry and still reports the inventory
- **AND** the command exits successfully

#### Scenario: Completed proposals list archive stems sorted
- **WHEN** the archive directory holds `b-change.tar.zst` and `a-change.tar.zst` regular files plus an unrelated text file
- **THEN** the completed list reports `a-change` then `b-change` and ignores the unrelated file

#### Scenario: Unlistable archive directory surfaces completed_error
- **WHEN** the configured archive directory exists but cannot be listed
- **THEN** the archives payload carries a non-null `completed_error`, the completed list is empty, and the rest of the archives report still renders

#### Scenario: Runtime-escaping archive path and symlinked occupants are completed_error, configuration escape is not
- **WHEN** the lexically valid configured archive directory is replaced on disk by a symlink escaping the project root
- **THEN** the archives view reports `completed_error` with an empty completed list and the rest of the report is unaffected
- **AND** when instead two `*.tar.zst` occupants in a real archive directory are symlinks, they are excluded, named in ascending order in the single `completed_error`, and other stems are still listed
- **AND** a lexically escaping `archive_directory` setting instead fails configuration loading before any report, with no `completed_error` produced

### Requirement: Survey proposal entries carry gate, work, and validation state
Proposal candidates SHALL be selected under the same valid-id rule the `validate proposals` sweep uses for real directories: direct child directories of `proposals/` whose names pass proposal-id validation, selected before any meta load, in proposal-id order for loading (the survey-only no-follow refusal below deliberately diverges from validate candidate metadata handling). Survey proposal reads SHALL be confined without following links against the notebook tree as inspected: the proposals root, each candidate directory, and each candidate RECORD note SHALL be inspected with non-following metadata before any bytes are loaded or serialized, and shapes present at inspection (symlinks, non-regular occupants, canonical escapes from the resolved notebook root) SHALL be refused as specified here, while concurrent modification of the namespace during the survey is outside the contract (the notebook is single-operator plain-folder storage, and a writer able to mutate it concurrently can already alter its contents directly, so no time-of-check/time-of-use guarantee is made), and a symlinked proposals root SHALL yield one error entry (proposal id `proposals`) with no candidates, a symlinked candidate directory or RECORD note, or a non-regular RECORD occupant SHALL yield an error entry naming the candidate and SHALL NOT be loaded, so no content from outside the namespace reaches the report. Only real directories are candidates (subject to the same valid-id rule), and every symlinked entry in the proposals directory SHALL yield a named error entry. Verdict reads SHALL be confined the same way before any verdict bytes are parsed or reviewer data reported: the `verdicts/` directory and each regular verdict file SHALL be inspected without following links, an absent verdicts directory reads as no verdicts, and a symlinked or non-directory verdicts path or a symlinked, non-regular, or unreadable verdict occupant SHALL make every gate entry for that proposal `unreadable` carrying the error, with a null reviewer and no verdict data contributed. Artifact rendering and work-note capture remain under their existing namespace confinement (rendering refuses paths escaping the canonical proposal directory and strict work capture refuses symlinked candidates); survey surfaces those failures as its own entries and SHALL NOT bypass them. Each loadable candidate SHALL report `proposal_id`, `title` (null when the RECORD declares none), lifecycle `status`, `structure`, `created_at`, and `updated_at` (RFC 3339), a humanized age in the text derived from `updated_at` (largest whole unit: just now, minutes, hours, or days), task progress from the strict work-note capture the merge gate uses (canonical `tasks.todo.md`, else a unique exact-title candidate; ambiguity, a missing title, invalid UTF-8, or an unparseable checklist yields a `work_error` and null task data rather than silent absence, while verified absence reports zero complete of zero total with `missing` true), task `percent` as the integer floor of complete times 100 over total (0 when total is 0). A proposal is work-clear when it has no `work_error` and either verified task absence or zero unchecked counted items (a valid empty checklist therefore is work-clear; an errored capture never is), mirroring the merge work gate, which accepts verified absence and valid empty checklists and refuses malformed ones. Validation state from the same validation `validate proposal` runs (`valid` boolean and `diagnostic_count`, both null only on load error entries), and one gate entry per known gate. Gate status SHALL be derived by the existing gate evaluation over reviewer positions bound to the current aggregate hash over the confined verdict read: `current` for a satisfied approval, `stale` for a stale approval, `revise-outstanding` for an outstanding revise, `absent` when no verdict addresses the gate, and `unreadable` when verdict notes cannot be read or parsed or the aggregate cannot be computed, carrying the error text; entries other than absent and unreadable SHALL name the evaluated reviewer. A candidate that cannot be loaded (missing or malformed RECORD, mixed notebook layout, rendering or structure failure) SHALL appear as an error entry carrying its proposal id, its error text, and null state fields, and SHALL NOT stop the survey; enumeration failures while listing the proposals directory SHALL likewise appear as error entries and never reduce the survey to a silent zero. Entries SHALL be ordered actionable-first: error entries first (by proposal id, with the id-less proposals-directory error carrying the id `proposals`); then proposals whose merge gate is revise-outstanding; then stale; then current with validation passing and work-clear (ready to merge); then absent gate with validation passing and work-clear (awaiting review, including verified task absence and valid empty checklists); then all remaining non-terminal proposals; then, last, proposals whose lifecycle status is terminal (archived, superseded, or abandoned). Terminal status SHALL be classified before gate and work state, so a terminal proposal reports in the terminal tier regardless of its gate or work state, because merge refuses terminal proposals and they are never actionable work. Within the revise, stale, ready, awaiting, and remaining tiers, ordering SHALL be by task percent ascending (missing or errored task data counts as 0), then `updated_at` ascending (least recently updated first), then proposal id ascending. Terminal-tier entries SHALL order by proposal id. Gate observation SHALL follow the existing gate evaluation even when reviewers disagree: a current approval by any reviewer reports `current` ahead of stale and revise positions, and a stale approval reports `stale` ahead of an outstanding revise. Tiers are ordering recommendations only and SHALL NOT guarantee that merge planning will pass, which still enforces delta coherence, target state, strict policy, and the work gate.

#### Scenario: Gate statuses are current, stale, revise-outstanding, absent, and unreadable
- **WHEN** five otherwise identical proposals carry, respectively, a current approving merge verdict, an approving verdict bound to a superseded aggregate, an outstanding revise verdict, no verdicts, and a malformed verdict note
- **THEN** their gate entries report `current`, `stale`, `revise-outstanding`, `absent`, and `unreadable` respectively
- **AND** the current, stale, and revise entries name the evaluated reviewer, while absent names none and unreadable carries the parse error text

#### Scenario: Malformed RECORD is an error entry and the survey continues
- **WHEN** one proposal RECORD note is unparseable and a later proposal is valid
- **THEN** the malformed proposal appears as an error entry naming the load failure with null state fields
- **AND** the later proposal is still reported in full

#### Scenario: Work progress distinguishes missing, malformed, and counted checklists
- **WHEN** one proposal has no tasks note, one has a tasks note with no tasks title, and one has two of three items checked
- **THEN** the first reports zero of zero with `missing` true, the second reports a `work_error` with null task data, and the third reports complete 2, total 3, percent 66

#### Scenario: Validation state mirrors validate
- **WHEN** one loadable proposal satisfies its structure and one has a differential requirement with no scenario
- **THEN** the first reports `valid` true with diagnostic count 0 and the second reports `valid` false with a nonzero diagnostic count

#### Scenario: Actionable proposals sort first
- **WHEN** the notebook holds a draft with no verdict and no checked tasks, a proposal with an outstanding revise verdict, and a proposal whose approving verdict went stale
- **THEN** the revise-outstanding proposal reports first, the stale proposal second, and the draft after both
- **AND** within one tier the less complete, then least recently updated, proposal reports first

#### Scenario: Age is humanized in text and typed in structured data
- **WHEN** a proposal was last updated two days before the survey runs
- **THEN** its text entry shows a two-day age
- **AND** its structured entry carries the RFC 3339 `created_at` and `updated_at` timestamps

#### Scenario: Terminal status is classified first and sorted last
- **WHEN** a superseded proposal carries an outstanding revise verdict and a complete checklist while a draft proposal carries a stale approval
- **THEN** the stale-approval draft reports in its actionable tier ahead of the superseded proposal, which reports last despite its otherwise actionable gate
- **AND** neither terminal nor error entries contribute to the active proposal count or overall task progress

#### Scenario: Verified absence and valid-empty are work-clear, malformed is not
- **WHEN** three valid proposals with current approvals have, respectively, no tasks note, a tasks note with a title and no items, and a tasks note with no tasks title
- **THEN** the first two are work-clear and report in the ready-to-merge tier
- **AND** the third carries a `work_error`, is not work-clear, and reports after both

#### Scenario: Gate priority follows existing evaluation across reviewers
- **WHEN** one reviewer holds a current approval and another holds an outstanding revise on the same proposal
- **THEN** the gate entry reports `current` naming the approving reviewer

### Requirement: Survey inventory lists artifacts by primary units
The inventory SHALL enumerate artifacts from the configured structure exactly as the `validate artifacts` sweep enumerates them: artifacts with a storage location are matched in declaration order with confined directory probes and confined file reads, filename matching strips the template prefix then suffix requiring a nonempty artifact id, and a location binding `{proposal-id}`, an unenumerable template, an escaping or unlistable directory, a non-regular or symlinked match, and a file matched by multiple bindings each yield one fail-closed error entry rather than a silent omission. Primary-unit identity SHALL be owned by the content interpretation: a federated interpretation registry declares each interpretation's primary unit and its unit name (today seeded with `delta-specification` → requirements), and kinds whose interpretation declares no primary units SHALL report `units` null and `unit_name` null. For kinds whose interpretation declares primary units, the count SHALL be computed only through the selected format's opt-in native primary-unit counting capability, dispatched exclusively to the native in-process format when the artifact binds no storage profile (for the native Markdown format, its target units under repeated `## Requirements` containers, contributing all their blocks as before) and labeled with the interpretation's unit name; formats without the capability report null, and the survey SHALL NOT construct or invoke subprocess formats for counting — the guard sits ahead of count dispatch, so a generic fallible unit parser that can launch subprocesses is never the survey's counting path. A zero from the native counter is census behavior after a permitted native read; it SHALL NOT absorb external-processing, unreadable-input, or confinement errors, which remain error entries. Survey counting SHALL compose the registry declaration with the selected format and SHALL NOT hardcode interpretation names or unit names itself; several interpretations sharing one storage format may name their primary units differently. An artifact requiring an external storage parser or binding an external validator SHALL contribute an error entry per matched document and SHALL NOT launch anything, so subprocess formats report no unit counts in the survey. Inventory rows are a census, not a validation outcome: a differential Markdown document with a missing or empty requirements container reports `units` 0 as a successful row, units are counted exactly as the format returns them whether or not they satisfy scenario or grammar rules, and a non-unit-bearing document with no authored content is likewise a successful presence row counted as a document; only documents that cannot be read as UTF-8, cannot be inspected under confinement, or require external processing are error rows. Validation outcomes remain the `validate artifacts` sweep applied over the same enumeration, unchanged. Inventory entries SHALL carry `class_id`, `artifact_id` (the filename stem, null on enumeration errors), repository-relative `path`, `units`, `unit_name` (the interpretation's declared unit name, null when the interpretation declares none or on error entries), and `error` (null on success), and SHALL be ordered by artifact declaration order, within a unit-bearing kind by unit count descending then path ascending, within other kinds by path ascending, with error entries after successful entries within their kind by path ascending. The structured `artifact_kinds` list SHALL carry one entry per located artifact binding in declaration order with `class_id`, `documents` (error-free count), `units` (the summed count, or null for non-unit-bearing kinds), and `unit_name`, including zero counts for kinds with no documents.

#### Scenario: Inventory counts primary units in deterministic order
- **WHEN** specifications of nine and three primary units and one design document are present
- **THEN** the specifications group lists the nine-unit document first, each followed by its repository-relative path
- **AND** the design entry carries no unit count, and `artifact_kinds` reports the summed specification unit total

#### Scenario: Missing containers and malformed-but-countable blocks are census rows
- **WHEN** one specification has no requirements container, one has an empty container, one has a requirement block with no scenario, and one design document has no authored content
- **THEN** all four appear as successful inventory rows, the first three with unit counts 0, 0, and 1, and the design counted as a document with null units
- **AND** none is excluded from the counts, while `validate artifacts` continues to report its own invalid outcomes for the same files

#### Scenario: Unreadable and external documents are error entries excluded from counts
- **WHEN** a durable document cannot be decoded as UTF-8 and another binds an external parser
- **THEN** each appears as an inventory error entry with its path and reason, neither contributes to document or unit counts, and nothing is launched
- **AND** the survey still succeeds

#### Scenario: Absent storage directory is a zero kind, not an error
- **WHEN** a located artifact kind has no storage directory in the project
- **THEN** `artifact_kinds` reports zero documents for that kind and the inventory carries no entry or error for it
