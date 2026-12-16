# Import / Export

Filesystem interchange for OpenSpec compatibility: `import` reads
an OpenSpec-style change tree from disk into the project
notebook, and `export` writes a notebook change back out as a
filesystem tree. This is the bridge for teams migrating to or
cooperating with `openspec`-based tooling — author wherever,
plan everywhere.

Active change trees are detected and reported as paused: the
execute arm is a no-op that leaves the source tree untouched,
pending a notebook transaction/checkpoint primitive. Legacy
archive trees under `openspec/changes/archive/` convert to
deterministic `documentation/archives/<proposal-id>.tar.zst`
archives. `--delete-original` is gated on a clean round-trip
proof; paused active sources are never deleted.

```sh
nbspec import path/to/source
nbspec export add-foo path/to/target
```
