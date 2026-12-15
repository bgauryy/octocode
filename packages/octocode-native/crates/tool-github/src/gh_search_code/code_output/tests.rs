//! File identity, source-read guidance, and identical evidence at multiple paths.
use super::super::leads::{unsearched_ref_clone, unsearched_ref_read};
use super::*;
use octocode_test_support::json_fixture;

/// Path projection avoids blob reads, and a row states a commit only when
/// the index proved one: never the blob's SHA.
#[test]
fn path_only_rows_state_only_a_proven_index_commit() {
    let commit = "a".repeat(40);
    let blob = "b".repeat(40);
    for repo in [Some("r"), None] {
        for requested in [None, Some("release/v1")] {
            for indexed in [commit.as_str(), "main", "0123"] {
                let query: GhSearchCodeQuery = serde_json::from_value(json!({
                    "owner":"o", "repo":repo, "keywords":["needle"],
                    "fields":["path"], "ref":requested
                }))
                .expect("query");
                let mut items = vec![json_fixture(
                    r#"{
                        "owner": "o",
                        "repo": "r",
                        "path": "src/lib.rs"
                    }"#,
                )];
                let found: CodeSearchItem = serde_json::from_value(json!({
                    "name":"lib.rs", "path":"src/lib.rs", "sha":blob,
                    "html_url":format!("https://github.com/o/r/blob/{indexed}/src/lib.rs"),
                    "repository":{
                        "full_name":"o/r", "html_url":"https://github.com/o/r",
                        "url":"https://api.github.com/repos/o/r"
                    }
                }))
                .expect("provider item");
                index_commits(&mut items, &[found], &query);
                let reads = shape_files(
                    &mut items,
                    &query,
                    &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
                    None,
                );
                assert!(reads.hits.is_empty(), "paths do not require source reads");
                let stated = items[0].get("commitSha").and_then(Value::as_str);
                assert_ne!(
                    stated,
                    Some(blob.as_str()),
                    "blob identity is not a revision"
                );
                assert_eq!(items[0]["path"], "src/lib.rs");
                if requested.is_none() && indexed != commit.as_str() {
                    assert!(
                        items[0].get("commitSha").is_none(),
                        "no immutable identity was proven"
                    );
                }
            }
        }
    }
}

#[test]
fn path_projection_distinguishes_unverified_paths_from_absent_paths() {
    use super::super::lines::FileHits;

    let query = serde_json::from_value(json!({
        "owner": "o", "repo": "r", "ref": "release", "keywords": ["needle"], "fields": ["path"]
    }))
    .expect("query");
    let mut rows = [
        json!({ "path": "present.rs" }),
        json!({ "path": "absent.rs" }),
        json!({ "path": "unavailable.rs" }),
    ];
    let commit = "a".repeat(40);
    let resolution = Resolution {
        sha: Some(commit.clone()),
        reference: Some("release".into()),
        hits: [
            FileHits::Unmatched,
            FileHits::Missing,
            FileHits::Unavailable,
        ]
        .into_iter()
        .map(|hits| (commit.clone(), hits.into()))
        .collect(),
        unlisted: Vec::new(),
    };
    let reads = shape_files(&mut rows, &query, &|_| false, Some(resolution));
    let [present, absent, unverified] = &rows;
    assert!(present.get("lineResolved").is_none(), "{present}");
    assert!(present.get("matchCount").is_none(), "{present}");
    assert_eq!(absent["atRef"], false, "{absent}");
    assert!(unverified.get("atRef").is_none(), "{unverified}");
    assert_eq!(unverified["lineResolved"], false, "{unverified}");
    assert_eq!(reads.unverified_at_ref, 1);
    assert!(reads.hits.is_empty());
    assert!(rows.iter().all(|row| row["commitSha"] == commit));
}

