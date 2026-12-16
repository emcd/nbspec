# Authoring

Authoring uses ordinary `nb` tooling: edit
`proposals/<proposal-id>/summary`, add specification notes under
`proposals/<proposal-id>/specifications/`, and check off work items with
`nb tasks do`.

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
