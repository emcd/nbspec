<!-- nbspec: change=add-designs-grammar notebook=nbspec note=proposals/add-designs-grammar/specifications/section_manifests.md hash=sha256:0217ba63d2caff99ce82868bcc3580f607f9ff33feb34c255b065ed645ab94c8 -->
# Section manifests

## Requirements

### Requirement: Framework defines bindings; the default ships as product detail

The framework defines artifacts, proposal parts, contracts, and storage profiles with class-id keys, storage locations and profiles, integral and differential modes, templates, and contract arguments. It does not hardcode any artifact inventory. The default structure ships as product detail (nbspec-default.toml) with summary, specifications, designs, and decisions; no tasks artifact (the tasks todo note is the live execution record). Decisions ship as authorable architecture decision records materialized whole under a proposal; they are not a reserved namespace. Persisted references resolve against known names (including `nbspec-default`); an unknown name refuses with a diagnostic naming the name. No migration machinery ships. The default is product detail and may change; breaking changes to the default are allowed.

#### Scenario: Existing default records resolve by name under current rules

- **WHEN** a persisted record names `nbspec-default`
- **THEN** it resolves by the same name to the shipped product structure and uses its current rules

#### Scenario: Unknown persisted structure name refuses by name

- **WHEN** a persisted record names an unknown structure
- **THEN** configuration refuses with a diagnostic naming the unknown name, before any planning

### Requirement: Structures declare artifacts, proposal parts, and contracts

Each structure declares an artifact inventory with dependencies, an omissible flag (default closed), storage locations and profiles, and authoring instruction. One structure definition per file; the slugified filename is the id. New files use kebab-case keys throughout: artifacts and proposal parts use class-id, storage location and profile under storage tables, integral or differential modes, optional template names, and contracts use arguments with require and accept.

#### Scenario: Single binding site survives the morph

- **WHEN** a proposal resolves an artifact's paths, dependencies, and targets
- **THEN** exactly one declaration (the structure) governs each artifact, with no second declaration to contradict it

### Requirement: Artifacts and proposal parts declare storage locations independently

Artifacts declare a storage location template and an optional storage profile — never a notebook-side location. Proposal parts declare a storage location template and an optional storage profile — never a filesystem destination. Storage locations bind {proposal-id} and {artifact-id} placeholders; profiles bundle a registered driver with its arguments (profile-only; declarations never name drivers or arguments directly). Notebook locations are relative to the proposal directory (for example specifications/{artifact-id}.md). When translating an ideas/13 example into a structure file, omit the illustrative proposals/{proposal-id}/ prefix. Profile and contract argument values coerce numeric and boolean literals to their text form (so heading-level = 2 reads as "2"). Template references are form-checked at load (kebab-case when present; resolution deferred, no files ship). Explicit storage media must select a backend (filesystem for artifacts, notebook for parts; absent is implicit); anything else refuses. Locations (file paths) are not block addresses: locations resolve from the binding, block addresses resolve from the contract's declared sections. Placeholders validate at load; unresolved tokens, uncontained destinations, and target collisions refuse before planning.

#### Scenario: Archive-only artifact needs no location

- **WHEN** a structure omits the artifact storage location
- **THEN** the document archives without persisting as a durable artifact

#### Scenario: Unresolved placeholder refuses at load

- **WHEN** a location template carries a token with no binding
- **THEN** configuration refuses before any planning

#### Scenario: Same interpretation in two storages

- **WHEN** one content interpretation is used with different profile arguments on each side under the same driver
- **THEN** each side resolves its own arguments under the same driver

#### Scenario: Notebook locations resolve change-relative

- **WHEN** a part declares a proposal-relative location such as specifications/{artifact-id}.md
- **THEN** rendering resolves it under the proposal directory

#### Scenario: Malformed template or medium refuses at load

- **WHEN** a part names a non-kebab-case template or an unsupported storage medium
- **THEN** configuration refuses before any planning

### Requirement: Differential parts declare operations; plain notes refuse

The default structure declares specifications and designs differential exclusively (breaking change from any former whole-write behaviour for those kinds). A native differential carrying no operation declaration is an authoring error: validation reports it and merge refuses it with no target, no archive, and no retirement. A new specification or design document is an ADDED differential against an absent target. A declared differential with no effective operations warns and skips without refusing. Integral parts in custom structures still materialize whole as declared. The shipped contracts name their grammar occupants: `openspec-specification` for specifications and `openspec-design` for designs; the retired names `delta-specification` and `design-note` route to no shipped grammar. The shipped `openspec-design` contract requires the `Context` and `Decisions` sections; custom `openspec-design` contracts may declare different required sections. Required sections apply to whole documents — authored integral designs, merged outputs, and durable targets — never to partial differential deltas, whose conformance is the section-delta grammar itself.

