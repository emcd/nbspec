<!-- nbspec: change=add-designs-grammar notebook=nbspec note=proposals/add-designs-grammar/designs/add_designs_grammar.md hash=sha256:c398ab896ab3dca914b2f7aac47d3dc3f640d5acbde0b588251aa55fe8817588 -->
# add-designs-grammar

## Context

Designs are the only shipped kind that cannot evolve. Every proposal
writes a new whole integral design note, materialized once to
`documentation/designs/<proposal-id>.md` and never edited again, so
living architecture knowledge freezes at proposal time and a
successor proposal cannot surgically revise the design document it
supersedes in part. The settled taxonomy (Specificator Option A) is
specifications = What (differential contracts), designs = How
(living architecture), decisions = Why (integral hot-stove records)
— but only specifications actually live differentially. The visible
pressure symptom is square-peg authoring: teams lawyering design
prose into requirement/Gherkin shape because that is the only
surgical grammar available (ideas/12).

Two naming debts ride along. The shipped spec interpretation is
called `delta-specification`, naming the proposal-side role even
though the contract binds both sides and the durable target is no
delta. The designs interpretation `design-note` names neither its
grammar nor its occupant. Both are routing keys in validation and
the interpretation registry, so the names are load-bearing data,
not comments.

## Goals / Non-Goals

Goals:

- Successor proposals surgically edit living design documents at
  H2-section granularity (add/modify/remove/rename sections), and a
  new design document is built from ADDED sections against an
  absent target — the same lifecycle specifications already have.
- Shipped interpretation names describe the grammar occupants:
  `openspec-specification` and `openspec-design`.
- Validation stays light: standard headings enforced structurally,
  no Gherkin-like language for designs, no external validator
  shipped or required.

Non-goals:

- No change to decisions (integral hot-stove records stay integral)
  or to the summary part.
- No block-addressed authoring verbs (`todos/30` follows this
  grammar); no data-models grammar or validator (tracked in
  `todos/51` for discussion with Specificator and Chief Ontologist).
- No compatibility path for retired interpretation names or for
  integral design notes under the new default (pre-1.0 data fix).

## Decisions

### Flip the default designs part to differential mode

The default structure's designs part becomes differential under the
renamed `openspec-design` interpretation. Mode remains declared per
part, so custom structures may keep integral designs untouched; the
flip is a default-structure (product detail) change, which pre-1.0
has always allowed. In-flight proposal design notes authored
integral must be re-authored as section deltas before merge under
the new default — including this proposal's own design note, which
is authored directly in section-delta format so it materializes
correctly under the new binary (the base binary's preview preserves
the literal operation headings, as integral rendering).

### Rename the shipped interpretations

`delta-specification` becomes `openspec-specification` (standard
headings plus lightweight Gherkin-style scenario validation, as
today) and `design-note` becomes `openspec-design` (standard H2
sections). The registry seeds become `openspec-specification` ->
requirement and `openspec-design` -> section, so survey counting
and display-differences participation pick designs up with no
surface changes beyond the unit name. Old names retire: a custom
structure still naming them gets no grammar routing (generic
structural checks only), which is the visible fail-closed outcome;
renaming in the structure file is the migration.

### H2 sections are the units; delta units are H4 blocks

Target decomposition: H1 title, verbatim preamble up to the first
H2, then one unit per H2 section (title is the address, body runs
to the next H2; H3 subsections inside are nested detail, parsed as
nested units for display/counting surfaces). Duplicate H2 titles
make addressing ambiguous and refuse at apply time, exactly as
duplicate requirement names do; census counting still counts them.

Delta notes cannot head units at H2 because the operation headers
are H2. Units inside `## ADDED|MODIFIED|REMOVED|RENAMED Sections`
are therefore `#### <section title>` blocks. Boundaries are
encoding rules, not heuristics: the parser splits units only on
exact four-hash lines, nested body headings are written shifted
two levels deeper than their target form (`###` becomes `#####`,
`####` becomes `######`), apply shifts body headings back while
reheading the unit line to `##`, and unmasked `#`/`##`/`###` lines
inside a unit body refuse as stray lines (fenced lookalikes stay
prose). Titles naming an operation header refuse on add/rename
so no valid plan can create an unsupported target.
Rename pairs use the same labeled form as requirements:
a `FROM:` line then a `TO:` line, each carrying a `####` title.
Coherence (duplicate operation sections, duplicates within a
section, cross-section conflicts, unpaired renames, cycles) reuses
the existing plan-coherence checks over the same plan shape.

