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

```sh
nbspec display status add-foo
nbspec display status --include-contents add-foo
nbspec display instructions add-foo specifications
```

There is no bare `display` form and no `--full` flag; both were
removed when the views split (no compatibility path).

MCP: the `display` tool takes `view` (`status` default,
`instructions` requiring `part_id`), `include_contents` (status
only), and `part_id` (instructions only); incompatible
combinations refuse.
