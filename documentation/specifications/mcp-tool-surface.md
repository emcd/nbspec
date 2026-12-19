<!-- nbspec: change=adopt-nb-api-0-5 notebook=nbspec note=proposals/adopt-nb-api-0-5/specifications/mcp_tool_surface.md hash=sha256:4b46a4aebba4b2fd7e6d116f027b6b24b5a6a958d23d3ae299df68f14d007594 -->
# mcp-tool-surface

## Requirements

### Requirement: Tool surface parity with the CLI
The system SHALL expose one MCP tool per CLI verb: `create`,
`display`, `validate`, `render`, and `merge`.

#### Scenario: Every CLI verb has a corresponding tool
- **WHEN** a client lists the server's tools
- **THEN** it sees exactly the five tools above, named
  identically to the CLI verbs (e.g., `create`, `display`)
- **AND** the tool descriptions reference the corresponding CLI
  verb by name so a human reading tool metadata can map to the CLI

### Requirement: Entry point is `nbspec serve mcp`
The system SHALL be launched as a subcommand on the existing
`nbspec` binary — `nbspec serve mcp` — rather than a separate
`nbspec-mcp` binary. The subcommand SHALL inherit the global
`--notebook` flag from the parent `nbspec` CLI.

#### Scenario: Operator starts the server from a project checkout
- **WHEN** an operator runs `nbspec serve mcp` inside a git
  repository
- **THEN** the server listens on stdio and serves the five
  tools over the MCP protocol
- **AND** the inherited `--notebook` flag, when provided, takes
  precedence over the git-derived notebook name

#### Scenario: Single binary ships the MCP surface
- **WHEN** a release is published (e.g., `cargo install nbspec`)
- **THEN** the resulting binary exposes BOTH the existing CLI
  verbs (create, display, validate, render, merge) AND the
  `serve mcp` subcommand on the same on-disk artifact
- **AND** there is no separately-installed `nbspec-mcp` binary
  to coordinate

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
