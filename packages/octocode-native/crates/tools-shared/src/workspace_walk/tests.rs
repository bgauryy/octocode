use std::path::PathBuf;

use octocode_engine::stamp::settle_written_so_far;
use octocode_engine::types::IgnorePolicy;
use octocode_runtime_base::test_support::{Fixture, simple_policy};

use super::*;

#[test]
fn snapshot_replays_across_different_include_globs_and_invalidates_on_fs_or_ignore_change() {
    let fixture = Fixture::new();
    fixture.write("src/lib.rs", "pub fn alpha() {}\n");
    fixture.write("src/app.ts", "export const beta = 1;\n");
    fixture.write("node_modules/pkg/index.ts", "export const dep = 1;\n");
    fixture.write(".hidden/secret.rs", "fn hidden() {}\n");
    fixture.write("ignored.rs", "fn ignored() {}\n");
    fixture.write(".ignore", "ignored.rs\n");
    settle_written_so_far();

    let root = fixture.0.canonicalize().expect("canonical");
    let (paths, _) = simple_policy(&root);

    let before = physical_walks_under(&root);
    let rs_include = vec!["*.rs".to_owned()];
    let ts_include = vec!["*.ts".to_owned()];

    // First consumer (e.g., localSearch / astSearch on *.rs) walks once.
    let first = obtain_snapshot(
        &root,
        &paths,
        IgnorePolicy::default(),
        true,
        &rs_include,
        &|| false,
    )
    .expect("first snapshot");
    assert!(!first.was_replayed());
    assert_eq!(physical_walks_under(&root) - before, 1);

    // Second consumer with different language globs (*.ts, e.g., lspSearch) replays!
    let second = obtain_snapshot(
        &root,
        &paths,
        IgnorePolicy::default(),
        true,
        &ts_include,
        &|| false,
    )
    .expect("second snapshot");
    assert!(second.was_replayed());
    assert_eq!(physical_walks_under(&root) - before, 1);

    let rs_files = files_from_snapshot(first.as_arc(), &rs_include, &paths).expect("rs files");
    assert_eq!(&*rs_files, &[root.join("src/lib.rs")]);
    let ts_files = current_files(&root, &ts_include, &paths).expect("ts files");
    assert_eq!(&*ts_files, &[root.join("src/app.ts")]);

    // Adding a file in `src/` invalidates the directory Watch proof and triggers 1 new walk.
    fixture.write("src/extra.rs", "pub fn extra() {}\n");
    settle_written_so_far();
    let after_add = obtain_snapshot(
        &root,
        &paths,
        IgnorePolicy::default(),
        true,
        &rs_include,
        &|| false,
    )
    .expect("after add");
    assert!(!after_add.was_replayed());
    assert_eq!(physical_walks_under(&root) - before, 2);
    let updated_rs: Vec<PathBuf> = files_from_snapshot(after_add.as_arc(), &rs_include, &paths)
        .expect("updated rs")
        .to_vec();
    assert_eq!(
        updated_rs,
        vec![root.join("src/extra.rs"), root.join("src/lib.rs")]
    );

    // Editing `.ignore` invalidates the rule Watch proof.
    fixture.write(".ignore", "");
    settle_written_so_far();
    let after_ignore = obtain_snapshot(
        &root,
        &paths,
        IgnorePolicy::default(),
        true,
        &rs_include,
        &|| false,
    )
    .expect("after ignore edit");
    assert!(!after_ignore.was_replayed());
    let unignored_rs: Vec<PathBuf> =
        files_from_snapshot(after_ignore.as_arc(), &rs_include, &paths)
            .expect("unignored rs")
            .to_vec();
    assert_eq!(
        unignored_rs,
        vec![
            root.join("ignored.rs"),
            root.join("src/extra.rs"),
            root.join("src/lib.rs"),
        ]
    );
}
