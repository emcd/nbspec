<!-- nbspec: change=rename-change-terminology notebook=nbspec note=proposals/rename-change-terminology/designs/terminology-rename.md hash=sha256:4e3b8b035ea3762adfab77a9f66def0619c77952643d7f1fda555c3a9ffe73d0 -->
# terminology-rename

# Terminology rename to proposal

## Context

The settled model (operator, 2026-12-15): a proposal is the
collection under proposals/<proposal-id>/; OpenSpec's proposal
document is our summary part; a change is each delta entry.
Surfaces drifted: new display/validate subcommands already say
proposal-id while code, payloads, filenames, and spec prose say
change. Reference counts at proposal time: 422 change_id uses
in src, 166 in tests, 35 change-id literals in specs/docs.

## Goals / Non-Goals

Goals: one spelling everywhere the collection surfaces
(identifiers, payloads, files, structure data, spec prose);
fail-closed behavior for unmigrated notebook data; survey and
extraction born on the new terms afterward.

Non-goals: verb renames (todos/30); renaming internal Rust
types/modules whose names are not surface (ChangeError,
validate_change, worknotes); changing the OpenSpec interchange
tree format (proposal.md there is an external contract);
compatibility paths or dual acceptance anywhere.

## Decisions

- Full sweep in one proposal, including specification prose,
  generated block-by-block from the current specs with
  verb-use protections (body changes, breaking changes,
  hash changes, COMMITTED changes). Scenario titles are
  preserved except where the title itself contains renamed
  terminology (work note -> tasks note titles); those renames
  are intentional and disclosed at merge. One requirement
  title is the exception: `Complete-change diff from render`
  keeps its baseline title (prose swept) because the RENAMED
  pair parser trims the trailing backtick and cannot bind
  that name — verified by applied diff preview showing the
  title as context with prose replaced in place.
- Meta JSON fields rename with the file: change_id ->
  proposal_id, meta_version -> record_version, schema ->
  structure. The parser accepts only the RECORD form; an
  unmigrated namespace fails closed naming RECORD.md.
- Default structure renames coherently: class-ids proposal ->
  summary, contract proposal-contract -> summary-contract,
  interpretation proposal -> summary. No code dispatch depends
  on the old interpretation string (verified by grep).
- Archive entry names follow the notes (RECORD.md,
  tasks.todo.md inside snapshots); already-published archives
  are historical records and are not rewritten.
- Fleet migration is mechanical data restamping per notebook:
  rename meta.md to RECORD.md (rewrite JSON keys),
  proposal.md to summary.md, work.todo.md to tasks.todo.md
  (title to tasks). This notebook has no live proposals, so
  its only live namespace is this proposal itself, which
  migrates mid-change (below); other notebooks are restamped
  by the operator with the same moves.
- Historical formats stay recognizable where they are
  persisted history, never live input: retired-archive
  lookup validates an archive under its own layout
  (historical meta.md snapshot or new RECORD.md, exactly
  one) and reports already-merged only when no live
  namespace remains; a historical archive with a live
  namespace refuses without effects (pending retirements
  complete under the pre-rename binary before migration).
  New-format resume keeps the byte-identical rebuilt-tarball
  invariant unchanged. Live namespace loads accept only the
  new layout, and the provenance header token stays
  `change=` on disk; only Rust field names move.
- Checklist identity carries across migration by resolution,
  not by filename assumption: the prior effective checklist
  (canonical, else the unique exact-title work fallback) is
  retitled to the tasks identity with checked state preserved
  before the namespace faces merges again; ambiguity or
  collision refuses the migration step. A still-`work`-titled
  root todo beside RECORD.md is a mixed layout and refuses
  at load, so the fallback can never vanish from the gate.
- Self-hosted cutover sequence for this proposal: implement
  against the old-layout namespace, migrate this namespace to
  the new layout (rendered summary path changes the
  aggregate), obtain fresh proposal and implementation
  verdicts against the new aggregate (earlier verdicts remain
  as stale history, never rewritten), then materialize with
  the new binary.
- Mixed layouts fail closed at load: RECORD.md present
  alongside any old-layout file (meta.md, work.todo.md, or
  the summary note under its old name), or both layouts'
  files for one note, refuses naming the mixture — so a
  partially migrated unchecked tasks note can never read as
  verified absence. Old layout alone refuses naming
  RECORD.md migration.

## Risks / Trade-offs

- Unmigrated fleet notebooks stop working until restamped.
  That is the intended fail-closed posture, but the operator
  should restamp before upgrading fleet-wide.
- Prose sweep judgment calls (collection vs verb vs delta
  senses) are the reviewable risk; generation guards verb
  phrases and the diff preview is the review surface.
- Internal names left behind (ChangeError, worknotes) mean
  the codebase keeps change vocabulary internally; accepted
  as non-surface, revisit only if a later surface exposes them.

## Migration Plan

Restamp steps per notebook (operator-run, mechanical): in each
live proposals/<id>/ namespace rename meta.md to RECORD.md and
rewrite its JSON keys (proposal_id, record_version,
structure), rename proposal.md to summary.md, rename
work.todo.md to tasks.todo.md and retitle it tasks. No
dual-acceptance period.

## Open Questions

None blocking. Whether internal type names follow in a later
cosmetic pass is deferred by the boundary above.

