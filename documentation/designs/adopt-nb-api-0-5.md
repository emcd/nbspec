<!-- nbspec: change=adopt-nb-api-0-5 notebook=nbspec note=proposals/adopt-nb-api-0-5/designs/adopt_nb_api_0_5.md hash=sha256:bd0e9cc19ebcd05d6c55811dbde40e16d93eb57bb26a868ab7e2a755d7d93dc3 -->
# adopt-nb-api-0-5

# Adopt nb-api 0.5 typed listing surfaces

## Context

nb-api 0.5.0 (2026-12-10) replaced the `nb`-spawned String
surfaces with native typed listings (`ListEntry`: selector, path,
kind, numeric id; lexical order by relative path; missing scope
is terminal `NotFound`; empty scope returns empty). 0.5.1 added
opt-in network config and `TaskEntry` listing; 0.5.2 added
`import_url` conversion. Breaking audits live in the nb-api
CHANGELOG ([0.5.0]-[0.5.2]); the NbApi Owner sequenced the rc branch-swap fix
(`nb-api:issues/37`) to ship with execve in 0.5.3 (regex search
and binary import follow in 0.5.4).

One parity gap found at proposal review (reviews/130) shaped
the design: the typed notes listing returns only direct files
(subfolder entries vanish where `nb list` surfaced them).
Store precedence is deliberately NOT pinned downstream: 0.5.x
resolver semantics match real `nb` (rc parsed over the
`NB_DIR` seed), superseding the 0.4.6 native-line divergence
— see Decisions. Remaining rc read-error branch divergences
are tracked upstream as `nb-api:issues/37` and gate
materialization.

## Goals / Non-Goals

- Goals: land on a released lock containing `nb-api:issues/37`
  (target 0.5.3), behaving identically to baseline except (a)
  the folder-listing rendering, which becomes ours, and (b)
  the deliberate precedence change to resolver semantics
  (below); preserve listing membership (notes and folders)
  and absence/unreadable error distinctions; preserve
  missing-notebook lifecycle outcomes; keep the bare test
  suite ambient-tool-free; keep live-nb probes on the
  true-`nb` wrapper.
- Non-goals: regex search-semantics adaptation (upstream
  target 0.5.4; no search call sites here); adopting
  `import_url` or `list_tasks_detailed`;
  enabling rc execution (`EvaluateNbrc`); restoring the paused
  interchange staging cycle beyond keeping its call site typed.

## Decisions

- **Requirement `"0.5"` with a release-gated lock.** The
  manifest takes the caret, but the final lock must resolve to
  a released version containing `nb-api:issues/37` (target
  0.5.3 with execve; regex search and binary import follow in
  0.5.4). Materialization is blocked until that lock lands
  and the rc parity pins pass against the upstream resolver
  with no local probe.
- **Own the listing rendering, preserve membership.** Combine
  `list_notes_typed` (direct files) with `list_folders_typed`
  (direct subdirectories) and render `[<selector>] <path>` per
  entry, notes and folders together ordered lexically by path.
  A folders-only scope lists its folders instead of `(empty)`.
  Title/checkmark enrichment would mean re-reading every listed
  note to reconstruct what `nb list` used to print; the selector
  is the stable, copyable identity and contents are already
  shown in the same view.
- **Absence vs unreadable stays distinct.** Probe the resolved
  notebook root and scope on the filesystem before classifying
  typed results: notebook absent -> unreadable path; scope path
  exists but is not a directory -> unreadable; scope absent or
  present-but-entryless -> `(empty)`; any other typed listing
  failure -> unreadable. The native scope's `NotFound` is never
  flattened to `(empty)` without that probe, because it covers
  both absent scopes and non-directory occupants.
- **Regression parity is the acceptance bar.** Adoption lands
  only if the existing suites pass with pins unchanged except
  the listing-render, test-env, and deliberate precedence
  swaps enumerated here: bare
  `cargo test`, clippy gate, doctests, validate sweeps, and the
  live-nb suite against pinned nb 7.24.0. The regression
  territory behind 0.5.1/0.5.2 (found downstream in NbMcp:
  commit-signing and conversion defaults) is behavior we either
  do not exercise (URL import/conversion) or preserve through
  defaults (signing); any parity failure blocks adoption rather
  than being absorbed as new expected behavior. The one
  deliberate exception is store precedence: following the
  resolver can redirect reads and writes to the rc-selected
  store when an explicit `NB_DIR` conflicts with a declarative
  rc assignment (matching real `nb`), so equivalence is
  claimed only for supported declarative rc inputs, and
  non-declarative rc content follows upstream resolver fallback
  semantics.
- **Store selection follows the resolver — no app-level pin.**
  The shared `Config` construction takes the resolver default
  (`ParseNbrc`): an rc assignment may override the `NB_DIR`
  seed exactly as real `nb` behaves. The 0.4.6 explicit-wins
  precedence was a native-line divergence that 0.5.x corrected;
  re-imposing it downstream duplicates upstream policy at the
  wrong layer and caused probe/read duplication (reviews/130-
  137). Acceptance cases flip accordingly: (a) `NB_DIR=A` with
  an rc assigning `B` selects `B`; (b) `NB_DIR` unset with rc
  assigning `B` selects `B`; (c) `NB_DIR` unset and no rc
  selects the default store; (d) `NBRC_PATH` honored in (b);
  (e) CLI and MCP select the same store under the same
  environment. The sole retained shim is executable-level: a
  relative explicit `NB_DIR` is absolutized pre-runtime in
  the binary, because `nb` accepts relative stores while the
  0.5.x resolver requires absolute paths. `EvaluateNbrc` is
  never selected. Remaining rc read-error branches are
  upstream `issues/37` scope (see Risks).
