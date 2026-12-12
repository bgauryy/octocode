//! Diff search: the `git log --raw` listing it walks, and how a wave's
//! counts become rows and disclosures.
use super::*;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";
const C: &str = "3333333333333333333333333333333333333333";

/// `git log --raw -z` in the walk's format, as git writes it: a header per
/// commit, then each change and its path; a merge has no change. The author
/// is the email `filters.author` takes back (the name only without one), and
/// a date in a local offset reads in UTC, as every history row's does.
#[test]
fn the_raw_listing_parses_into_commits_and_their_changes() {
    let stdout = format!(
        "\u{1e}c2\u{1f}ada@example.org\u{1f}Ada Lovelace\u{1f}2026-12-01T03:00:00+02:00\u{1f}fix: a b\0\n\
         :100644 100644 {A} {B} M\0src/a.rs\0\
         :000000 160000 {ABSENT} {C} A\0vendor/sub\0\
         \u{1e}m1\u{1f}bo@example.org\u{1f}Bo\u{1f}2026-11-30T00:00:00+00:00\u{1f}Merge x\0\
         \u{1e}c1\u{1f}\u{1f}Bo\u{1f}2026-11-29T00:00:00+00:00\u{1f}add\0\n\
         :000000 100644 {ABSENT} {A} A\0src/a b.rs\0"
    );
    let listed = parse_log(&stdout);
    assert_eq!(
        listed
            .iter()
            .map(|commit| commit.sha.as_str())
            .collect::<Vec<_>>(),
        ["c2", "m1", "c1"]
    );
    assert_eq!(listed[0].headline, "fix: a b");
    assert_eq!(listed[0].author, "ada@example.org");
    assert_eq!(listed[0].committed_at, "2026-12-01T01:00:00Z");
    assert_eq!(listed[2].author, "Bo", "no email: the name");
    assert_eq!(
        listed[0].changes,
        [
            Change {
                old: A.into(),
                new: B.into(),
                path: "src/a.rs".into(),
                submodule: false
            },
            Change {
                old: ABSENT.into(),
                new: C.into(),
                path: "vendor/sub".into(),
                submodule: true
            },
        ]
    );
    assert!(listed[1].changes.is_empty(), "a merge is not diffed");
    assert_eq!(
        listed[2].changes[0].path, "src/a b.rs",
        "-z paths are verbatim"
    );
}

fn counter(terms: &[&str], engine: &str) -> Counter {
    Counter::of(
        &serde_json::from_value(json!({
            "operation": "diff", "owner": "o", "repo": "r",
            "matchString": terms, "regexEngine": engine,
        }))
        .expect("query"),
    )
    .unwrap_or_else(|_| panic!("valid terms"))
}

/// A count is case-sensitive, as git's -S is; a regex counts its matches;
/// a NUL in the first bytes makes the file binary, unsearched.
#[test]
fn a_blob_counts_its_matches_case_sensitively_and_binary_is_skipped() {
    let literal = counter(&["needle"], "literal");
    assert_eq!(literal.count(b"needle Needle needle"), Count::Text(vec![2]));
    assert_eq!(literal.count(b"nothing"), Count::Text(vec![0]));
    assert_eq!(literal.count(b"needle\0needle"), Count::Binary);
    let regex = counter(&["ne+dle"], "rust");
    assert_eq!(regex.count(b"nedle needle neeedle"), Count::Text(vec![3]));
}

/// A pattern the engine refuses fails the row before any git work, naming
/// the field.
#[test]
fn an_invalid_pattern_fails_before_the_walk() {
    let failure = Counter::of(
        &serde_json::from_value(json!({
            "operation": "diff", "owner": "o", "repo": "r",
            "matchString": ["(unclosed"], "regexEngine": "rust",
        }))
        .expect("query"),
    )
    .err()
    .expect("refused");
    assert!(
        failure.message.contains("matchString"),
        "{}",
        failure.message
    );
}

/// A row says whether its commit added or removed matches, per file: the
/// searched file by its count alone, any other file by count and path; a
/// change that leaves the count alone is no row, and a withheld file is
/// never read.
#[test]
fn a_row_states_each_files_count_change_and_names_files_past_the_searched_path() {
    let commit = |sha: &str, changes: Vec<Change>| Listed {
        sha: sha.into(),
        author: "ada@example.org".into(),
        committed_at: "2026-12-01T00:00:00Z".into(),
        headline: "x".into(),
        changes,
    };
    let change = |old: &str, new: &str, path: &str| Change {
        old: old.into(),
        new: new.into(),
        path: path.into(),
        submodule: false,
    };
    let counts = HashMap::from([
        (A.to_owned(), Count::Text(vec![1])),
        (B.to_owned(), Count::Text(vec![3])),
        (C.to_owned(), Count::Text(vec![1])),
    ]);
    let mut walk = Walk {
        limit: 10,
        path: Some("src/a.rs".into()),
        ..Walk::default()
    };
    walk.take(
        vec![
            commit(
                "c3",
                vec![change(A, B, "src/a.rs"), change(B, ABSENT, "src/b.rs")],
            ),
            commit("c2", vec![change(A, C, "src/a.rs")]),
            commit("c1", vec![change(ABSENT, A, ".env")]),
        ],
        &counts,
        &|path| path == ".env",
    );
    assert_eq!(walk.offset, 3);
    assert_eq!(walk.withheld, 1);
    let rows = walk
        .rows
        .into_iter()
        .map(crate::gh_search_history::lines::commit)
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        [json!(
            "c3 2026-12-01T00:00:00Z ada@example.org +2 -3=src/b.rs: x"
        )],
        "an unchanged count is no row"
    );
}

#[test]
fn a_rename_with_an_unchanged_total_still_reports_each_changed_term() {
    for engine in ["literal", "rust", "pcre2"] {
        let counter = counter(&["old", "new", "old"], engine);
        let counts = HashMap::from([
            (A.to_owned(), counter.count(b"old old")),
            (B.to_owned(), counter.count(b"new new")),
            (C.to_owned(), counter.count(b"unchanged")),
        ]);
        let change = |old: &str, new: &str, path: &str| Change {
            old: old.into(),
            new: new.into(),
            path: path.into(),
            submodule: false,
        };
        let mut walk = Walk {
            limit: 1,
            ..Walk::default()
        };
        walk.take(
            vec![Listed {
                changes: vec![
                    change(A, B, "a"),
                    change(A, ABSENT, "b"),
                    change(ABSENT, C, "c"),
                    change(A, A, "d"),
                ],
                ..Listed::default()
            }],
            &counts,
            &|_| false,
        );
        assert_eq!(
            walk.rows[0]["files"],
            json!(["1:-2,2:+2=a", "1:-2=b"]),
            "{engine}"
        );
    }
}
