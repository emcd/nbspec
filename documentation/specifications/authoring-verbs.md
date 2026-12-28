<!-- nbspec: change=add-block-addressed-authoring-verbs notebook=nbspec note=proposals/add-block-addressed-authoring-verbs/specifications/authoring_verbs.md hash=sha256:4dfedc8ed749620c4ab7e22fd03463bd4288e797d94a4f99be0ba0b1b2dcf2dd -->
# authoring-verbs

## Requirements

### Requirement: Authoring verbs address differential blocks by tree path and exact unit name
The system SHALL expose `add`, `modify`, `remove`, `rename`, and `edit` verbs over both CLI and MCP. Each verb SHALL take a proposal identifier, `--document <tree-path>` naming one differential proposal document by its rendered proposal-relative tree path (the same addressing `display differences --document` accepts), and `--unit <exact-name>` naming one primary unit by exact name. The proposal SHALL already exist: a missing proposal namespace refuses and creates nothing. Each verb SHALL refuse a missing or blank document or unit, a unit or destination name containing a CR or LF or blank after trimming, a document path escaping the proposal namespace, and a document that does not resolve to a differential proposal part. On success each verb SHALL return text plus structured data naming at least `proposal_id`, `document`, `unit`, and `operation`.

#### Scenario: Add names a new requirement in a new specification note
- **WHEN** an author runs `add add-foo --document specifications/widget.md --unit "Widget retries"` with a target-form requirement body for a capability with no specification note yet
- **THEN** the verb creates `specifications/widget.md` in the proposal holding the unit under `## ADDED Requirements`
- **AND** the structured result names proposal `add-foo`, document `specifications/widget.md`, unit `Widget retries`, and operation `added`

#### Scenario: Document naming an integral part refuses
- **WHEN** an author runs any authoring verb with `--document summary.md`
- **THEN** the verb refuses, naming the document as not differential
- **AND** no note is written

#### Scenario: Missing proposal refuses and creates nothing
- **WHEN** an author runs any authoring verb against a proposal id with no namespace in the notebook
- **THEN** the verb refuses, naming the missing proposal
- **AND** no namespace or note is created

#### Scenario: Aliased source note resolves by its rendered tree path
- **WHEN** the source note is `specifications/widget_api.md`, rendered as `specifications/widget-api.md`, and an author addresses `--document specifications/widget-api.md`
- **THEN** the verb resolves the rendered path to that one source note and operates on it
- **AND** addressing the path by a tree path that renders to a different address refuses

### Requirement: Bodies are supplied in target form and encoded by the verb
For `add`, `modify`, `edit` of ADDED/MODIFIED entries, the supplied body SHALL be exactly one complete target-form unit: exactly the block as it reads in the durable document, header included (`### Requirement: <name>` for requirements; `## <title>` for design sections, with nested headings at their natural levels). A body SHALL parse standalone as one unit naming the addressed `--unit`; a second complete unit, a blank body, an unclosed fence, or a header mismatch SHALL refuse without writing. The verb SHALL verify the body header names the addressed `--unit` exactly. The verb SHALL encode the delta form itself: requirement blocks splice verbatim under their operation section; section blocks are re-headed to `#### <title>` with every heading line shifted two levels deeper, while fenced lines are never shifted. `display differences` output is delta-form text (for sections, `####` units) and is NOT a directly acceptable body; authors copy target-form text from the durable document or convert heading levels back.

#### Scenario: A design section body is encoded two levels deeper
- **WHEN** an author runs `modify add-foo --document designs/widget.md --unit "Config loading"` with a `## Config loading` body containing a `### Sources` subsection
- **THEN** the written delta unit is headed `#### Config loading` and its subsection appears as `##### Sources`
- **AND** applying the resulting delta reproduces the supplied target-form body

#### Scenario: Fenced headings are not shifted
- **WHEN** a supplied section body contains a fenced code block holding a `###` line
- **THEN** the encoded delta leaves the fenced line byte-identical

#### Scenario: Delta-form text from display differences refuses as a section body
- **WHEN** an author copies the `#### Context` unit printed by `display differences --unit Context` and supplies it as the body for `--unit "Context"`
- **THEN** the verb refuses the header mismatch (expected target-form `## Context`) and writes nothing

