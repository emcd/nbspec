<!-- nbspec: change=normalize-spec-materialization notebook=nbspec note=proposals/normalize-spec-materialization/designs/normalized-materialization-and-applied-diff.md hash=sha256:3dfe4a2b67c36f173763a5727e3812d26a8343a3eef37a5bff3a72b284d17a12 -->
# Normalized materialization and applied diff

## Context

Two coupled defects share one root: durable bodies and delta notes are the same shape in the current pipeline, so neither materialization nor diffing distinguishes them. `build_new_document` emits a fresh `## ADDED Requirements` section; `append_blocks` locates (or creates) that same heading in existing targets; recomposition preserves the header line verbatim — hence fossilized delta grammar in shipped specs. `complete_change_diff` compares rendered documents verbatim, which is correct for integral documents and wrong-shaped for differentials. The apply machinery needed for the fix already exists: `plan_delta_merge_with_plan` plans one surgical document and returns the rebuilt body (or a skipped verdict); the native planner is exactly the applied-result engine a native preview needs.

## Goals / Non-Goals

- Goals: durable specs read as durable documents (`## Requirements` container, no delta-operation headings); `render --diff` shows surgical applied hunks for differentials; legacy targets keep merging throughout.
- Non-goals: no authoring-grammar change (delta notes keep `## ADDED` / `MODIFIED` / `REMOVED` / `RENAMED` sections); no big-bang rewrite of existing spec files; no change to verdict binding (aggregate still hashes rendered delta notes).

## Decisions

- **Normalize on every merge write.** `build_new_document` emits `## Requirements`; recomposition rewrites a legacy structural `## ADDED Requirements` header line to `## Requirements` (mask-aware, EOL preserved, no other line touched); `append_blocks` accepts either spelling when locating the container and creates `## Requirements` when absent. Unmanaged-target adoption follows the same write path, so it normalizes too.
- **Kebab-case filenames with explicit rollout, no silent retargeting.** Stems are normalized at materialization (lowercase, underscores to hyphens) alongside timestamp-to-H1-slug derivation — a normalization of slug-shaped stems, not general kebab-case validation of arbitrary filenames. Stale-target detection only diagnoses same-change retargets; it never moves files and ignores other owners, so it is NOT the migration mechanism. Supported rollout: (a) the four existing snake_case durable documents are renamed in git with this change (done locally, provenance headers unchanged); (b) a derived kebab target that is absent while its underscore counterpart exists with provenance refuses naming counterpart and owner instead of twin-creating from ADDED content; (c) integral folder artifacts share the stem derivation and normalize the same way, with same-change renames still surfacing through stale-target diagnostics. A normalized path change alters rendered paths and therefore stales prior verdicts — re-review is required, stated in the proposal.
- **Opportunistic migration.** Existing native differential specs normalize on the next merge that writes them, with provenance re-stamped by merge itself; skipped operations never normalize. Hand-editing the six current files was rejected: it invalidates provenance hashes and manufactures drift. This change's own merge_delta_sections delta normalizes that file as a side effect of landing.
- **Applied preview is native-only and launch-free.** Diff mode applies native differential parts with the native planner under the same confined target read, coherence, contract-address, and no-overwrite rules merge planning applies upstream of apply; it enforces no review/ownership/drift/strict policy and launches no parser or validator (render today launches neither, and its output-only promise cannot cover subprocess effects without a separate execution contract). A differential part whose storage requires an external parser refuses the whole diff with an explicit diagnostic — no raw fallback. Skipped documents omit their section; incoherent native deltas likewise refuse whole-diff. Integral preview is unchanged. `rendering` receives applied bodies and stays a pure formatter.
- **Drifted-target preview boundary.** Preview applies onto the current body as-is; a drifted target whose ADDED collision differs therefore refuses under no-overwrite planning (merge --force semantics unchanged; the preview has no force).

## Risks / Trade-offs

- [Risk] A block-location site keeps recognizing only the legacy spelling (or only the new one), breaking merges against legacy or normalized targets. -> Mitigation: legacy-plus-normalized fixture coverage in both directions (apply onto legacy, remerge onto normalized, idempotent no-op detection against rebuilt bodies).
- [Risk] Preview/merge divergence if the two planning call sites drift apart. -> Mitigation: single planner entry reused; preview tests assert applied hunks for MODIFIED/ADDED/REMOVED/RENAMED shapes merge itself produces.
- [Risk] Untouched legacy specs keep `## ADDED Requirements` until next written, so the fleet reads a mix during transition. -> Mitigation: accepted; new scaffolds and every merge write are normalized from this change forward, and no hand-edit hash breakage is introduced.

## Open Questions

- None blocking proposal approval.
