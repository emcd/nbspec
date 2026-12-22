# Display

`display` takes a required view subcommand.

**Status view**: metadata, artifact readiness against the structure
dependency graph, work checklist progress, review state, and
merge-target drift. `--include-contents` additionally includes
artifact note contents and folder listings.

**Instructions view**: prints the authoring instruction declared
for one proposal part in the change's resolved structure — the
guidance for what that part should contain. The part is selected
by proposal-part class-id; unknown ids refuse. A part with no
paired artifact prints an explicit no-instruction notice.

**Differences view**: reports the proposal's differential
breakdown — per participating document (differential mode whose
contract interpretation declares primary units), the added,
modified, removed, and renamed units its bound storage format
parses, with unit text, full unit text, and nested-unit detail.
`--document <tree-path>` narrows the view to one document;
`--unit <unit-name>` selects one unit by exact name (an ambiguous
name without `--document` refuses, naming the candidate
documents); `--names-only` lists operations and names without
unit bodies. Bindings and launch-free coherence for every
participating document resolve before the first parser launches;
a failure refuses the whole view naming the document. External
parsers launch only under the user-global trust grant and are
trusted executables, not filesystem sandboxes — nbspec itself
writes nothing on this view. A proposal with no differences
succeeds with a count of zero.

```sh
nbspec display status add-foo
nbspec display status --include-contents add-foo
nbspec display instructions add-foo specifications
nbspec display differences add-foo
nbspec display differences --unit "Configuration resolution" add-foo
```

There is no bare `display` form and no `--full` flag; both were
removed when the views split (no compatibility path).

MCP: the `display` tool takes `view` (`status` default,
`instructions` requiring `part_id`, `differences` accepting
`document`, `unit`, and `names_only`), `include_contents` (status
only), and `part_id` (instructions only); incompatible
combinations refuse, including differences parameters with an
omitted view.
