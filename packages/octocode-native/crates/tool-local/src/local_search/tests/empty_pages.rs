use super::*;
use octocode_contract_types::ErrorCode;
use octocode_test_support::json_fixture;

#[test]
fn punctuation_is_literal_until_the_caller_selects_a_regex_engine() {
    let files = [("a.txt", "a.c\nabc\nx|y\nx\ny\n")];
    for (engine, expected) in [("literal", 2), ("rust", 5)] {
        let result = search_fixture(
            &files,
            ls_query(
                serde_json::json!({
                    "matchString":["a.c","x|y"], "regexEngine":engine
                }),
                None,
            ),
        );
        // The line count is absent when it equals `matchCount`.
        let lines = result
            .get("matchedLineCount")
            .unwrap_or(&result["matchCount"]);
        assert_eq!(lines, &serde_json::json!(expected), "{result}");
    }
    let empty = search_fixture(
        &files,
        ls_query(json_fixture(r#"{"matchString": ["[absent]"]}"#), None),
    );
    assert_eq!(
        empty["files"],
        serde_json::json!([]),
        "a miss stays literal: {empty}"
    );
}

#[test]
fn invalid_regex_and_unknown_file_type_fail_without_reinterpreting_the_request() {
    let root = tempfile::tempdir().expect("fixture");
    fs::write(root.path().join("a.rs"), "needle\n").expect("fixture");
    let (policy, security) = policy_for(root.path());
    for (fields, expected) in [
        (
            json_fixture(r#"{"matchString": ["["], "regexEngine": "rust"}"#),
            ErrorCode::InvalidPattern,
        ),
        (
            json_fixture(
                r#"{
                    "matchString": ["needle"],
                    "fileType": "unknown_fixture_type"
                }"#,
            ),
            ErrorCode::InvalidInput,
        ),
    ] {
        let q = ls_query(
            serde_json::json!({"path":root.path()}),
            Some(&ls_query(fields, None)),
        );
        let error = search_in(&q, &policy, &security, None).expect_err("invalid request");
        assert_eq!(error.code, expected, "{error:?}");
    }
}

/// List validation reports exactly the error of the first invalid entry,
/// under every view and regex dialect, without exposing a joined pattern.
#[test]
fn pattern_lists_report_the_first_invalid_entry() {
    let root = tempfile::tempdir().expect("fixture");
    let (policy, security) = policy_for(root.path());
    for engine in ["rust", "pcre2"] {
        for view in ["content", "files", "matchOnly"] {
            for (terms, invalid) in [
                (["valid", "["], "["),
                (["(", "["], "("),
                (["valid", "one\ntwo"], "one\ntwo"),
            ] {
                let query = |terms: Vec<&str>| {
                    ls_query(
                        serde_json::json!({
                            "path": root.path(), "matchString": terms,
                            "regexEngine": engine, "view": view,
                        }),
                        None,
                    )
                };
                let list = search_in(&query(terms.to_vec()), &policy, &security, None)
                    .expect_err("invalid list entry");
                let single = search_in(&query(vec![invalid]), &policy, &security, None)
                    .expect_err("invalid single entry");
                assert_eq!(list.code, ErrorCode::InvalidPattern);
                assert_eq!(list.message, single.message, "{engine} {view} {terms:?}");
            }
        }
    }
}

#[test]
fn missing_path_offers_an_executable_listing_of_the_nearest_parent() {
    let root = tempfile::tempdir().expect("fixture");
    fs::create_dir(root.path().join("src")).expect("directory");
    fs::write(root.path().join("src/exists.rs"), "needle\n").expect("file");
    let (policy, security) = policy_for(root.path());
    let q = ls_query(
        serde_json::json!({"path":root.path().join("src/gone/deeper"),"matchString":["needle"]}),
        None,
    );
    let error = search_in(&q, &policy, &security, None).expect_err("missing");
    assert_eq!(error.code, ErrorCode::NotFound);
    let calls = error.calls.expect("recovery");
    let listing = calls
        .as_object()
        .expect("calls")
        .values()
        .find(|call| call["tool"] == "structureSearch")
        .expect("parent listing");
    let result = list_structure(listing["input"]["queries"][0].clone(), &policy, &security);
    assert!(result.contains("exists.rs"), "{result}");
}

/// A pattern the shell split at a space (`rg (a b src`) leaves a broken
/// regex and a path that is the rest of it: the missing path says to quote
/// the pattern. A missing path beside a valid pattern says nothing of it.
#[test]
fn a_missing_path_beside_a_broken_pattern_says_to_quote_it() {
    let root = tempfile::tempdir().expect("fixture");
    let (policy, security) = policy_for(root.path());
    let hint = |pattern: &str| {
        let q = ls_query(
            serde_json::json!({"path": root.path().join("gone"), "matchString": [pattern], "regexEngine": "rust"}),
            None,
        );
        let error = search_in(&q, &policy, &security, None).expect_err("missing");
        assert_eq!(error.code, ErrorCode::NotFound);
        error.hints.iter().any(|hint| hint.contains("quote"))
    };
    assert!(hint("(unclosed"));
    assert!(!hint("closed"));
}

/// `rg alpha beta .` reads `beta` as a path, not a second pattern: a missing
/// bare word says how to search for both words. A path with a separator,
/// and a broken pattern (the quoting hint's case), do not get it.
#[test]
fn a_missing_bare_word_path_says_the_second_word_is_no_pattern() {
    let root = tempfile::tempdir().expect("fixture");
    let (policy, security) = policy_for(root.path());
    let hints = |path: &str, pattern: &str| {
        let q = ls_query(
            serde_json::json!({"path": path, "matchString": [pattern], "regexEngine": "rust"}),
            None,
        );
        let error = search_in(&q, &policy, &security, None).expect_err("missing");
        assert_eq!(error.code, ErrorCode::NotFound);
        error.hints
    };
    let has = |hints: &[String], text: &str| hints.iter().any(|hint| hint.contains(text));
    let hints_for_word = hints("beta", "alpha");
    assert!(
        has(&hints_for_word, "'beta' was read as a path"),
        "{hints_for_word:?}"
    );
    assert!(has(&hints_for_word, "-e A -e B"), "{hints_for_word:?}");
    assert!(!has(&hints("gone/deeper", "alpha"), "read as a path"));
    assert!(!has(&hints("gone.txt", "alpha"), "read as a path"));
    assert!(!has(&hints("beta", "(unclosed"), "read as a path"));
}

/// No shell expands a glob in the path, so it names no file: the reply
/// offers one call, the same search of exactly the files the glob names.
#[test]
fn a_glob_in_the_path_offers_the_search_of_the_files_it_names() {
    let root = tempfile::tempdir().expect("fixture");
    for file in [
        "top.rs",
        "src/a.rs",
        "src/b.ts",
        "src/[slug]/a.rs",
        "src/sub/c.rs",
        "src/sub/deep/d.rs",
        "src/other/c.rs",
    ] {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().expect("parent")).expect("directory");
        fs::write(path, "needle\n").expect("file");
    }
    let (policy, security) = policy_for(root.path());
    let search = |path: &str| {
        search_in(
            &ls_query(
                serde_json::json!({
                    "path": root.path().join(path), "matchString": ["needle"], "view": "files",
                }),
                None,
            ),
            &policy,
            &security,
            None,
        )
    };
    for (glob, names) in [
        ("*.rs", &["top.rs"][..]),
        ("src/*.rs", &["src/a.rs"]),
        ("src/{a,b}.*", &["src/a.rs", "src/b.ts"]),
        ("src/[slug]/*.rs", &["src/[slug]/a.rs"]),
        ("src/*/c.rs", &["src/other/c.rs", "src/sub/c.rs"]),
        ("src/su*", &["src/sub/c.rs", "src/sub/deep/d.rs"]),
        ("src/sub/*", &["src/sub/c.rs", "src/sub/deep/d.rs"]),
        ("src/**/c.rs", &["src/other/c.rs", "src/sub/c.rs"]),
    ] {
        let error = search(glob).expect_err(glob);
        assert_eq!(error.code, ErrorCode::NotFound, "{glob}");
        let calls = error.calls.expect(glob);
        let calls = calls
            .as_object()
            .expect("calls")
            .values()
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), 1, "{glob}: {calls:?}");
        assert_eq!(calls[0]["tool"], "localSearch", "{glob}: {calls:?}");
        let query: LocalSearchQuery =
            serde_json::from_value(calls[0]["input"]["queries"][0].clone()).expect("a query");
        let found = search_in(&query, &policy, &security, None).expect(glob);
        let mut paths = found
            .files
            .iter()
            .map(|file| file.path.replace('\\', "/"))
            .collect::<Vec<_>>();
        paths.sort();
        assert_eq!(paths, names, "{glob}: {query:?}");
    }
    // A missing folder before the glob is the mistake to show.
    let error = search("sorc/*.rs").expect_err("missing");
    let calls = error.calls.expect("recovery");
    assert!(
        calls
            .as_object()
            .expect("calls")
            .values()
            .all(|call| call["tool"] == "structureSearch"),
        "{calls}"
    );
}
