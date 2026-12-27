<!-- nbspec: change=add-section-manifests notebook=nbspec note=proposals/add-section-manifests/designs/two_layer_vocabulary.md hash=sha256:7a7fcf1be68242e206b24713e97d4596bdf8d2caa2fc987c3a46baadf6b6a464 -->
# Two-layer vocabulary

## Context

The trait answers "how are bytes parsed". Configuration answers "what does a document mean, what may change it, where both sides live, who checks it". Specifics — which interpretations, which validators, which section lists, which templates — answer "what ships". Mixing the third question into the first two bakes product decisions into architecture: every new interpretation would then read as an architecture change. The framework must be reviewable, testable, and mergeable with no shipped occupant beyond what parity already requires.

## What lives where

- Framework (this proposal): vocabulary, structures-as-binder, contracts as entities, placeholders, gate and refusal semantics, config boundary, trust layering, kebab-case, code rename.
- Follow-up small proposals (design-heavy, minimal spec deltas each): individual content contracts and their validators, templates, the block-addressed verb surface, second-storage backends. Each adheres to the framework interfaces exactly as a third-party extension would.

## Decisions

Framework first, specifics later: the framework must be
reviewable, testable, and mergeable with no shipped occupant
beyond what parity already requires (see Context); specifics
ship as follow-ups per What lives where.

## Alternatives considered

- **Special-case designs in the planner.** Rejected: N special cases for N interpretations, each with its own refusal semantics to review.
- **Stretch the single grammar.** Rejected: forces non-specification content into Requirement / Scenario shapes it does not have, and corrupts the specification contract by generalization.
- **Extend schema artifacts in place.** Rejected in favor of the morph: parallel fields on a Greek-named file preserve the naming problem and the underscore legacy; replacement is cheaper than coexistence because nothing was ever deployed.
- **Ship first contracts in this change.** Rejected: names and behaviors of shipped occupants do not belong in framework specifications; the proving tests use a bounded fixture interpretation instead of a shipped backend.

## Consequences

- Schemata goes away; structures, templates-as-files, and the two registries take its place with kebab-case keys throughout.
- The placeholder substituter is intentionally small; anyone proposing conditionals must bring the use case.
- The verb surface (todos/30) builds on bound addresses; it cannot start until structures land.
- No migration machinery ships, by decision: pre-1.0 software breaks sharply rather than carrying backwards-compatibility debt. Persisted notebook record formats are unaltered by this change.

## Supersession note (narrative, non-normative)

This change supersedes the schemata feature (the `schema.toml` workflow-schema mechanism from the foundation change): artifact inventory, dependencies, omissible flag, target mapping, and authoring instruction move into structure declarations, and schemata goes away with no migration and no version bump. This note lives here and in the proposal because supersession is historical context — the specification deliberately contains no reference to schemata, so that a future reader applying the merged docs never meets a dangling pointer.

## reviews/68 fold-in (proposal REVISE)

Three blockers, all spec-clarity, no philosophy disputes: (1) day-one default carry-forward plus persisted schema-name handling, stated as behavior with no migration machinery; (2) an authoritative structural plain/delta discriminator before parsing, with side pairing, destination address spaces, validator ownership, and the empty-delta and mixed no-effect cases; (3) native vs invocation-arg config mechanism with precedence, grant-gated executable selection, and late-trust-loss zero-launch. Template files clarified as out of slice (binding field exists, resolution deferred). Proving tests stay bounded-fixture, normal merge path, no new isolation subsystem.

## Single execution path (operator decision, reviews/74 wording)

Built-in structural checks need no grant. Every external validator uses the same subprocess protocol. Preflight resolves all bindings and snapshots the user-global grant for the canonical project identity before any extension launch. The snapshot governs that run; live revocation is deferred. No invocation tuples are stored or compared.

## Reference sketch

The operator's worked example lives at [[nbspec:ideas/13]] ("Structures"): artifact classes with `class-id` / `source` / `contract`, storage blocks with medium, location, and profile, proposal parts with mode and template, contracts with validator arguments, and storage profiles with drivers. The draft above converges toward that sketch; where they differ (explicit interpretation field, explicit mode over implied archive-only, per-contract severity), the draft states the reason. Reviewers reading the sketch as intent and the draft as binding will find them consistent.

## reviews/69 fold-in (second REVISE)

- Plain materialization pinned: whole-section has two planned outcomes (materialize with location, archive-only without); existing plain durable docs keep working unchanged. The revision forbids unplanned writes, not writing targets.
- Pairing requires one shared contract; merged-output validation is owned by the artifact side. Native structural checks distinguished from external content validators; strict promotion never demotes.
- Precedence pinned: per-project over user-global, explicit over defaults, grants per-project only. Denied override at preflight (config error, zero launch); trust snapshotted once per run, live revocation deferred (operator ceiling: no further trust machinery without explicit approval).
- Table spelling settled: `[[proposal-parts]]`, kebab-case keys, `validators.toml` + `storage-drivers.toml`. Template files out of slice. The sketch (ideas/13) remains intent, not semantics.

## reviews/70 fold-in (bounded exit)

- Contradiction removed: carried-not-applied governs entries without targets (archive-only); planned writes proceed normally. Archive-only bindings pinned; default parity proven with built-in checks only.
- Address source is the binding; the artifact side is the single destination owner. Invalid late bindings refuse with no target, archive, or retirement effects.
- Precedence pinned; post-launch trust loss replaced by preflight snapshot (live revocation deferred per operator ceiling). Table spelling settled; sketch remains intent, not semantics.

## reviews/71 fold-in (third REVISE, narrowing)

- Structural-only contracts: a contract binds validation with or without a subprocess — native structural checks need no grant and no launch. The locationless, unpaired default summary is the canonical structural-only case.
- Locations vs addresses split: bindings resolve file paths; contracts resolve block addresses. Neither side names the other side's paths.
- Late-binding refusal is change-wide: an earlier-valid pairing gone bad refuses the whole change (no targets, no publication, no retirement).
- Authority pinned per-project (selection and args); registries list only. Denied override is a preflight outcome, testable before any launch. Template references checked for form, resolution deferred.
 

## reviews/74 fold-in (paste-ready replacements applied verbatim)

Applied verbatim where given: execution-path paragraph and ungranted-project scenario; TOML trust sentence; scenario retitle; generic untrusted-override rewording; late-binding bullets; archive-only outcome; contract-that-names-an-external-validator; proposal contract/boundary/template bullets; this single-execution-path paragraph. Earlier fold-in notes mentioning terminate-and-discard are superseded by the snapshot model and retained as history only. Template references: form-checked now, lookup deferred.