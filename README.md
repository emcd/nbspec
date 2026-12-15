# nbspec

Notebook-first OpenSpec orchestration for spec-driven development.

`nbspec` makes [nb](https://github.com/xwmx/nb) notebooks the sole home of
in-flight change proposals: proposal text, delta specifications, and design
notes live as notes; execution status lives as a todo checklist. The
repository never holds an in-flight change tree — review happens against
deterministic scratch renders, and only durable documents (specifications,
designs, decisions) plus a compressed change archive enter git history at
merge. Proposal churn never pollutes `rg` scans of the repository.

`nbspec` keeps the [OpenSpec](https://github.com/Fission-AI/OpenSpec)
requirement/scenario grammar and its structure mechanism for change
namespaces (serialized as TOML) with no runtime dependency on the
`openspec` binary.

## Installation

`nbspec` is published to crates.io as a binary crate:

```sh
cargo install nbspec
```

Prerequisite: [`nb`](https://github.com/xwmx/nb) installed and on
`$PATH`. `nbspec` orchestrates around `nb` but does not replace it;
the project notebook holds proposal artifacts (proposal text,
specifications, designs, decisions, verdicts) and `nbspec` reads and
writes them through the `nb` CLI. CI uses `nb.sh@7.24.0`; older and
newer 7.x releases should work but are not exercised in our test
matrix.

For unreleased versions (from `master` or a branch), install from the
repository:

```sh
cargo install --git https://github.com/emcd/nbspec
```

## Status

**[v0.2.1](CHANGELOG.md#021---2026-08-04)** released 2026-08-04 — see
[CHANGELOG.md](CHANGELOG.md) for full release notes.

The verbs in the [Usage](#usage) section below are all implemented:
change authoring, rendering with review diffs, drift-protected
merge, native grammar validation, content-bound review gating, and
an MCP server mirroring the CLI.

OpenSpec 1.x grammar compatibility is verified end-to-end against a
pinned upstream `openspec validate --strict`; no runtime dependency
on the `openspec` binary.

The canonical procedure file for Nbspec is `documentation/agents/nbspec.md`
— it is the agent-facing reference for the workflow and CLI/MCP
surface. README sections below summarize the user-facing pieces.

## Usage

All commands operate on the project notebook, derived from the git remote
by default or named explicitly with `--notebook <name>`.

### Create

Scaffold a change namespace under `proposals/<change-id>/`: meta
control-plane note, work todo checklist, artifact notes, and folders.

```sh
nbspec create add-foo --title "Add the foo capability"
```

### Display

Status view: metadata, artifact readiness against the structure
dependency graph, work checklist progress, and merge-target drift.
`--full` adds note contents and folder listings.

```sh
nbspec display add-foo
nbspec display add-foo --full
```

### Render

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

### Review

Record a verdict bound to the change's **current** rendered content;
any later edit stales it. Each verdict is one immutable note under
`proposals/<change-id>/verdicts/`. A newer verdict from the same
reviewer supersedes their older one.

Revise verdicts require a findings comment: `--comment` takes literal
text; `--comment-file` reads a file, or stdin when the path is `-`
(the two flags conflict).

```sh
nbspec review add-foo --verdict approve
nbspec review add-foo --verdict revise --comment "findings at reviews/9"
nbspec review add-foo --verdict revise --comment-file findings.md
nbspec render add-foo --diff | summarize \
  | nbspec review add-foo --verdict revise --comment-file -
```

### Merge

Transfer durable documents to their configured repository targets with
provenance headers, and write the change archive. Verdict notes ride the
archive and never materialize into the repository.

Merge **refuses** without a current approving verdict (no verdict, stale
approval, outstanding revise, or an unparseable verdict note). `--force`
overrides the review gate, loudly. Hand-edited targets refuse without
`--force`; a refused merge writes nothing.

A target inherited from an earlier change succeeds when it still matches
its recorded provenance — the takeover is announced, never silent. A
foreign target that has drifted refuses without `--force`.

A successful merge with archiving enabled ends retired: the change
archive is verified and published, then the source namespace under
`proposals/` is deleted in one snapshot-bound transaction — the
tarball is the surviving record. Re-running merge reports
already-merged without writing anything. With `archives = false`,
merge materializes, warns loudly, and leaves the namespace in place
as the only record. Superseded and abandoned changes never merge,
under `--force` or otherwise.

Direct filesystem edits to the notebook (an agent editing notes
outside `nb`) must be committed — via `nb` or git — before any verb
that writes through a transaction (`create`, `review`, `merge`,
`import`). Uncommitted edits refuse with a dirty-baseline error
rather than being swept into someone else's checkpoint.

Change archives are compressed tarballs committed to the repository,
so track them with Git LFS — git cannot delta-compress non-textual
data, so without LFS every version of every tarball lives in history
forever. One line in `.gitattributes` covers all
current and future change archives:

```gitattributes
documentation/archives/*.tar.zst filter=lfs diff=lfs merge=lfs -text
```

nbspec never writes this rule itself (merge writes only durable
documents plus the archive, never repository configuration), so set
it up once per repository. The rule is safe to add at any time:
archives committed as raw blobs before the rule stay valid, and
merging after the rule stores new tarballs in LFS. Until the rule
exists, every merge warns (`no .gitattributes rule marks ... for Git
LFS`) — deliberately on every archive regardless of size, so the
setup is never silently skipped for small changes.

```sh
nbspec merge add-foo
```

### Validate

Native OpenSpec-grammar validation (no external binary). Exits zero with
a one-line summary when valid; otherwise exits nonzero with a summary
line and one `note:line: [artifact] message` diagnostic per line on
stderr, each anchored to a notebook note rather than a filesystem path.

```sh
nbspec validate add-foo
```

### Import / Export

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
deterministic `documentation/archives/<change-id>.tar.zst`
archives. `--delete-original` is gated on a clean round-trip
proof; paused active sources are never deleted.

```sh
nbspec import path/to/source
nbspec export add-foo path/to/target
```

### Authoring

Authoring uses ordinary `nb` tooling: edit
`proposals/<change-id>/proposal`, add specification notes under
`proposals/<change-id>/specifications/`, and check off work items with
`nb tasks do`.

Two naming conventions are load-bearing. Root artifact notes resolve
by full filename, so their H1 titles are *not* selector-critical —
human-readable titles are safe there. Document notes under
`specifications/` and `designs/` instead materialize to targets
derived from their filenames (timestamp filenames from `nb add`
materialize to a kebab-case slug of the H1 title), so give document
notes meaningful filenames or titles at authoring time.

Specifications are differential-only (breaking change): every
specifications note must declare operations (`## ADDED` /
`MODIFIED` / `REMOVED` / `RENAMED Requirements`). A new
specification is an `ADDED` differential against an absent target —
its added blocks become the initial content. A plain note with no
operation declaration is an authoring error: `validate` reports it
and `merge` refuses it (no target, no archive, no retirement). A
declared differential with no effective operations still warns and
skips without refusing.

## MCP Server

`nbspec serve mcp` starts a Model Context Protocol server on stdio that
exposes one tool per CLI verb (`create`, `display`, `validate`,
`render`, `merge`, `review`, `import`, `export`). The notebook resolves once at startup (the
`--notebook` flag is inherited from the parent CLI) and holds that
notebook for the server lifetime — there is no per-tool override.

The `import` and `export` tools report a `paused` status for
active change trees: the structured payload records the pause
and its prerequisite (a notebook transaction/checkpoint
primitive). Legacy archive trees convert to deterministic
tar.zst archives. See `nbspec import --help` and
`documentation/agents/nbspec.md` for the full pause contract.

Start the MCP server with an explicit notebook:

```sh
nbspec serve mcp --notebook myproject
```

Or run it inside the project's git checkout to derive the notebook
name from the working directory:

```sh
nbspec serve mcp
```

Register the server with an MCP-aware client (Claude Desktop, OpenCode,
etc.) by adding an entry to its `mcpServers` configuration:

```json
{
  "mcpServers": {
    "nbspec": {
      "command": "nbspec",
      "args": ["serve", "mcp"]
    }
  }
}
```

The `validate` tool returns text plus structured diagnostics: on
success, `{ valid: true, change_id, documents_checked, structure }`;
on failure, `{ valid: false, change_id, diagnostics: [...] }` where
each entry carries `note`, `artifact_id`, `line` (nullable), and
`message`. Clients branch on the structured payload; agents that
prefer text can still scrape the conventional
`note:line: [artifact] message` lines.

## Configuration

Settings are TOML (`general.toml`) and layer, lowest to highest
precedence: embedded defaults, the user-global file (platform
configuration directory, e.g. `~/.config/nbspec/general.toml`), and the
per-project file (`.auxiliary/configuration/nbspec/general.toml`; the
directory is relocatable via `NBSPEC_CONFIG_DIR` or the user-global
`project_configuration_directory` setting).

| Setting | Default | Purpose |
|---------|---------|---------|
| `schema` | embedded `nbspec-default` | Structure name for changes that do not name one |
| `scratch_directory` | platform cache directory | Where rendered change trees land |
| `archives` | `true` | Whether merge writes a change archive |
| `archive_directory` | `documentation/archives` | Repository directory receiving archives (Git LFS recommended; see Merge) |

Structures (artifact sets, bindings, contracts, storage profiles)
follow the OpenSpec 1.x change-namespace model as
`structures/<name>.toml` beside the project settings. The default
structure ships proposal, specifications, designs, and reserved
decisions artifacts targeting
`documentation/{specifications,designs,decisions}` — and no tasks
artifact: the `work` todo note is the live execution record and ends
with the change. Flat `validators.toml` and `storage-drivers.toml`
registries list available extension executables; structure bindings
select them, and the user-global `trusted_projects` allowlist
authorizes the project before any launch.

## Motivation

- Proposal drafting and review generate heavy token churn when historical
  text lives loose in the repository; notebooks keep drafts searchable and
  structured without polluting `rg` scans.
- `nb` todo checklists are a better live execution tracker than
  hand-edited `tasks.md` checkboxes; `nbspec` surfaces them through
  `display` and never materializes them.
- OpenSpec 1.x workflow schemas define what artifacts a change carries;
  `nbspec` generalizes over schemas rather than hardcoding artifact types.

## License

Apache-2.0
