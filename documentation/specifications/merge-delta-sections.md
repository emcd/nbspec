<!-- nbspec: change=add-designs-grammar notebook=nbspec note=proposals/add-designs-grammar/specifications/merge_delta_sections.md hash=sha256:7b218a0b1a4ce06468b9eea783a8308733a6535d7a180171f414376751262748 -->
# Merge delta sections

## Requirements

### Requirement: Delta operations apply against the target block map

`merge` SHALL NOT refuse a document for carrying `MODIFIED` /
`REMOVED` / `RENAMED` delta sections. For hash-valid targets it
SHALL decompose the target into requirement blocks and apply delta
operations in order `RENAMED → REMOVED → MODIFIED → ADDED`,
matching requirement names exactly: `REMOVED` deletes the named
block, `MODIFIED` replaces it with the delta block, `RENAMED`
re-headers it in place preserving position, `ADDED` appends new
blocks under the target's `## Requirements` section.
Notes carrying only an `ADDED Requirements` section apply the same
way (new blocks append, identical blocks no-op, differing blocks
refuse) — there is no whole-write exemption.
Recomposition SHALL preserve the target title, non-requirement
prose, and existing block order. Untouched lines round-trip
byte-identical, including line-ending style and deliberate blank
spacing; inserted lines adopt the target's EOL. Headers inside
fenced code blocks (backtick/tilde runs of 3+, length-matched
closing) are prose, never merge state. Drifted targets refuse;
`--force` applies onto the drifted body anyway.

For requirement grammar, native Markdown differential
materialization SHALL use `## Requirements` for its structural
requirement container, and
durable targets are read under that container only. Container
selection for creation and append follows the target storage:
native Markdown targets always write `## Requirements`, even when
the proposal side uses an external parser; external target storage
retains its convention. Integral materialization and third-party
storage conventions are unchanged. When an effective differential
targets a native Markdown body with a structural delta-operation
container, planning SHALL refuse with a diagnostic naming the
unsupported target shape before interpreting any operations. It
SHALL NOT write a target, publish an archive, or retire the
change; force does not waive this refusal. Applied preview SHALL
refuse the whole diff on the same target shape. Fenced lookalikes
remain prose, and declared-empty plans keep their existing
warn-and-skip behavior. When a target
carries more than one structural `## Requirements` container, all
contribute their blocks and appends go to the first container. A
skipped operation (merge warns and writes nothing for the document)
SHALL NOT rewrite its target. Materialization filenames for
durable specifications SHALL be kebab-case: document-note stems
are lowercased with underscores replaced by hyphens (timestamp
stems already derive kebab-case slugs from H1 titles).
Normalization never retargets an existing durable file by itself:
when the derived kebab-case target is absent but its
underscore-stem counterpart exists carrying a provenance header,
merge SHALL refuse with a diagnostic naming the counterpart and
its owning proposal instead of creating a second target from ADDED
content. The supported migration is an explicit git rename of the
durable file (provenance headers unchanged) and re-run.

Design documents under the `openspec-design` interpretation
decompose by H2 section instead: the target block map is the
document's `##` sections addressed by exact heading title, with
any preamble before the first H2 preserved verbatim and never
addressed. The same operation order and exact-title matching
apply: `RENAMED` re-heads a section in place, `REMOVED` deletes
the section including its nested subsections, `MODIFIED` replaces
the section body in place, and `ADDED` appends new sections after
the last existing section in delta order. In delta notes, section
units are `####` blocks under `## ADDED Sections`, `## MODIFIED
Sections`, `## REMOVED Sections`, and `## RENAMED Sections`
operation headers. Unit boundaries are exact four-hash lines
only: a heading line's hash-run length decides its role, so
nested headings inside a unit body are encoded shifted two
levels deeper than their target form (`###` in the target is
`#####` in the delta unit, `####` is `######`), and apply shifts
body heading lines back two levels while re-heading the unit
line itself to `##`, making the encoding reversible. Unmasked
hash lines at levels `#`, `##`, or `###` inside a delta unit
body are stray lines and refuse before interpretation (fenced
lookalikes remain prose, as everywhere). Section titles that
are empty, or that name an operation header (`ADDED|MODIFIED|
REMOVED|RENAMED Sections` or `... Requirements`, case-insensitive),
refuse on `ADDED` and on the `TO` side of `RENAMED` so a valid
plan cannot create an unsupported target. Duplicate H2 titles
in a native design target refuse before interpreting any
operations as ambiguous addressing, and a native design target
carrying `## ADDED Sections` as a content section refuses on the
same unsupported-shape terms as the requirements container. A
fresh design document built against an absent target consists of
the delta note's title and preamble followed by its added sections
in delta order, with no structural container. A delta note's
preamble before the first operation header is prose only: an
unmasked H2 there refuses as a stray heading.

