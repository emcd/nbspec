use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use nbspec::rendering::{
    AppliedSection, RenderedDocument, aggregate_content_hash,
    complete_change_diff, render_documents, write_tree,
};
use nbspec::structures::{default_structure, parse_structure};

const TEMP_TEST_ROOT: &str = ".auxiliary/temporary/tests";

fn unique_temp_root(label: &str) -> PathBuf {
    let unique = format!(
        "{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    PathBuf::from(TEMP_TEST_ROOT).join(unique)
}

/// Builds a fixture change directory shaped like an authored change
/// namespace on the notebook filesystem.
fn fixture_change(root: &Path) -> PathBuf {
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications/nested")).unwrap();
    fs::create_dir_all(change.join("designs")).unwrap();
    fs::create_dir_all(change.join("decisions")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n\nWhy: reasons.\n")
        .unwrap();
    fs::write(change.join("meta.md"), "# meta\n\n```json\n{}\n```\n").unwrap();
    fs::write(
        change.join("20260101000000.todo.md"),
        "# [ ] work\n\n- [ ] Do it.\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/alpha.md"),
        "# alpha\n\n## ADDED Requirements\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/nested/beta.md"),
        "# beta\n\n## ADDED Requirements\n",
    )
    .unwrap();
    fs::write(change.join("designs/gamma.md"), "# gamma\n\nDesign.\n")
        .unwrap();
    change
}