#### Scenario: A body holding a second complete unit refuses untouched
- **WHEN** a supplied requirement body contains two complete `### Requirement:` blocks
- **THEN** the verb refuses before writing and the note is unchanged (or not created)

#### Scenario: An unclosed fence in a body refuses
- **WHEN** a supplied body opens a code fence and never closes it
- **THEN** the verb refuses, so no following content can be swallowed or reinterpreted

### Requirement: Existence rules gate each verb against the durable target
Target units SHALL be read through the bound storage format for the paired durable document (a trusted external parser under the user-global grant where the target side selects one; an absent target reads as an empty unit set). Presence and collision checks are pinned separately: presence (modify/remove/rename source, and the per-operation rechecks below) uses exact unit-name match against the target, mirroring merge addressing; collisions (add against the target, rename destination against the target, and every delta-entry reservation) use the grammar's folded equivalence (case and whitespace normalization), so a folded variant collides even when the exact string is absent. `add` SHALL require the unit absent from the target; `modify`, `remove`, and `rename` SHALL require it present. `rename` SHALL additionally require its `--to` name absent from the target and different from the addressed unit. Every verb except `edit` SHALL require the addressed unit (and, for `rename`, the `--to` name) absent from the document's existing delta entries in every operation; both FROM and TO names of an existing rename pair are reserved. `edit` SHALL recheck existence by its preserved operation: ADDED requires the unit absent from the target, MODIFIED and REMOVED require it present, and RENAMED requires the FROM name present and the (possibly replaced) TO destination absent from the target and from every other delta entry. Hand-authored plans can coherently overlap (for example a rename A-to-B beside an ADDED A, or chained renames); when the addressed unit matches more than one existing entry, every verb SHALL refuse as ambiguous, naming the candidate entries, and recovery is by hand.

#### Scenario: Add of an existing target unit refuses
- **WHEN** an author runs `add` for a requirement that already exists in the durable specification
- **THEN** the verb refuses as already present and writes nothing

#### Scenario: Add with a folded variant of a target unit refuses
- **WHEN** the durable target holds `Widget Retries` and an author runs `add` with `--unit "widget retries"`
- **THEN** the verb refuses as a folded collision and writes nothing

#### Scenario: Modify of an absent unit refuses
- **WHEN** an author runs `modify` for a section the durable design does not contain
- **THEN** the verb refuses as absent and writes nothing

#### Scenario: A second verb on an already-deltaed unit refuses
- **WHEN** a unit already has an ADDED entry in the proposal and an author runs `modify` for the same unit
- **THEN** the verb refuses, naming the existing ADDED entry
- **AND** the note is unchanged, with `edit` named as the replacement path

#### Scenario: Edit of a rename onto an occupied destination refuses
- **WHEN** a RENAMED entry A-to-B is edited with `--to C` and the durable target already holds a unit named `C`
- **THEN** the verb refuses, naming the occupied destination, and writes nothing

#### Scenario: Edit with two candidate entries refuses as ambiguous
- **WHEN** a hand-authored plan holds both a rename A-to-B and an ADDED A entry, and an author runs `edit --unit A`
- **THEN** the verb refuses, naming both candidate entries, and the note is unchanged

### Requirement: Pre-write checks refuse without writing
Before writing, each verb SHALL compute the resulting note content in memory and verify: the current note (when present) parses under its delta grammar; the supplied unit satisfies the grammar's structural unit rules (for requirements: normative text and at least one scenario with content; for sections: the target-form body parses as exactly one section unit, and reserved operation titles refuse); the resulting delta plan is coherent under the same launch-free plan rules merge enforces (duplicate names, cross-operation conflicts, rename cycles); and every entry of the resulting plan still addresses the target under the preserved operations (so a rename retarget that strands a dependent entry refuses, naming it). Beyond coherence, the verb SHALL prove the exact single-entry effect: the parsed plan after splicing differs from the parsed plan before by exactly the intended entry — its operation, its name or FROM/TO pair, and its content — with every other entry parsed-identical and the note's other bytes untouched. Pre-commit refusals SHALL leave the existing note byte-identical and SHALL NOT create a missing note; contract-bound external validators SHALL NOT launch at author time. Where a parser was legitimately launched for existence reads, its effects are those of a trusted executable: the no-write guarantee covers nbspec's own actions only.