#### Scenario: Plain native differential refuses

- **WHEN** a specifications or designs note carries no operation declaration
- **THEN** merge refuses with the native authoring diagnostic and writes nothing, publishes nothing, and retires nothing

#### Scenario: Declared empty differential warns and skips

- **WHEN** a declared differential carries sections but no effective operations
- **THEN** planning warns, writes nothing for that document, and never falls back to whole-write

#### Scenario: New specification arrives as ADDED

- **WHEN** an ADDED differential targets an absent specification or design document
- **THEN** its added blocks become the initial content

#### Scenario: New design arrives as ADDED sections

- **WHEN** an ADDED Sections differential targets an absent design document
- **THEN** the document is built from the delta title, its preamble, and the added sections in delta order

### Requirement: Contracts declare content-interpretation bindings with validator configuration

Each named content contract binds one content interpretation to validation: either an external validator plus validator-specific configuration, or structural-only (native structural checks, no subprocess, no grant needed). Every contract carries arguments with require (sections that must appear) and accept (sections that may be addressed), plus any extra validator configuration and a default severity. Any proposal-part class may be declared unpaired: with no storage location and no pairing, its entries archive as content. Unpaired entries are ordinary cases of the model, not special entities. The contract is the interpretation made checkable: no separate interpretation entity exists. Severity promotes one way only — a merge-time flag promotes advisory findings to refusals globally and never demotes a contract-level refusal. Contracts name no shipped occupant: specific interpretations, section lists, validators, and templates ship in follow-up proposals under the same interfaces as third-party extensions. Contracts are reusable across projects and live under the same per-project / per-user-global layering as structures.

#### Scenario: Contract parameterizes its validator

- **WHEN** a document is validated under a contract that names an external validator
- **THEN** the validator runs with the contract's configured arguments, not hardcoded lists

### Requirement: Artifacts are integral; proposal parts declare integral or differential mode

Planning never sniffs content to decide how a document applies: mode is declared. Artifacts are always integral; proposal parts declare integral (carried as content, e.g. an abstract or summary) or differential (applied surgically) per entry. In the default structure, specifications and designs declare differential mode and summary and decisions declare integral mode. Each part side pairs with at most one artifact side; notebook-side and filesystem-side destinations are distinct address spaces with containment enforced on both. Third-party differential drivers define their own declaration semantics through parse results; native declaration uses Markdown sections without imposing them on third-party drivers.

#### Scenario: Empty differential warns and writes nothing

- **WHEN** differential sections carry no effective operations
- **THEN** planning warns, writes nothing, and never falls back to whole-write

#### Scenario: Integral part without a target archives, never writes

- **WHEN** an integral entry has no storage location binding a target
- **THEN** planning includes the content in the archive and schedules no durable artifact write

#### Scenario: Mixed change plans each document by its own mode

- **WHEN** one change carries a surgical differential, an integral summary document, and an empty differential
- **THEN** the differential applies surgically, the integral document materializes whole, and the empty differential warns and writes nothing — each with its own report line and no cross-contamination

### Requirement: Pairing requires one shared contract; merged output validates under the artifact side

A part pairs with an artifact only when both sides reference the same contract; differing contracts refuse as a mismatched pairing before any write. Merged-output validation is owned by the artifact-side contract in all cases — including when the pairing was proposed from the differential side — because the artifact side is what persists. For `openspec-design` targets that validation includes the contract's required sections on the merged whole document, checked before any write: a planned output missing a required section, or emptying one, refuses with the registry diagnostic naming the section, and no target is written, no archive is published, and no namespace is retired. Partial deltas are never held to whole-document section presence; only the merged whole document (or a fresh document built from ADDED sections) must carry every required section non-empty.

#### Scenario: Differing contracts refuse as mismatched pairing

- **WHEN** a proposal part references a different contract than its paired artifact
- **THEN** planning refuses with a mismatched-pairing diagnostic before any write

#### Scenario: Merged output answers to the artifact contract

