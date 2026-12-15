# Validate

Native OpenSpec-grammar validation (no external binary). Exits zero with
a one-line summary when valid; otherwise exits nonzero with a summary
line and one `note:line: [artifact] message` diagnostic per line on
stderr, each anchored to a notebook note rather than a filesystem path.

```sh
nbspec validate add-foo
```
