<!-- nbspec: change=add-display-instructions notebook=nbspec note=proposals/add-display-instructions/designs/display-instructions.md hash=sha256:1cbb4a346e3201baf613571414b448fadf85a7f2e28bff19357d91ea14e69789 -->
# display-instructions

# Display split and instructions view

## Context

Structures declare per-artifact authoring instruction text (the default
structure ships four blocks), but the field is never read outside its
declaration: scaffolding writes generic placeholders and display
reports readiness without guidance. Separately, display carries two
modes behind --full: a status summary by default and note contents
under the flag. OpenSpec parity work (todos/44) needs an instructions
surface; the guidance is change-scoped because the change meta note
selects the structure.

## Goals / Non-Goals

Goals: split display into required status and instructions views;
surface the declared instruction for one proposal part, resolved
live from the change structure; refuse incomplete guidance at
structure load; keep MCP at parity through one display tool.

Non-goals: a bare display form; a separate instructions verb or MCP
tool; embedding guidance into scaffolded notes; OpenSpec
templates/context/doctor/schemas equivalents (todos/48); an offline
structure validation command (todos/46); the global
change-id to proposal-id rename (todos/47).

## Decisions

- Subcommand-first grammar with no bare form: display status
  [--include-contents] <proposal-id> and display instructions
  <proposal-id> <proposal-part-class-id>. Symmetry with serve mcp
  and one required view name beat preserving the flag-conflated
  bare invocation; breaking with no compatibility path.
- Selection by proposal-part class-id. OpenSpec artifact means our
  proposal part (what the author writes); the instruction lives on
  the paired artifact side and resolves through the declared
  source pairing. Structured output exposes both ids.
- Live resolution only. Instructions are read from the resolved
  structure at query time, never frozen into scaffolded notes, so
  guidance cannot drift from the structure that owns it. Content
  templates (none ship today) are skeletons; instruction text
  remains the canonical procedural guidance.
- Load-time validation in structure loading (the existing
  declaration-validation site), not per-change diagnostics: a
  paired artifact with missing or blank instruction refuses every
  operation resolving that structure. Existing source validation
  is preserved unchanged (every artifact source resolves, ambiguous
  pairing refuses), so the requirement binds every valid artifact;
  standalone proposal parts with no paired artifact are exempt
  because parts carry no instruction field.
- Interim naming: new CLI positionals read <proposal-id> per the
  terminology model (proposal is the collection; change is each
  delta), while code identifiers and MCP parameter names keep
  change_id until the tracked global rename. The divergence is
  deliberate and temporary.
- One MCP display tool with a view parameter (status default;
  instructions requires part_id) and include_contents replacing
  full, rather than new per-view tools: tool count and names stay
  stable while the parameter schema carries the split.

## Risks / Trade-offs

- Breaking CLI and MCP parameter changes churn agent prompts and
  scripts that call display or pass full. Accepted pre-1.0 with
  no compatibility path; usage docs update in the same change.
- Custom structures lacking paired instructions now refuse to
  load everywhere. That is the intended fail-closed behavior:
  guidance is authoring contract, and the fix is data-side.
- The mcp-tool-surface specification prose still enumerates the
  original five-tool surface although the server has grown since;
  correcting that enumeration is out of scope here and noted for
  a separate spec-maintenance proposal.

## Migration Plan

No migration machinery and no compatibility paths. Existing
display invocations move to the status subcommand; --full callers
move to --include-contents on status. Custom structures gain the
instructions their paired artifacts lack. The terminology guide
and display usage docs land with the implementation.

## Open Questions

None blocking authoring of this proposal. The part-id argument is
required (no list-all form) by the decided grammar; a future
survey verb may list parts with their guidance if dogfooding
shows the need.
