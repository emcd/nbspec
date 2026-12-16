<!-- nbspec: change=rename-change-terminology notebook=nbspec note=proposals/rename-change-terminology/specifications/review-gating.md hash=sha256:aeed52ca11d697d7567dfc7964e8217735d53878304fa719c3f9aa9187ee0a44 -->
# review-gating

## Requirements

### Requirement: Verdict recording

The `review` verb MUST record each verdict as ONE new immutable note under `proposals/<proposal-id>/verdicts/`, whose body carries a fenced JSON object containing: reviewer identity, gate name, verdict value (`approve` or `revise`), the proposal's aggregate content hash at recording time, an RFC 3339 timestamp, and a comment (REQUIRED for `revise` — the findings reference that makes the revision actionable; optional for `approve`). The note name MUST be collision-resistant (recorded timestamp plus a random suffix); the name MUST NOT serve as the semantic ordering key. Existing verdict notes MUST never be modified or removed by the verb. Reviewer identity resolves from an explicit `--reviewer` argument when given, else from Git identity (`user.name`); when neither yields a non-empty identity, the verb MUST refuse with a clear diagnostic and create no note. Comment intake is split by source: `--comment` takes literal comment content on every surface and MUST NOT interpret any value (including `-`) as a stdin or file marker; the CLI additionally accepts `--comment-file <path>`, which reads the comment from the named file, or from standard input when the path is `-`. The two options MUST be mutually exclusive (supplying both is a usage error). `--comment-file` is a CLI-only affordance: the MCP tool exposes only the literal `comment` string, because file paths and standard input are client-side notions. A `--comment-file` that cannot be read MUST refuse with a diagnostic naming the path and create no note; comment content read from a file is subject to the same non-whitespace requirement as inline content where a comment is required.

#### Scenario: Approving verdict recorded

- **WHEN** a reviewer runs `nbspec review <proposal-id> --gate merge --verdict approve`
- **THEN** a new note is created under `proposals/<proposal-id>/verdicts/` with verdict `approve`, gate `merge`, the current aggregate content hash, and the resolved reviewer identity
- **AND THEN** no existing verdict note is modified or removed

#### Scenario: Revise verdict recorded with comment

- **WHEN** a reviewer runs `nbspec review <proposal-id> --gate merge --verdict revise --comment "findings at <selector>"`
- **THEN** the created note carries verdict `revise` and the comment text
- **AND THEN** the proposal's lifecycle status is unchanged (verdicts observe; they do not transition lifecycle)

#### Scenario: Revise without a comment refused

- **WHEN** a reviewer runs `nbspec review <proposal-id> --verdict revise` with no comment (or a whitespace-only comment)
- **THEN** the verb refuses with a diagnostic explaining that a revise verdict must name its findings
- **AND THEN** no note is created

#### Scenario: Comment read from a file or standard input

- **WHEN** a reviewer runs `nbspec review <proposal-id> --verdict revise --comment-file findings.md`, or `--comment-file -` with the findings text piped on standard input
- **THEN** the recorded comment is the file (or standard-input) contents
- **AND THEN** `--comment -` records the literal string `-` on every surface (no stdin semantics inside `--comment`)

#### Scenario: Conflicting comment sources refused

- **WHEN** a reviewer supplies both `--comment` and `--comment-file` in one invocation
- **THEN** the invocation is refused as a usage error
- **AND THEN** no note is created

#### Scenario: Unreadable comment file refused

- **WHEN** `--comment-file` names a path that cannot be read
- **THEN** the verb refuses with a diagnostic naming the path
- **AND THEN** no note is created

#### Scenario: Unknown gate refused

- **WHEN** a reviewer names a gate that the proposal's schema does not define (slice 1 defines only `merge`)
- **THEN** the verb refuses with a diagnostic naming the known gates
- **AND THEN** no note is created

#### Scenario: Missing reviewer identity refused

- **WHEN** no `--reviewer` argument is given and Git `user.name` is unset or empty
- **THEN** the verb refuses with a diagnostic explaining how to supply an identity
- **AND THEN** no note is created

#### Scenario: Concurrent verdicts do not conflict

- **WHEN** two recordings occur near-simultaneously — whether from one reviewer or many, possibly in concurrent invocations
- **THEN** each verdict lands as its own uniquely named note
- **AND THEN** no shared file is contended and Git treats the outcome as additive (no content conflict)

### Requirement: Aggregate content hash

The system MUST compute a proposal's aggregate content hash as the SHA-256 digest over the sorted sequence of (tree_path, body_hash) pairs of the proposal's FULL rendered artifact set — the same byte-for-byte rendered content that `nbspec render` produces. Adding, removing, or renaming an artifact MUST change the aggregate hash even when no artifact body changes.

#### Scenario: Deterministic for unchanged content

- **WHEN** the aggregate hash is computed twice for a proposal whose notes have not changed
- **THEN** both computations yield the same hash

#### Scenario: Body edit changes the aggregate

