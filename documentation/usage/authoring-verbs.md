# Authoring verbs

Five block-addressed verbs create and edit differential entries
in a proposal instead of hand-encoding delta notes: `add`,
`modify`, `remove`, `rename`, and `edit`. Each takes the
proposal id, `--document <tree-path>` (the rendered
proposal-relative path, the same addressing
`display differences --document` accepts), and `--unit
<exact-name>`:

```sh
nbspec add add-foo --document specifications/widget.md \
  --unit "Widget retries" --body-file /tmp/requirement.md
nbspec modify add-foo --document designs/widget.md \
  --unit "Config loading" --body-file /tmp/section.md
nbspec remove add-foo --document specifications/widget.md \
  --unit "Legacy mode" --body "Superseded by the new mode."
nbspec rename add-foo --document specifications/widget.md \
  --unit "Old name" --to "New name"
nbspec edit add-foo --document specifications/widget.md \
  --unit "Widget retries" --body-file /tmp/requirement-v2.md
```

**Bodies are target-form**: the full unit exactly as it reads
in the durable document, header included (`### Requirement:
<name>`; `## <title>` for design sections). The verb encodes
the delta form itself — including the two-level heading shift
for design sections — so `display differences` output
(delta-form `####` units) is not directly acceptable as a
section body; copy from the durable document or convert
heading levels back. CLI bodies come from `--body` or
`--body-file <path|->` (mutually exclusive); MCP tools take a
literal `body` string.

**Existence rules** gate every verb against the durable
target: `add` requires the unit absent; `modify`, `remove`,
and `rename` require it present; `rename` also requires the
destination absent. A unit that already has a delta entry
refuses every verb except `edit`, which replaces that entry's
contents in place (preserving its operation; a renamed entry
is edited with `--to`). Changing an entry's operation or
deleting an entry remains a hand edit.

**Checks run before writing.** Each verb computes the
resulting note in memory and verifies target existence,
structural unit rules, plan coherence, target addressability,
and that the parsed change is exactly the intended single
entry with all other entries and bytes untouched. A refusal
writes nothing on nbspec's side and creates no note.
Contract validators never launch at author time; `validate`
and `merge` re-verify as usual. Writes go through one
notebook transaction bound to the snapshot read (revision
plus body fingerprint), so a concurrent change refuses as
stale instead of losing updates.

**Refusals to know about:** integral parts (summary,
decisions) are not differential and refuse; delta documents
bound to external storage formats refuse (hand-author those);
a native section delta over an external target refuses
statically before any parser launches, while a requirement
document with an external target reads existence through the
granted parser. Non-invertible creation addresses (paths no
source note can render to) refuse naming the rendered form.

MCP: one tool per verb (`add`, `modify`, `remove`, `rename`,
`edit`), parameters mirroring the CLI flags; explicit nulls
refuse as untyped.
