use super::*;
use octocode_test_support::json_fixture;

#[test]
fn typed_filter_bounds_reject_invalid_input_before_execution() {
    for fields in [
        json_fixture(r#"{"bytes": {}}"#),
        json_fixture(r#"{"bytes": {"min": -1}}"#),
        json_fixture(r#"{"bytes": {"min": 2, "max": 1}}"#),
        json_fixture(r#"{"bytes": {"min": "1k"}}"#),
        json_fixture(r#"{"modifiedAt": {}}"#),
        json_fixture(r#"{"modifiedAt": {"from": "yesterday"}}"#),
        json_fixture(r#"{"modifiedAt": {"from": "-P1M"}}"#),
        json_fixture(r#"{"modifiedAt": {"from": "P1D"}}"#),
        json_fixture(r#"{"minDepth": 3, "maxDepth": 2}"#),
        json_fixture(r#"{"pageSize": 1}"#),
        json_fixture(r#"{"extras": ["details"]}"#),
        json_fixture(r#"{"entryType": "f"}"#),
        json_fixture(r#"{"time": {"modifiedWithin": "1d"}}"#),
        json_fixture(r#"{"size": {"greater": "1k"}}"#),
        json_fixture(r#"{"sort": "name"}"#),
    ] {
        let mut row = json_fixture(r#"{"operation": "files", "path": "."}"#);
        row.as_object_mut()
            .expect("row")
            .extend(fields.as_object().expect("fields").clone());
        assert!(
            octocode_runtime_base::contracts::validate_query("structureSearch", row.clone())
                .is_err(),
            "{row}"
        );
    }
    for fields in [
        json_fixture(r#"{"bytes": {"min": 0, "max": 2}}"#),
        json_fixture(
            r#"{
                "modifiedAt": {
                    "from": "2026-10-24T10:00:00Z",
                    "to": "2026-10-24T10:00:00Z"
                }
            }"#,
        ),
        json_fixture(r#"{"accessedAt": {"to": "2026-10-24T10:00:00Z"}}"#),
        // A duration back from now, and a window whose order depends on
        // the clock it resolves against: execution refuses an inverted one
        // (`time_windows`).
        json_fixture(r#"{"modifiedAt": {"from": "-P1D", "to": "-PT6H"}}"#),
        json_fixture(
            r#"{
                "accessedAt": {
                    "from": "2026-10-24T10:00:00Z",
                    "to": "2026-10-23T10:00:00Z"
                }
            }"#,
        ),
    ] {
        let mut row = json_fixture(r#"{"operation": "files", "path": "."}"#);
        row.as_object_mut()
            .expect("row")
            .extend(fields.as_object().expect("fields").clone());
        octocode_runtime_base::contracts::validate_query("structureSearch", row.clone())
            .unwrap_or_else(|error| panic!("{row}: {error:?}"));
    }
}

#[test]
fn missing_path_is_not_found() {
    let root = Fixture::new();
    let error = run(
        &root.0,
        json!({"operation":"tree","path":root.0.join("nope")}),
    )
    .expect_err("missing path");
    assert_eq!(error.code, ErrorCode::NotFound, "{error:?}");
}

/// A file passed as a tree root is named for what it is, workspace-relative
/// (no absolute path), with a lead that reads its outline instead.
#[test]
fn a_file_tree_root_leads_to_reading_the_file() {
    let root = Fixture::new();
    std::fs::create_dir(root.0.join("src")).expect("src");
    std::fs::write(root.0.join("src/lib.rs"), "fn a() {}\n").expect("file");
    {
        let error = run(
            &root.0,
            json!({"operation":"tree","path":root.0.join("src/lib.rs")}),
        )
        .expect_err("a file is not a directory");
        assert_eq!(error.code, ErrorCode::NotADirectory, "{error:?}");
        assert!(
            error.message.contains("parent") && !error.message.contains("localFetch"),
            "{error:?}"
        );
        assert!(
            !error.message.contains(&*root.0.to_string_lossy()),
            "absolute path leaked: {error:?}"
        );
        let lead = &error.calls.as_ref().expect("lead")["read"];
        assert_eq!(lead["tool"], "localFetch", "{error:?}");
        let row = &lead["input"]["queries"][0];
        assert_eq!(row["path"], "src/lib.rs", "{error:?}");
        assert_eq!(row["view"], "symbols", "{error:?}");
    }
    // L6: a file whose type has no outline leads to its content, never to
    // an outline it cannot give.
    std::fs::write(root.0.join("src/notes.txt"), "plain\n").expect("file");
    let error = run(
        &root.0,
        json!({"operation":"tree","path":root.0.join("src/notes.txt")}),
    )
    .expect_err("a file is not a directory");
    let row = &error.calls.as_ref().expect("lead")["read"]["input"]["queries"][0];
    assert_eq!(row["path"], "src/notes.txt", "{error:?}");
    assert_ne!(row["view"], "symbols", "{error:?}");
}

/// A path refusal with no shared code (here a symlink loop) uses the local
/// tools' one code, never a structureSearch-only dotted code.
#[cfg(unix)]
#[test]
fn a_symlink_loop_root_is_a_path_validation_failure() {
    let root = Fixture::new();
    std::os::unix::fs::symlink(root.0.join("b"), root.0.join("a")).expect("a");
    std::os::unix::fs::symlink(root.0.join("a"), root.0.join("b")).expect("b");
    let error = run(&root.0, json!({"operation":"tree","path":root.0.join("a")}))
        .expect_err("a looping root");
    assert_eq!(error.code, ErrorCode::PathValidationFailed, "{error:?}");
}

/// A missing path leads to a tree of its nearest existing parent, so the
/// agent sees what is there instead of a dead end.
#[test]
fn a_missing_path_leads_to_its_nearest_existing_parent() {
    let root = Fixture::new();
    std::fs::create_dir(root.0.join("src")).expect("src");
    let error = run(
        &root.0,
        json!({"operation":"files","path":root.0.join("src/gone/deeper")}),
    )
    .expect_err("missing path");
    assert_eq!(error.code, ErrorCode::NotFound, "{error:?}");
    let lead = &error.calls.as_ref().expect("lead")["viewTree"];
    assert_eq!(lead["tool"], "structureSearch", "{lead}");
    let query = lead["input"]["queries"][0].clone();
    assert_eq!(query["operation"], "tree", "{lead}");
    assert_eq!(query["path"], "src", "{lead}");
    run(&root.0, query).expect("the parent lists");
}

#[test]
fn retired_listing_fields_are_not_structure_queries() {
    let root = Fixture::new();
    for retired in [
        json!({"operation":"tree","treeKind":"filesystem","path":root.0}),
        json!({"operation":"tree","path":root.0,"fileType":"rust"}),
    ] {
        assert!(
            serde_json::from_value::<octocode_contract_types::StructureSearchQuery>(retired)
                .is_err(),
            "not a structureSearch query"
        );
    }
    // A syntax tree is the code-shape engine's row, never a listing's.
    let syntax = json!({"operation":"syntaxTree","path":root.0});
    assert!(
        serde_json::from_value::<octocode_tools_shared::structure_rows::ListingRow>(syntax.clone())
            .is_err()
    );
    assert!(
        serde_json::from_value::<octocode_tools_shared::structure_rows::CodeShape>(syntax).is_ok()
    );
}
