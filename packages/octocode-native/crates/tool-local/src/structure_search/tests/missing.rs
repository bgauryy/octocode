//! A missing path that names an entry under its nearest existing directory
//! (an entry copied from a listing without the `path` it was named from)
//! leads to that entry where it is.
use super::*;

/// The first related call a failed listing offers.
fn lead(error: &ToolError) -> Value {
    let calls = error.calls.as_deref().cloned().unwrap_or_default();
    let mut row = json!({});
    octocode_runtime_base::response::result::attach_calls(&mut row, calls);
    row["related"][0].clone()
}

/// One entry of that name under the nearest existing directory: the call
/// names the joined path, keeps the request's operation and runs.
#[test]
fn a_missing_path_found_under_its_listed_root_leads_to_the_joined_path() {
    let root = Fixture::new();
    root.write("pkg/config/contract/tool_types.rs", "x");
    root.write("pkg/config/contract/schema.json", "{}");
    for (asked, joined, tool) in [
        (
            json!({"operation": "files", "path": "contract/tool_types.rs"}),
            "pkg/config/contract/tool_types.rs",
            "structureSearch",
        ),
        (
            json!({"operation": "tree", "path": "contract", "maxDepth": 2}),
            "pkg/config/contract",
            "structureSearch",
        ),
        // A tree of a file is no outline: the lead reads it.
        (
            json!({"operation": "tree", "path": "config/contract/tool_types.rs"}),
            "pkg/config/contract/tool_types.rs",
            "localFetch",
        ),
    ] {
        let error = run(&root.0, asked.clone()).expect_err("a missing path");
        assert_eq!(error.code, ErrorCode::NotFound, "{error:?}");
        assert!(error.message.contains(joined), "{asked}: {}", error.message);
        let call = lead(&error);
        assert_eq!(call["tool"], tool, "{asked}: {call}");
        let query = &call["input"]["queries"][0];
        assert_eq!(query["path"], joined, "{asked}: {call}");
        if tool == "structureSearch" {
            assert_eq!(query["operation"], asked["operation"], "{call}");
            let out = run(&root.0, query.clone()).expect("the joined path lists");
            assert!(!listed(&out).is_empty(), "{out}");
        }
    }
}

/// Several entries of that name: the one call lists every one of them.
#[test]
fn a_missing_path_found_twice_leads_to_the_listing_of_both() {
    let root = Fixture::new();
    root.write("a/src/lib.rs", "x");
    root.write("b/src/lib.rs", "y");
    let error =
        run(&root.0, json!({"operation": "tree", "path": "src/lib.rs"})).expect_err("missing");
    assert_eq!(error.code, ErrorCode::NotFound, "{error:?}");
    let call = lead(&error);
    assert_eq!(call["tool"], "structureSearch", "{call}");
    let out = run(&root.0, call["input"]["queries"][0].clone()).expect("listing");
    let mut found = paths(&out);
    found.sort();
    assert_eq!(found, ["./a/src/lib.rs", "./b/src/lib.rs"], "{out}");
}

/// A name found nowhere keeps the tree of the nearest existing directory.
#[test]
fn a_missing_path_found_nowhere_leads_to_its_nearest_tree() {
    let root = Fixture::new();
    root.write("pkg/a.rs", "x");
    let error =
        run(&root.0, json!({"operation": "files", "path": "pkg/zzz.rs"})).expect_err("missing");
    let call = lead(&error);
    assert_eq!(call["input"]["queries"][0]["operation"], "tree", "{call}");
    assert_eq!(call["input"]["queries"][0]["path"], "pkg", "{call}");
}