- **WHEN** any artifact note's body changes
- **THEN** the aggregate hash changes

#### Scenario: Set membership changes the aggregate

- **WHEN** an artifact note is added, removed, or renamed without any body edit to other artifacts
- **THEN** the aggregate hash changes

### Requirement: Staleness and gate applicability

A verdict MUST be considered current if and only if its stored aggregate hash equals the proposal's current aggregate hash; hash mismatch is the ONLY staleness condition. A verdict whose gate differs from the gate under evaluation MUST be treated as non-applicable, never as expired or stale.

#### Scenario: Verdict goes stale on content change

- **WHEN** an approving `merge` verdict exists and any artifact subsequently changes
- **THEN** the verdict is reported stale, identifying the hash it bound

#### Scenario: Gate mismatch is non-applicability

- **WHEN** a verdict exists for a gate other than the one being evaluated
- **THEN** the verdict is excluded from that evaluation as non-applicable
- **AND THEN** it is not reported as stale or expired

### Requirement: Supersession

When one reviewer has recorded multiple verdicts for the same gate, the newest MUST supersede that reviewer's older verdicts for that gate. Recency is determined by the recorded RFC 3339 timestamp inside the verdict payload, with the collision-resistant note identifier as a deterministic tie-breaker. Verdicts from distinct reviewers MUST coexist independently. Superseded verdict notes remain in the namespace as history.

#### Scenario: Newer same-gate verdict supersedes

- **WHEN** a reviewer records `revise` and later records `approve` for the same gate
- **THEN** evaluation considers only the `approve` verdict for that reviewer
- **AND THEN** the superseded verdict note remains in the namespace as history

#### Scenario: Distinct reviewers coexist

- **WHEN** two reviewers each record a verdict for the same gate
- **THEN** each reviewer's latest verdict is evaluated independently

#### Scenario: Timestamp tie broken deterministically

- **WHEN** two verdicts from the same reviewer for the same gate carry identical recorded timestamps
- **THEN** evaluation breaks the tie by the collision-resistant note identifier
- **AND THEN** repeated evaluations yield the same winner

### Requirement: Strict verdict parsing

Evaluation MUST read verdict notes via resolved filesystem paths and MUST parse every candidate note in the `verdicts/` namespace strictly. A malformed or near-miss note MUST fail the evaluation loudly, naming the offending note; silent skips are forbidden (an unreadable verdict blocks the gate rather than vanishing from it). In merge, a parse failure surfaces as a plan-phase refusal (see Merge gate enforcement); in display, as an explicit parse-failure status. Parsing MUST tolerate CRLF line endings and MUST recognize fences only as whole trimmed lines.

#### Scenario: Malformed verdict note blocks evaluation

- **WHEN** a note in `verdicts/` cannot be parsed as a well-formed verdict
- **THEN** gate evaluation fails with a diagnostic naming that note
- **AND THEN** the malformed note is NOT silently excluded from evaluation

#### Scenario: CRLF-normalized note still parses

- **WHEN** a verdict note's line endings have been normalized to CRLF by Git checkout settings
- **THEN** the note parses identically to its LF form

### Requirement: Merge gate enforcement

`nbspec merge` MUST refuse to execute when no current approving `merge`-gate verdict exists, reporting the refusal in the plan phase alongside existing refusal kinds (all refusals collected before any write). The refusal MUST distinguish four kinds: "no verdict", "verdict stale" (naming the bound hash), "latest verdict is revise", and "verdict unparseable" (naming the offending note). All four are plan-phase POLICY refusals: `--force` MUST override them, and the override MUST be reported in merge output. (`--force` continues to never override unsupported-delta refusals — integrity, not policy.) In slice 1, any single current approving verdict satisfies the gate.

#### Scenario: Merge refused without verdict

- **WHEN** `nbspec merge <proposal-id>` runs and the proposal has no `merge`-gate verdicts
- **THEN** the plan reports a review-gate refusal ("no verdict") and nothing is written

#### Scenario: Merge refused on stale approval

- **WHEN** the only approving `merge` verdict binds a superseded aggregate hash
- **THEN** the plan reports the verdict as stale, naming the bound hash and the current hash, and nothing is written

#### Scenario: Merge refused when latest verdict is revise

- **WHEN** the evaluating reviewer's latest `merge`-gate verdict is `revise`
- **THEN** the plan reports a review-gate refusal ("latest verdict is revise", with the reviewer and comment reference) and nothing is written

#### Scenario: Merge refused on unparseable verdict

- **WHEN** any note in `verdicts/` fails strict parsing
- **THEN** the plan reports a review-gate refusal ("verdict unparseable", naming the note) and nothing is written
- **AND THEN** the refusal is `--force`-overridable like the other review-gate refusal kinds

#### Scenario: Merge proceeds with current approval

- **WHEN** a current approving `merge`-gate verdict exists
- **THEN** the merge proceeds per the existing merge contract

#### Scenario: Force override is loud

