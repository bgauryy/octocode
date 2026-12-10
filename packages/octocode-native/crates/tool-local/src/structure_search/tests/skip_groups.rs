//! What a listing says it skipped stays small beside the rows asked for:
//! one counted entry per cause and rule, only what the filters could list,
//! never the listed directory itself, and a path both hidden and ignored
//! under the cause that names both flags.
use super::*;

/// Credential files in many directories are one withheld entry per rule,
/// counted, at the deepest directory holding them all: the rows asked for
/// fill the page.
#[test]
fn withheld_entries_group_by_rule_and_leave_the_page_to_the_rows() {
    let root = Fixture::new();
    for index in 0..40 {
        root.write(&format!("pkg{index:02}/.env"), "DUMMY_VALUE=placeholder\n");
        root.write(&format!("pkg{index:02}/src/main.rs"), "x".repeat(index + 1));
    }
    let out = run(
        &root.0,
        json!({"operation":"files","path":root.0,"sort":{"by":"bytes"},"limit":5}),
    )
    .expect("ranked");
    assert_eq!(listed(&out).len(), 5, "{out}");
    let withheld = out["skippedPaths"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .filter(|entry| entry["cause"] == "withheld")
        .collect::<Vec<_>>();
    assert_eq!(withheld.len(), 1, "{out}");
    assert_eq!(withheld[0]["count"], 40, "{out}");
    assert_eq!(withheld[0]["reason"], "credential file", "{out}");
}

/// A skipped file the listing's name filters could not have listed is not
/// disclosed; a skipped directory, which may hold matches, is.
#[test]
fn skips_the_filters_could_not_list_are_not_disclosed() {
    let root = Fixture::new();
    root.write(".eslintrc", "x\n");
    root.write(".docs/guide.md", "x\n");
    root.write("README.md", "x\n");
    let out = run(
        &root.0,
        json!({"operation":"files","path":root.0,"include":["*.md"]}),
    )
    .expect("listing");
    assert_eq!(skipped_names(&out, "hidden"), [".docs"], "{out}");
}

/// Listing a dot directory by name lists it: the listed directory is never
/// one of the paths its own walk skipped.
#[test]
fn a_listed_dot_directory_is_not_reported_as_skipped() {
    let root = Fixture::new();
    root.write(".github/FUNDING.yml", "x\n");
    let out = run(
        &root.0,
        json!({"operation":"tree","path":root.0.join(".github")}),
    )
    .expect("tree");
    assert_eq!(listed(&out).len(), 1, "{out}");
    assert!(out.get("skippedPaths").is_none(), "{out}");
}

/// A path both hidden and ignored is counted once, under the cause that
/// names both: lifting `includeIgnored` alone never surfaces it, and the
/// `ignored` count is exactly what `includeIgnored` lists.
#[test]
fn a_hidden_ignored_path_is_counted_under_both_causes() {
    let root = Fixture::new();
    std::fs::create_dir(root.0.join(".git")).expect("repository marker");
    root.write(".gitignore", ".scratch/\nbuild.log\n");
    root.write(".scratch/blob", "x\n");
    root.write("build.log", "x\n");
    root.write("main.rs", "x\n");
    let out = run(&root.0, json!({"operation":"tree","path":root.0})).expect("tree");
    assert_eq!(skipped_names(&out, "ignored"), ["build.log"], "{out}");
    assert_eq!(skipped_names(&out, "hidden-ignored"), [".scratch"], "{out}");
    let lifted = run(
        &root.0,
        json!({"operation":"tree","path":root.0,"includeIgnored":true}),
    )
    .expect("lifted");
    let shown = paths(&lifted);
    assert!(
        shown.iter().any(|path| path.ends_with("build.log")),
        "{lifted}"
    );
    assert!(
        !shown.iter().any(|path| path.contains(".scratch")),
        "{lifted}"
    );
}