- **WHEN** a surgical differential applies cleanly under a shared contract
- **THEN** the merged output is validated against the artifact-side contract before writing

#### Scenario: Invalid late binding refuses change-wide

- **WHEN** a proposal has a valid plan for one target and a later binding fails to resolve during planning
- **THEN** the whole change refuses with an unresolvable-binding diagnostic; no target is written, no archive is published, and the proposal namespace is not retired — an earlier valid state never excuses a later bad binding

#### Scenario: Creation missing a required section refuses before write

- **WHEN** an ADDED Sections delta builds a new design document without a `#### Context` unit
- **THEN** planning refuses with `missing-required-section` naming `Context` before any write, and no archive is published or namespace retired

#### Scenario: Succession emptying a required section refuses before write

- **WHEN** a section delta removes `Decisions`, or modifies it to an empty body, against an existing design target
- **THEN** merged-output validation refuses with the required-section diagnostic before any write, and the existing target, archive state, and namespace are untouched

### Requirement: File paths resolve from bindings; block addresses resolve from contracts

File paths come from exactly one source: the structure binding's declared storage locations. Block addresses come from exactly one source: the contract's declared sections. A location is not an address; neither side substitutes for the other. The artifact side is the single owner of the destination — proposal parts never name destinations, only bindings. A differential with no resolvable target writes nothing, archives nothing, and retires nothing.

#### Scenario: Destination ownership is singular and explicit

- **WHEN** a proposal part references a binding
- **THEN** the artifact side alone owns the destination; the part names no destination of its own

### Requirement: Built-in structural checks are distinct from external content validators

Grammar, coherence, and structural checks are built in: they always run, refuse per their own codes, and are not extensions. Content validation runs out-of-process through the extension protocol under the trust grant — including checks Nbspec ships itself, which use the identical path. Strict promotion applies to advisory findings from either source; it never demotes a refusal.

#### Scenario: Structural failure refuses without any extension

- **WHEN** a document violates a structural rule with no extension involved
- **THEN** planning refuses per the structural code, independent of the trust grant

### Requirement: One resolution and planning gate with explicit differential discrimination

The differential-vs-plain discriminator is the declared mode plus native declaration at a single gate: undeclared native differential content refuses as an authoring error, declared differentials with no effective operations warn and skip, and differential operations against an interpretation without a contract refuse fail-closed. Three extension states refuse distinctly — registered and granted proceeds, unregistered is a configuration error, registered-but-ungranted is a trust refusal — each before merge side effects, and before launch for unauthorized code.

#### Scenario: Undeclared address refuses before writes

- **WHEN** a differential names a section the applicable contract does not declare
- **THEN** planning refuses with a dangling-address diagnostic and writes nothing

#### Scenario: Unavailable extension refuses as configuration error

- **WHEN** a structure names a storage profile or interpretation with no registered extension
- **THEN** configuration validation errors before any planning, without attempting any launch

#### Scenario: Untrusted extension refuses before launch

- **WHEN** the selected extension is registered but the canonical project identity is not granted
- **THEN** planning refuses before the extension process is launched

#### Scenario: Declared blocks apply surgically through the normal merge path

- **WHEN** ADDED and MODIFIED differentials target contract-declared blocks
- **THEN** they apply against the target with byte-exactness guarantees, through the normal merge path with no target, archive, or retirement mutation outside the plan

### Requirement: One execution path — every validator runs out-of-process under the grant

All external validators SHALL execute through the v1 subprocess protocol. The user-global allowlist authorizes the canonical project identity; project configuration cannot grant trust to itself. For a granted project, per-project configuration is authoritative for executable selection and explicit invocation arguments. Registries list availability only. Proposal content cannot supply executable selection, invocation arguments, or effective extension configuration. Before launching any extension, preflight SHALL resolve and validate the executable, arguments, and effective parser or validator configuration for every binding in the operation's participating set and verify the project grant. Preflight scope is the operation's participating set: merge resolves every binding for the whole change before the first launch; `display differences` and `render --diff` resolve and validate every participating document's binding (drivers, registrations, grant, invocation shape) and run launch-free coherence for each before the first launch, with `display differences --document` narrowing the participating set to the named document. The survey inventory is the narrow census exception: bindings resolve per artifact kind, a successfully bound kind may launch and count before another kind's binding is resolved or fails, and that failure surfaces as error entries for its kind without refusing the survey. Each storage side binds independently: a side selecting no driver parses natively, a side selecting a driver uses that parser with the arguments resolved for that side, and when both sides of one document select drivers they SHALL agree or planning refuses. A parser or validator launched under the grant is a trusted executable, not a filesystem sandbox: it receives document text through the protocol, and no guarantee is made about its own effects beyond that input; the host operation's own writes remain exactly as its surface specifies, and nothing launches on a path whose preflight refuses. The resolved configuration and grant govern the run. An unavailable registration or invalid configuration refuses as a configuration error; a missing project grant refuses as a trust error. Neither permits any launch. The allowlist stores no invocation tuples, and preflight does not compare against any stored approved arguments or configuration. Changes to trust after preflight apply to subsequent runs.