/// Missing commit metadata cannot silently remove the requested source lines.
/// Every unresolved row retains its own read, without an invented immutable ref.
#[test]
fn unresolved_code_rows_keep_required_reads_without_inventing_commits() {
    use super::super::lines::FileHits;
    let query: GhSearchCodeQuery =
        serde_json::from_value(json_fixture(r#"{"owner": "o", "keywords": ["needle"]}"#))
            .expect("query");
    for planned in [false, true] {
        let mut items = vec![
            json_fixture(r#"{"owner": "o", "repo": "r", "path": "a.rs"}"#),
            json_fixture(
                r#"{
                    "owner": "o",
                    "repo": "s",
                    "path": "README.md"
                }"#,
            ),
        ];
        let resolution = planned.then(|| Resolution {
            sha: None,
            reference: None,
            hits: vec![(String::new(), FileHits::Unavailable.into()); items.len()],
            unlisted: Vec::new(),
        });
        let reads = shape_files(
            &mut items,
            &query,
            &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
            resolution,
        );
        assert_eq!(reads.hits.len(), items.len(), "{planned}: {items:?}");
        assert_eq!(reads.unanchored, items.len());
        let mut page = json!({});
        super::super::page_facts::disclose_reads(
            &mut page,
            &reads,
            &crate::gh_shared::test_support::default_context(),
        );
        assert!(
            page["warnings"]
                .to_string()
                .contains("cannot verify the historical index snapshot"),
            "{page}"
        );
        for (row, read) in items.iter().zip(&reads.hits) {
            assert_eq!(row["lineResolved"], false, "{row}");
            assert!(row.get("commitSha").is_none(), "{row}");
            let read = serde_json::to_value(read).expect("a read row");
            octocode_runtime_base::contracts::validate_saved(
                "ghGetFileContent",
                json!({"queries": [read]}),
            )
            .expect("required read is executable");
            assert_eq!(read["path"], row["path"]);
            assert!(read.get("ref").is_none(), "{read}");
        }
        // The page offers them as one continued ghGetFileContent call.
        let mut page = json!({});
        super::super::page_facts::add_reads(&mut page, reads);
        let call = &page["calls"]["readHits"];
        assert_eq!(call["kind"], "continue", "{page}");
        assert_eq!(call["tool"], "ghGetFileContent", "{page}");
        assert_eq!(
            call["input"]["queries"].as_array().map(Vec::len),
            Some(items.len()),
            "{page}"
        );
        assert!(page["calls"].get("readHits2").is_none(), "{page}");
    }
}

/// Shaping preserves source identity for both repository and owner scopes,
/// with or without resolved source lines.
#[test]
fn shaped_files_retain_repository_and_commit_identity() {
    use super::super::lines::FileHits;
    for repo in [Some("r"), None] {
        let query: GhSearchCodeQuery = serde_json::from_value(json!({
            "owner":"o", "repo":repo, "keywords":["needle"]
        }))
        .expect("query");
        for resolved in [false, true] {
            let sha = "a".repeat(40);
            let mut items = vec![
                json_fixture(r#"{"owner": "o", "repo": "r", "path": "a.rs"}"#),
                json_fixture(r#"{"owner": "o", "repo": "r", "path": "b.rs"}"#),
            ];
            let resolution = resolved.then(|| Resolution {
                sha: Some(sha.clone()),
                reference: None,
                hits: (0..2)
                    .map(|_| {
                        (
                            sha.clone(),
                            FileHits::Lines {
                                lines: vec!["1\tneedle".into()],
                                matched: vec![1],
                                subsets: Box::default(),
                                best: 1,
                                total: 1,
                                line_count: 1,
                                declared: Vec::new(),
                                redacted: 0,
                            }
                            .into(),
                        )
                    })
                    .collect(),
                unlisted: Vec::new(),
            });
            shape_files(
                &mut items,
                &query,
                &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
                resolution,
            );
            for (row, path) in items.iter().zip(["a.rs", "b.rs"]) {
                assert_eq!(row["owner"], "o");
                assert_eq!(row["repo"], "r");
                assert_eq!(row["path"], path);
                if resolved {
                    assert_eq!(row["commitSha"], sha);
                    assert_eq!(row["matches"], json!(["1\tneedle"]));
                } else {
                    assert!(row.get("commitSha").is_none());
                }
            }
        }
    }
}

#[test]
fn unsearched_ref_guidance_distinguishes_named_files_and_scopes() {
    let query: GhSearchCodeQuery = serde_json::from_value(json_fixture(
        r#"{"owner": "o", "repo": "r", "keywords": ["x"], "ref": "dev"}"#,
    ))
    .expect("query");
    // The empty row's one fact is the ref the index did not cover; a
    // named file at that ref is read there.
    assert_eq!(
        empty_hints(&query, None),
        [
            "GitHub indexes only the default branch; `dev` was not searched. Keep ref. Read known files, skip index retries."
        ]
    );
    // Known, the default branch is named; a ref naming it was searched.
    assert_eq!(
        empty_hints(&query, Some("main")),
        [
            "GitHub indexes only the default branch `main`; `dev` was not searched. Keep ref. Read known files, skip index retries."
        ]
    );
    assert!(empty_hints(&query, Some("dev")).is_empty());
    assert_eq!(unsearched_ref(&query, Some("dev")), None);
    assert!(unsearched_ref_read(&query).is_none());
    let mut named = query.clone();
    named.name_contains = Some("Cargo.toml".parse().expect("filename"));
    named.path = Some("crates/x".parse().expect("path"));
    let read = unsearched_ref_read(&named).expect("read at the ref");
    assert_eq!(read["tool"], "ghGetFileContent", "{read}");
    assert_eq!(
        read["input"]["queries"][0]["path"], "crates/x/Cargo.toml",
        "{read}"
    );
    assert_eq!(read["input"]["queries"][0]["ref"], "dev", "{read}");
    let plain: GhSearchCodeQuery =
        serde_json::from_value(json_fixture(r#"{"owner": "o", "keywords": ["x"]}"#))
            .expect("query");
    assert!(empty_hints(&plain, None).is_empty());
    // A path scope adds no hint: `path` names a file or a folder.
    let mut both = query.clone();
    both.path = Some("crates/x".parse().expect("path"));
    assert_eq!(
        empty_hints(&both, None),
        [
            "GitHub indexes only the default branch; `dev` was not searched. Keep ref. Read known files, skip index retries."
        ]
    );
    let clone = unsearched_ref_clone(&both, None).expect("clone at ref");
    assert_eq!(clone["tool"], "ghCloneRepo", "{clone}");
    assert_eq!(clone["input"]["queries"][0]["ref"], "dev", "{clone}");
    assert_eq!(
        clone["input"]["queries"][0]["paths"],
        json!(["crates/x"]),
        "{clone}"
    );
    assert!(
        unsearched_ref_clone(&query, None).is_none(),
        "unscoped repo search never emits an unbounded clone lead"
    );
}

/// Only adjacent files with identical evidence can share a row without
/// reordering the paths when a reader expands each group.
#[test]
fn identical_files_preserve_rank_across_runs() {
    let header = json_fixture(r##"[{"line": 1, "value": "# Octocode"}]"##);
    let mut items = vec![
        json!({"path": "a/README.md", "matches": header}),
        json!({"path": "a2/README.md", "matches": header}),
        json_fixture(
            r#"{
                "path": "src/x.rs",
                "matches": [{"line": 3, "value": "fn octocode()"}]
            }"#,
        ),
        json!({"path": "b/README.md", "matches": header}),
        json!({"path": "c/README.md", "matches": header, "matchCount": 40}),
        json!({"path": "d/README.md", "matches": header}),
        json_fixture(r#"{"path": "p1"}"#),
        json_fixture(r#"{"path": "p2"}"#),
    ];
    merge_identical(&mut items);
    assert_eq!(
        items,
        vec![
            json!({"path": "a/README.md", "alsoAt": ["a2/README.md"], "matches": header}),
            json_fixture(
                r#"{
                    "path": "src/x.rs",
                    "matches": [{"line": 3, "value": "fn octocode()"}]
                }"#
            ),
            json!({"path": "b/README.md", "matches": header}),
            json!({"path": "c/README.md", "matches": header, "matchCount": 40}),
            json!({"path": "d/README.md", "matches": header}),
            json_fixture(r#"{"path": "p1"}"#),
            json_fixture(r#"{"path": "p2"}"#),
        ]
    );
}

/// Evidence is every field but `path`, wherever `path` sits in the row and
/// in the row's order; a row without a `path` is never merged.
#[test]
fn identical_evidence_ignores_only_the_path_entry() {
    let lines = json_fixture(r#"[{"line": 1, "value": "fn main()"}]"#);
    let mut items = vec![
        json!({"matches": lines, "path": "a.rs", "matchCount": 1}),
        json!({"matches": lines, "path": "b.rs", "matchCount": 1}),
        json!({"matches": lines, "matchCount": 1, "path": "c.rs"}),
        json!({"matchCount": 1, "matches": lines, "path": "d.rs"}),
        json!({"matches": lines, "matchCount": 1}),
        json!({"matches": lines, "matchCount": 1}),
    ];
    merge_identical(&mut items);
    assert_eq!(
        items,
        vec![
            json!({"path": "a.rs", "alsoAt": ["b.rs", "c.rs"], "matches": lines, "matchCount": 1}),
            json!({"matchCount": 1, "matches": lines, "path": "d.rs"}),
            json!({"matches": lines, "matchCount": 1}),
            json!({"matches": lines, "matchCount": 1}),
        ]
    );
}

#[test]
fn unsearched_commit_hint_leaves_the_full_pin_in_the_action() {
    let pin = "a".repeat(40);
    let query: GhSearchCodeQuery = serde_json::from_value(json!({
        "owner":"o","repo":"r","keywords":["x"],"path":"src","ref":pin
    }))
    .unwrap();
    let hints = empty_hints(&query, Some("main"));
    assert_eq!(hints.len(), 1);
    let hint = &hints[0];
    assert!(hint.contains("main") && hint.contains("not searched") && hint.contains("Keep ref"));
    assert!(!hint.contains(&pin), "{hint}");
    let action = unsearched_ref_clone(&query, None).expect("scoped clone");
    assert_eq!(action["input"]["queries"][0]["ref"], pin);
}

#[test]
fn identical_lines_do_not_merge_different_commits_or_nested_evidence_order() {
    let mut items = vec![
        json!({"path":"a","matches":["1:fn main()"],"commitSha":"A","declarations":[{"line":1,"kind":"fn"}]}),
        json!({"path":"b","matches":["1:fn main()"],"commitSha":"B","declarations":[{"line":1,"kind":"fn"}]}),
        json!({"path":"c","matches":["1:fn main()"],"commitSha":"A","declarations":[{"kind":"fn","line":1}]}),
        json!({"path":"d","matches":["1:fn main()"],"commitSha":"A","declarations":[{"line":1,"kind":"fn"}]}),
    ];
    let expected = items.clone();
    let capacity = items.as_ptr();
    merge_identical(&mut items);
    assert_eq!(items.as_ptr(), capacity, "compact in the input allocation");
    assert_eq!(items, expected);
}
