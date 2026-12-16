# Validate

Native OpenSpec-grammar validation (no external binary). The
verb takes a target subcommand, or none:

- `validate proposal <proposal-id>` — validate one change.
  Exits zero with a one-line summary when valid; otherwise exits
  nonzero with a summary line and one
  `note:line: [artifact] message` diagnostic per line on stderr.
- `validate proposals` — sweep every change namespace in the
  notebook.
- `validate artifacts` — sweep durable documents at the
  configured structure's storage locations (repository-relative
  paths in diagnostics).
- `validate` (bare) — sweep both collections, proposals first.

Sweeps report a totals line first
(`validate: X passed, Y failed (Z items)`), then one line per
item (valid, invalid with diagnostics, or error). A change or
document that fails to load counts as a failed item and the
sweep continues; any failure exits nonzero, an empty sweep
succeeds with zero totals. Artifacts bound to external parsers
or validators fail as explicit error items (never launched,
never silently passed).

```sh
nbspec validate proposal add-foo
nbspec validate proposals
nbspec validate artifacts
nbspec validate
```

The old positional-only form (`nbspec validate add-foo`) was
removed when the target subcommands landed; there is no
compatibility path.

MCP: the `validate` tool takes `target` (`proposal`,
`proposals`, `artifacts`; omitted with no `proposal_id` sweeps
both) and `proposal_id` (required with `target=proposal`, refused
otherwise, including explicit nulls).
