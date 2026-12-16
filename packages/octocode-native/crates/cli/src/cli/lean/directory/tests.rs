use serde_json::{Value, json};

const SHA: &str = "abcdef0123456789abcdef0123456789abcdef01";

fn listing() -> Value {
    json!({
        "path":"src",
        "commitSha":SHA,
        "files":[{"src/":["one (1)", "two (old) (2)", "dir/", "test/ (5)"]}],
        "summary":{"fileCount":2,"dirCount":2,"bytes":3}
    })
}

fn input() -> Value {
    json!({"queries":[{"owner":"o","repo":"r","path":"src","ref":SHA}]})
}

fn project(mut data: Value, query: Value, complete: bool) -> Value {
    super::project(data.as_object_mut().unwrap(), &query, complete);
    data
}

#[test]
fn complete_pinned_siblings_carry_the_path_and_the_entries() {
    let data = listing();
    assert_eq!(
        project(data.clone(), input(), true),
        json!({"path":"src","entries":data["files"][0]["src/"]})
    );
}

#[test]
fn a_resolved_commit_and_a_normalized_path_remain_explicit() {
    let mut query = input();
    query["queries"][0]["ref"] = json!("main");
    query["queries"][0]["path"] = json!("src/");
    let data = project(listing(), query, true);
    assert_eq!(data["path"], "src");
    assert_eq!(data["commitSha"], SHA);
    assert!(data.get("summary").is_none());
}

#[test]
fn incomplete_disclosed_or_unidentified_queries_keep_their_facts() {
    let mut disclosed = listing();
    disclosed["warnings"] = json!(["read failed"]);
    let mut paged = listing();
    paged["pagination"] = json!({"total":9});
    for (data, query, complete) in [
        (listing(), input(), false),
        (disclosed, input(), true),
        (paged, input(), true),
        (listing(), json!({"cursor":"opaque"}), true),
        (listing(), json!({"queries":[{},{}]}), true),
    ] {
        let result = project(data.clone(), query, complete);
        for key in ["path", "commitSha", "summary", "warnings", "pagination"] {
            assert_eq!(result.get(key), data.get(key));
        }
    }
}

#[test]
fn never_drop_a_summary_whose_facts_cannot_be_recovered() {
    for entry in [
        "unsized",
        "link (link -> dest)",
        "sub/file (1)",
        "mismatch (3)",
        "a (18446744073709551615)",
    ] {
        let mut data = listing();
        data["files"][0]["src/"][0] = json!(entry);
        assert_eq!(
            project(data.clone(), input(), true)["summary"],
            data["summary"]
        );
    }
    let mut data = listing();
    data["summary"]["extra"] = json!(true);
    assert_eq!(
        project(data.clone(), input(), true)["summary"],
        data["summary"]
    );
}

#[test]
fn offsets_and_cursor_requests_do_not_hide_the_pin() {
    for field in ["rowOffset", "walkOffset", "materializeOffset"] {
        let mut query = input();
        query["queries"][0][field] = json!(1);
        let result = project(listing(), query, true);
        assert_eq!(result["commitSha"], SHA);
        assert_eq!(result["path"], "src");
        assert!(result.get("summary").is_some());
    }
    let mut cursor = input();
    cursor["cursor"] = json!("opaque");
    assert_eq!(project(listing(), cursor, true)["commitSha"], SHA);
}

#[test]
fn nested_groups_and_flat_root_files_keep_their_shape() {
    for files in [
        json!([{"src/nested/":["child (1)"]}]),
        json!([{"src/":["child (1)"]},{"src/nested/":["other (2)"]}]),
        json!(["root (1)"]),
    ] {
        let mut data = listing();
        data["files"] = files;
        assert_eq!(project(data.clone(), input(), true), data);
    }
}

#[test]
fn flat_root_and_single_sibling_omit_only_reconstructible_facts() {
    let root = json!({"commitSha":SHA,"files":["one (3)","src/ (4)"],"summary":{"fileCount":1,"dirCount":1,"bytes":3}});
    let root_input = json!({"queries":[{"ref":SHA}]});
    assert_eq!(
        project(root.clone(), root_input.clone(), true),
        json!({"files":root["files"]})
    );
    assert_eq!(project(root.clone(), root_input.clone(), false), root);
    let one = json!({"commitSha":SHA,"path":"src","files":["src/example (x) (3)"],"summary":{"fileCount":1,"dirCount":0,"bytes":3}});
    assert_eq!(
        project(one.clone(), input(), true),
        json!({"path":"src","entries":["example (x) (3)"]})
    );
    for text in [
        "src/nested/foo (3)",
        "src2/file (3)",
        "src/link (link -> other/file)",
        "src/file (4)",
    ] {
        let mut ambiguous = one.clone();
        ambiguous["files"][0] = json!(text);
        assert_eq!(project(ambiguous.clone(), input(), true), ambiguous);
    }
    assert_eq!(project(root.clone(), input(), true), root);
}
