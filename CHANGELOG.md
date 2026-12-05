# Changelog

All notable changes to `nbspec` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and `nbspec` adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-12-05

### Added

- **Multi-format parsing seam**: parser abstraction (unit
  identification plus delta addressing with Add/Modify/Delete/
  Rename, format-owned reheader, normalized-key identity).
  Markdown is carried over as format #1 with byte-identical
  behavior (parity suite unmodified).
- **Parser extensions**: third-party executables over a
  versioned, framed stdio protocol, selected from
  user-controlled configuration with a per-project trust grant
  (a project can never authorize itself); untrusted
  registrations refuse before planning, and start, timeout,
  exit, or malformed failures abort planning fail-closed.
- **Validator extensions**: advisory findings on every merge,
  promotable to refusals under `--strict`; any execution
  failure refuses fail-closed.
- **Windows extension hardening**: private Job Object assigned
  atomically at spawn, crate-wide spawn lock, bounded
  fail-closed teardown, readiness-gated descendant handling,
  temp-file stdin with the writer thread deleted, and no
  pathname reopening of staged requests. MCP serve mode
  dispatches tool calls serially under a documented host
  precondition (no concurrent legacy-inherit spawns; the Job
  is lifecycle management, not a sandbox).

### Changed

- **Surgical delta scope**: surgical merge (ADDED / MODIFIED /
  REMOVED / RENAMED against the target block map) is supported
  for specification documents. Designs and decisions
  addressing via section manifests is planned follow-up work,
  not claimed here.

## [0.3.1] - 2026-11-19

### Fixed

- **nb-api 0.4.6 locked**: child `TERM` is canonicalized to
  `dumb` for `nb` spawns, so terminal color sequences no longer
  leak into parsed command output; notebook store resolution with
  an unset `NB_DIR` now tries explicit `NB_DIR`, the parsed
  `~/.nbrc` value, then `~/.nb` with warn-and-fallback instead of
  failing. No nbspec source or API changes.

## [0.3.0] - 2026-11-17

### Added

- **Filesystem-notebook interchange**: `import` and `export` verbs
  move OpenSpec-style change trees between the filesystem and the
  project notebook, with deterministic tar.zst archives, round-trip
  fidelity proofs, and quarantine discipline for deletions.
- **Surgical delta merge**: `REMOVED`, `MODIFIED`, and `RENAMED`
  delta sections apply against the target block map with exact-name
  matching; fence-aware parsing, byte-identical untouched lines,
  and drift-only `--force` semantics.
- **Namespace retirement at merge**: a successful merge with
  archiving enabled ends with the change namespace deleted in one
  snapshot-bound transaction (whole-namespace verified tarball as
  the surviving record, inventory precondition via nb-api
  `AssertRevision`, already-merged reporting, `archives = false`
  retention path, tarball-collision refusal on create/import).

### Changed

- **Archive storage documented**: the README Merge section carries
  the one-line Git LFS `.gitattributes` rule, migration safety for
  pre-rule raw blobs, and the rationale for warning on every
  archive regardless of size (merge/3).
- **nb-api 0.4.5 pinned**: native filesystem reads without `nb`
  spawns, folder deletion, and revision assertion. Direct
  filesystem edits to the notebook must be committed (via `nb` or
  git) before transacting verbs — the removed `nb`-spawn
  auto-checkpoints no longer commit them as a side effect.
- **Atomic no-clobber publication on macOS** via
  `renamex_np(RENAME_EXCL)`; Unix-only test constructs gated for
  Windows; APFS/Windows filename rules honored
  (`issues/interchange/1`).

## [0.2.1] - 2026-08-04

### Fixed

- **Note selectors use full filenames**: `display` and related paths
  resolve artifact notes as `proposal.md` (and peers) rather than
  bare stems, so authored notes are not reported as ready-to-author
  when the H1 diverges from the filename stem, and cross-notebook
  display no longer fails selector resolution (issues/1, issues/8).
- **Read failures surface as unreadable**: note and folder artifact
  probes map only the pinned `nb` 7.24.0 missing-item diagnostic for
  the requested selector to absence; other failures report
  `unreadable` on short and `--full` display instead of empty/ready.
- **Timestamp note materialization**: document notes with nb-timestamp
  filenames materialize to kebab-case H1-derived slugs at render and
  merge; collisions on rendered path or durable target are refused
  with source diagnostics (issue/3).
- **Stale targets after H1 rename**: merge planning detects
  provenance-owned files left behind when an H1-derived slug changes
  and refuses (or announces under `--force`) rather than creating a
  second durable document silently.
- **Durable-path confinement**: merge planning and pre-write checks
  walk every path component with non-following metadata; symlink
  ancestors and live or dangling target-file symlinks are refused
  with no external effects. Non-directory parents fail during
  planning so multi-document merges write nothing on refusal.
- **Structural validation**: authored documents require an H1 outside
  fenced code and HTML comments; schema-declared `required_sections`
  (default proposal: `## Why`) are checked with a shared
  Markdown-context scanner that continues past non-matching H2s
  (issue/2).

## [0.2.0] - 2026-07-11

### Added

- **MCP server** (`nbspec serve mcp`): one tool per CLI verb —
  `create`, `display`, `validate`, `render`, `merge`, `review`.
  Each tool returns text plus a structured payload; agents branch
  on the structured form and fall back to the text. The notebook
  resolves once at startup (the CLI `--notebook` flag is inherited)
  and holds that notebook for the server lifetime — there is no
  per-tool override.
- **Review verb** (`nbspec review`): content-bound verdicts that
  gate `merge`. Each verdict is one immutable note under
  `proposals/<change-id>/verdicts/`; a newer verdict from the same
  reviewer supersedes their older one. Slice 1 ships a single
  `merge` gate (verdict of `approve` or `revise`).
- **Clean succession of merge targets**: when merging onto a target
  owned by another change whose body matches its recorded
  provenance, the takeover proceeds without `--force` and is
  announced loudly (the change that previously owned the target is
  named in the merge output). A foreign target that has drifted
  from its recorded provenance still requires `--force`, which
  overrides loudly and records the override.
- **Inherited-environment hygiene**: ambient `GIT_*` environment
  variables (leaked from git hooks, CI runners, or shell sessions)
  are now scrubbed from every spawned subprocess. Running `nbspec`
  from inside a git hook or CI context no longer redirects the
  underlying git operations to the wrong repository.

### Changed

- **Breaking**: `--comment -` no longer reads from stdin; it
  records the literal string `-`. Use `--comment-file -` to read
  from stdin. The MCP `review` tool always records the comment
  verbatim, including any literal `-`. (A former asymmetric
  CLI-vs-MCP affordance that did not survive contact with field
  use.)

## [0.1.0] - 2026-07-05

Initial release. Foundation: change authoring (`create`, `display`),
deterministic rendering with review diffs (`render`), drift-protected
merge with provenance headers and change archives (`merge`), and
native grammar validation (`validate`). OpenSpec 1.x grammar
compatibility proven end-to-end via a pinned upstream
`openspec validate --strict`.