#### Scenario: An available extension does not grant trust

- **WHEN** an ungranted project selects an available registration in its own configuration
- **THEN** preflight refuses before any extension launches, without target writes, archive publication, or namespace retirement.

#### Scenario: Template references are checked for form, resolved later

- **WHEN** a structure carries a template reference
- **THEN** the reference must be kebab-case or configuration refuses; resolution itself is deferred with template authoring, and no present reference launches anything

#### Scenario: Preflight snapshot governs the run

- **WHEN** a grant verified present at preflight is removed mid-run
- **THEN** the run continues under the snapshot; live revocation is deferred, not specified

#### Scenario: Survey census resolves bindings per kind

- **WHEN** a survey inventory holds one artifact kind whose external parser is registered and granted and another kind whose parser is unregistered
- **THEN** the first kind launches and counts while the second contributes error entries and a null unit total, and the survey still succeeds
- **AND** within each kind nothing launches before that kind's binding preflight passes

### Requirement: Structure files use a fixed TOML layout with kebab-case keys

structures/ holds one file per structure (filename is the id) with [[artifacts]], [[proposal-parts]], [[contracts]], and [[storage-profiles]] tables; templates/ holds content files; validators.toml and storage-drivers.toml are flat registries. Artifacts and proposal parts use class-id keys with storage location and profile subtables, integral or differential modes, and optional template names. Contracts use arguments tables with require and accept plus any extra validator configuration. Authority for names and precedence: per-project files override user-global ones; profile-only arguments apply (declarations never carry explicit driver arguments); only the user-global allowlist grants trust to a project identity; neither a project file nor a registry can grant trust. A structure MAY declare named [[storage-profiles]], each binding a registered driver to default arguments. An artifact or proposal part MAY reference a profile through its storage declaration. Unknown profiles SHALL refuse at structure load. On operations that bind both sides of a document, the artifact and part sides selecting different drivers SHALL refuse before any extension launch for that operation; an operation binding only one side (`display differences`, which binds the delta side and never opens the target) does not consult the other side's driver selection, so a cross-side difference alone does not refuse it.

#### Scenario: Layout violation refuses at load

- **WHEN** a structure file breaks the fixed layout or naming rules
- **THEN** configuration refuses before any planning

#### Scenario: Unknown storage profile refuses at load

- **WHEN** a storage declaration references a profile the structure does not declare
- **THEN** configuration refuses before any planning

#### Scenario: Conflicting driver selection refuses before launch

- **WHEN** an operation binding both sides of a document (merge planning or a `render --diff` preview) finds artifact and part sides selecting different drivers through their profiles
- **THEN** planning refuses before any extension launches for that operation

#### Scenario: One-side operation ignores a cross-side driver difference

- **WHEN** `display differences` runs for a document whose artifact side selects a different driver than its proposal-part side
- **THEN** the view parses the delta side only, does not open the target, and the cross-side difference alone does not refuse it

### Requirement: Default surgical merge needs no validator beyond structural checks

The default path — surgical differentials under a structural-only contract — is accepted with no extension involved: native structural checks plus the contract's section rules suffice. A proposal may also combine defects; refusal composes instead of partially applying.

#### Scenario: Structural-only surgical merge is accepted

- **WHEN** ADDED and MODIFIED differentials target contract-declared blocks under a structural-only contract
- **THEN** planning accepts and applies them with no validator subprocess and no trust grant involved

#### Scenario: Two simultaneous defects produce one refusal and no effects

- **WHEN** a single change carries both a dangling address and an ungranted extension
- **THEN** the run fails closed with a single refusal: no target is written, no extension is launched, no archive entry is added

### Requirement: Effective configuration resolves native-side under the existing grant

