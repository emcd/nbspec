//! Section grammar: H2 decomposition, delta parsing with the
//! +2 nested encoding, coherence, and surgical apply.

use nbspec::section_apply::apply_section_delta;
use nbspec::section_grammar::{
    check_section_coherence, parse_section_blocks, parse_section_delta,
    section_count,
};

fn apply(
    delta_content: &str,
    target: Option<&str>,
) -> Result<nbspec::delta_apply::AppliedDoc, String> {
    let delta = parse_section_delta(delta_content)?;
    apply_section_delta(
        delta_content,
        &delta.plan(),
        target,
        "fallback",
        false,
    )
    .map_err(|failure| failure.message())
}

#[test]
fn nested_headings_round_trip_through_successor_edit() {
    let target = "\
# living

## Context

Original context.

## Decisions

Original decisions.

### Detail

Deep detail.
";
    let delta = "\
# living

## MODIFIED Sections

#### Decisions

Revised decisions.

##### Options

Chosen option.

###### Costs

Accepted cost.
";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert!(applied.body.contains("## Context\n\nOriginal context."));
    assert!(applied.body.contains("## Decisions\n\nRevised decisions."));
    assert!(
        applied.body.contains("### Options"),
        "nested H3 restored: {}",
        applied.body
    );
    assert!(
        applied.body.contains("#### Costs"),
        "nested H4 restored: {}",
        applied.body
    );
    assert!(!applied.body.contains("Original decisions."));
}

#[test]
fn deep_headings_shift_and_back() {
    let target = "\
# living

## Context

Body.

##### Deep5

Five.

###### Deep6

Six.
";
    // Context body in the delta encodes target ##### as #######
    // and ###### as ######## (shift +2); apply restores 5/6.
    let delta = "\
# living

## MODIFIED Sections

#### Context

Body.

####### Deep5

Five revised.

######## Deep6

Six revised.
";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert!(applied.body.contains("##### Deep5\n\nFive revised."));
    assert!(applied.body.contains("###### Deep6\n\nSix revised."));
}

#[test]
fn stray_headings_in_unit_bodies_refuse() {
    let stray_h2 = "\
# living

## MODIFIED Sections

#### Decisions

Body.

## Extra

Not a unit.
";
    let parsed = parse_section_delta(stray_h2);
    assert!(
        matches!(&parsed, Err(e) if e.contains("stray heading")),
        "{parsed:?}"
    );
    let stray_h3 = "\
# living

## MODIFIED Sections

#### Decisions

Body.

### Options

Wrong level.
";
    let parsed = parse_section_delta(stray_h3);
    assert!(
        matches!(&parsed, Err(e) if e.contains("stray heading")),
        "{parsed:?}"
    );
}

#[test]
fn reserved_operation_titles_refuse_coherence() {
    let delta = "\
# living

## ADDED Sections

#### Added Sections

Body.
";
    let checked = check_section_coherence(delta);
    assert!(
        matches!(&checked, Err(e) if e.contains("operation header")),
        "{checked:?}"
    );
}

#[test]
fn duplicate_target_titles_refuse_apply() {
    let target = "\
# living

## Decisions

One.

## Decisions

Two.
";
    let delta = "\
# living

## MODIFIED Sections

#### Decisions

New body.
";
    let failed = apply(delta, Some(target));
    let message = match &failed {
        Err(e) => e.clone(),
        Ok(_) => panic!("duplicate titles must refuse"),
    };
    assert!(message.contains("duplicate section"), "{message}");
}

#[test]
fn fresh_build_from_added_sections() {
    let delta = "\
# living

Intro preamble.

## ADDED Sections

#### Context

Ctx.

#### Decisions

Dec.
";
    let applied = apply(delta, None).expect("fresh build succeeds");
    assert!(applied.body.starts_with("# living\n"));
    assert!(applied.body.contains("Intro preamble."));
    assert!(applied.body.contains("## Context\n\nCtx."));
    assert!(applied.body.contains("## Decisions\n\nDec."));
    assert!(!applied.body.contains("ADDED Sections"));
}

#[test]
fn fenced_lookalikes_are_prose_not_addresses() {
    let target = "\
# living

## Context

```markdown
## Decisions

fenced lookalike
```

## Decisions

Real decisions.
";
    let blocks = parse_section_blocks(target);
    let names: Vec<&str> = blocks.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, vec!["Context", "Decisions"]);
    assert_eq!(section_count(target), 2);
}

#[test]
fn census_counts_duplicate_titles_without_refusing() {
    let target = "# x\n\n## Decisions\n\nOne.\n\n## Decisions\n\nTwo.\n";
    assert_eq!(section_count(target), 2);
    assert_eq!(parse_section_blocks(target).len(), 2);
}