#### Scenario: REMOVED deletes the named block

- **WHEN** the target contains `### Requirement: Old thing`
- **AND** the delta names it under `REMOVED Requirements`
- **THEN** the merged target no longer contains that block
- **AND** all other blocks keep their order and content

#### Scenario: ADDED-only note appends

- **WHEN** the delta carries only `ADDED Requirements` with a new
  `### Requirement: Fresh` block
- **AND** the hash-valid target holds other requirements
- **THEN** the merged target appends the fresh block after the
  existing ones
- **AND** no existing block is duplicated or rewritten

#### Scenario: Fenced headers stay prose

- **WHEN** the target shows `### Requirement: Ghost` only inside a
  fenced example
- **AND** the delta removes `### Requirement: Ghost`
- **THEN** merge warns the removal as already applied
- **AND** the fenced example is byte-identical afterwards

#### Scenario: Drifted target refuses, force applies

- **WHEN** the target body no longer matches its provenance hash
- **THEN** merge refuses with `Drifted` even though the delta
  sections are well-formed
- **AND** `--force` applies the delta
  operations onto the drifted body

#### Scenario: Legacy delta container refuses operations

- **WHEN** a target carries `## ADDED Requirements` as its
  container heading and an effective delta adds, modifies, or
  removes one of its blocks
- **THEN** merge refuses with a diagnostic naming the unsupported
  target shape, before interpreting any operations
- **AND** no target is written, no archive is published, and the
  namespace is not retired (force does not waive the refusal)
- **AND** applied preview refuses the whole diff on the same shape

#### Scenario: MODIFIED section replaces in place

- **WHEN** a design target carries `## Context` and `## Decisions`
  sections and a MODIFIED Sections delta carries a `#### Decisions`
  unit with a new body
- **THEN** the merged target's Decisions body is replaced in place
- **AND** the Context section, preamble, and section order are
  byte-identical afterwards

#### Scenario: New design arrives as ADDED sections

- **WHEN** an ADDED Sections differential targets an absent design
  document
- **THEN** the document is built from the delta title and preamble
  followed by the added sections in delta order under `##` headings

#### Scenario: Duplicate section titles refuse

- **WHEN** a native design target carries two `## Decisions`
  sections and an effective delta applies to it
- **THEN** merge refuses with a diagnostic naming the duplicate
  title before interpreting any operations
- **AND** no target is written, no archive is published, and the
  namespace is not retired

### Requirement: Absent targets and name mismatches fail safe

Against an absent target only `ADDED` SHALL apply; `REMOVED`
SHALL warn and be ignored; `MODIFIED` / `RENAMED` SHALL refuse.
When no effective `ADDED` block remains (e.g. a `REMOVED`-only
note against an absent target), merge SHALL warn, skip the
document, and create no durable target — an empty specification
SHALL NOT materialize accidentally.
Name mismatches SHALL fail safe: a `REMOVED` name with no exact
target match warns as already-removed; `MODIFIED` / `RENAMED`
with no exact match refuse; `ADDED` over differing content on a
hash-valid target refuses (never silent duplication); identical
content is a no-op. Under `--force`, an `ADDED` collision against
drifted text resolves delta-wins (the difference may itself be
the drift); absences never resolve under force.
A case/whitespace near-miss present in the target SHALL refuse as
a typo in every operation. In non-strict mode, `MODIFIED` dropping
`#### Scenario:` subsections present in the current target block
SHALL warn with one `ScenarioDropped` diagnostic per dropped
scenario, in deterministic requirement-then-scenario order, and
apply the drop; the merge continues. Under strict mode the same
drop SHALL refuse during planning before any write (see the
typed-diagnostics requirement).