- **WHEN** `nbspec merge <proposal-id> --force` runs without a current approving verdict
- **THEN** the merge proceeds and the output states that the review gate was overridden

### Requirement: Verdict visibility

`nbspec display status` MUST surface verdict status per gate AND per reviewer: for each known gate, each reviewer's latest verdict is listed separately (current approval, stale approval, or revise outstanding, with reviewer and timestamp), or absence when no verdicts exist. Supersession is an evaluation detail; the display summary shows every reviewer's latest position. Verdict notes MUST never materialize to repository documentation targets. The merge-time proposal archive MUST include each verdict note EXPLICITLY (archive inclusion is not automatic for change-namespace content), placed under `<proposal-id>/verdicts/` and sorted by archive path to preserve deterministic archive output.

#### Scenario: Display shows current approval

- **WHEN** a current approving `merge` verdict exists and `nbspec display status <proposal-id>` runs
- **THEN** the output includes the gate, verdict, reviewer, and timestamp

#### Scenario: Display lists each reviewer's latest position

- **WHEN** two reviewers have recorded `merge`-gate verdicts (one approve, one revise)
- **THEN** the display output lists both reviewers' latest verdicts separately
- **AND THEN** neither reviewer's position hides the other's

#### Scenario: Display shows staleness

- **WHEN** the only approving verdict is stale
- **THEN** the display output marks it stale rather than omitting it

#### Scenario: Archive preserves the review trail

- **WHEN** a proposal with verdicts is merged and archived
- **THEN** the archive contains each `verdicts/` note alongside `RECORD` and `tasks`, sorted by archive path
- **AND THEN** no verdict content is written into the repository tree

### Requirement: Merge refuses while work items remain unchecked

`nbspec merge` SHALL refuse at planning time — before any target write, archive publication, or namespace retirement — when the proposal's tasks note contains unchecked items, reporting how many of how many remain. `--force` SHALL override this refusal, and the override SHALL be announced in the merge output and recorded in the structured report; force SHALL NOT override snapshot or namespace-integrity failures. Tasks-note identity is deterministic: the scaffolded `tasks.todo.md` is the tasks note when present; absent it, a unique exact-title ("# [ ] tasks" or "# [x] tasks") `.todo.md` note is the tasks note, multiple such candidates are ambiguous, and no candidate is verified absence. A recognized tasks note with a bad title, invalid UTF-8, or malformed items SHALL refuse the same way (force-overridable), naming the cause. Only verified absence, a valid empty checklist, or a fully checked note SHALL NOT gate the merge. I/O, inventory, or confinement failures while locating or reading the tasks note SHALL be hard errors, never treated as absence and never force-overridable. The gate SHALL parse the same captured work bytes that populate the archive's tasks entry, from a single read. With archives disabled, a fresh merge SHALL apply this gate from that single capture before writing targets. Re-running merge after a byte-identical archive was already published SHALL resume retirement without re-gating; the original gate decision stands. This gate is independent of `--strict`.

#### Scenario: Unchecked items refuse without force

- **WHEN** a merge runs for a proposal whose tasks note has unchecked items and neither review-gate nor drift refusals apply
- **THEN** the merge refuses, naming the unchecked count (for example "1 of 3 work items unchecked")
- **AND** no target is written, no archive is published, and the namespace is not retired

#### Scenario: Force overrides loudly

- **WHEN** the same merge runs with `--force`
- **THEN** the merge proceeds
- **AND** the output announces the override and the structured report records `tasks_gate_overridden` with the refusal cause

#### Scenario: Completed, empty, or verifiably absent tasks note proceeds

- **WHEN** every work item is checked, the checklist is validly empty, or no work-note candidate exists (verified absence)
- **THEN** this gate does not refuse the merge

#### Scenario: Malformed or ambiguous tasks note refuses

- **WHEN** the canonical tasks note has a bad title, invalid UTF-8, or malformed items — or multiple exact-title candidates make the tasks note ambiguous
- **THEN** the merge refuses, naming the cause, unless `--force` is given
- **AND** no target is written, no archive is published, and the namespace is not retired

#### Scenario: Unreadable tasks note is a hard error

- **WHEN** locating or reading the tasks note fails on I/O, inventory, or confinement
- **THEN** the merge fails with that hard error — not as absence, and not overridable by `--force`

#### Scenario: Archives-disabled merge still gates fresh writes

- **WHEN** archiving is disabled and the tasks note has unchecked items
- **THEN** the merge refuses before writing any target, exactly as with archiving enabled

#### Scenario: Byte-identical published archive resumes without re-gating

- **WHEN** materialization published an archive after a recorded work-gate override, retirement did not complete, and the live namespace still rebuilds that archive byte-for-byte (including the same unchecked work items)
- **THEN** retirement resumes without re-evaluating the work gate or requiring a new force override

#### Scenario: Post-publication work edits prevent retirement

- **WHEN** the archived tasks note is edited after publication
- **THEN** the rebuilt archive no longer matches and merge refuses retirement, including under `--force`
- **AND** the published archive and live namespace are preserved