The v1 extension wire is unchanged (protocol / op / document only). Effective parser and validator configuration — profile arguments and exactly which arguments cross into a subprocess invocation — resolves native-side and is documented under the existing per-project trust grant. No new wire payload is implied.

#### Scenario: Unresolvable invocation refuses before any launch

- **WHEN** effective arguments or validator configuration cannot be resolved from the declared layers for a binding
- **THEN** the run fails closed before the first launch of the run, with every binding validated first — preflight resolves the whole effective configuration live (identity, arguments, validator config), not just names and grants, and nothing is compared against a stored tuple because none exists

#### Scenario: Wire carries no configuration

- **WHEN** an extension is invoked under a structure with parser and validator configuration
- **THEN** the wire request carries only protocol, op, and document, and all configuration stays native-side or in documented invocation arguments

### Requirement: Contract diagnostic detail codes

The contract registry owns these `detail` values, emitted under
the `invalid-content-interpretation` umbrella because contracts
declare them: `required-artifact-empty`,
`missing-required-section`, and `empty-required-section`.
Diagnostics for contract-declared structural failures SHALL carry
`code` = `invalid-content-interpretation` and `detail` from
this list. New detail codes join this registry only via spec
delta here.

#### Scenario: Missing required section carries its registry detail

- **WHEN** validation reports a contract-declared required section
  absent from an authored document
- **THEN** the diagnostic carries `code` =
  `invalid-content-interpretation` and `detail` =
  `missing-required-section`

### Requirement: Paired artifacts declare authoring instruction
Every artifact SHALL declare a non-blank authoring instruction.
Existing source validation is preserved unchanged: every artifact
effective source (explicit, or its own class-id by default) SHALL
resolve to a declared proposal part, and ambiguous pairing SHALL
refuse. Because a valid artifact therefore always pairs with a
proposal part, structure loading SHALL refuse any structure whose
artifact declares no instruction or a blank (whitespace-only) one,
naming the artifact class-id, for every operation that resolves
the structure. A standalone proposal part with no paired artifact
declares no instruction and is exempt: proposal parts carry no
instruction field, so guidance attaches only on the artifact side
of a pairing.

#### Scenario: Artifact without instruction refuses load
- **WHEN** a structure declares an artifact whose effective source
  resolves to a proposal part and the artifact declares no instruction
- **THEN** loading the structure fails with a refusal naming the
  artifact class-id
- **AND** no operation proceeds against that structure

#### Scenario: Blank instruction counts as absent
- **WHEN** an artifact declares an instruction containing only
  whitespace
- **THEN** loading the structure refuses as if the instruction were
  absent

#### Scenario: Standalone integral proposal part loads without guidance
- **WHEN** a structure declares an integral proposal part with no
  paired artifact
- **THEN** the structure loads normally; the part carries no
  instruction obligation

#### Scenario: Unresolved artifact source still refuses
- **WHEN** an artifact effective source names no declared proposal
  part
- **THEN** loading the structure refuses under the existing source
  validation, unchanged by this requirement

#### Scenario: Default structure loads
- **WHEN** the embedded default structure is resolved
- **THEN** it loads without refusal, because every artifact declares
  authoring instruction

### Requirement: Proposal terminology and control-plane identity

Terminology SHALL use proposal for the collection under
`proposals/<proposal-id>/` in a notebook, summary for the
introduction part of a proposal, and change only for a single
delta entry applying operations to one durable document. The
control-plane note SHALL be `RECORD.md`, a JSON payload in a
markdown fence carrying exactly the keys `proposal_id`,
`record_version`, `structure`, `title`, `status`, `notebook`,
`created_at`, `updated_at`, and `repository_commits`. The
execution checklist SHALL be the tasks todo note
(`tasks.todo.md`). Identifiers on CLI, MCP, and structured
surface SHALL spell `proposal_id` (CLI value name
`proposal-id`); no `change_id` surface spelling remains. Migration SHALL
resolve the prior effective checklist under the prior gate's
identity rules (canonical file, else the unique exact-title
`work` fallback) and carry that note to the tasks identity
preserving checked state; ambiguity or collision refuses the
migration step. A root todo note still titled `work` beside
`RECORD.md` is a mixed layout and refuses at load.

#### Scenario: Scaffold writes the renamed control plane

- **WHEN** a proposal is created
- **THEN** the namespace contains `RECORD.md`, `summary.md`,
  and `tasks.todo.md`, and no `meta.md`, `proposal.md`, or
  `work.todo.md`

