# Render

Write the change to a scratch tree — never the repository working
tree. `--diff` emits a complete change diff without writing a
scratch tree: one git-format unified diff covering every
document, including proposal content and synthesized work tasks
when present, suitable for piping into review tooling.
Differential parts show the applied result (operations applied in
memory against the current target) through their bound storage
format: each side parses natively or through its selected parser
(registered and granted, with per-side arguments), after
whole-operation preflight of every participating binding and
launch-free coherence. A binding, coherence, or parse failure
refuses the whole diff with no partial output and no launch when
preflight itself refuses; validators are never launched for the
preview, and nbspec itself writes nothing (a bound parser is a
trusted executable, not a filesystem sandbox).

```sh
nbspec render add-foo
nbspec render add-foo --diff | difit --clean
```
