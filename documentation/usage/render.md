# Render

Write the change to a scratch tree — never the repository working tree.
`--diff` emits a complete change diff without writing a scratch tree:
one git-format unified diff covering every document, including
proposal content and synthesized work tasks when present, suitable
for piping into review tooling. Native differential parts show the
applied result (operations applied in memory against the current
target); parts requiring an external parser refuse the diff.

```sh
nbspec render add-foo
nbspec render add-foo --diff | difit --clean
```