#### Scenario: REMOVED-missing warns on an existing target

- **WHEN** the delta removes `### Requirement: Gone` and no exact
  target block matches
- **AND** no case/whitespace variant is present
- **THEN** merge warns the removal as already applied and continues

#### Scenario: REMOVED-only note against an absent target skips

- **WHEN** the delta carries only a `REMOVED Requirements` section
- **AND** the merge target does not exist
- **THEN** merge warns that no effective operation remains
- **AND** no durable target file is created

#### Scenario: ADDED over differing content refuses

- **WHEN** the delta adds `### Requirement: X` with new body text
- **AND** a hash-valid target already holds `### Requirement: X`
  with different body text
- **THEN** merge refuses with a collision diagnostic
- **AND** rerunning with `--force` still refuses

#### Scenario: Force resolves drift-induced ADDED collision

- **WHEN** the delta adds `### Requirement: X` with new body text
- **AND** a drifted target holds `### Requirement: X` with
  different body text
- **THEN** merge without `--force` refuses with `Drifted`
- **AND** `--force` replaces the block with the delta content

#### Scenario: MODIFIED scenario-drop warns and applies outside strict

- **WHEN** the merge runs without `--strict` (and without the strict
  MCP merge parameter)
- **AND** the delta `MODIFIED` block omits `#### Scenario: Old`
  present in the hash-valid target block
- **THEN** merge warns `ScenarioDropped` naming the requirement
  and the dropped scenario, and continues
- **AND** the merged target no longer contains that scenario

#### Scenario: Strict mode refuses scenario-drop before any write

- **WHEN** the merge runs with `--strict` (or the strict MCP merge
  parameter)
- **AND** the delta drops a scenario as above
- **THEN** merge refuses during planning instead of warning
- **AND** no target is written, no archive is published, and no
  namespace is retired

### Requirement: Delta incoherence refuses without force override

`merge` SHALL reject incoherent deltas before any write:
duplicate names within one section; repeated delta sections;
one name in two of `ADDED` / `MODIFIED` / `REMOVED`; `RENAMED`
unpaired `FROM:` / `TO:`; rename cycles; `RENAMED`-to colliding
with an `ADDED` name; `MODIFIED` naming a `RENAMED`-from side; a
`RENAMED`-from name also named under `REMOVED` (the rename would
consume the old header while the removal silently no-ops as
already-applied). Rename chains (`A→B→C`) stay legal and resolve
to final-state on remerge. These refusals SHALL NOT be
force-overridable: force overrides drift, never validation.

#### Scenario: Cross-section duplicate refuses with force

- **WHEN** a note names one requirement under both `ADDED` and
  `REMOVED Requirements`
- **THEN** merge refuses with an incoherence diagnostic
- **AND** rerunning with `--force` still refuses

#### Scenario: Rename-plus-remove refuses with force

- **WHEN** a note renames `### Requirement: A` to `B` and also
  names `A` under `REMOVED Requirements`
- **THEN** merge refuses with an incoherence diagnostic
- **AND** rerunning with `--force` still refuses

#### Scenario: Repeated sections refuse

- **WHEN** a note carries two `## ADDED Requirements` sections
- **THEN** merge refuses with an incoherence diagnostic
- **AND** rerunning with `--force` still refuses

#### Scenario: Rename cycle refuses

- **WHEN** a note renames `A→B` and `B→A`
- **THEN** merge refuses with an incoherence diagnostic
- **AND** rerunning with `--force` still refuses