- **Missing-notebook lifecycle is pinned per entry point.**
  No read creates a notebook (the incidental 0.4.6 empty-
  directory creation on reads is dropped deliberately); writes
  are unchanged, transactions ensure the notebook as before
  (the create verb depends on it). Outcomes at each read seam:
  - Single-proposal loads (`load_change_context` and its
    callers: display, render, review, single-proposal validate,
    merge with archives disabled): absent notebook -> the
    existing absent-proposal outcome (`ChangeNotFound`), not a
    raw `nb-api` `NotFound`.
  - Merge with archives enabled: a `NotFound` from
    `show_notebook_path` does NOT short-circuit; it is treated
    as an absent live namespace so archive lookup still runs —
    valid archive -> already merged, invalid archive occupant
    or identity -> refusal, no archive -> `ChangeNotFound`.
  - Bulk validation: the proposals sweep maps an absent
    notebook to zero proposal items (an absent `proposals/`
    directory already sweeps empty), and bare `validate` still
    runs and reports the durable artifacts sweep.
  - Folder-listing classification keeps its own pin (absent
    notebook -> unreadable path; see the listing decision).
  - MCP startup keeps requiring a configured, ready notebook
    (`list_notebook_names` membership) and fails at startup
    naming it, with the existing remedy preserved.
  Other notebook/IO failures at these seams remain hard errors
  exactly as today; only genuine notebook absence takes the
  mapped outcomes above.
- **Config otherwise untouched.** Every literal already uses
  `..Default::default()`; removed fields were never set here;
  defaults preserve commit-signing behavior
  (`disable_commit_signatures` defaults true) and zero-network
  behavior (`access_network` defaults false).
- **Test-env split by suite contract.** Sites in the bare suite
  (`tests/unit/transaction_atomicity.rs`, the integration
  harness) move to `new_hermetic`; the `live-nb`-gated probes in
  `tests/unit/nb_diagnostics.rs` (already feature-gated) move to
  `new_nb_wrapper`. Implementation verifies by running the bare
  suite with no ambient `nb` assumption, and any site that only
  passes under the wrapper is reclassified deliberately, not by
  accident.

## Risks / Trade-offs

- Typed listing semantics differ in corners (leading-slash scopes
  fail closed; our scopes are always relative). The folder path
  is exercised by display unit and integration tests, and the
  new boundary pins cover mixed, folders-only, non-directory,
  and absent-notebook scopes.
- Following resolver precedence means a host rc assigning
  `NB_DIR` redirects explicit-`NB_DIR` runs — exactly as real
  `nb` behaves, so CLI/MCP/`nb` stay consistent. Test fixtures
  stay hermetic because the fixture harness isolates `HOME`
  (no host rc is ever read), not because of any pin. Residual
  rc divergences pending upstream `issues/37`: stream-rc
  content errors are suppressed to the default fallback
  instead of hard-erroring, and a missing custom rc hard-errors
  instead of falling back. The adoption stack stays held
  until the branch-swap fix lands; then the app-level probe
  classification is deleted and the resolver is authoritative.
- `ureq`/rustls enter the lockfile through nb-api's network
  feature line even though we never enable network access;
  cargo-deny is disabled for this repo, but the dependency graph
  grows and CI observes it.
- Hermetic test env is git-only: a test that secretly depended
  on `nb` spawn behavior (message text, glyph rendering) will
  fail loudly under `new_hermetic` against the typed native
  implementation — that is the desired detector, but it may
  surface classification fixes we have not predicted.

## Migration Plan

1. Bump requirement and lockfile; let the compiler enumerate
   breaks (exhaustive `NbError` matches, removed surfaces).
2. Add the shared `Config` construction (resolver-default
   precedence); adapt the
   three production call sites and the read-seam lifecycle
   mappings.
3. Rework the folder listing (combined typed membership, probe-
   based error distinctions, own rendering) and update its pins,
   including the new boundary cases.
4. Split test-env constructors; run bare suite, clippy gate, and
   the live-nb suite (`cargo test-live`, pinned nb 7.24.0).
5. On the `issues/37` release: bump the lock to the released
   version containing it, delete the probe classification,
   and pin missing-custom-rc fallthrough plus valid/invalid
   one-shot first resolution through public paths.
6. Materialize the `mcp-tool-surface` delta at merge.

Rollback is the pin revert: no data formats change.

## Release Gate

Materialization is blocked until the final lock resolves to a
released nb-api containing `nb-api:issues/37` (target 0.5.3)
and the rc parity pins pass against the upstream resolver
with no local probe. Whether survey should later adopt
`list_tasks_detailed` fingerprints is a survey-proposal
question.
