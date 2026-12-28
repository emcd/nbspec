# Authoring

Authoring uses ordinary `nb` tooling: edit
`proposals/<proposal-id>/summary`, add specification notes under
`proposals/<proposal-id>/specifications/`, and check off work items with
`nb tasks do`. For differential entries, prefer the
block-addressed authoring verbs (`nbspec add|modify|remove|rename|edit`),
which encode the delta form and check existence and coherence
before writing — see [Authoring verbs](authoring-verbs.md).
Hand-authoring the delta notes described below remains fully
supported.

Under the shipped default structure, two naming conventions are
load-bearing. Root artifact notes resolve by full filename, so their
H1 titles are *not* selector-critical — human-readable titles are
safe there. Document notes under `specifications/` and `designs/`
materialize to targets derived from their filenames (timestamp
filenames from `nb add` materialize to a kebab-case slug of the H1
title), so give document notes meaningful filenames or titles at
authoring time. Custom structures may resolve note locations and
targets differently; their bindings are authoritative.

Merge refuses while work items remain unchecked (override with
`--force`, loudly). Tasks that complete *at* merge — sign-off-shaped
items — therefore do not belong in the work checklist: the review
verdict is the sign-off mechanism. Record follow-ups in the
notebook's todo system, not as parked work items.

Specifications are differential-only (breaking change): every
specifications note must declare operations (`## ADDED` /
`MODIFIED` / `REMOVED` / `RENAMED Requirements`). A new
specification is an `ADDED` differential against an absent target —
its added blocks become the initial content. A plain note with no
operation declaration is an authoring error: `validate` reports it
and `merge` refuses it (no target, no archive, no retirement). A
declared differential with no effective operations still warns and
skips without refusing.

Designs are differential too, addressed by H2 section: a design
note declares operations with `## ADDED` / `MODIFIED` / `REMOVED` /
`RENAMED Sections`, and each unit is a `#### <section title>` block
(re-headed to `##` on apply; nested headings inside a unit are
written two levels deeper than in the target document and shifted
back on apply). A new design document is built from its ADDED
sections against an absent target, and a successor proposal edits
an existing design document surgically. Whole documents must carry
the required `Context` and `Decisions` sections — enforced on
merged outputs and durable targets, never on partial deltas.
