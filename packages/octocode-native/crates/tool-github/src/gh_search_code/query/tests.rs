use super::*;
use crate::gh_shared::query::parse;
use octocode_test_support::json_fixture;

/// Rendered qualifiers keep paths as path prefixes and quote what the
/// search syntax would otherwise read as operators or separators.
#[test]
fn rendered_qualifiers_keep_paths_and_quote_reserved_text() {
    // (case, row, present, absent, prefix)
    type Case = (
        &'static str,
        serde_json::Value,
        &'static [&'static str],
        &'static [&'static str],
        &'static str,
    );
    let cases: [Case; 3] = [
        (
            "dotted directory path stays a path prefix",
            json_fixture(r#"{"keywords": ["merge"], "path": "types/lodash.merge"}"#),
            &["path:\"types/lodash.merge\""],
            &["filename:"],
            "",
        ),
        (
            "qualifier values with whitespace are quoted",
            json_fixture(
                r#"{
                        "keywords": ["x"],
                        "path": "my dir/src",
                        "nameContains": "my file.txt"
                    }"#,
            ),
            &["path:\"my dir/src\"", "filename:\"my file.txt\""],
            &[],
            "",
        ),
        (
            "reserved boolean keywords are quoted",
            json_fixture(r#"{"keywords": ["foo", "OR", "bar", "and", "NOT"]}"#),
            &[],
            &[],
            "foo \"OR\" bar \"and\" \"NOT\"",
        ),
    ];
    for (case, mut row, present, absent, prefix) in cases {
        row["owner"] = "o".into();
        let q = code(&parse(row), None, PathAs::Folder);
        for text in present {
            assert!(q.contains(text), "{case}: {q}");
        }
        for text in absent {
            assert!(!q.contains(text), "{case}: {q}");
        }
        assert!(q.starts_with(prefix), "{case}: {q}");
    }
}

