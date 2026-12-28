<!-- nbspec: change=add-block-addressed-authoring-verbs notebook=nbspec note=proposals/add-block-addressed-authoring-verbs/designs/block_authoring.md hash=sha256:54a281e207bf5dd9114bf9585b9f84026b952d66abb2cba8dbd531f910bec546 -->
# block-authoring

## Context

Differential notes are hand-authored today. An author writing a
specification delta must place full requirement blocks under the
right operation header; an author writing a design delta must
additionally re-head sections from `##` to `####` and shift every
nested heading two levels deeper, then write rename pairs as
FROM:/TO: lines. Existence rules (add only what is absent, modify
only what exists) and coherence rules (no duplicate or
cross-operation names, no rename cycles) are enforced by merge
planning, so mistakes surface at validate or merge time rather
than at the moment of the edit.

The reading side of this problem is solved. `display
differences` addresses documents by rendered tree path and units
by exact name through bound storage formats, with whole-operation
preflight and launch-free coherence. Merge planning already
parses durable targets into unit maps and checks plan coherence
before writing anything. The notebook transaction API can add
notes and replace note bodies under a fingerprint, in one
checkpoint. The brainstorm this design implements is `todos/30`
(2026-12-05), scoped against the shipped surface on 2026-12-28.

## Decisions

**Sequencing.** Authoring verbs land first, alone. The
`propose`/`complete` lifecycle renames, the review-gate rename
they imply, and mandatory summary treatment form a separate
follow-up change so each cutover stays atomic and reviewable.
Operator rulings recorded 2026-12-28 fix the follow-up's shape:
abstract, introduction, and summary are the same document (the
entire summary note), there is no `--abstract` flag, and the
proposal template provides fill-in placeholders. The
seed-text brainstorm in `todos/30` is superseded by that ruling.

**Addressing.** Verbs reuse the shipped display-differences
addressing: `--document` is a rendered proposal-relative tree
path and `--unit` is an exact unit name, required on every verb
(unlike differences, where both narrow an already-selected
proposal). `display differences` output is delta-form text —
for design sections it prints `####` units — so it is not
directly reusable as a target-form body; authors copy from the
durable document or convert heading levels back. Sub-units
(scenarios, nested sections) are never addressed: the unit is
the whole block, matching the differences precedent.

**Body form.** Bodies are target-form — the unit exactly as it
reads in the durable document, header included (the one
exception is REMOVED rationale prose, written under the unit
header the verb supplies) — because that is the form authors
already hold from reading targets. The verb owns delta
encoding: requirement blocks splice verbatim, section blocks
are re-headed and shifted two levels deeper (fenced lines
untouched, via the existing masking). Delta-form input was
rejected: hand-shifting nested headings is precisely the
error-prone step the verbs exist to remove.

**Existence, reservations, and overlap.** Every verb is gated
against the durable target read through the bound format.
Presence checks use exact names (merge addressing); collision
checks use the grammar's folded equivalence, so case/whitespace
variants collide. `edit` rechecks by preserved operation:
ADDED still absent, MODIFIED/REMOVED present, RENAMED source
present and destination absent. A unit with a delta entry
refuses every verb except `edit`; both names of a rename pair
are reserved. Hand-authored plans can coherently overlap
(rename beside ADDED of the source, chained renames), making
an addressed unit ambiguous — verbs refuse naming the
candidates, and recovery is by hand. Changing an entry's
operation or deleting an entry remains a hand edit.

**Exact single-entry effect.** Coherence of the resulting plan
cannot prove the verb did only the intended thing: a remove
rationale containing a second unit header would remove two
units coherently. So each verb parses the plan before and
after splicing and requires the difference to be exactly the
intended entry (operation, name or FROM/TO pair, content)
with every other entry and every unrelated byte unchanged.
Supplied bodies must parse as exactly one complete unit with
balanced fences; rationale text that would parse as further
entries refuses, while fenced lookalikes are inert prose.

**Pre-write checking, no author-time validators.** The verb
splices into an in-memory copy, parses the result, checks the
supplied unit's structural rules, whole-plan coherence, target
addressability of every resulting entry, and the exact-effect
diff, and only then commits one transaction. Refusals
therefore write nothing and create nothing (the guarantee
covers nbspec's own actions; a legitimately launched trusted
parser's own effects are outside it, as on every other
surface). External contract validators deliberately do not
launch at author time: they are the validate/merge gate's
job, and launching them per edit would slow the loop for
errors the structural checks already catch.

**Format-pair preflight is static.** Eligibility of the
(delta-side, target-side) format pair is resolved before any
parser launch or write, mirroring merge planning: external
delta sides refuse (no encoder exists in the protocol);
native section delta plus external target refuses statically;
native requirement delta plus external target proceeds with
existence reads through the granted parser. Tests pin empty
launch logs on every refusal path.

**Source mapping and stale writes.** A `--document` rendered
tree path must map to exactly one original source note (source
names may be underscored, timestamped, or slug-derived — the
rendered mapping is authoritative, and this proposal's own
`authoring_verbs.md` rendering as `authoring-verbs.md` is the
working example). Creation inverts the location template at
the requested stem and refuses non-invertible addresses or
collisions instead of creating a sibling. The splice operates
on the one snapshot read (body plus fingerprint) and commits
bound to that fingerprint: concurrent changes refuse as stale
with no lost update, fragmented bodies refuse, and unrelated
bytes (CRLF, missing final newline) survive exactly. The
no-write guarantee ends at commit; indeterminate commit
outcomes are propagated, never dressed up as rollbacks.

**Body sources.** CLI follows the review precedent:
`--body` literal or `--body-file <path|->`, mutually exclusive,
with a pinned per-verb body/to matrix. MCP takes literal
parameters only, explicit nulls refuse. No editor is launched.

**Descoped.** Display/render/survey evolution: addressed-delta
content already ships as `display differences --unit`;
durable-document display is `todos/41`; render absorption
waits for demonstrated parity in its own change; survey
arguments are superseded by those two.

## Risks / Trade-offs

- External-format authors keep hand-authoring until a future
  protocol encode operation exists. Accepted: the refusal is
  explicit, early, and launch-free, and the reading surfaces
  already treat external formats uniformly.
- The entry state machine makes operation changes manual. An
  author who ADDs and then wants MODIFY territory edits the
  entry in place (contents follow) or hand-edits the note;
  the coherence net still catches mistakes at merge.
- Overlapping hand-authored plans (rename plus ADDED of its
  source) make units ambiguous to every verb. Accepted: the
  refusal names the candidates, hand recovery is one note
  edit, and merge keeps accepting the plan as today.
- Target-form section bodies must parse as exactly one `##`
  unit. A body copied from a whole document with preamble
  prose refuses; the refusal names the mismatch so the fix is
  to trim to the one section.
- Non-invertible creation addresses (a requested rendered
  path no source filename can invert to) refuse; the author
  re-addresses by the rendered form. Existing aliased notes
  remain fully addressable by their rendered paths.
- Five new MCP tools grow the server module toward its line
  cap; implementation may split authoring tool handlers into
  their own module (an implementation detail, not a contract
  change).
