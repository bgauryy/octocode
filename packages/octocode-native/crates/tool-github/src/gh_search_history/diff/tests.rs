//! Diff search: the `git log --raw` listing it walks, and how a wave's
//! counts become rows and disclosures.
use super::*;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";
const C: &str = "3333333333333333333333333333333333333333";

/// `git log --raw -z` in the walk's format, as git writes it: a header per
/// commit, then each change and its path; a merge has no change.
#[test]
fn the_raw_listing_parses_into_commits_and_their_changes() {
    let stdout = format!(
        "\u{1e}c2\u{1f}Ada\u{1f}2026-12-01T01:00:00+00:00\u{1f}fix: a b\0\n\
         :100644 100644 {A} {B} M\0src/a.rs\0\
         :000000 160000 {ABSENT} {C} A\0vendor/sub\0\
         \u{1e}m1\u{1f}Bo\u{1f}2026-11-30T00:00:00+00:00\u{1f}Merge x\0\
         \u{1e}c1\u{1f}Bo\u{1f}2026-11-29T00:00:00+00:00\u{1f}add\0\n\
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
    assert_eq!(listed[0].author, "Ada");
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
    assert_eq!(literal.count(b"needle Needle needle"), Count::Text(2));
    assert_eq!(literal.count(b"nothing"), Count::Text(0));
    assert_eq!(literal.count(b"needle\0needle"), Count::Binary);
    let regex = counter(&["ne+dle"], "rust");
    assert_eq!(regex.count(b"nedle needle neeedle"), Count::Text(3));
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