### Grammar selection is interpretation-aware, format-owned

`StorageFormat::parse_delta` takes content only, by design: formats
own syntax, interpretations own meaning. With no driver selected
the operation layer therefore chooses the native format
implementation by contract interpretation — `openspec-specification`
keeps today's requirement grammar, `openspec-design` selects a new
native section grammar implementing the same trait (its
`format_name` distinguishes it where container/native checks branch).
Selected external drivers are unchanged: the driver owns its
grammar, and the extension bridge's launch-free coherence delegate
remains as-is (vacuous for section headers, with plan coherence
enforced on the returned plan). Mode sniffing is not introduced:
planning still keys off declared mode; interpretation only picks
which native grammar a Markdown document parses under, the same
place validation routing already keys off interpretation today.

Declaration diagnostics move behind a trait default: both native
grammars report their own undeclared-differential diagnostic
(no operation headers present); external formats keep declaring
through parse results, and merge's native-only gate becomes the
trait call. Fresh-document build for sections differs from
requirements: title plus preserved preamble, then ADDED sections
reheaded in delta order with no container heading. The legacy
unsupported-target-shape refusal gains its section twin: a native
design target carrying `## ADDED Sections` as a content section
refuses before interpretation, like the requirements container.

### Validation is structural only, routed by interpretation

The `openspec-design` contract requires `Context` and `Decisions`
H2 sections. Enforcement points mirror specifications: authored
integral design documents (custom structures) get the existing
generic required-section checks; differential design notes get
section-delta grammar checks (declaration, coherence, contract
addresses) instead of whole-document section presence; durable
design targets in the artifacts sweep get section target checks
(H1, required sections present and non-empty, duplicate titles).
No validator is shipped for designs and none is required;
deep semantic validation is out of scope by operator ruling.

Corpus conformance: 14 of 17 landed designs carry both required
sections. The three that do not (`mcp-server-design`,
`two-layer-vocabulary`, `verdict-model`) are restamped in this
change by lifting existing prose under the missing headings (no
new prose invented) and re-stamping provenance, so the artifacts
sweep is green on the corpus without grandfathering exceptions.

## Risks / Trade-offs

- [Risk] Interpretation-aware native format selection couples the
  operation layer to interpretation names. -> Mitigation: selection
  is a two-name match at the same sites that already route
  validation by interpretation; external drivers bypass it entirely.
- [Risk] H4 delta units look odd in rendered notes. -> Mitigation:
  the level is forced by H2-addressed targets (same-level units
  would collide with operation headers and nested H3 bodies);
  instructions in the default structure teach the form.
- [Risk] Restamping three historical designs rewrites landed
  records. -> Mitigation: lift-only edits (existing prose under new
  headings, no invented content), provenance re-stamped in the
  same commit so drift detection stays honest afterwards.
- [Risk] In-flight fleet proposals with integral design notes fail
  merge under the new default. -> Accepted pre-1.0: migration is
  re-authoring the design note as section deltas; the declaration
  diagnostic names the problem.

## Migration Plan

Land in one change: renames and registry/routing updates, section
grammar + surgical apply, default-structure flip with required
sections, corpus restamps, usage/agent guidance. No compatibility
shims: old interpretation names stop routing, integral design notes
under the new default refuse as undeclared differentials at merge
(validation diagnoses them earlier). Custom structures opting to
keep integral designs by declaring integral mode are unaffected.

## Open Questions

- None blocking authoring. The judgement call most worth reviewer
  attention: required sections are exactly `Context` and
  `Decisions` after the corpus census (Migration Plan appears in
  only 9 of 17 landed designs, Open Questions in 10) — the
  instruction still recommends the fuller standard heading set
  without enforcing all of it.