#[test]
fn remove_earlier_then_identical_add_later_is_noop() {
    // Review repro: splicing a deletion must not shift the
    // coordinates of a later identical ADDED collision check.
    let target = "# x\n## Context\nc\n## Decisions\nd\n## Old\none\ntwo\nthree\n## Tail\nt\n";
    let delta = "# x\n## REMOVED Sections\n#### Old\n## ADDED Sections\n#### Tail\nt\n";
    let applied =
        apply(delta, Some(target)).expect("identical add is a no-op");
    assert!(!applied.body.contains("## Old"));
    assert_eq!(applied.body.matches("## Tail").count(), 1);
    assert!(applied.body.contains("## Tail\nt"));
}

#[test]
fn growing_earlier_section_keeps_later_collision_span() {
    let target =
        "# x\n\n## Context\n\nc\n\n## Decisions\n\nd\n\n## Tail\n\nt\n";
    let delta = "\
# x

## MODIFIED Sections

#### Context

c1

c2

c3

## ADDED Sections

#### Tail

replaced tail
";
    let parsed = parse_section_delta(delta).expect("parse");
    let applied = apply_section_delta(
        delta,
        &parsed.plan(),
        Some(target),
        "fallback",
        true,
    )
    .expect("forced collision overwrite applies");
    assert!(applied.body.contains("## Decisions\n\nd"));
    assert!(applied.body.contains("## Tail\n\nreplaced tail"));
    assert!(applied.body.contains("c3"));
}

#[test]
fn fenced_heading_lookalikes_stay_verbatim() {
    let target = "# x\n\n## Context\n\nc\n\n## Decisions\n\nd\n";
    let delta = "\
# x

## MODIFIED Sections

#### Decisions

```markdown
## literal

##### example
```

After fence.
";
    let parsed = parse_section_delta(delta).expect("parse");
    assert!(
        parsed.modified[0].scenarios.is_empty(),
        "fenced ##### is not a nested unit: {:?}",
        parsed.modified[0].scenarios
    );
    let applied = apply_section_delta(
        delta,
        &parsed.plan(),
        Some(target),
        "fallback",
        false,
    )
    .expect("apply succeeds");
    assert!(
        applied.body.contains("## literal"),
        "fenced H2 not unshifted: {}",
        applied.body
    );
    assert!(applied.body.contains("##### example"));
}

#[test]
fn tilde_fenced_nested_lookalikes_do_not_duplicate() {
    let delta = "\
# x

## MODIFIED Sections

#### Decisions

Real.

##### Options

~~~markdown
##### Options

fenced twin
~~~
";
    let parsed = parse_section_delta(delta).expect("parse");
    assert_eq!(parsed.modified[0].scenarios.len(), 1);
    assert_eq!(parsed.modified[0].scenarios[0].name, "Options");
}

#[test]
fn crlf_rename_keeps_cr_and_appends_keep_final_newline() {
    let target =
        "# x\r\n\r\n## Context\r\n\r\nc\r\n\r\n## Decisions\r\n\r\nd\r\n";
    let delta = "\
# x

## RENAMED Sections

- FROM: `#### Decisions`
- TO: `#### Choices`

## ADDED Sections

#### Risks / Trade-offs

Risky.
";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert!(
        applied.body.contains("## Choices\r\n"),
        "renamed header keeps CR: {:?}",
        applied.body
    );
    assert!(
        applied.body.ends_with("\r\n"),
        "CRLF append ends with CRLF: {:?}",
        applied.body
    );
    assert!(!applied.body.ends_with("\r\n\r"));

    let lf_target = "# x\n\n## Context\n\nc\n\n## Decisions\n\nd\n";
    let applied = apply(delta, Some(lf_target)).expect("apply succeeds");
    assert!(
        applied.body.ends_with('\n'),
        "LF append keeps final newline: {:?}",
        applied.body
    );
}

#[test]
fn preamble_h2_and_first_line_operation_are_safe() {
    let delta = "\
# x

## Unplanned

text

## ADDED Sections

#### Context

c
";
    let parsed = parse_section_delta(delta);
    assert!(
        matches!(&parsed, Err(e) if e.contains("stray heading")),
        "{parsed:?}"
    );
    // Operation header on the very first line: no title to slice,
    // fallback title applies, no panic.
    let bare =
        "## ADDED Sections\n\n#### Context\n\nc\n\n#### Decisions\n\nd\n";
    let parsed = parse_section_delta(bare).expect("parse succeeds");
    let applied =
        apply_section_delta(bare, &parsed.plan(), None, "fallback", false)
            .expect("fresh build succeeds");
    assert!(applied.body.starts_with("# fallback"));
    assert!(applied.body.contains("## Context"));
}