#### Scenario: Applied chain remerges silently

- **WHEN** a delta renames `A→B` and `B→C`
- **AND** the target already holds only `### Requirement: C`
- **THEN** merge succeeds without writing
- **AND** no warning is emitted

### Requirement: Surgical merge composes with target state and reporting

`--force` against an unmanaged existing target (no provenance
header) SHALL require a populated requirement-block map: when the
target holds addressable blocks, merge applies the delta
operations, stamps the result, and adopts the target; when it
holds none, merge refuses regardless of `--force` (no base to
apply onto — this narrows the old whole-overwrite behavior
deliberately, since whole-writing a sparse delta note would
corrupt the target). A target holding duplicate requirement
names (exact or folded) likewise refuses as structurally invalid,
since application would proceed partially while the twin
survives.
Target-state comparison (`target_status`, remerge detection)
SHALL run against the rebuilt durable body, not the raw delta
note, so idempotent no-op merges report `Current` instead of
perpetual `UpdatePending` rewrites. All merge warnings (already-
removed, ignored delta `Purpose` including targets without one,
skipped vacuous documents) SHALL surface in merge text output
and in a structured `warnings` report field alongside
`successions` / `drift_overrides`, on every merge including
idempotent remerges.

#### Scenario: Force adopts a parseable unmanaged target

- **WHEN** an unmanaged file at the target parses into
  requirement blocks
- **AND** merge runs with `--force`
- **THEN** the delta operations apply onto that body
- **AND** the written file carries the proposal's provenance stamp

#### Scenario: Duplicate target names refuse

- **WHEN** the target holds two `### Requirement: Same` blocks
- **AND** the delta modifies `### Requirement: Same`
- **THEN** merge refuses with a structural diagnostic
- **AND** rerunning with `--force` still refuses

#### Scenario: Idempotent remerge reports current

- **WHEN** every delta operation is an already-applied no-op
- **AND** the target body equals the rebuilt body
- **THEN** merge reports the target `unchanged`
- **AND** no rewrite occurs

### Requirement: Warnings are typed diagnostics with a strict preflight mode

Every preflight merge diagnostic (already-removed names, vacuous
skips, ignored delta `Purpose`, `ScenarioDropped` drops, `ADDED`
overwrite notices) SHALL be a typed diagnostic carrying a stable
code, a human-readable message, and scope-appropriate identity:
the target document path or capability where applicable, plus the
requirement name and (where applicable) scenario name. Multiple
scenario drops SHALL yield one diagnostic per dropped scenario in
deterministic order. The text report SHALL name each diagnostic
code with its identity, and the structured report SHALL carry the
same codes and identity fields; the existing structured `warnings`
string array stays as a compatibility projection of the messages.
Document-level diagnostics (ignored `Purpose`, vacuous skips) carry
the document path and no requirement or scenario identity.
A `--strict` CLI flag and a strict MCP `merge` parameter SHALL
promote every preflight diagnostic to a refusal decided during
planning, before any target write, archive publication, or
namespace retirement — including multi-document merges, where one
strict refusal writes nothing. Retention and status notices
(archives-disabled retention, LFS coverage, successions, drift and
review-gate overrides, stale targets) are not preflight
diagnostics and SHALL NOT trigger strict refusal. `--force` SHALL
NOT bypass strict: when both are present, strict refusal prevails.
Strict refusals SHALL expose the same diagnostic codes and identity
in CLI text and in the structured MCP error, never prose alone.

#### Scenario: Diagnostics carry identity in both reports

- **WHEN** the delta triggers a requirement-scoped warning (e.g. an
  already-removed `REMOVED`, or a scenario drop)
- **THEN** the text report names the diagnostic code and the
  requirement (and scenario, where applicable)
- **AND** the structured report carries the same code and
  identity fields

#### Scenario: Document-level diagnostics carry the document path

- **WHEN** the delta carries a `## Purpose` section the target
  already settles differently
