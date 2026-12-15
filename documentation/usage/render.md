# Render

Write the change to a scratch tree — never the repository working tree.
`--diff` emits a complete change diff without writing a scratch tree:
one git-format unified diff covering every document, including
proposal content and synthesized work tasks when present, suitable
for piping into review tooling. Differential parts are compared as
rendered text; the diff does not apply their operations.

```sh
nbspec render add-foo
nbspec render add-foo --diff | difit --clean
```
