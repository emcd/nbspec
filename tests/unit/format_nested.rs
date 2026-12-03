//! Nested-format seam coverage: an in-process nested fixture
//! proving scoped addressing through the real planning entry
//! point — per-parent uniqueness, in-place nested rename, and
//! nested scenario drops with parent-path identity.

use nbspec::delta_apply::plan_delta_merge_with;
use nbspec::format::{DeltaPlan, Format, MarkdownFormat, TargetUnit};

/// An in-process nested format for the seam's scoped-addressing
/// proof: groups (`## `) contain items (`### `), addressed by
/// path (`Group/Item`). Deltas reuse Markdown delta sections with
/// path names, so no new syntax is involved; the nesting lives
/// entirely in unit identity and spans.
#[cfg(unix)]
struct NestedFixtureFormat;

#[cfg(unix)]
impl NestedFixtureFormat {
    fn parse(content: &str) -> Vec<TargetUnit> {
        let lines: Vec<&str> = content.lines().collect();
        let header = |line: &str, marker: &str| {
            line.strip_prefix(marker)
                .filter(|rest| {
                    !rest.starts_with('#') && !rest.trim().is_empty()
                })
                .map(|rest| rest.trim().to_string())
        };
        // Collect headers first: (line_index_1based, level, name).
        let mut headers: Vec<(usize, u8, String)> = vec![];
        for (index, line) in lines.iter().enumerate() {
            if let Some(name) = header(line, "### ") {
                headers.push((index + 1, 3, name));
            } else if let Some(name) = header(line, "## ") {
                headers.push((index + 1, 2, name));
            }
        }
        // A unit runs to the start of the next header at its own
        // level or higher, minus trailing blanks — so a parent
        // span covers its children and siblings stay disjoint.
        // This mirrors target block spans, which run to the next
        // requirement header rather than the next nested line.
        let mut units: Vec<TargetUnit> = vec![];
        let mut stack: Vec<(u8, String, usize)> = vec![];
        for (position, (start, level, name)) in headers.iter().enumerate() {
            while stack.last().is_some_and(|(parent, _, _)| parent >= level) {
                stack.pop();
            }
            let path = match stack.last() {
                Some((_, parent, _)) => format!("{parent}/{name}"),
                None => name.clone(),
            };
            let mut end = lines.len();
            for (next, next_level, _) in headers.iter().skip(position + 1) {
                if *next > *start && *next_level <= *level {
                    end = next - 1;
                    break;
                }
            }
            while end > *start && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            let raw = lines[start - 1..end].join("\n");
            let prefix = if stack.is_empty() {
                name.clone()
            } else {
                format!("{}/", stack.last().unwrap().1)
            };
            let _ = prefix;
            stack.push((*level, path.clone(), *start));
            units.push(TargetUnit {
                name: path,
                raw: raw + "\n",
                scenarios: vec![],
                start_line: *start,
                end_line: end,
            });
        }
        // Children lists: every unit names its direct children.
        let names: Vec<String> =
            units.iter().map(|unit| unit.name.clone()).collect();
        for unit in units.iter_mut() {
            let prefix = format!("{}/", unit.name);
            unit.scenarios = names
                .iter()
                .filter(|name| {
                    name.starts_with(&prefix)
                        && !name[prefix.len()..].contains('/')
                })
                .map(|name| name[prefix.len()..].to_string())
                .collect();
        }
        units
    }
}

#[cfg(unix)]
impl Format for NestedFixtureFormat {
    fn format_name(&self) -> &'static str {
        "nested-fixture"
    }

    fn normalize_unit_name(&self, name: &str) -> String {
        MarkdownFormat.normalize_unit_name(name)
    }

    fn parse_target_units(
        &self,
        content: &str,
    ) -> Result<Vec<TargetUnit>, nbspec::extension::NamedFailure> {
        Ok(Self::parse(content))
    }

    fn parse_delta(
        &self,
        content: &str,
    ) -> Result<DeltaPlan, nbspec::extension::NamedFailure> {
        MarkdownFormat.parse_delta(content)
    }

    fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
        MarkdownFormat.check_delta_coherence(content)
    }

    fn has_delta_content(&self, content: &str) -> bool {
        MarkdownFormat.has_delta_content(content)
    }

    fn reheader_unit(&self, name: &str, current_header: &str) -> String {
        let marker = current_header.split_whitespace().next().unwrap_or("###");
        let leaf = name.rsplit('/').next().unwrap_or(name);
        format!("{marker} {leaf}")
    }

    fn supports_nested_units(&self) -> bool {
        true
    }

    fn document_frame(&self, content: &str) -> nbspec::format::DocumentFrame {
        MarkdownFormat.document_frame(content)
    }

    fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
        MarkdownFormat.structural_mask(lines)
    }
}

#[cfg(unix)]
const NESTED_TARGET: &str = "\
# doc

## Group North
### Item one
body one.
### Item two
body two.

## Group Beta
### Item one
body three.
";

#[test]
#[cfg(unix)]
fn nested_rename_preserves_slot_body_and_sibling_scope() {
    // Rename the first of two siblings in one scope while another
    // scope holds a same-named unit: the renamed unit keeps its
    // slot, body, and nested content; the sibling and the
    // same-named unit elsewhere are byte-identical afterwards.
    let format = NestedFixtureFormat;
    let applied = plan_delta_merge_with(
        &format,
        "# doc\n\n## RENAMED Requirements\n\n- FROM: `### Requirement: Group North/Item one`\n- TO: `### Requirement: Group North/Item uno`\n",
        Some(NESTED_TARGET),
        "doc",
        false,
    )
    .expect("nested rename applies");
    assert!(
        applied.diagnostics.is_empty(),
        "rename is silent: {:?}",
        applied.diagnostics
    );
    let body = applied.body;
    let renamed_at = body.find("### Item uno").expect("renamed header");
    let sibling_at = body.find("### Item two").expect("sibling");
    assert!(
        renamed_at < sibling_at,
        "renamed unit keeps its slot: {body}"
    );
    assert!(body.contains("body one."), "body intact: {body}");
    assert!(
        body.find("### Item one").unwrap() > sibling_at,
        "same-named unit in the other scope untouched: {body}"
    );
    assert_eq!(
        body.matches("### Item one").count(),
        1,
        "exactly one survivor: {body}"
    );
}

