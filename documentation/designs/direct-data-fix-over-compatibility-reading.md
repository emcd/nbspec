<!-- nbspec: change=remove-legacy-container-compat notebook=nbspec note=proposals/remove-legacy-container-compat/designs/direct-data-fix-over-compatibility-reading.md hash=sha256:ef1e0e0a7e6e0a5b4f1366eaa59e0ded2ab75e1786cd65610829677e1ebd9ea9 -->
# Direct data fix over compatibility reading

## Context

The compatibility surface added by normalize-spec-materialization is exactly three places: the target block parser accepting `added requirements` / `modified requirements` titles alongside `requirements`; the append locator accepting both spellings; and the recomposition pass rewriting legacy structural headings on write. Operator ruling: pre-1.0 projects do not carry compatibility paths — fix the data. The remaining legacy corpus in this repository is four specification files; everything else already materializes normalized.

## Goals / Non-Goals

- Goals: exactly one durable container spelling read and written for native differentials; the four legacy files corrected directly with valid provenance; no behavior change for delta authoring, integral materialization, external formats, or the applied preview.
- Non-goals: no migration machinery for other repositories' legacy files (they correct and re-stamp alike, or stay unaddressable); no fallback/raw reading of legacy containers anywhere.

## Decisions

- **Fix data by heading correction plus provenance re-stamp.** Each legacy file's container line becomes `## Requirements`; the provenance header keeps its change/notebook/note tokens and its hash is recomputed as SHA-256 over the corrected body (the same `content_hash` merge stamps with). Verified by `body_matches` semantics: each corrected file is a hash-valid clean-succession target for the next merge. No content lines change.
- **Unsupported shape refuses before interpretation.** Ignoring legacy sections would let ADDED twin still-present blocks under a new normalized container and REMOVED report already-removed while the block survives into archive/retirement. Instead, detection runs on the structural headings only (mask-aware; fenced lookalikes are prose) without reading legacy blocks as state: an effective native differential against such a target refuses whole-operation in merge planning (new never-force-overridable refusal kind) and in applied preview, before any write/archive/retirement. Declared-empty plans keep warn-and-skip and never trip the shape check.
- **Container follows target storage.** Writer selection keys on the target-side format alone: native targets always emit `## Requirements` (even with an external proposal-side parser, whose fresh output the normalized reader can then reopen); external targets keep their convention. The append locator selects likewise. Mixed bindings therefore stay readable on the target side; preview still refuses any external parser on either side by launching nothing.
- **Single-title target reading.** `parse_target_blocks` accepts only `requirements` (case-insensitive) as the native container title; legacy headings are detected solely by the shape refusal above, never read as blocks. Delta-note parsing (authoring side) is untouched and still keys on the operation headings. A legacy-container target therefore yields no addressable blocks: MODIFIED/RENAMED refuse as dangling, REMOVED warns as already-removed — the ordinary fail-safe paths, no new refusal kind.
- **Delete the normalization pass.** Recomposition no longer rewrites headings; the byte-identical exemption added for it is removed from the requirement. Append location selects by native flag only: native targets locate `## Requirements`, external targets keep locating their legacy container (their live convention, not compatibility).
- **Counterpart guard retained.** The underscore-counterpart refusal protects against twin creation during filename migration; it is fail-closed protection, not reading compatibility, and stays as specified.

## Risks / Trade-offs

- [Risk] Other repositories holding legacy-container files lose addressability until corrected and re-stamped. -> Accepted deliberately (pre-1.0, operator ruling): the failure mode is a loud dangling refusal, never silent corruption, and the correction is mechanical.
- [Risk] Test fixtures written against legacy targets must migrate to the normalized spelling or they stop exercising apply paths. -> Mitigation: fixture sweep is a named work task; legacy-specific tests are replaced by the unaddressable-legacy refusal pin.

## Open Questions

- None blocking proposal approval.