#### Scenario: Structured payloads spell proposal_id

- **WHEN** a client reads the display status structured payload
- **THEN** it carries `proposal_id` and no `change_id` key

#### Scenario: Fallback checklist identity carries across migration

- **WHEN** a namespace's prior effective checklist is a renamed
  root todo note titled `# [x] work` (canonical file absent)
  and the namespace migrates
- **THEN** that note becomes `tasks.todo.md` titled
  `# [x] tasks` with checked state preserved, before the
  namespace is exposed to merges; ambiguity or a collision
  with an existing tasks note refuses the migration step
  without deleting either note

### Requirement: Default decision records require ADR sections

Under the default structure, an authored decision record SHALL carry nonempty `## Status`, `## Context`, `## Decision`, `## Alternatives Considered`, and `## Consequences` sections. The default `decision-contract` declares exactly those sections as required, and proposal validation (`validate proposal`, or the proposal portion of a sweep) refuses an authored decision record that omits any of them or leaves any empty, through the contract diagnostic details already registered for required sections. This enforcement is scoped to proposal validation: durable artifact sweeps check native integral records for presence only, and merge materializes integral decision records whole without rerunning the section checks. Decision records remain integral: each record materializes whole as one durable document, and reversal is authored as a new record superseding the prior ruling.

#### Scenario: Complete authored decision record passes proposal validation

- **WHEN** proposal validation evaluates an authored decision record with an H1 heading and all five required sections carrying content
- **THEN** proposal validation reports no diagnostic for that record

#### Scenario: Proposal validation refuses decision record missing a required section

- **WHEN** proposal validation evaluates an authored decision record omitting `## Alternatives Considered`
- **THEN** proposal validation refuses with `code` = `invalid-content-interpretation` and `detail` = `missing-required-section` naming the missing section

#### Scenario: Proposal validation refuses empty required decision section

- **WHEN** proposal validation evaluates an authored decision record whose required section heading carries no content
- **THEN** proposal validation refuses with `detail` = `empty-required-section` for that section

#### Scenario: Durable sweeps and merge do not recheck decision sections

- **WHEN** an artifacts sweep evaluates a durable decision record, or merge materializes an integral decision record
- **THEN** neither reruns the required-section checks: the sweep remains presence-only for native integral records and merge writes the record whole

### Requirement: Configuration resolution absolutizes at the boundary and gates the global tier
Configuration resolution SHALL absolutize a relative project root against the process current directory at the configuration boundary before any approots resolution, on every entry path, so one approots-backed resolution serves all root shapes and no lexical fork remains. A set-but-empty `NBSPEC_CONFIG_DIR` SHALL refuse as an empty-path configuration error on every root shape. The declared environment SHALL be captured once as a caller-supplied environment snapshot, and both presence selection and resolver validation SHALL consume that one capture (passed through the deterministic configuration seam): presence, emptiness, and value SHALL all derive from that one capture without a platform-probe resolve and without a second read of the variable: nbspec code derives only the state (absent, empty, or present) from the capture, and the declared-only resolver consumes the snapshot itself at tier reach to validate and return the value. Environment names match case-sensitively under snapshot capture on every platform, including Windows (where live lookup is case-insensitive); the declared name is exactly `NBSPEC_CONFIG_DIR`. The snapshot SHALL govern only the declared-variable tier; user-directory platform derivation for the global layer SHALL keep live-provider semantics (including passwd-database and known-folder fallbacks), so assigning a snapshot never drops or redirects the existing user settings source. The user-global layer (the global settings file, the flat registries beside it, and the `trusted_projects` allowlist it alone may grant) SHALL resolve through a resolver chain that omits the site tier: a site-tier resolution SHALL supply nothing to that layer, preserving user-tier-only sourcing exactly as before this adoption. Platform temporary bases are the scoped exception: the `Temporary` class may resolve site-provided bases for render scratch, and that acceptance SHALL NOT extend to the configuration layer. Render scratch SHALL resolve in order: the configured scratch directory, else a private verified anchor under the platform `Temporary` root, else the local `.auxiliary/temporary` fallback. The anchor is the root's `nbspec` directory: created with owner-only permissions when absent (atomic creation; a losing racer re-verifies or falls back), or reused only when already private at inspection — directory, non-symlink, owned by the effective user, and owner-only mode exactly; wider permissions are never repaired into trust (a previously writable anchor may contain foreign descendants), and any wider, foreign, linked, or unverifiable anchor refuses to the local fallback untouched. Before descent, every existing component of the in-anchor path (`renders`, notebook, proposal destination ancestors) SHALL be inspected non-symlink directory (absent components are created owner-only inside the verified anchor); a linked or non-directory component refuses to the local fallback. The temporary root path itself SHALL satisfy an explicit parent predicate before anchoring: a non-symlink directory that is either protected user-owned (owned by the effective user with no group/other write permission) or an appropriately owned sticky shared directory (sticky bit set and owned by the effective user or root); any other shared or untrusted parent — including a readable nonsticky other-writable directory — refuses to the local fallback. This is an acceptance rule over the inspected tree, not adversarial-race support. Anchor and path verification is a stable-tree inspection: concurrent mutation during a render is outside this contract. On Windows, privacy cannot be established without ACL inspection, so the platform anchor path SHALL NOT be used and scratch falls back to the local path unless configured. Platform temporary bases are site-provided by nature (on Linux, an absolute `TMPDIR` else `/tmp`; `XDG_RUNTIME_DIR` belongs to the Execution class and SHALL NOT be used for scratch) and are accepted for scratch only as just bounded. Global settings paths SHALL join their file suffixes through the same validated appendages rather than manual path joins. All other layering is unchanged: explicit environment override, then the user-global `project_configuration_directory` setting, then the conventional local `.auxiliary/configuration/nbspec` composition, with per-key project-over-global merging and archive-directory confinement staying nbspec-owned.

