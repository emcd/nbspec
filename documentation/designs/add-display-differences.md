<!-- nbspec: change=add-display-differences notebook=nbspec note=proposals/add-display-differences/designs/add_display_differences.md hash=sha256:44da04645a9bcea17de57b2da64ccfc87b2509f340598b6a981d904cf962a709 -->
# add-display-differences

## Context

`display` today offers `status` (metadata, readiness, work, review,
drift; raw contents only behind `--include-contents`) and
`instructions` (authoring guidance for one proposal part). Neither
reports what a proposal's differential notes actually change: which
units are added, modified, removed, or renamed in which document.
Agents must fetch raw notes and parse storage-format text themselves.

The parsers behind storage formats already produce exactly that
breakdown. `StorageFormat::parse_delta` returns an operation plan
(added/modified units with text, full block text, and nested detail;
removed names; rename pairs) for every format: native Markdown
in-process, external formats through their registered parser
subprocess with structural validation of the result. Merge planning
binds those formats through a preflight (structure storage selection,
registry lookup, user-global trust grant, invocation shape) and then
parses uniformly. Two read surfaces deviate from that uniformity:
`render --diff` applied previews refuse external differential parts
outright, and the survey inventory never launches parsers, reporting
null unit totals and error entries for external-format artifacts
(and for artifacts merely binding a validator). The operator ruling
for this change: that deviation is inconsistent UX, not a safety
property. Surfaces that need a parsed representation bind and parse;
surfaces that need judged content run validators. Counts and diffs
need representations.

## Goals / Non-Goals

Goals:

- A structured, deterministic differential breakdown of a proposal
  on CLI text and MCP structured data, without scraping note text.
- One format-binding discipline shared by `display differences`,
  `render --diff` previews, and survey inventory counting, reusing
  merge preflight semantics instead of per-surface reinvention.
