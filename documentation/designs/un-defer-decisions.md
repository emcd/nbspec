<!-- nbspec: change=un-defer-decisions notebook=nbspec note=proposals/un-defer-decisions/designs/un_defer_decisions.md hash=sha256:fe6dca83acfbb3cc0d72869d4c1c2e151d8f987e503e2995d38d18f5345b6900 -->
# un-defer-decisions

# Un-defer decisions in the default structure

## Context

Option A taxonomy (operator + Specificator,
`home:artifacts/specificator/3`): `specifications/` is What/Shall
(differential), `designs/` is How (living architecture), and
`decisions/` is Why/Why-Not — durable hot-stove rulings,
proposal-gated, reversed by supersession. The shipped default
structure already carries the decisions artifact, contract
(`decision-record` interpretation), proposal part, and storage
location; only the instruction stub ("do not author") and the
absence of declared required sections keep the class unusable as
documented guidance. The structural-check loop already enforces
`arguments.require` H2 sections for every authored paired document
(summary precedent: `Why`, `What Changes`), and the registry
diagnostic details (`missing-required-section`,
`empty-required-section`) already exist. No new machinery is
needed.

## Goals / Non-Goals

- Goals: replace the stub with ADR guidance; declare the five ADR
  sections as contract-required; align specification and usage
  wording; pin behavior with tests.
- Non-goals: designs integral-to-differential (a heading-addressed
  grammar project, separate proposal); a mandated numeric ADR
  filename scheme; survey/spec-inventory surfaces, which follow
  and will enumerate decisions as a kind once authorable.

## Decisions

- **Contract require, not instruction-only.** Listing the sections
  in prose guidance without `arguments.require` would leave
  incomplete ADRs valid. Declaring them reuses the existing
  fail-closed diagnostics and matches the summary contract.
  Enforcement sits in proposal validation only: the artifacts
  sweep is presence-only for native integral records and merge
  materializes integral content without rerunning section checks,
  so a record edited after validation is not rechecked — the same
  boundary every contract-required section already has.
- **Integral mode stays.** Supersede-by-new-file plus a Status
  section fits whole-file materialization; surgical apply would
  invite editing accepted rationale in place, which the taxonomy
  forbids. Reversal guidance (new record, prior marked superseded)
  lives in the instruction, not in new enforcement machinery.
- **Boundary guidance in the instruction.** Cross-cutting durable
  rulings go to `decisions/`; choices local to one design stay in
  that design note's Decisions section. This boundary is guidance:
  the framework cannot prove a choice's blast radius.
- **No NNN- numbering mandate.** Artifact ids are already
  kebab-normalized stems; a numeric prefix scheme is a fleet
  convention adopters may follow, not a framework rule to enforce.

## Risks / Trade-offs

- In-flight decision notes lacking a required section fail
  proposal validation by name on upgrade (already-merged durable
  records are not rechecked: artifact sweeps are presence-only
  and merge does not rerun section checks). Intended pre-1.0 break: the
  diagnostic names the remedy, and no shipped in-repo
  `documentation/decisions/` documents exist to restamp.
- Fleet notebooks already materializing decisions produced
  free-form records; their authors now get the ADR template and
  section refusals. That is the point of the change, but rollout
  communication belongs with the release notes, not this change.

## Migration Plan

None for this repository. Adopters restamp or complete in-flight
decision notes when validation names a missing section.

## Open Questions

None blocking. Whether a future decisions differential grammar is
ever wanted is deferred with the designs grammar question.