#### Scenario: Remove rationale smuggling a second removal refuses pre-write
- **WHEN** an author runs `remove` for unit A with a rationale containing an unfenced `### Requirement: B` line (or the removal bullet spelling)
- **THEN** the verb refuses: the resulting plan would also remove B, violating the single-entry effect
- **AND** the note is unchanged (or not created)

#### Scenario: Fenced lookalike in rationale stays a rationale
- **WHEN** a remove rationale contains a `### Requirement: B` line inside a closed code fence
- **THEN** the verb proceeds: only unit A is removed and the fenced text is preserved verbatim

#### Scenario: Duplicate scenario names in a supplied body refuse pre-write
- **WHEN** an author supplies a requirement body containing two scenarios with the same name
- **THEN** the verb refuses before writing and the note is unchanged (or not created)

#### Scenario: A rename retarget stranding a dependent entry refuses
- **WHEN** a plan holds a rename A-to-B plus a MODIFIED B entry, and an author edits the rename destination to C
- **THEN** the verb refuses, naming the dependent MODIFIED B entry the retarget would strand

### Requirement: Verbs create missing delta notes and insert deterministically
The addressed rendered tree path SHALL map to exactly one original source note through the proposal's rendered-document enumeration; a collision (two source notes rendering to the addressed path) refuses. When the addressed delta note does not exist, the verb SHALL create it in a single transaction at the source path obtained by inverting the part's location template at the requested rendered stem, beginning with the deterministic H1 line `# <stem>`, followed by the operation section holding the encoded unit; creation SHALL refuse when that source path is not invertible to the requested rendered address or would collide with an existing different note, and SHALL NOT create a sibling note at a merely similar name. When the note exists, the verb SHALL insert a new unit at the end of its operation section, preserving every other byte of the note (including CRLF line endings and a missing final newline); when the operation section is absent, the verb SHALL append the section at the end of the note. The verb SHALL splice the single note snapshot it read (body plus fingerprint) and SHALL write through one notebook transaction bound to that fingerprint, so a note changed between read and commit refuses as stale with no lost update; a fragmented (non-contiguous) note body refuses rather than splicing a partial view. Writes SHALL go through one notebook transaction, so a dirty notebook baseline refuses exactly as `create` and `review` do. The no-write guarantee covers refusals before commit; an indeterminate commit outcome is propagated as an error without claiming rollback.

#### Scenario: First verb on a document creates a minimal note
- **WHEN** the first authoring verb for `designs/widget.md` runs with no existing note
- **THEN** the created note holds the H1 line `# widget` and exactly the one operation section with the one encoded unit, at the source path rendering to `designs/widget.md`

#### Scenario: Insertion preserves authored preamble
- **WHEN** an existing delta note opens with authored prose before its operation sections and an author adds a second unit
- **THEN** the new unit lands at the end of the operation section and the preamble is byte-identical

#### Scenario: Append into a CRLF note without final newline preserves bytes exactly
- **WHEN** an existing CRLF delta note has no final newline and an author adds a unit
- **THEN** every pre-existing byte is unchanged, the former terminal line is completed in CRLF, and the new unit's lines end in CRLF

#### Scenario: Non-invertible creation address refuses
- **WHEN** an author runs `add` with `--document specifications/my_widget.md` and no rendered document matches that path
- **THEN** the verb refuses, naming the rendered form the source would produce, and creates nothing

### Requirement: Edit replaces an authored delta entry in place
`edit` SHALL require exactly one existing delta entry addressed by `--unit` (a RENAMED entry is addressed by its FROM name; multiple candidates refuse as ambiguous per the existence rules) and SHALL preserve the entry's operation. The body/to matrix by entry kind is pinned: ADDED and MODIFIED entries take a required target-form body (header must match `--unit`) and refuse `--to`; REMOVED entries take an optional rationale body — the exception to the blanket body-header rule, written under the preserved unit header, with omission clearing the rationale — and refuse `--to`; RENAMED entries take a required `--to` destination and refuse a body. Supplying both body and `--to`, or neither where one is required, SHALL refuse. An edit SHALL NOT change the entry's operation; operation changes and entry deletion remain hand edits.