#[test]
fn incomplete_and_orphan_renames_refuse() {
    let dangling = "\
# x

## RENAMED Sections

- FROM: `#### Old`
- TO: `#### New`
- FROM: `#### Tail`
";
    let parsed = parse_section_delta(dangling);
    assert!(
        matches!(&parsed, Err(e) if e.contains("incomplete")),
        "{parsed:?}"
    );
    let orphan = "\
# x

## RENAMED Sections

- TO: `#### New`
";
    let parsed = parse_section_delta(orphan);
    assert!(
        matches!(&parsed, Err(e) if e.contains("orphan")),
        "{parsed:?}"
    );
    let empty_to = "\
# x

## RENAMED Sections

- FROM: `#### Old`
- TO: `####`
";
    let parsed = parse_section_delta(empty_to);
    assert!(
        matches!(&parsed, Err(e) if e.contains("empty section title")),
        "{parsed:?}"
    );
}

#[test]
fn open_fence_in_modified_body_refuses_recomposition() {
    let target = "# x\n## Context\nc\n## Decisions\nd\n## Old\none\ntwo\nthree\n## Tail\nt\n";
    let delta = "\
# x

## MODIFIED Sections

#### Decisions

```
unclosed new body
";
    let failed = apply(delta, Some(target));
    let message = match &failed {
        Err(e) => e.clone(),
        Ok(_) => panic!("open fence must refuse recomposition"),
    };
    assert!(message.contains("recomposed output"), "{message}");
}

#[test]
fn append_after_open_target_fence_refuses() {
    let target = "# x\n\n## Context\n\nc\n\n## Decisions\n\n```\nopen\n";
    let delta = "\
# x

## ADDED Sections

#### Extra

x
";
    let failed = apply(delta, Some(target));
    let message = match &failed {
        Err(e) => e.clone(),
        Ok(_) => panic!("invisible append must refuse"),
    };
    assert!(message.contains("recomposed output"), "{message}");
}

#[test]
fn tilde_open_fence_refuses_recomposition() {
    let target =
        "# x\n\n## Context\n\nc\n\n## Decisions\n\nd\n\n## Tail\n\nt\n";
    let delta = "\
# x

## MODIFIED Sections

#### Decisions

~~~
unclosed
";
    let failed = apply(delta, Some(target));
    assert!(failed.is_err(), "tilde open fence must refuse");
}

#[test]
fn crlf_append_exact_bytes() {
    let target = "# x\r\n## Context\r\nc\r\n## Decisions\r\nd\r\n";
    let delta = "# x\n\n## ADDED Sections\n\n#### Extra\n\nx\n";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert_eq!(
        applied.body,
        "# x\r\n## Context\r\nc\r\n## Decisions\r\nd\r\n\r\n## Extra\r\n\r\nx\r\n"
    );
}

#[test]
fn lf_no_final_newline_append_exact_bytes() {
    let target = "# x\n## Context\nc\n## Decisions\nd";
    let delta = "# x\n\n## ADDED Sections\n\n#### Extra\n\nx\n";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert_eq!(
        applied.body,
        "# x\n## Context\nc\n## Decisions\nd\n\n## Extra\n\nx"
    );
}

#[test]
fn terminal_modification_no_final_newline_crlf_exact() {
    let target = "# x\r\n## Context\r\nc\r\n## Decisions\r\nd";
    let delta = "# x\n\n## MODIFIED Sections\n\n#### Decisions\n\nnew\n";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert_eq!(
        applied.body,
        "# x\r\n## Context\r\nc\r\n## Decisions\r\n\r\nnew"
    );
}

#[test]
fn append_no_final_newline_crlf_exact() {
    let target = "# x\r\n## Context\r\nc\r\n## Decisions\r\nd";
    let delta = "# x\n\n## ADDED Sections\n\n#### Extra\n\nx\n";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert_eq!(
        applied.body,
        "# x\r\n## Context\r\nc\r\n## Decisions\r\nd\r\n\r\n## Extra\r\n\r\nx"
    );
}

#[test]
fn modify_remove_append_no_final_newline_crlf_exact() {
    let target = "# x\r\n## Context\r\nc\r\n## Decisions\r\nd\r\n## Old\r\none\r\n## Tail\r\nt";
    let delta = "\
# x

## MODIFIED Sections

#### Decisions

new

## REMOVED Sections

#### Old

## ADDED Sections

#### Extra

x
";
    let applied = apply(delta, Some(target)).expect("apply succeeds");
    assert_eq!(
        applied.body,
        "# x\r\n## Context\r\nc\r\n## Decisions\r\n\r\nnew\r\n## Tail\r\nt\r\n\r\n## Extra\r\n\r\nx"
    );
}
