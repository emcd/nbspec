<!-- nbspec: change=add-work-completion-merge-gate notebook=nbspec note=proposals/add-work-completion-merge-gate/designs/work-completion-gate-at-merge.md hash=sha256:1bcc4a8ab699e8206894d59509812ed9a0d91447646585e994d777e0577f1c45 -->
# Work-completion gate at merge

## Context

Merge planning already carries one policy refusal with exactly the right shape: the review gate. `operations/merge.rs` computes a refusal cause string; `merging.rs` turns it into `RefusalReason::ReviewGate` unless `--force`, in which case the cause is recorded as `review_gate_overridden` and announced. The work gate is a second cause of the same class, computed from the work note the archive snapshot already reads (`read_work_note` + `worknotes::parse_work_note`, the display path's parser). The refinement from the `add-review-verb` incident (todos/7): the one unchecked item was a sign-off task that completes *at* merge, so the convention — not a syntax exemption — carries that case.

## Goals / Non-Goals

- Goals: unchecked work blocks merge by default on both surfaces; force overrides loudly; no writes of any kind happen behind a refusal.
- Non-goals: no work-note changes to the rendered set or aggregate hash; no new flags; no per-refusal override granularity (`--force` cannot express "override the task gate but not drift" — accepted cost, same bundling the review gate already has).

## Decisions

- **Parallel policy cause.** New `RefusalReason::WorkGate` variant, a `work_gate_state` computed beside the review-gate state and threaded through planning the same way, plus `work_gate_overridden` on the report and a loud `WORK GATE OVERRIDDEN (--force):` output line. The work note is read once and shared with the archive snapshot.
- **Refuse by default.** Warn-only was considered and rejected: the motivating incident happened under an honor-system rule, and a warning trained to be ignored protects nothing. Refusal-with-force keeps the escape hatch explicit and audible.
- **Deterministic identity; missing, malformed, and unreadable are distinct.** `read_work_note` (display's reader) drops directory/entry/read errors, skips bad UTF-8 and bad titles, and returns the first exact-title match in filesystem order — adequate for a forgiving status view, unusable for a gate. The gate therefore uses its own capture: canonical `work.todo.md` when present; otherwise a unique exact-title `.todo.md`; multiple non-canonical candidates are ambiguous (malformed-class refusal); none is verified absence. A recognized note with bad title, bad UTF-8, or malformed items refuses force-overridably naming the cause; only verified absence or a valid empty checklist passes. I/O/inventory/confinement failures during capture are hard errors, never absence and never force-overridable. Display's reader is unchanged.
- **One captured byte stream feeds gate and archive.** Retirement already captures namespace bytes; the gate parses the work note from that same capture (post-snapshot-verify) and the archive's work entry is populated from the identical bytes — no reread that could disagree after a transient edit. `read_work_note`'s current independent reread for the summarized entry goes away. With archives disabled there is no snapshot; the gate still performs its single fallible capture and gates fresh materialization from it before any write. Recovery semantics are retained explicitly: a byte-identical already-published archive resumes retirement without re-gating (the original decision, including any force override, stands and remains visible in that run's report); if the work note (or any namespace byte) changed since publication the rebuilt archive no longer matches and retirement refuses even under force, preserving both archive and namespace; a force override never waives snapshot or namespace-integrity failures.
- **Deadlock remedy is convention.** Sign-off-shaped items live in the review gate, never as checklist items; the README Authoring section states this. A task-text exemption marker was rejected: item text is data, and a parser convention for it is surface without safety.
- **`--strict` untouched.** The gate is refusal-mode policy, not a diagnostic promotion; strict neither enables nor bypasses it.

## Risks / Trade-offs

- [Risk] Authors habitually leave merge-time tasks unchecked and reach for `--force` reflexively, re-creating the erosion this gate exists to stop. -> Mitigation: the override is announced and structured-recorded, and the convention is documented where authors write the checklist.
- [Risk] A change with a legitimately partial work note (parked follow-ups recorded as items) can no longer merge clean. -> Mitigation: follow-ups belong in the notebook's todo system, not the change's execution checklist; `--force` remains available with a loud record.

## Open Questions

- None blocking proposal approval. Spec home is `review-gating` (the existing merge-gate requirements); reviewer may redirect if a merge-policy home reads better.
