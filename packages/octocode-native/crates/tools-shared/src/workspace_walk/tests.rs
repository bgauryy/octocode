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

    // First consumer (e.g., localSearch / structureSearch on *.rs) walks once.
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

#[test]
fn ancestor_walk_snapshot_slices_subroot_with_zero_physical_readdirs_and_exact_parity() {
    let populate = |f: &Fixture| {
        f.write(".ignore", "*.bak\n");
        f.write("crates/engine/src/lib.rs", "pub mod search;\n");
        f.write("crates/engine/src/search.rs", "pub fn run() {}\n");
        f.write("crates/engine/src/stale.bak", "ignored\n");
        f.write("crates/engine/.ignore", "local_skip.rs\n");
        f.write("crates/engine/src/local_skip.rs", "fn skipped() {}\n");
        f.write("crates/engine/.secret_dir/in.rs", "fn dot() {}\n");
        f.write(
            "crates/engine/node_modules/pkg/index.js",
            "module.exports = {};\n",
        );
        f.write("crates/other/src/main.rs", "fn main() {}\n");
    };
    let oracle_fixture = Fixture::new();
    populate(&oracle_fixture);
    let fixture = Fixture::new();
    populate(&fixture);
    settle_written_so_far();

    let oracle_root = oracle_fixture.0.canonicalize().expect("canonical oracle");
    let oracle_sub = oracle_root.join("crates/engine");
    let (oracle_paths, _) = simple_policy(&oracle_root);
    let root = fixture.0.canonicalize().expect("canonical");
    let sub_root = root.join("crates/engine");
    let (paths, _) = simple_policy(&root);
    let rs_include = vec!["*.rs".to_owned()];

    // Collect a ground-truth fresh walk of `oracle_sub` in its own isolated root.
    let expected = obtain_snapshot(
        &oracle_sub,
        &oracle_paths,
        IgnorePolicy::default(),
        true,
        &rs_include,
        &|| false,
    )
    .expect("direct subroot walk")
    .into_arc();

    // Walk ancestor `root` once.
    let walks_before = physical_walks_under(&root);
    let _anc = obtain_snapshot(
        &root,
        &paths,
        IgnorePolicy::default(),
        true,
        &rs_include,
        &|| false,
    )
    .expect("ancestor walk");
    assert_eq!(physical_walks_under(&root) - walks_before, 1);

    // Querying `sub_root` now slices the live ancestor snapshot with 0 physical walks!
    let walks_before_sub = physical_walks_under(&root);
    let sliced = obtain_snapshot(
        &sub_root,
        &paths,
        IgnorePolicy::default(),
        true,
        &rs_include,
        &|| false,
    )
    .expect("sliced subroot");
    assert!(
        sliced.was_replayed(),
        "subroot must be replayed from ancestor"
    );
    assert_eq!(
        physical_walks_under(&root) - walks_before_sub,
        0,
        "subroot slice must execute 0 physical OS directory walks"
    );

    assert_eq!(sliced.as_arc().root(), &sub_root);
    let rel_dirs = |snap: &WalkSnapshot, base: &std::path::Path| -> Vec<std::path::PathBuf> {
        snap.dirs()
            .iter()
            .map(|d| d.strip_prefix(base).expect("under subroot").to_path_buf())
            .collect()
    };
    assert_eq!(
        rel_dirs(sliced.as_arc(), &sub_root),
        rel_dirs(&expected, &oracle_sub)
    );

    let summarize = |snap: &WalkSnapshot| -> Vec<String> {
        snap.steps()
            .iter()
            .map(|step| match step {
                SnapshotStep::Entry {
                    rel_path, depth, ..
                } => format!("E:{depth}:{rel_path}"),
                SnapshotStep::LeftOut {
                    reason,
                    rel_path,
                    shown,
                    depth,
                    is_dir,
                    ..
                } => format!("L:{reason:?}:{depth}:{is_dir}:{rel_path}:{shown}"),
                SnapshotStep::Error {
                    depth,
                    denied,
                    message,
                } => format!("X:{depth}:{denied}:{message}"),
            })
            .collect()
    };
    assert_eq!(summarize(sliced.as_arc()), summarize(&expected));

    let sub_files =
        current_files(&sub_root, &rs_include, &paths).expect("current_files on subroot");
    assert_eq!(
        &*sub_files,
        &[sub_root.join("src/lib.rs"), sub_root.join("src/search.rs"),]
    );
}

#[test]
fn snapshot_key_distinguishes_policy_and_ignore_flags() {
    let fixture = Fixture::new();
    let root = fixture.0.canonicalize().expect("canonical");
    let (paths, _) = simple_policy(&root);

    let k_default = snapshot_key(&root, &paths, IgnorePolicy::default(), true, &[]);
    let k_hidden = snapshot_key(
        &root,
        &paths,
        IgnorePolicy::new(Some(false), Some(true)),
        true,
        &[],
    );
    let k_ignored = snapshot_key(
        &root,
        &paths,
        IgnorePolicy::new(Some(true), Some(false)),
        true,
        &[],
    );
    let k_no_prune = snapshot_key(&root, &paths, IgnorePolicy::default(), false, &[]);

    assert_ne!(k_default, k_hidden);
    assert_ne!(k_default, k_ignored);
    assert_ne!(k_default, k_no_prune);
}