#### Scenario: Edit updates a MODIFIED entry without touching neighbors
- **WHEN** an author edits a MODIFIED requirement's body in a note holding several entries
- **THEN** only that entry's span changes; sibling entries and operation sections are byte-identical and the entry stays under MODIFIED

#### Scenario: Edit of a REMOVED entry replaces rationale without a header
- **WHEN** an author edits a REMOVED entry supplying rationale prose that does not start with a unit header
- **THEN** the entry keeps its unit header, the rationale under it is replaced, and no other entry changes

#### Scenario: Edit of a missing entry refuses
- **WHEN** an author runs `edit` for a unit with no delta entry in the addressed document
- **THEN** the verb refuses, naming the missing entry, and writes nothing

### Requirement: Remove and rename carry grammar-native entry shapes
`remove` SHALL write the grammar's unit header naming `--unit` under `## REMOVED <family>`, with any supplied body written verbatim after the header as rationale prose, subject to the single-entry effect (rationale text that would parse as further entries refuses). `rename` SHALL write the grammar-native FROM:/TO: pair for `--unit` and `--to` under `## RENAMED <family>` and SHALL refuse any supplied body.

#### Scenario: Remove preserves its rationale
- **WHEN** an author runs `remove` with a rationale body
- **THEN** the REMOVED entry names the unit and the rationale text follows its header in the note

#### Scenario: Rename with a body refuses
- **WHEN** an author supplies a body to `rename`
- **THEN** the verb refuses as an incompatible argument and writes nothing

### Requirement: Format-pair eligibility is static preflight; unencodable formats refuse
Before any parser launch or write, the verb SHALL resolve the document's format pair statically: an external delta-side bound format refuses (target-form encoding and textual splicing are capabilities of the native grammars; the external protocol carries no encode or splice operation), and a native section-format delta paired with an external target format refuses, mirroring merge planning. A native requirement-format delta paired with an external target format is eligible: existence reads then launch the registered target parser under the trust grant with its selected side arguments and a confined target read, exactly as merge binds the target side. Every static refusal SHALL name the document and launch no parser and no validator. Hand-authored delta notes in external formats remain accepted by validate, display, render, and merge exactly as today.

#### Scenario: Mixed section pair refuses with an empty launch log
- **WHEN** an author runs `add` on a design document whose target side selects a registered external driver
- **THEN** the verb refuses before launching anything, and the parser invocation log stays empty

#### Scenario: External delta format refuses without launching
- **WHEN** an author runs `add` on a document whose delta side selects a registered external driver
- **THEN** the verb refuses naming the document and no parser process is launched

#### Scenario: Requirement document with external target reads existence under the grant
- **WHEN** a specification document's target side selects a registered, granted external driver and an author runs `modify`
- **THEN** the verb launches that parser for the target existence read and proceeds under the usual pre-write checks

### Requirement: Body sources and the argument matrix follow the CLI/MCP precedent
On the CLI, a required body SHALL come from exactly one of `--body <text>` or `--body-file <path>` (with `-` reading standard input), mirroring the `review --comment`/`--comment-file` split; supplying both or neither SHALL refuse, as shall a resolved body that is blank where a body is required. The per-verb matrix is pinned: `add` and `modify` require a body and refuse `--to`; `remove` accepts an optional rationale body and refuses `--to`; `rename` requires `--to` and refuses any body; `edit` follows the entry-kind matrix of the edit requirement. The MCP tools SHALL accept body and destination only as literal parameters (no file source), and explicit nulls for `document`, `unit`, `body`, or `to` SHALL refuse as untyped rather than reading as omission.

#### Scenario: Body file and literal body agree
- **WHEN** the same unit body is supplied once via `--body` and once via `--body-file`
- **THEN** both runs produce byte-identical notes

#### Scenario: Unexpected destination refuses
- **WHEN** an author supplies `--to` to `add` or a body to `rename`
- **THEN** the verb refuses as an incompatible argument and writes nothing