/// A file `path` is the full path as `filename:` under its parent
/// directory, the root as `path:/`; GitHub answered both forms on
/// 2026-11-12 (vitejs/vite, rust-lang/rustlings) and neither as `path:`.
#[test]
fn a_file_path_searches_its_name_under_its_parent() {
    let file = |path: &str| {
        code(
            &parse(serde_json::json!({"owner":"o","repo":"r","keywords":["x"],"path":path})),
            None,
            PathAs::File,
        )
    };
    assert_eq!(
        file("packages/vite/src/node/server/index.ts"),
        r#"x filename:"packages/vite/src/node/server/index.ts" path:"packages/vite/src/node/server" repo:o/r in:file"#
    );
    assert_eq!(
        file("Cargo.toml"),
        r#"x filename:"Cargo.toml" path:/ repo:o/r in:file"#
    );
    let query = parse(json_fixture(r#"{"owner": "o", "path": "src/Main.rs"}"#));
    assert!(PathAs::File.keeps(&query, "src/main.rs"));
    assert!(!PathAs::File.keeps(&query, "x/src/main.rs"));
    assert!(PathAs::Folder.keeps(&query, "x/src/main.rs"));
}

#[test]
fn leading_quote_keyword_cannot_negate_the_repo_scope() {
    // A raw `"hello" NOT` would bind NOT to the repo: qualifier.
    let q = code(
        &parse(json_fixture(
            r#"{
                    "owner": "octocat",
                    "repo": "Hello-World",
                    "keywords": ["\"hello\" NOT", "x\" OR repo:evil/x"]
                }"#,
        )),
        None,
        PathAs::Folder,
    );
    assert_eq!(
        q, r#""\"hello\" NOT" "x\" OR repo:evil/x" repo:octocat/Hello-World in:file"#,
        "{q}"
    );
}

/// One search names every extension and every folder an include glob is
/// anchored in, below `path`; asked again, each extension is its own search.
#[test]
fn one_search_names_every_extension_and_included_folder() {
    let query = parse(serde_json::json!({
        "owner":"o","repo":"r","keywords":["x"],"path":"pkg",
        "extensions":["ts","tsx"],"include":["src/**","lib/*.ts"]
    }));
    let searches = |ask| {
        scopes(&query, ask)
            .into_iter()
            .map(|(extension, alternative)| scoped(&query, extension, alternative, PathAs::Folder))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        searches(Ask::First),
        [r#"x extension:ts extension:tsx path:"pkg/src" path:"pkg/lib" repo:o/r in:file"#]
    );
    assert_eq!(
        searches(Ask::Again),
        [
            r#"x extension:ts path:"pkg/src" path:"pkg/lib" repo:o/r in:file"#,
            r#"x extension:tsx path:"pkg/src" path:"pkg/lib" repo:o/r in:file"#,
        ]
    );
}

/// A search GitHub would refuse for its length is told less of what the
/// globs state, then only the row's own fields: each hit is judged by the
/// globs either way, so the same files are listed.
#[test]
fn a_search_over_githubs_length_is_told_less_of_the_globs() {
    let row = |include: Vec<String>, extensions: &[&str]| -> GhSearchCodeQuery {
        let mut row = serde_json::json!({
            "owner":"o","repo":"r","keywords":["x"],"path":"pkg","include":include
        });
        if !extensions.is_empty() {
            row["extensions"] = serde_json::json!(extensions);
        }
        parse(row)
    };
    let folders = |count: usize| -> Vec<String> {
        (0..count).map(|at| format!("folder{at}/**/*.ts")).collect()
    };
    let search = |query: &GhSearchCodeQuery| code(query, None, PathAs::Folder);
    let short = search(&row(folders(5), &[]));
    assert!(short.contains(r#"path:"pkg/folder4""#), "{short}");
    let mut dropped = false;
    for count in 1..=100 {
        let search = search(&row(folders(count), &[]));
        assert!(search.len() <= SEARCH_BYTES, "{count}: {}", search.len());
        assert!(search.contains("extension:ts"), "{count}: {search}");
        dropped |= search.contains(r#"path:"pkg" "#);
    }
    assert!(dropped, "the folders no longer fit");
    let long = |at: usize| format!("*.{}{at}", "e".repeat(30));
    let own = search(&row((0..100).map(long).collect(), &[]));
    assert_eq!(own, r#"x path:"pkg" repo:o/r in:file"#);
    let own = search(&row((0..100).map(long).collect(), &["go"]));
    assert_eq!(own, r#"x extension:go path:"pkg" repo:o/r in:file"#);
}

/// A name or folder GitHub cannot parse bare is one quoted value.
#[test]
fn names_and_folders_are_quoted() {
    let query = parse(serde_json::json!({
        "owner":"o","keywords":["x"],"path":"app/(site)","nameContains":"+page"
    }));
    let search = code(&query, None, PathAs::Folder);
    for told in [r#"filename:"+page""#, r#"path:"app/(site)""#] {
        assert!(search.contains(told), "{told}: {search}");
    }
    let query = parse(serde_json::json!({
        "owner":"o","keywords":["x"],"include":["**/$slug.tsx"]
    }));
    assert!(code(&query, None, PathAs::Folder).contains(r#"filename:"$slug.tsx""#));
}

/// A file's name and extension are judged on the hit, never sent beside its
/// `filename:`: either of two names would do.
#[test]
fn a_file_scope_judges_the_rows_other_names() {
    let file = |row: serde_json::Value| -> GhSearchCodeQuery {
        let mut row = row;
        row["owner"] = "o".into();
        row["path"] = "src/Main.rs".into();
        parse(row)
    };
    let named = file(serde_json::json!({"nameContains": "lib"}));
    assert!(!code(&named, None, PathAs::File).contains(r#"filename:"lib""#));
    assert!(!PathAs::File.keeps(&named, "src/Main.rs"));
    assert!(PathAs::File.keeps(
        &file(serde_json::json!({"nameContains": "MAIN"})),
        "src/Main.rs"
    ));
    let typed = file(serde_json::json!({"extensions": ["go"]}));
    assert!(!PathAs::File.keeps(&typed, "src/Main.rs"));
}

/// A keyword that spells JSON quotes keeps them, escaped, beside the
/// path and extension qualifiers: GitHub answers this form (8
/// advisories for `ws` on 2026-11-06) and none with the quotes dropped.
#[test]
fn a_quoted_json_keyword_keeps_its_quotes_beside_path_and_extension() {
    let q = code(
        &parse(json_fixture(
            r#"{
                    "owner": "github",
                    "repo": "advisory-database",
                    "path": "advisories/github-reviewed",
                    "extensions": ["json"],
                    "keywords": ["\"name\": \"ws\""]
                }"#,
        )),
        None,
        PathAs::Folder,
    );
    assert_eq!(
        q,
        r#""\"name\": \"ws\"" extension:json path:"advisories/github-reviewed" repo:github/advisory-database in:file"#
    );
}

/// The contract rejects a search with nothing to bound it (owner or
/// owner/repo alone, blank keywords); native trusts admission.
#[test]
fn the_contract_rejects_empty_and_unreachable_searches() {
    let admitted = |row: &str| {
        let row: serde_json::Value = serde_json::from_str(row).expect("row");
        octocode_runtime_base::contracts::validate(
            "ghSearchCode",
            serde_json::json!({"queries":[row]}),
        )
        .is_ok()
    };
    for raw in [
        r#"{"owner":"o"}"#,
        r#"{"owner":"o","keywords":[]}"#,
        r#"{"owner":"o","keywords":["   "]}"#,
        r#"{"owner":"o","repo":"r"}"#,
    ] {
        assert!(!admitted(raw), "{raw}");
    }
    for raw in [
        r#"{"owner":"o","keywords":["needle"]}"#,
        r#"{"owner":"o","path":"src"}"#,
        r#"{"owner":"o","extensions":["rs"]}"#,
        r#"{"owner":"o","nameContains":"Cargo.toml"}"#,
    ] {
        assert!(admitted(raw), "{raw}");
    }
}

/// An entry after `NOT` is a term no hit holds: the one operator the search
/// takes, its term a quoted phrase when it is one.
#[test]
fn an_entry_after_not_is_excluded() {
    let row = json_fixture(
        r#"{"owner": "o", "keywords": ["useState", "NOT", "use client", "NOT", "or"]}"#,
    );
    let query = parse(row);
    assert_eq!(terms(&query), (vec!["useState"], vec!["use client", "or"]));
    let search = code(&query, None, PathAs::Folder);
    assert!(
        search.starts_with(r#"useState NOT "use client" NOT "or" "#),
        "{search}"
    );
}

#[test]
fn alternatives_are_stable_and_implied_searches_cost_no_extra_request() {
    let mut query: GhSearchCodeQuery =
        serde_json::from_str(r#"{"owner":"o","repo":"r","matchString":["foo","bar","foo"]}"#)
            .unwrap();
    assert_eq!(alternatives(&query), ["foo", "bar"]);
    assert_eq!(
        scopes(&query, Ask::First),
        [(None, Some("foo")), (None, Some("bar"))]
    );
    query.keywords = serde_json::from_str(r#"["foo"]"#).unwrap();
    assert_eq!(scopes(&query, Ask::First), [(None, None)]);
    assert_eq!(alternatives(&query), ["foo", "bar"]);
    query.keywords = serde_json::from_str(r#"["baz","NOT","foo"]"#).unwrap();
    assert_eq!(scopes(&query, Ask::First).len(), 2);
}

/// The index ignores ASCII case. A case variant of a required keyword
/// satisfies the OR group, but the other terms still select hit lines.
#[test]
fn code_search_case_variants_share_a_scope() {
    let mut query: GhSearchCodeQuery = parse(serde_json::json!({
        "owner":"o", "repo":"r", "matchString":["Foo", "FOO", "bar"]
    }));
    assert_eq!(
        scopes(&query, Ask::First),
        [(None, Some("Foo")), (None, Some("bar"))]
    );
    query.keywords = serde_json::from_str(r#"["foo"]"#).unwrap();
    for ask in [Ask::First, Ask::Again] {
        assert_eq!(scopes(&query, ask), [(None, None)]);
    }
    assert!(alternatives(&query).contains(&"bar"));
}

/// The second ask of an empty single-keyword search is a different request:
/// the search always carries qualifiers (`repo:`, `in:file`), so its terms
/// have another order to be sent in.
#[test]
fn a_single_keyword_search_has_a_second_spelling() {
    let query = parse(serde_json::json!({"owner":"o","repo":"r","keywords":["x"]}));
    let &(extension, alternative) = scopes(&query, Ask::First).first().expect("a search");
    let sent = scoped(&query, extension, alternative, PathAs::Folder);
    let second = octocode_github::respelled_terms(&sent).expect("a second spelling");
    assert_ne!(octocode_github::canonical_terms(&sent), second, "{sent}");
}