- **THEN** the diagnostic carries the target document path with no
  requirement or scenario identity
- **AND** both the text and structured reports name that path

#### Scenario: Strict promotes a non-scenario preflight warning

- **WHEN** the delta removes `### Requirement: Gone` with no exact
  target match and no near-miss variant
- **AND** strict mode is on
- **THEN** merge refuses during planning instead of warning
- **AND** no target is written

#### Scenario: Archives-disabled retention stays outside strict

- **WHEN** the merge runs with `--strict` and `archives = false`
- **AND** the proposal carries no preflight diagnostic
- **THEN** merge materializes, emits the archives-disabled
  retention notice, and leaves the namespace in place
- **AND** strict does not refuse the retention notice itself

#### Scenario: Force does not bypass strict

- **WHEN** the merge runs with both `--force` and `--strict`
- **AND** the delta drops a scenario as above
- **THEN** merge refuses under strict instead of applying under
  force
- **AND** no target is written

#### Scenario: Strict refusal exposes codes without prose parsing

- **WHEN** strict mode refuses a scenario drop
- **THEN** the CLI text names the `ScenarioDropped` code with the
  requirement and scenario identity
- **AND** the structured MCP error carries the same code and
  identity fields

#### Scenario: No-warning strict success merges

- **WHEN** the merge runs with `--strict`
- **AND** the delta triggers no preflight diagnostic
- **THEN** merge applies and reports normally with no refusal

### Requirement: Delta-grammar diagnostic detail codes

The delta-grammar interpretation registry owns these `detail`
values under the `invalid-content-interpretation` umbrella:
`no-delta-sections`, `empty-section`,
`duplicate-requirement`, `missing-normative-text`,
`missing-scenario`, `empty-scenario`,
`missing-requirements-container`, `duplicate-section-title`,
`stray-heading`, `reserved-section-title`, `incoherent-delta`,
`dangling-address`, and
`empty-document`. Diagnostics for delta-structure and integral
target-grammar violations SHALL carry `code` =
`invalid-content-interpretation` and `detail` from this list.
New detail codes join this registry only via spec delta here.
`empty-document` is owned for delta-grammar documents (delta
specifications and integral target documents under the
openspec-specification interpretation, and integral target
documents under the openspec-design interpretation) only; other
interpretations report absent content as sweep item errors,
never with this registry. `duplicate-section-title` is owned
for openspec-design target and merged-output diagnostics
naming an H2 title that appears more than once.
`incoherent-delta` owns cross-section conflicts, rename cycles,
and unpaired renames in section deltas; `dangling-address` owns
contract-address refusals at validation.
`missing-requirements-container` applies to integral
target documents under main-container semantics (repeated
containers follow the standing target parser); a present
container with zero requirements reports `empty-section`.

#### Scenario: Grammar violation carries its registry detail

- **WHEN** validation reports a requirement with no scenario block
- **THEN** the diagnostic carries `code` =
  `invalid-content-interpretation` and `detail` =
  `missing-scenario`

#### Scenario: Empty durable document carries its registry detail

- **WHEN** the artifacts sweep finds a durable document with no
  authored content
- **THEN** the diagnostic carries `code` =
  `invalid-content-interpretation` and `detail` =
  `empty-document`

#### Scenario: Missing container on a target document

- **WHEN** an integral target document has authored content but
  no `## Requirements` container
- **THEN** the diagnostic carries `code` =
  `invalid-content-interpretation` and `detail` =
  `missing-requirements-container`

#### Scenario: Present empty container on a target document

- **WHEN** an integral target document has a `## Requirements`
  container with zero requirements
- **THEN** the diagnostic carries `detail` = `empty-section`

#### Scenario: Duplicate section title carries its registry detail

- **WHEN** validation or merged-output checking finds two
  `## Decisions` sections in a design target
- **THEN** the diagnostic carries `code` =
  `invalid-content-interpretation` and `detail` =
  `duplicate-section-title` naming the duplicate title