#[test]
#[cfg(unix)]
fn nested_scenario_drop_warns_with_parent_identity() {
    let format = NestedFixtureFormat;
    let applied = plan_delta_merge_with(
        &format,
        "# doc\n\n## MODIFIED Requirements\n\n### Requirement: Group North\nBody.\n",
        Some(NESTED_TARGET),
        "doc",
        false,
    )
    .expect("nested drop applies");
    assert_eq!(applied.diagnostics.len(), 2, "one per dropped child");
    for diagnostic in &applied.diagnostics {
        assert_eq!(diagnostic.code, "ScenarioDropped");
        assert_eq!(diagnostic.requirement.as_deref(), Some("Group North"));
    }
    let mut scenarios: Vec<&str> = applied
        .diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic.scenario.as_deref())
        .collect();
    scenarios.sort_unstable();
    assert_eq!(scenarios, vec!["Item one", "Item two"]);
    assert!(
        !applied.body.contains("### Item two"),
        "dropped children gone: {}",
        applied.body
    );
    assert!(
        applied.body.contains("Group Beta"),
        "other scope untouched: {}",
        applied.body
    );
}

#[test]
fn nested_coedit_refuses_instead_of_silently_dropping() {
    // An ancestor replacement and a descendant modification in
    // the same delta have no defined composition: the planner
    // refuses rather than silently dropping the inner edit.
    let format = NestedFixtureFormat;
    let delta = "# doc\n\n## MODIFIED Requirements\n\n### Requirement: Group North\nNew parent.\n\n### Requirement: Group North/Item one\nNew child.\n";
    let error = match plan_delta_merge_with(
        &format,
        delta,
        Some(NESTED_TARGET),
        "doc",
        false,
    ) {
        Ok(applied) => {
            panic!("nested co-edit must refuse, merged: {}", applied.body)
        },
        Err(error) => error,
    };
    assert!(
        error.message().contains("disjoint"),
        "refusal names the rule: {}",
        error.message()
    );
}

#[test]
#[cfg(unix)]
fn same_start_coedit_on_distinct_units_refuses() {
    // Distinct parent and child units sharing one start line:
    // differently addressed replacements would both splice at
    // the same line, leaving the later span stale. The blanket
    // same-start exemption must not pass this through — slot
    // tracking refuses it as a co-edit.
    struct SameStartFixture;
    impl Format for SameStartFixture {
        fn format_name(&self) -> &'static str {
            "same-start-fixture"
        }

        fn normalize_unit_name(&self, name: &str) -> String {
            MarkdownFormat.normalize_unit_name(name)
        }

        fn parse_target_units(
            &self,
            _content: &str,
        ) -> Result<Vec<TargetUnit>, nbspec::extension::NamedFailure> {
            Ok(vec![
                TargetUnit {
                    name: "P".to_string(),
                    raw: "### Requirement: P\nParent body.\n".to_string(),
                    scenarios: vec![],
                    start_line: 5,
                    end_line: 10,
                },
                TargetUnit {
                    name: "P/C".to_string(),
                    raw: "### Requirement: C\nChild body.\n".to_string(),
                    scenarios: vec![],
                    start_line: 5,
                    end_line: 7,
                },
            ])
        }

        fn parse_delta(
            &self,
            content: &str,
        ) -> Result<DeltaPlan, nbspec::extension::NamedFailure> {
            MarkdownFormat.parse_delta(content)
        }

        fn check_delta_coherence(&self, content: &str) -> Result<(), String> {
            MarkdownFormat.check_delta_coherence(content)
        }

        fn has_delta_content(&self, content: &str) -> bool {
            MarkdownFormat.has_delta_content(content)
        }

        fn reheader_unit(&self, name: &str, current_header: &str) -> String {
            MarkdownFormat.reheader_unit(name, current_header)
        }

        fn supports_nested_units(&self) -> bool {
            true
        }

        fn document_frame(
            &self,
            content: &str,
        ) -> nbspec::format::DocumentFrame {
            MarkdownFormat.document_frame(content)
        }

        fn structural_mask(&self, lines: &[&str]) -> Vec<bool> {
            MarkdownFormat.structural_mask(lines)
        }
    }
    let target = "# doc\n\n## S\n\n### Requirement: P\nParent body.\nline7\nline8\nline9\nline10\n";
    let delta = "# doc\n\n## MODIFIED Requirements\n\n### Requirement: P\nNew parent.\n\n### Requirement: P/C\nNew child.\n";
    let error = match plan_delta_merge_with(
        &SameStartFixture,
        delta,
        Some(target),
        "doc",
        false,
    ) {
        Ok(applied) => {
            panic!("same-start co-edit must refuse, merged: {}", applied.body)
        },
        Err(error) => error,
    };
    assert!(
        error.message().contains("disjoint"),
        "refusal names the rule: {}",
        error.message()
    );
    assert!(
        error.message().contains("same-start"),
        "refusal names the bypass it closes: {}",
        error.message()
    );
}
