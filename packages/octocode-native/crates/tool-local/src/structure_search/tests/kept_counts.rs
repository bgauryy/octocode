//! Folder counts kept across calls: a repeat of an unchanged tree walks no
//! counted folder again, and every change a count depends on (an entry of
//! the folder, a rule file in it or above it, a repository marker) shows on
//! the next call.
use super::*;
use crate::structure_search::folder_counts::count_walks;

fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(30));
}

/// The count the entry of folder `name` states.
fn count_of(out: &Value, name: &str) -> Option<usize> {
    let text = out["files"].to_string();
    let at = text.find(&format!("{name}/ ("))? + name.len() + 3;
    text[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

/// A repeated tree over unchanged folders answers the same and walks none
/// of its counted folders again.
#[test]
fn a_repeated_tree_walks_no_counted_folder_again() {
    let root = Fixture::new();
    root.write("a/b/x.rs", "1");
    root.write("a/c/y.rs", "1");
    root.write("a/c/z.rs", "1");
    root.write("d/w.rs", "1");
    octocode_engine::stamp::settle_written_so_far();
    let row = json!({"operation":"tree","path":root.0,"maxDepth":2});
    let before = count_walks();
    let first = run(&root.0, row.clone()).expect("first");
    let walked = count_walks();
    assert!(
        walked > before,
        "the first call counts its folders: {first}"
    );
    assert_eq!(count_of(&first, "c"), Some(2), "{first}");
    let again = run(&root.0, row).expect("again");
    assert_eq!(first, again);
    assert_eq!(count_walks(), walked, "a repeat walked a counted folder");
}

/// Each change a kept count depends on shows on the next call, and the new
/// count is kept in its turn: an entry created in the folder, a rule file
/// created, edited or removed in it, one created in a folder between it and
/// the listed root and in the root, and the repository marker that makes
/// `.gitignore` apply.
#[test]
fn kept_counts_follow_each_change_in_and_above_a_counted_folder() {
    let root = Fixture::new();
    std::fs::create_dir_all(root.0.join("proj/.git")).expect("git dir");
    for file in ["x.rs", "y.log", "z.txt"] {
        root.write(&format!("proj/a/b/{file}"), "1");
    }
    let row = json!({"operation":"tree","path":root.0.join("proj"),"maxDepth":2});
    let counted = |expected: usize, step: &str| {
        octocode_engine::stamp::settle_written_so_far();
        let out = run(&root.0, row.clone()).expect("tree");
        assert_eq!(count_of(&out, "b"), Some(expected), "{step}: {out}");
        let walked = count_walks();
        let again = run(&root.0, row.clone()).expect("again");
        assert_eq!(out, again, "{step}");
        assert_eq!(count_walks(), walked, "{step}: the new count was not kept");
        pause();
    };
    counted(3, "start");
    root.write("proj/a/b/w.rs", "1");
    counted(4, "an entry created in the folder");
    root.write("proj/a/b/.gitignore", "*.log\n");
    counted(3, "a rule file created in the folder");
    root.write("proj/a/b/.gitignore", "*.log\nz.txt\n");
    counted(2, "the folder's rule file edited");
    root.write("proj/a/.ignore", "w.rs\n");
    counted(1, "a rule file created in the folder above");
    root.write("proj/.gitignore", "x.rs\n");
    counted(0, "a rule file created in the listed root");
    std::fs::remove_file(root.0.join("proj/a/b/.gitignore")).expect("remove rules");
    counted(2, "the folder's rule file removed");
    std::fs::remove_dir(root.0.join("proj/.git")).expect("remove marker");
    counted(3, "the repository marker removed");
}

/// A tree listed through a link to its root keeps the counts of the real
/// folders and follows a change in them, through the link or the real path.
#[cfg(unix)]
#[test]
fn kept_counts_through_a_linked_root_follow_a_change_in_the_real_folder() {
    let root = Fixture::new();
    root.write("real/a/b/x.rs", "1");
    std::os::unix::fs::symlink(root.0.join("real"), root.0.join("link")).expect("link");
    let tree = |listed: &str| {
        octocode_engine::stamp::settle_written_so_far();
        let out = run(
            &root.0,
            json!({"operation":"tree","path":root.0.join(listed),"maxDepth":2}),
        )
        .expect("tree");
        count_of(&out, "b")
    };
    assert_eq!(tree("link"), Some(1));
    assert_eq!(tree("real"), Some(1));
    pause();
    root.write("real/a/b/y.rs", "1");
    assert_eq!(tree("link"), Some(2));
    assert_eq!(tree("real"), Some(2));
}
