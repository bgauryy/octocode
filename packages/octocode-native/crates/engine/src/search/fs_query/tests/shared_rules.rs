//! Walks of several folders sharing the ignore rules of their common root
//! ([`query_file_system_under`]) list what each folder's own walk lists.

use super::*;
use crate::search::walk::{GlobalIgnore, IgnoreRules, LEVELS_STATED};
use std::sync::Arc;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    fs::write(path, text).expect("write");
}

/// A repository whose rules for `a/b` and `a/c` sit in the root and in `a`.
fn tree() -> TmpDir {
    let root = TmpDir::new();
    fs::create_dir_all(root.join(".git")).expect("git dir");
    write(&root.join(".gitignore"), "*.log\nbuild/\n");
    write(&root.join("a/.gitignore"), "gen/\n!keep.log\n");
    write(&root.join("a/.ignore"), "z.txt\n");
    // A rule file of the walked folder itself.
    write(&root.join("a/c/.gitignore"), "x.rs\n");
    for folder in ["a/b", "a/c"] {
        for file in ["x.rs", "y.log", "keep.log", "z.txt"] {
            write(&root.join(folder).join(file), "1");
        }
        for dir in ["gen", "build", "src"] {
            fs::create_dir_all(root.join(folder).join(dir)).expect("dir");
        }
    }
    root
}

/// The names one level into `folder`, its ignored entries decided by
/// `rules` when given, else by its own walk's rules.
fn listed(folder: &Path, rules: Option<&Arc<IgnoreRules>>) -> Vec<String> {
    let mut names = query_file_system_under(
        FileSystemQueryOptions {
            path: folder.to_string_lossy().into_owned(),
            include_root: Some(false),
            recursive: Some(true),
            max_depth: Some(1),
            names_only: true,
            ..Default::default()
        },
        rules,
        &|_, _, _| true,
        &|| false,
    )
    .expect("walk")
    .entries
    .into_iter()
    .map(|entry| entry.relative_path)
    .collect::<Vec<_>>();
    names.sort();
    names
}

fn levels_stated() -> usize {
    LEVELS_STATED.with(std::cell::Cell::get)
}

#[test]
fn shared_root_rules_list_what_each_folders_own_rules_list() {
    let root = tree();
    let rules = Arc::new(IgnoreRules::new(&root));
    for (folder, kept) in [
        ("a/b", vec!["keep.log", "src", "x.rs"]),
        ("a/c", vec!["keep.log", "src"]),
    ] {
        let folder = root.join(folder);
        let own = listed(&folder, None);
        assert_eq!(listed(&folder, Some(&rules)), own);
        assert_eq!(own, kept);
    }
}

#[test]
fn shared_rules_under_a_symlinked_root_list_what_own_rules_list() {
    let base = TmpDir::new();
    let root = tree();
    let link = base.join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&*root, &link).expect("symlink");
    #[cfg(not(unix))]
    return;
    let rules = Arc::new(IgnoreRules::new(&link));
    let folder = link.join("a/b");
    assert_eq!(listed(&folder, Some(&rules)), listed(&folder, None));
}

#[test]
fn a_second_folder_under_shared_rules_loads_no_directory_above_it() {
    let root = tree();
    let rules = Arc::new(IgnoreRules::new(&root));
    listed(&root.join("a/b"), Some(&rules));
    let before = levels_stated();
    listed(&root.join("a/c"), Some(&rules));
    assert_eq!(
        levels_stated(),
        before,
        "a shared directory's rules loaded again"
    );
    // Each folder's own walk loads every directory above it.
    let before = levels_stated();
    listed(&root.join("a/c"), None);
    assert!(levels_stated() > before);
}

#[test]
fn rules_that_do_not_cover_the_walk_are_not_used() {
    let root = tree();
    let elsewhere = TmpDir::new();
    let foreign = Arc::new(IgnoreRules::new(&elsewhere));
    let folder = root.join("a/b");
    assert_eq!(listed(&folder, Some(&foreign)), listed(&folder, None));
    let other_global = IgnoreRules::with_global(&root, GlobalIgnore::NONE);
    assert!(other_global.covers(&folder, &GlobalIgnore::NONE));
    assert!(!other_global.covers(&elsewhere, &GlobalIgnore::NONE));
}

#[test]
fn shared_rules_across_a_nested_repository_list_what_own_rules_list() {
    let root = tree();
    // `a` is a repository of its own: the outer `.gitignore` stops at it.
    fs::create_dir_all(root.join("a/.git/info")).expect("nested git dir");
    write(&root.join("a/.git/info/exclude"), "x.rs\n");
    let rules = Arc::new(IgnoreRules::new(&root));
    for folder in ["a", "a/b", "a/c"] {
        let folder = root.join(folder);
        assert_eq!(
            listed(&folder, Some(&rules)),
            listed(&folder, None),
            "{}",
            folder.display()
        );
    }
}