#### Scenario: Relative root resolves through the unified path
- **WHEN** configuration loads outside a Git repository, where the project root falls back to the relative `.`
- **THEN** resolution proceeds through the approots path from the cwd-absolutized root and the conventional local configuration directory under the current directory is honored

#### Scenario: Empty declared environment refuses everywhere
- **WHEN** `NBSPEC_CONFIG_DIR` is set to an empty value and configuration loads from a relative root
- **THEN** loading refuses with an empty-path configuration error instead of silently ignoring the variable

#### Scenario: Site tier supplies nothing to the global layer
- **WHEN** a simulated environment offers both a user-tier global file (granting a trusted project and setting a schema) and a site-tier global file (granting a different project and setting a different schema)
- **THEN** the user-tier file governs the global layer and the site-tier file contributes nothing to settings, registries, or the allowlist
- **AND** when only the site-tier file exists, the global layer reads as absent for settings, registries, and the allowlist alike (defaults, no registry entries, empty allowlist), all bound to the one resolved user-tier global root of the operation

#### Scenario: Declared environment is honored from the snapshot
- **WHEN** `NBSPEC_CONFIG_DIR` names an exact directory in the captured environment
- **THEN** that directory is the project configuration directory, validated by the resolver at reach, with no platform-probe resolution performed to detect it

#### Scenario: Scratch defaults to the private temporary anchor, then local fallback
- **WHEN** no scratch directory is configured and a platform temporary root resolves
- **THEN** the render destination is the verified private anchor (`nbspec` directory, owner-only) under that root joined to `renders/<notebook>/<proposal-id>`
- **AND** when no platform temporary root resolves or the anchor is unsafe (symlink, foreign-owned, or unverifiable), the destination is the local `.auxiliary/temporary/nbspec/renders/<notebook>/<proposal-id>` path

#### Scenario: Unsafe pre-existing temporary anchor falls back
- **WHEN** the anchor path under the platform temporary root already exists as a symlink
- **THEN** renders take the local fallback path and nothing under the symlink target is created, replaced, or read

#### Scenario: Wider anchor with unsafe contents falls back untouched
- **WHEN** the anchor pre-exists wider than owner-only and contains a symlinked descendant naming a sentinel file outside the anchor
- **THEN** renders take the local fallback path, the anchor permissions are not repaired into trust, and the sentinel file is byte-identical afterwards

#### Scenario: Untrusted temporary parent falls back
- **WHEN** the platform temporary root is a real nonsticky other-writable directory
- **THEN** renders take the local fallback path and nothing is created under the untrusted parent

#### Scenario: Windows scratch takes the local fallback
- **WHEN** no scratch directory is configured on Windows
- **THEN** the render destination is the local `.auxiliary/temporary` path, because platform-anchor privacy cannot be established there without ACL inspection
