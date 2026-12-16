<!-- nbspec: change=rename-change-terminology notebook=nbspec note=proposals/rename-change-terminology/specifications/target-ownership.md hash=sha256:e4a84d67de8df5157b05e8509c355e7067ed259f53653f33ef7e14428e16de45 -->
# target-ownership

## Requirements

### Requirement: Provenance ownership of merge targets

Every repository target written by `nbspec merge` MUST carry a provenance header recording the materializing proposal, source notebook and note, and the content hash of the materialized body. The proposal named in a target's provenance header is the target's OWNER. The persisted provenance header token remains `change=` (its historical spelling is the on-disk format); its value is the owning proposal's id, and already-stamped targets remain owned under that token. Ownership transfers whenever a merge writes the target: the header always names the most recent materializing proposal.

#### Scenario: Provenance header written on merge

- **WHEN** a proposal materializes a target
- **THEN** the written file begins with a provenance header naming that change and the content hash of the written body

#### Scenario: Ownership transfers on succession

- **WHEN** a second proposal later materializes the same target
- **THEN** the target's provenance header afterward names the second proposal

### Requirement: Clean succession

When a merge plans to write a target owned by a DIFFERENT proposal, and the target's current content matches the content hash recorded in its own provenance header, the merge MUST proceed without `--force` and MUST announce the takeover in merge output, naming the previous owning proposal and the succeeding proposal. The succession test compares the target's CURRENT content against the hash in its OWN provenance header — the existing drift computation — never the proposed new content against the old header.

#### Scenario: Clean succession proceeds without force

- **WHEN** a proposal with a satisfied review gate merges onto a target owned by another proposal whose current content matches its recorded provenance hash
- **THEN** the merge proceeds without `--force`
- **AND THEN** the merge output announces the takeover, naming both proposals

#### Scenario: Succession is never silent

- **WHEN** any clean succession occurs
- **THEN** the merge output states the previous owner and the new owner (operators see the inheritance rather than guessing why no force was needed)

### Requirement: Drifted takeover remains force-gated

When a merge plans to write a target owned by a different change and the target's current content does NOT match the hash in its provenance header, the plan MUST refuse before any write, stating that the target has drifted from its recorded provenance and naming the owning proposal; `--force` MUST override, loudly, per existing force semantics.

#### Scenario: Drifted takeover refused

- **WHEN** a proposal merges onto another proposal's target that has been modified since its materialization
- **THEN** the plan reports a drift refusal naming the owning proposal and nothing is written

#### Scenario: Force override of drifted takeover is loud

- **WHEN** the same merge reruns with `--force`
- **THEN** the merge proceeds and the output states that a drifted target was overwritten

### Requirement: Succession scope

Clean succession MUST relax only the ownership refusal. Review-gate refusals and unsupported-delta refusals MUST retain their existing semantics and force requirements unchanged.

#### Scenario: Unreviewed successor still refused

- **WHEN** a proposal without a current approving merge verdict merges onto a cleanly successible target
- **THEN** the plan reports the review-gate refusal and nothing is written
- **AND THEN** the clean-succession recognition does not bypass the review gate