#[test]
fn renders_documents_in_schema_and_path_order() {
    let root = unique_temp_root("rendering-order");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let paths: Vec<String> = documents
        .iter()
        .map(|document| document.tree_path.clone())
        .collect();
    assert_eq!(
        paths,
        vec![
            "proposal.md",
            "specifications/alpha.md",
            "specifications/nested/beta.md",
            "designs/gamma.md",
        ]
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn excludes_control_plane_files() {
    let root = unique_temp_root("rendering-control-plane");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    assert!(
        documents
            .iter()
            .all(|document| !document.tree_path.contains("meta"))
    );
    assert!(
        documents
            .iter()
            .all(|document| !document.tree_path.contains("todo"))
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn copies_content_verbatim_with_provenance_paths() {
    let root = unique_temp_root("rendering-content");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let alpha = documents
        .iter()
        .find(|document| document.tree_path == "specifications/alpha.md")
        .unwrap();
    assert_eq!(alpha.content, "# alpha\n\n## ADDED Requirements\n");
    assert_eq!(alpha.artifact_id, "specifications");
    assert_eq!(
        alpha.source_note,
        "proposals/add-demo/specifications/alpha.md"
    );
    assert_eq!(
        alpha.target_path.as_deref(),
        Some("documentation/specifications/alpha.md")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn proposal_renders_without_merge_target() {
    let root = unique_temp_root("rendering-proposal");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let proposal = documents
        .iter()
        .find(|document| document.artifact_id == "proposal")
        .unwrap();
    assert_eq!(proposal.target_path, None);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn skips_unauthored_artifacts() {
    let root = unique_temp_root("rendering-unauthored");
    let change = root.join("notebook/proposals/add-bare");
    fs::create_dir_all(change.join("specifications")).unwrap();
    let documents =
        render_documents(&change, "proposals/add-bare", &default_structure())
            .unwrap();
    assert!(documents.is_empty());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn rendering_is_deterministic() {
    let root = unique_temp_root("rendering-deterministic");
    let change = fixture_change(&root);
    let first =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let second =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    assert_eq!(first, second);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn write_tree_replaces_stale_contents() {
    let root = unique_temp_root("rendering-write");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let destination = root.join("render");
    fs::create_dir_all(&destination).unwrap();
    fs::write(destination.join("stale.md"), "left over\n").unwrap();
    write_tree(&documents, &destination).unwrap();
    assert!(!destination.join("stale.md").exists());
    assert!(destination.join("specifications/nested/beta.md").is_file());
    assert_eq!(
        fs::read_to_string(destination.join("proposal.md")).unwrap(),
        "# proposal\n\nWhy: reasons.\n"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn diff_reports_new_documents_from_dev_null() {
    let root = unique_temp_root("rendering-diff-new");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let diff = complete_change_diff(
        &documents,
        &project,
        "add-demo",
        None,
        &HashMap::new(),
    )
    .unwrap();
    assert!(diff.contains(
        "diff --git a/documentation/specifications/alpha.md \
         b/documentation/specifications/alpha.md"
    ));
    assert!(diff.contains("new file mode 100644"));
    assert!(diff.contains("--- /dev/null"));
    assert!(diff.contains("+# alpha"));
    // Target-less documents appear as new files under the change
    // namespace prefix, proposal first in rendered order.
    assert!(diff.starts_with(
        "diff --git a/proposals/add-demo/proposal.md \
         b/proposals/add-demo/proposal.md\nnew file mode 100644\n"
    ));
    assert!(diff.contains("+# proposal"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn diff_omits_unchanged_targets() {
    let root = unique_temp_root("rendering-diff-unchanged");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let project = root.join("project");
    fs::create_dir_all(project.join("documentation/specifications")).unwrap();
    fs::write(
        project.join("documentation/specifications/alpha.md"),
        "# alpha\n\n## ADDED Requirements\n",
    )
    .unwrap();
    let diff = complete_change_diff(
        &documents,
        &project,
        "add-demo",
        None,
        &HashMap::new(),
    )
    .unwrap();
    assert!(!diff.contains("alpha.md"));
    assert!(diff.contains("nested/beta.md"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn diff_shows_changed_targets() {
    let root = unique_temp_root("rendering-diff-changed");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let project = root.join("project");
    fs::create_dir_all(project.join("documentation/designs")).unwrap();
    fs::write(
        project.join("documentation/designs/gamma.md"),
        "# gamma\n\nOld design.\n",
    )
    .unwrap();
    let diff = complete_change_diff(
        &documents,
        &project,
        "add-demo",
        None,
        &HashMap::new(),
    )
    .unwrap();
    assert!(diff.contains("a/documentation/designs/gamma.md"));
    assert!(diff.contains("-Old design."));
    assert!(diff.contains("+Design."));
    assert!(
        !diff.contains("new file mode 100644\n--- a/documentation/designs")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_includes_synthesized_tasks_last() {
    let root = unique_temp_root("rendering-diff-tasks");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let diff = complete_change_diff(
        &documents,
        &project,
        "add-demo",
        Some("# Tasks\n\n- [ ] Do it.\n"),
        &HashMap::new(),
    )
    .unwrap();
    let proposal_at = diff.find("a/proposals/add-demo/proposal.md").unwrap();
    let spec_at = diff
        .find("a/documentation/specifications/alpha.md")
        .unwrap();
    let tasks_at = diff.find("a/proposals/add-demo/tasks.md").unwrap();
    assert!(
        proposal_at < spec_at,
        "proposal section precedes spec section"
    );
    assert!(spec_at < tasks_at, "tasks section is emitted last");
    assert!(diff.contains("+# Tasks"));
    assert!(diff.contains("+- [ ] Do it."));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_without_work_note_omits_tasks() {
    let root = unique_temp_root("rendering-diff-no-tasks");
    let change = fixture_change(&root);
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let diff = complete_change_diff(
        &documents,
        &project,
        "add-demo",
        None,
        &HashMap::new(),
    )
    .unwrap();
    assert!(!diff.contains("a/proposals/add-demo/tasks.md"));
    assert!(diff.contains("a/proposals/add-demo/proposal.md"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_refuses_durable_prefix_collision() {
    // A custom structure can aim a durable target at the
    // proposals/<id>/ prefix a target-less document emits under.
    let root = unique_temp_root("rendering-diff-collision-durable");
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let mut durable =
        hash_fixture_document("specifications/alpha.md", "# alpha\n");
    durable.target_path = Some("proposals/add-demo/proposal.md".to_string());
    let targetless = hash_fixture_document("proposal.md", "# proposal\n");
    let error = complete_change_diff(
        &[durable, targetless],
        &project,
        "add-demo",
        None,
        &HashMap::new(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("proposals/add-demo/proposal.md"),
        "diagnostic names the duplicate path: {error}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_refuses_synthesized_tasks_collision() {
    // A part rendering `tasks.md` collides with the synthesized
    // tasks document at the same emitted path.
    let root = unique_temp_root("rendering-diff-collision-tasks");
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let part = hash_fixture_document("tasks.md", "# tasks\n");
    let error = complete_change_diff(
        &[part],
        &project,
        "add-demo",
        Some("# Tasks\n\n- [ ] Do it.\n"),
        &HashMap::new(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("proposals/add-demo/tasks.md"),
        "diagnostic names the duplicate path: {error}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_refuses_lexical_path_alias_collision() {
    // A durable target spelled with a redundant separator
    // (`proposals/add-demo//tasks.md`, as a custom template with
    // `//` resolves) is the same path as the synthesized tasks
    // document and must refuse, naming the normalized path.
    let root = unique_temp_root("rendering-diff-collision-alias");
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let mut durable =
        hash_fixture_document("specifications/tasks.md", "# tasks\n");
    durable.target_path = Some("proposals/add-demo//tasks.md".to_string());
    let error = complete_change_diff(
        &[durable],
        &project,
        "add-demo",
        Some("# Tasks\n\n- [ ] Do it.\n"),
        &HashMap::new(),
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("proposals/add-demo/tasks.md"),
        "diagnostic names the normalized duplicate path: {error}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_compares_differential_text_without_applying() {
    // A MODIFIED differential compares as rendered text against the
    // current target body: the old body is removed, never kept as
    // context the way an applied merge result would keep it.
    let root = unique_temp_root("rendering-diff-raw");
    let project = root.join("project");
    fs::create_dir_all(project.join("documentation/specifications")).unwrap();
    fs::write(
        project.join("documentation/specifications/alpha.md"),
        "# alpha\n\nOld body.\n",
    )
    .unwrap();
    let mut document = hash_fixture_document(
        "specifications/alpha.md",
        "# alpha\n\n## MODIFIED Requirements\n\nNew body.\n",
    );
    document.target_path =
        Some("documentation/specifications/alpha.md".to_string());
    let diff = complete_change_diff(
        &[document],
        &project,
        "add-demo",
        None,
        &HashMap::new(),
    )
    .unwrap();
    assert!(diff.contains("-Old body."));
    assert!(diff.contains("+## MODIFIED Requirements"));
    assert!(diff.contains("+New body."));
    assert!(
        !diff.contains("\n Old body."),
        "applied result would keep the old body as context: {diff}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn underscore_stems_materialize_to_kebab_targets() {
    let root = unique_temp_root("rendering-kebab-stem");
    let change = fixture_change(&root);
    fs::write(
        change.join("specifications/my_spec.md"),
        "# my-spec\n\n## ADDED Requirements\n",
    )
    .unwrap();
    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let document = documents
        .iter()
        .find(|document| document.tree_path.contains("my"))
        .expect("underscore-stemmed note renders");
    assert_eq!(document.tree_path, "specifications/my-spec.md");
    assert_eq!(
        document.target_path.as_deref(),
        Some("documentation/specifications/my-spec.md")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_shows_applied_surgical_hunk() {
    let root = unique_temp_root("rendering-diff-applied");
    let project = root.join("project");
    fs::create_dir_all(project.join("documentation/specifications")).unwrap();
    fs::write(
        project.join("documentation/specifications/alpha.md"),
        "# alpha\n\n### Requirement: Alpha\nOld.\n\n### Requirement: Beta\nBeta body.\n",
    )
    .unwrap();
    let mut document = hash_fixture_document(
        "specifications/alpha.md",
        "# alpha\n\n## MODIFIED Requirements\n\n### Requirement: Alpha\nNew.\n",
    );
    document.target_path =
        Some("documentation/specifications/alpha.md".to_string());
    let mut applied: HashMap<String, Option<AppliedSection>> = HashMap::new();
    applied.insert(
        "specifications/alpha.md".to_string(),
        Some(AppliedSection {
            baseline: Some(
                "# alpha\n\n### Requirement: Alpha\nOld.\n\n### Requirement: Beta\nBeta body.\n"
                    .to_string(),
            ),
            body: "# alpha\n\n### Requirement: Alpha\nNew.\n\n### Requirement: Beta\nBeta body.\n"
                .to_string(),
        }),
    );
    let diff = complete_change_diff(
        &[document],
        &project,
        "add-demo",
        None,
        &applied,
    )
    .unwrap();
    assert!(diff.contains("-Old."));
    assert!(diff.contains("+New."));
    assert!(
        !diff.contains("-### Requirement: Beta"),
        "unchanged blocks stay out of the applied hunk: {diff}"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn complete_diff_omits_skipped_applied_documents() {
    let root = unique_temp_root("rendering-diff-applied-skip");
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let mut document = hash_fixture_document(
        "specifications/alpha.md",
        "# alpha\n\n## REMOVED Requirements\n",
    );
    document.target_path =
        Some("documentation/specifications/alpha.md".to_string());
    let mut applied: HashMap<String, Option<AppliedSection>> = HashMap::new();
    applied.insert("specifications/alpha.md".to_string(), None);
    let diff = complete_change_diff(
        &[document],
        &project,
        "add-demo",
        None,
        &applied,
    )
    .unwrap();
    assert!(!diff.contains("alpha.md"));
    fs::remove_dir_all(&root).unwrap();
}

/// Builds an in-memory rendered document for aggregate-hash tests.
fn hash_fixture_document(tree_path: &str, content: &str) -> RenderedDocument {
    RenderedDocument {
        artifact_id: "specifications".to_string(),
        tree_path: tree_path.to_string(),
        target_path: None,
        source_note: format!("proposals/add-demo/{tree_path}"),
        content: content.to_string(),
    }
}

#[test]
fn aggregate_hash_is_deterministic_and_order_independent() {
    let alpha = hash_fixture_document("specifications/alpha.md", "# alpha\n");
    let beta = hash_fixture_document("specifications/beta.md", "# beta\n");
    let forward = aggregate_content_hash(&[alpha.clone(), beta.clone()]);
    let reversed = aggregate_content_hash(&[beta, alpha]);
    assert_eq!(
        forward, reversed,
        "aggregate must not depend on enumeration order"
    );
    assert_eq!(forward.len(), 64, "SHA-256 hex digest expected");
}

#[test]
fn aggregate_hash_changes_on_body_edit() {
    let original =
        hash_fixture_document("proposal.md", "# proposal\n\nWhy: reasons.\n");
    let edited = hash_fixture_document(
        "proposal.md",
        "# proposal\n\nWhy: better reasons.\n",
    );
    assert_ne!(
        aggregate_content_hash(&[original]),
        aggregate_content_hash(&[edited]),
        "any body edit must change the aggregate"
    );
}

#[test]
fn aggregate_hash_changes_on_added_document() {
    let proposal = hash_fixture_document("proposal.md", "# proposal\n");
    let spec = hash_fixture_document("specifications/alpha.md", "# alpha\n");
    assert_ne!(
        aggregate_content_hash(std::slice::from_ref(&proposal)),
        aggregate_content_hash(&[proposal, spec]),
        "set membership growth must change the aggregate"
    );
}

#[test]
fn aggregate_hash_changes_on_rename_without_body_edit() {
    let original =
        hash_fixture_document("specifications/alpha.md", "# alpha\n");
    let renamed =
        hash_fixture_document("specifications/renamed.md", "# alpha\n");
    assert_ne!(
        aggregate_content_hash(&[original]),
        aggregate_content_hash(&[renamed]),
        "a rename with identical body must change the aggregate"
    );
}

#[test]
fn aggregate_hash_of_empty_set_is_stable() {
    assert_eq!(
        aggregate_content_hash(&[]),
        aggregate_content_hash(&[]),
        "empty rendered set must hash deterministically"
    );
}

#[test]
fn timestamp_filename_replaced_by_h1_slug_in_tree_path() {
    let root = unique_temp_root("rendering-timestamp-slug");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n\nWhy.\n").unwrap();
    fs::write(change.join("meta.md"), "# meta\n\n```json\n{}\n```\n").unwrap();
    fs::write(
        change.join("20260101000000.todo.md"),
        "# [ ] work\n\n- [ ] Do it.\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/20260710175830.md"),
        "# Review Gating Model\n\n## ADDED Requirements\n",
    )
    .unwrap();

    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let spec = documents
        .iter()
        .find(|d| d.artifact_id == "specifications")
        .unwrap();
    assert_eq!(
        spec.tree_path, "specifications/review-gating-model.md",
        "timestamp filename must be replaced by H1-derived slug"
    );
    assert_eq!(
        spec.target_path.as_deref(),
        Some("documentation/specifications/review-gating-model.md"),
        "target path must use the slug"
    );
    assert_eq!(
        spec.source_note,
        "proposals/add-demo/specifications/20260710175830.md",
        "source note must preserve the original notebook filename"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn non_timestamp_filename_preserved_in_tree_path() {
    let root = unique_temp_root("rendering-non-timestamp");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n\nWhy.\n").unwrap();
    fs::write(change.join("meta.md"), "# meta\n\n```json\n{}\n```\n").unwrap();
    fs::write(
        change.join("20260101000000.todo.md"),
        "# [ ] work\n\n- [ ] Do it.\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/user-auth.md"),
        "# User Authentication\n\n## ADDED Requirements\n",
    )
    .unwrap();

    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let spec = documents
        .iter()
        .find(|d| d.artifact_id == "specifications")
        .unwrap();
    assert_eq!(
        spec.tree_path, "specifications/user-auth.md",
        "non-timestamp filename must be preserved"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn timestamp_filename_without_h1_falls_back_to_original() {
    let root = unique_temp_root("rendering-timestamp-no-h1");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n\nWhy.\n").unwrap();
    fs::write(change.join("meta.md"), "# meta\n\n```json\n{}\n```\n").unwrap();
    fs::write(
        change.join("20260101000000.todo.md"),
        "# [ ] work\n\n- [ ] Do it.\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/20260710175830.md"),
        "<!-- no H1 here -->\n\n## ADDED Requirements\n",
    )
    .unwrap();

    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let spec = documents
        .iter()
        .find(|d| d.artifact_id == "specifications")
        .unwrap();
    assert_eq!(
        spec.tree_path, "specifications/20260710175830.md",
        "timestamp without H1 must fall back to original filename"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn duplicate_h1_slugs_across_timestamp_notes_collide() {
    let root = unique_temp_root("rendering-collision-duplicate-h1");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n\n## Why\n\nWhy.\n")
        .unwrap();
    fs::write(change.join("meta.md"), "# meta\n\n```json\n{}\n```\n").unwrap();
    fs::write(
        change.join("20260101000000.todo.md"),
        "# [ ] work\n\n- [ ] Do it.\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/20260710175830.md"),
        "# User Auth\n\n## ADDED Requirements\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/20260710175831.md"),
        "# User Auth\n\n## ADDED Requirements\n",
    )
    .unwrap();

    let result =
        render_documents(&change, "proposals/add-demo", &default_structure());
    let err = result.unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("duplicate"), "{msg}");
    assert!(msg.contains("user-auth.md"), "{msg}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn timestamp_slug_colliding_with_named_note_is_rejected() {
    let root = unique_temp_root("rendering-collision-named");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n\n## Why\n\nWhy.\n")
        .unwrap();
    fs::write(change.join("meta.md"), "# meta\n\n```json\n{}\n```\n").unwrap();
    fs::write(
        change.join("20260101000000.todo.md"),
        "# [ ] work\n\n- [ ] Do it.\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/user-auth.md"),
        "# User Auth\n\n## ADDED Requirements\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/20260710175830.md"),
        "# User Auth\n\n## ADDED Requirements\n",
    )
    .unwrap();

    let result =
        render_documents(&change, "proposals/add-demo", &default_structure());
    assert!(
        result.is_err(),
        "timestamp slug colliding with named note must error"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn distinct_tree_paths_sharing_durable_target_collide() {
    let root = unique_temp_root("rendering-collision-shared-target");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("alpha")).unwrap();
    fs::create_dir_all(change.join("beta")).unwrap();
    fs::write(change.join("alpha/same.md"), "# Alpha same\n\nBody.\n")
        .unwrap();
    fs::write(change.join("beta/same.md"), "# Beta same\n\nBody.\n").unwrap();

    let structure = parse_structure(
        r#"
name = "shared-target"
version = 1

[[contracts]]
id = "doc-contract"
interpretation = "doc"

[[artifacts]]
class-id = "alpha"
instruction = "Write demo guidance."
source = "alpha"
contract = "doc-contract"
storage.location = "documentation/shared/{artifact-id}.md"

[[artifacts]]
class-id = "beta"
instruction = "Write demo guidance."
source = "beta"
contract = "doc-contract"
storage.location = "documentation/shared/{artifact-id}.md"

[[proposal-parts]]
class-id = "alpha"
storage.location = "alpha/{artifact-id}.md"
mode = "integral"
contract = "doc-contract"

[[proposal-parts]]
class-id = "beta"
storage.location = "beta/{artifact-id}.md"
mode = "integral"
contract = "doc-contract"
"#,
    )
    .unwrap();

    let result = render_documents(&change, "proposals/add-demo", &structure);
    let err = result.expect_err(
        "distinct tree paths sharing one durable target must collide",
    );
    let msg = err.to_string();
    assert!(msg.contains("durable target"), "{msg}");
    assert!(msg.contains("documentation/shared/same.md"), "{msg}");
    assert!(msg.contains("alpha/same.md"), "{msg}");
    assert!(msg.contains("beta/same.md"), "{msg}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn timestamp_filename_with_fenced_h1_falls_back_to_original() {
    let root = unique_temp_root("rendering-timestamp-fenced-h1");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n\n## Why\n\nWhy.\n")
        .unwrap();
    fs::write(change.join("meta.md"), "# meta\n\n```json\n{}\n```\n").unwrap();
    fs::write(
        change.join("20260101000000.todo.md"),
        "# [ ] work\n\n- [ ] Do it.\n",
    )
    .unwrap();
    fs::write(
        change.join("specifications/20260710175830.md"),
        "```\n# Not A Real H1\n```\n\n## ADDED Requirements\n",
    )
    .unwrap();

    let documents =
        render_documents(&change, "proposals/add-demo", &default_structure())
            .unwrap();
    let spec = documents
        .iter()
        .find(|d| d.artifact_id == "specifications")
        .unwrap();
    assert_eq!(
        spec.tree_path, "specifications/20260710175830.md",
        "fenced H1 must not produce a slug; fall back to original filename"
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn namespaced_template_renders_and_resolves_target() {
    // Normal namespaced case: scaffold directory, render tree path,
    // and durable target agree through one directory-plus-suffix
    // rule (no literal filename prefix).
    let root = unique_temp_root("rendering-namespaced");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("changes/add-demo/specs")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n").unwrap();
    fs::write(
        change.join("changes/add-demo/specs/alpha.md"),
        "# alpha\n\nContent.\n",
    )
    .unwrap();
    let structure = parse_structure(
        "name = \"demo\"\nversion = 1\n\n[[contracts]]\nid = \"doc-contract\"\ninterpretation = \"doc\"\n\n[[artifacts]]\nclass-id = \"specifications\"\ninstruction = \"Write demo guidance.\"\nsource = \"specifications\"\ncontract = \"doc-contract\"\nstorage.location = \"documentation/specs/{artifact-id}.md\"\n\n[[proposal-parts]]\nclass-id = \"specifications\"\nstorage.location = \"changes/{proposal-id}/specs/{artifact-id}.md\"\nmode = \"integral\"\ncontract = \"doc-contract\"\n",
    )
    .unwrap();
    let documents =
        render_documents(&change, "proposals/add-demo", &structure).unwrap();
    assert_eq!(documents.len(), 1);
    assert_eq!(documents[0].tree_path, "changes/add-demo/specs/alpha.md");
    assert_eq!(
        documents[0].target_path.as_deref(),
        Some("documentation/specs/alpha.md")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn notebook_symlink_refuses_fail_closed() {
    // A symlink inside the change namespace refuses instead of
    // being followed: link cycles and escapes can never enter
    // planning.
    let root = unique_temp_root("rendering-symlink");
    let change = root.join("notebook/proposals/add-demo");
    fs::create_dir_all(change.join("specifications")).unwrap();
    fs::write(change.join("proposal.md"), "# proposal\n").unwrap();
    let outside = root.join("outside.md");
    fs::write(&outside, "# outside\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        &outside,
        change.join("specifications/link.md"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        let structure = default_structure();
        let result =
            render_documents(&change, "proposals/add-demo", &structure);
        assert!(
            result.is_err(),
            "symlinked notebook note must refuse: {result:?}"
        );
        assert!(
            result.unwrap_err().to_string().contains("symlink"),
            "refusal names the link"
        );
    }
    fs::remove_dir_all(&root).unwrap();
}
