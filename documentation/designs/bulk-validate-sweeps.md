<!-- nbspec: change=add-bulk-validate notebook=nbspec note=proposals/add-bulk-validate/designs/bulk-validate-sweeps.md hash=sha256:b6ea0265a22291df09c0b307c335f9066652686d9cff35c2e3aa4438b8c8ceae -->
# bulk-validate-sweeps

# Bulk validate sweeps

## Context

validate checks exactly one change namespace. There is no sweep
across the notebook, and no validation of the durable artifact
corpus at all: a broken in-flight change or a malformed durable
specification surfaces only when something builds on it. The
per-change machinery (load_change_context + validate_change,
typed diagnostics) is complete; what is missing is enumeration,
rollup, and target grammar application to integral documents.

## Goals / Non-Goals

Goals: validate proposals (sweep), validate artifacts (sweep),
bare validate as both, one change (today behavior, new spelling);
deterministic reporting with totals; MCP parity with a target
parameter; per-item failure isolation.

Non-goals: strict promotion inside validate (merge-time gate
stays); running external validators from the artifacts sweep;
survey/dashboard presentation (todos/25); TTY styling
(todos/40); a --all flag or required options.

## Decisions

- Subcommand grammar mirroring the display split: proposal
  (singular, one change), proposals (sweep), artifacts (sweep),
  bare validate sweeps both collections. Per-change verbs keep
  required targets because their output is undefined without
  one; validate is the recorded exception because its
  targetless meaning is the whole collection. The positional-only
  form is removed (breaking, no compatibility path).
- Continue-on-failure sweeps. Load failures (meta parse,
  structure resolution) become failed items carrying error text;
  validation failures carry diagnostics. Totals decide the exit
  status. Ordering is deterministic: change-id order, then path
  order, proposals before artifacts in the combined sweep.
- Artifacts enumeration from the configured structure only
  (general.toml schema, else the embedded default): each
  artifact storage location contributes its directory listing
  matching the location filename pattern; reads are confined to
  the project root; missing directories contribute zero items.
  Multiple structures are not swept in v1. Enumeration fails
  closed: {proposal-id} locations, unreadable directories,
  non-file or escaping matches, and multi-binding overlaps each
  become failed enumeration entries (never a silent zero), while
  absent directories and location-less artifacts contribute
  zero by definition; structure load failure is a hard error
  before any report. Proposal candidates are selected by
  directory name before meta load, so malformed meta is a failed
  item, never absence.
- Integral target grammar reuses the delta grammar rules on
  target blocks: exactly the requirements container, at least
  one requirement, normative text, and a scenario per
  requirement for delta-specification interpretations; authored-
  content presence for other native interpretations. Two new
  registry details cover the target-only shapes:
  missing-requirements-container and empty-document.
- Target grammar edge cases follow standing merge semantics:
  repeated Requirements containers parse as the merge path
  parses them; missing container, present empty container, and
  no authored content carry distinct stable details
  (missing-requirements-container, empty-section,
  empty-document — the last scoped to the delta-grammar
  interpretation). Presence-only interpretations report absent
  content as item errors, and unreadable or non-UTF-8 documents
  are error items, never grammar diagnostics. Artifacts whose
  storage requires an external parser fail closed exactly like
  external-validator artifacts, even with no validator bound.
- External-validator artifacts fail closed as items. Launching
  validators from a sweep would need grant/policy decisions the
  sweep does not make; silently passing them would lie. The
  explicit error keeps the gap visible until a later change
  defines sweep-time validator execution.
- Reporting reuses existing shapes: single-proposal text and
  payload unchanged; sweep failure prints its report verbatim
  (no Error banner, matching the Invalid convention) and the
  MCP tool returns valid:false structured data rather than a
  protocol error, mirroring single-change validation.
- MCP target matrix via the presence type: target proposal
  requires change_id; change_id with proposals, artifacts, or
  omitted target refuses (omitted target runs both sweeps only
  when change_id is also omitted); explicit nulls refuse as
  untyped. Migration for existing callers: a bare
  {"change_id": "add-foo"} call refuses; the equivalent is
  {"target": "proposal", "change_id": "add-foo"}.

## Risks / Trade-offs

- The validate spelling break churns scripts and agent prompts;
  accepted pre-1.0 with docs updated in the same change.
- Artifacts sweep on the default structure mostly exercises
  specifications; designs/decisions get only presence checks in
  v1, which is honest but shallow until their interpretation
  grammars deepen.
- Custom structures binding external validators will show
  failed artifact items until a later change defines sweep-time
  execution; the error text states this rather than hiding it.

## Migration Plan

No migration machinery and no compatibility paths. Callers move
from validate <id> to validate proposal <id>. Sweeps need no
configuration change.

## Open Questions

None blocking. Whether bare validate should also validate the
archive corpus is explicitly out of scope; archives are records,
not live documents.

