<!-- nbspec: change=add-diagnostic-codes notebook=nbspec note=proposals/add-diagnostic-codes/designs/diagnostic-code-taxonomy.md hash=sha256:153390ff427c7b7f6f61131c032f0bdb25df991a9e1a5c397216fa6497549d9e -->
# Diagnostic code taxonomy

## Context

`validation::Diagnostic` has thirteen construction sites today (one struct literal for required-artifact absence, the rest through the `document_diagnostic` helper). The seven codes named in todos/3 (2026-07-05) predate the H1 and required-section rules (v0.2.1) and the empty-required-section rule, so the enumeration is completed here from the live site list rather than copied from the todo.

## Goals / Non-Goals

- Goals: every validation diagnostic carries a stable, branchable kind; structured consumers gain it without any text-format churn; adding a rule without a code is impossible by construction.
- Non-goals: no message rewording; no text-line format change; merge `RefusalReason` untouched (already typed); no CLI flag or opt-in — the field is always present in structured data.

## Decisions

- **Typed umbrella enum, string detail.** `code` is a two-value enum (`invalid-storage-format`, `invalid-content-interpretation`) so every construction site must assign a layer — an unassigned site does not compile. `detail` is registry-owned open data (string): format/interpretation registries evolve their code lists without touching this surface's enum, which is exactly the federation point. A free-form `code` string was rejected because it cannot enforce layer assignment.
- **Complete site mapping.** Required-artifact absence -> interpretation/`required-artifact-empty`; H1 absence -> storage/`missing-h1-heading`; required-section absence -> interpretation/`missing-required-section`; required-section empty -> interpretation/`empty-required-section`; no delta sections -> interpretation/`no-delta-sections`; the four empty-delta-section sites -> interpretation/`empty-section`; duplicate requirement -> interpretation/`duplicate-requirement`; no normative text -> interpretation/`missing-normative-text`; no scenario block -> interpretation/`missing-scenario`; empty scenario -> interpretation/`empty-scenario`. Two umbrella values, ten detail codes, thirteen sites.
- **Layering is federated, with two umbrella codes.** The operator preference (2026-12-15) is federated registries over one flat enumeration: `code` carries exactly `invalid-storage-format` or `invalid-content-interpretation`, and `detail` carries the specific code from the producing layer's registry. Storage registries own format-shape codes (Markdown: `missing-h1-heading`); interpretation registries own grammar codes (`missing-scenario`, `missing-normative-text`, `duplicate-requirement`, `no-delta-sections`, `empty-section`, `empty-scenario`); contract-declared structural codes (`required-artifact-empty`, `missing-required-section`, `empty-required-section`) ride the interpretation umbrella, whose contracts declare them. This surface owns only the umbrella pair; extension parsers/validators keep their own finding codes outside both umbrellas (existing channels). A flat ten-value enumeration in this surface was rejected: it would enshrine one format's and one interpretation's codes as universal MCP contract.
- **Codes stay out of the text block.** Interpolating `[code]` into `failure_report` lines was rejected: the spec pins the text format for log scrapers, and structured consumers already receive `code` losslessly. If a future text consumer needs it, that is a separate, deliberate format change.
- **Registry governance with named homes.** Detail registries are seeded normatively in this change: Markdown storage codes (`missing-h1-heading`) in a new `markdown-storage` specification; delta-grammar interpretation codes (`no-delta-sections`, `empty-section`, `duplicate-requirement`, `missing-normative-text`, `missing-scenario`, `empty-scenario`) in `merge-delta-sections`; contract-declared codes (`required-artifact-empty`, `missing-required-section`, `empty-required-section`) in `section-manifests`, emitted under the interpretation umbrella because contracts declare them. New validation rules assign an umbrella by producing layer and join the owning registry via that registry's spec delta; this surface's spec changes only if the umbrella pair itself changes.
- **Rust source break stated plainly.** `Diagnostic` is a public struct with public fields (`src/validation.rs`): adding required `code`/`detail` fields breaks downstream struct literals and exhaustive destructuring, while tolerant JSON consumers gain fields additively. No compatibility mechanism (no `Default` impl, no builder) — pre-1.0 intentional break, shipped under the breaking-change posture with a changelog entry at release.

## Risks / Trade-offs

- [Risk] Consumers branch on codes and a future taxonomy refinement breaks them. -> Mitigation: codes are additive-only by policy; renaming or removing a code is a breaking spec change requiring its own delta and review, same as any contract change.
- [Risk] Enum exhaustiveness forces a code decision at sites where the kind is genuinely ambiguous (the four empty-section variants share one code). -> Mitigation: sharing is deliberate — the section name already travels in `message` and `note` context; kind-level branching does not need per-section codes.

## Open Questions

- None blocking proposal approval.