- Generic surface vocabulary: documents, units, operations, nested
  detail. Interpretation-owned names (for example the
  delta-specification interpretation's unit name) are data, never
  flag or key names.

Non-goals:

- No CLI `--json` (deferred to `todos/50`), no durable-document
  display (`todos/41`), no block-addressed authoring verbs
  (`todos/30`).
- No sub-unit selection or addressing: nested units are detail
  inside a unit, never individually selectable.
- No change to `validate` (single, sweeps): native-grammar
  validation and its external-artifact refusals stay as specified.
  Validation is a judgement surface, not a representation surface;
  revisiting it is separate work if ever wanted.
- No validator launches anywhere new: render previews and survey
  counting never run contract validators.

## Decisions

### A differences view under `display`, not a new verb

`nbspec display differences <proposal-id>` plus MCP display
`view: "differences"`. The required-view split already exists;
this is its third view. A new top-level verb (`show`, `extract`)
would duplicate display semantics and add a tenth MCP tool for a
read view over one proposal. The name `differences` matches the
view-noun pattern (`status`, `instructions`) and the differential
mode vocabulary without importing another system's delta terminology
into flags or payload keys. It complements `render --diff` (unified
text of the whole change) rather than replacing it: differences is
the typed breakdown, the diff is the reviewable text.

### Participation is declared, not detected

A rendered document participates when its paired proposal part
declares differential mode and its contract interpretation declares
primary units in the federated registry (today delta-specification
only). This mirrors survey counting identity: interpretation owns
what a primary unit is; mode owns whether the part applies
surgically. Integral documents never appear, even if their text
contains unit-shaped headings, and differential documents under an
interpretation with no primary units are skipped rather than probed
by content sniffing.

### Uniform binding through merge preflight machinery

All three surfaces resolve a document's format the way merge
planning does, per storage side (see the next subsection): each
side's selected driver, when it selects one, must be registered
and the project must hold the user-global trust grant; effective
invocations are validated before any launch. Native (no driver)
needs no grant and parses in-process. Implementationally this means
lifting the currently merge-private registry/trust construction and
`bind_parser` into shared helpers (`operations::helpers` /
`merge_plan`) with refusal reporting adapted per surface, rather
than a third copy of the logic. Coherence runs through the bound
format before parsing (launch-free for every current driver,
matching merge phase one); external parse results arrive already
coherence-validated by the extension bridge. Native-only rules
(declaration diagnostic, structural delta-container target shape)
apply only on the native path, exactly as in merge.

### Side-specific binding; differences parses the delta side only

Merge binding is per storage side, and the read surfaces keep that
shape instead of a single agreed format per document: a side
selecting no driver parses natively, a side selecting a driver uses
that parser with the arguments resolved for that side (the two sides
may select the same driver with different arguments), and refusal
follows only when both sides select different drivers. `render
--diff` previews bind both sides this way, since the applied result
needs the delta parse and the target parse. `display differences`
binds the proposal-part (delta) side only: it breaks down what the
proposal changes without opening or parsing any merge target, so
target-side storage selection is irrelevant to it and a target-side
defect cannot block it.

Launching is automatic on these commands when a participating
document selects an external parser, and the boundary is the grant:
a launched parser is a trusted executable fed document text over
the protocol, not a filesystem sandbox, so the host's no-write
promise covers nbspec's own actions (notebook, repository, scratch)
and makes no claim about the parser's own effects. Nothing launches
when preflight refuses (unregistered, ungranted, or unlaunchable
invocation), and no validator launches on any of these surfaces.

### Failure semantics stay per-surface, binding does not vary

- `display differences`: whole-operation preflight first — every
  participating document's delta-side binding and launch-free
  coherence resolve before the first parser launches, and any
  failure refuses the whole view naming the first failing document
  in rendered order within the failing phase (preflight failures
  are determined across the set before any launch, so a later
  document's preflight failure refuses before an earlier document
  can fail at parse time). `--document` narrows the participating
  set to the named document, so after successful proposal loading
  and render enumeration an unrelated document failing binding,
  coherence, or parsing cannot block a narrowed view (common
  loader failures still can, before selection applies); without
  it, a partial list presented as complete is the hazard the
  refusal prevents.
- `render --diff`: refuses the whole diff (unchanged shape, new
  reasons), with the same whole-operation preflight across every
  participating differential document before the first launch. Applied previews for external parts now run the bound
  parsers against confined target reads with the same
  contract-address and no-overwrite apply rules as merge planning
  for that format; validators, review, drift, and strict policy
  remain unenforced in preview.
- Survey inventory: census semantics retained, as the narrow
  exception to whole-operation preflight (scoped in the
  execution-path requirement this proposal modifies). A kind's
  binding is resolved once per kind before that kind counts; bind failure makes the kind's unit total
  null and each matched document an error entry; parse failure is
  a per-document error entry and nulls the kind total; the survey
  still succeeds. Non-unit-bearing kinds never bind or parse:
  a validator or profile binding alone no longer errors their
  presence rows, because counting presence needs no representation.

External counting uses the bound format's parsed target units
(validated by the bridge), not the opt-in native counter: that
counter exists precisely so census code cannot accidentally launch
a subprocess through a generic parser. The survey now launches
deliberately, per bound artifact kind, only after grant preflight —
the launch is the specified behaviour, not an accident of dispatch.
Native counting keeps the lenient census counter (units in
otherwise-invalid Markdown still count). Successful native
rows are unchanged; a kind total may now go null when a sibling
row errors, where today a partial native total was reported.

### Payload and selection shape

Entries are grouped by rendered document order, then operation
group (added, modified, removed, renamed), parser order within a
group — the `DeltaPlan` order, deterministic without inventing a
flattened index. Entry keys: `document`, `target`, `operation` on
every entry; `unit_name`/`text`/`raw`/`nested_units` for
added/modified; `unit_name` only for removed (the plan format
carries names only there); `from`/`to` for renamed.
`difference_count` counts returned entries, so the invariant
`difference_count == len(differences)` always holds.

Selection: `--document` (exact tree path) and `--unit` (exact unit
name; either side for renames). Exactness mirrors merge addressing;
folded near-misses are authoring typos for `validate` to diagnose,
not silently selected. Ambiguous `--unit` without `--document`
refuses naming candidate documents, and `--document` exists as the
disambiguator, so every refusal is recoverable. Unknown document or
unit refuses naming the value, following the instructions view's
unknown-part precedent. No positional index: names are the stable
identity agents already use.

Trimming is one orthogonal flag, `--names-only`, dropping
text/raw/nested detail. There is no nested-toggle: nested units
are content detail inside a unit (scenarios inside a requirement
in today's grammar), and hiding only their structured list while
`raw` still contains them would be a meaningless knob. OpenSpec's
four overlapping show flags (`--deltas-only`, `--requirements-only`,
`--requirements`, `--no-scenarios`) name one system's concepts and
interact; nbspec ships the two orthogonal ideas (select one unit;
omit bodies) under generic names.

### Requirement and scenario renames (disclosed)

- Requirement "Display splits into status and instructions views"
  is renamed via RENAMED to "Display splits into status,
  instructions, and differences views"; its existing scenario
  titles are preserved verbatim in the MODIFIED block.
- Scenario "External-parser differential refuses the diff" is
  intentionally replaced by "External-parser differential applies
  through its bound parser" plus an unbound-refusal scenario.
- Scenario "Unreadable and external documents are error entries
  excluded from counts" keeps its title; its terms now cover
  unreadable and unbound documents, with bound external documents
  counted. No other existing scenario titles change.

## Risks / Trade-offs

- [Risk] Survey now launches registered parsers during a read-only
  census: a slow or hostile registered parser slows every survey.
  -> Mitigation: launches require registration plus the user-global
  grant (the same trust basis as merge); binding resolves once per
  kind; unbound kinds launch nothing. Parser subprocess protocol
  unchanged.
- [Risk] A broken external parser now breaks `render --diff` and
  `display differences` for proposals that previously rendered
  textually. -> Accepted: those surfaces already special-cased
  external formats (refusal or absence); uniform parsing replaces
  special cases with one failure mode naming the document.
- [Risk] External counting is stricter than native counting
  (bridge-validated spans/duplicates vs lenient Markdown census).
  -> Accepted and specified: native rows unchanged; external rows
  count exactly what a validated parse returns, else error rows.
- [Risk] `validate artifacts` still refuses external artifacts, so
  survey can count a document validate cannot check. -> Accepted
  as scope boundary (see Non-goals); census rows already diverged
  from validation outcomes for native documents.

## Migration Plan

Pre-1.0, no compatibility paths: the three surfaces change
behaviour in one release-bound change. `render --diff` stops
refusing granted external differentials; survey stops reporting
null totals and validator/profile error rows for bound or
presence-kind artifacts; MCP gains view-gated parameters with the
usual refuse-elsewhere matrix. Documentation updates land in the
same change (usage display/render/survey, agents guidance). No data
migration: no persisted formats change.

## Open Questions

- None blocking. Survey kind totals go null when any matched
  document in a unit-bearing kind errors (rather than summing the
  counted subset — an honest null over a partial total presented
  as complete, mirroring the differences/render refusal stance
  inside census semantics). The mixed-row, zero-launch, per-kind
  isolation, and empty-kind boundaries are pinned as scenarios in
  the specification deltas of this proposal.
