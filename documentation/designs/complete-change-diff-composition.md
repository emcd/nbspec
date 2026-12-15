<!-- nbspec: change=add-complete-proposal-diff notebook=nbspec note=proposals/add-complete-proposal-diff/designs/complete-change-diff-composition.md hash=sha256:96c181584b431d1195979475279eaaf59f3d6ba0fbc343dbc34837c2ed4e18ef -->
# Complete-change diff composition

## Context

`render --diff` today composes its output from rendered documents that carry merge targets (`review_diff` in `src/rendering.rs` skips target-less documents). The proposal note therefore never appears, and the work note cannot appear at all: rendering deliberately excludes control-plane files (`meta`, the `work` todo note) because they belong to no artifact. `display --full` prints note contents but computes no deltas. The only complete view today is `export` plus `git diff --no-index`, which writes a tree into the worktree. Two further constraints shape the design: rendering currently writes the scratch tree before the diff branch, and a relative configured scratch directory can lie inside the repository (`src/configuration.rs`, `src/operations/context.rs`), so retaining that write would let a successful diff modify the worktree. And duplicate detection today compares rendered paths and durable targets separately, without the synthesized tasks document, so final emitted paths can collide under custom structures.

## Goals / Non-Goals

- Goals: one command (`render --diff`, CLI and MCP alike) whose single unified diff covers the proposal, designs, decisions, specification deltas, and tasks; deterministic output; output-only in diff mode (no scratch rendering); repository working tree untouched.
- Non-goals: no new verb, flag, or MCP tool; no change to `display`; no applied-result (post-delta) preview; no change to the rendered document set or the aggregate hash that review verdicts bind.

## Decisions

- **Broaden `render --diff` instead of adding surface.** A new `diff` verb would break the five-tool parity contract in `mcp-tool-surface` and duplicate render's scratch semantics. A `--complete` flag would keep two diff flavors when the issue asks for one command. Broadening keeps the merge-target subset byte-identical and in the same relative order, so existing `difit` pipelines keep working.
- **Path and baseline per document.** Target-bearing documents keep today's rule: diff against the current target body (provenance stripped), omitted when unchanged, new-file from `/dev/null` when the target is absent. Target-less documents have no repository baseline, so they appear as new files under `proposals/<change-id>/<tree path>` — the namespace prefix keeps them distinct from repository-root paths in the same diff stream.
- **Diff mode is output-only.** `render` currently writes the scratch tree before checking `diff`, and repo-local scratch is a supported configuration, so the scratch write must be skipped entirely on the diff path. Ordinary tree rendering keeps today's behavior. The regression pins repo-local scratch with a pre-existing render preserved.
- **Tasks synthesized at composition time only.** The tasks document reuses the exact reconstruction `export` applies to the work note (single shared implementation, no second copy to drift). It is appended after the rendered documents and is not added to the rendered set, so the aggregate content hash and review binding are untouched. An absent work note simply contributes nothing, mirroring how rendering skips absent notes.
- **One unambiguous emitted path per patch section.** Final emitted paths come from three sources (durable targets, prefixed target-less paths, synthesized tasks) and a custom structure can make them overlap — a confined durable target under `proposals/{proposal-id}/...`, or a part rendering `tasks.md`. Diff composition therefore checks the full emitted set and refuses with a diagnostic naming the duplicate path, returning no partial diff. This is a diff-composition rule only; rendered sets and merge planning are unchanged.
- **Raw rendered content, not applied deltas.** The diff compares each rendered document verbatim with its baseline. Applying differential operations would import merge-planning refusals (drift, dangling names) into a read-only preview whose job is to show the change, not to judge merge admissibility. An applied-result preview can be a later, separate proposal. The normative text and the CLI/MCP help state the raw comparison explicitly, and a MODIFIED fixture pins the distinction without running merge planning.
- **Structure-agnostic.** The rule quantifies over rendered documents and target presence, never over artifact names, so custom structures get complete diffs without framework changes. The work note is framework scaffolding present for every change, not an artifact-inventory entry.

## Risks / Trade-offs

- [Risk] Existing `render --diff` consumers receive larger output that now includes the proposal and tasks. -> Mitigation: `diff --git` path headers make per-file filtering trivial, and the target-bearing subset is unchanged.
- [Risk] For differential specifications the diff shows raw delta text against the current target body, which can read as wholesale replacement. -> Mitigation: this is the established `render --diff` semantics for targets today; the spec states the comparison explicitly, and merge remains the authority on applied results.
- [Risk] A custom structure makes two emitted diff paths identical, producing ambiguous sections for file-keyed reviewers. -> Mitigation: the fail-closed collision check above refuses before any output, naming the duplicate path.
- [Risk] Sharing the export work-note reconstruction couples `render` to interchange code. -> Mitigation: one implementation with two callers is preferable to two reconstructions drifting apart; the unit tests pin the tasks document content.

## Open Questions

- None blocking proposal approval. The path-prefix choice for target-less documents is recorded above for reviewer scrutiny.
