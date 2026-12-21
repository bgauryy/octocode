use super::super::reshape;
use octocode_runtime_base::id::ToolId;
use serde_json::{Value, json};

fn batch() -> Value {
    let files = json!([
        {"path":"a","change":"M +2 -0","patch":"2 +a","fullPatchChars":88,"matchCount":1},
        {"path":"b","change":"M +3 -1","patch":"3 +b","fullPatchChars":99,"matchCount":2}
    ]);
    let common =
        json!({"number":1,"title":"T","author":"A","headCommitSha":"a".repeat(40),"files":files});
    let mut reply = json!({"results":[
        {"index":2,"data":{"pullRequests":[common]}},
        {"index":5,"data":{"pullRequests":[common]}}
    ],"next":{"tool":"ghGetHistoryItem","input":{"cursor":"x"}}});
    reply["results"][1]["data"]["pullRequests"][0]["title"] = json!("other");
    reply
}

#[test]
fn matched_patch_tables_keep_per_file_counts() {
    let mut reply = batch();
    reshape(ToolId::GhGetHistoryItem, &mut reply, &Value::Null);
    let files = &reply["results"][0]["data"]["pullRequests"][0]["files"];
    assert_eq!(
        *files,
        json!({"columns":["path","change","patch","fullPatchChars","matchCount"],"rows":[["a","M +2 -0","2 +a",88,1],["b","M +3 -1","3 +b",99,2]]})
    );
}

#[test]
fn pull_request_common_fields_preserve_distinct_values_and_calls() {
    let mut reply = batch();
    let before = reply.clone();
    reshape(ToolId::GhGetHistoryItem, &mut reply, &Value::Null);
    assert_eq!(
        reply["shared"]["pullRequest"],
        json!({"number":1,"author":"A","headCommitSha":"a".repeat(40)})
    );
    assert!(reply.to_string().len() < before.to_string().len());
    assert_eq!(reply["next"], before["next"]);
    for i in 0..2 {
        assert_eq!(reply["results"][i]["index"], before["results"][i]["index"]);
        let pr = &reply["results"][i]["data"]["pullRequests"][0];
        assert!(pr.get("number").is_none());
        assert_eq!(
            pr["title"],
            before["results"][i]["data"]["pullRequests"][0]["title"]
        );
    }
}

#[test]
fn pull_request_common_fields_require_unambiguous_success_rows() {
    for (path, value) in [
        ("/shared", json!({"data":{"repo":"r"}})),
        ("/results/1/status", json!("error")),
        ("/results/1/status", json!("empty")),
        (
            "/results/1/data/pullRequests/0/headCommitSha",
            json!("b".repeat(40)),
        ),
        ("/results/1/data/pullRequests", json!([{}, {}])),
        ("/results/1/data/pullRequests", json!([])),
        ("/results/1/data/pullRequests/0/files", Value::Null),
    ] {
        let mut reply = batch();
        if path == "/shared" {
            reply["shared"] = value;
        } else if path.ends_with("status") {
            reply["results"][1]["status"] = value;
        } else {
            *reply.pointer_mut(path).unwrap() = value;
        }
        let shared = reply.get("shared").cloned();
        reshape(ToolId::GhGetHistoryItem, &mut reply, &Value::Null);
        assert_eq!(reply.get("shared"), shared.as_ref(), "{path}");
        assert_eq!(reply["results"][0]["data"]["pullRequests"][0]["number"], 1);
    }
}

#[test]
fn split_patch_pointers_stay_valid() {
    let mut reply = batch();
    let path = "/data/pullRequests/0/files/0/patch";
    reply["results"][1]["rowPart"] = json!({"part":1,"of":2,"text":path});
    let piece = reply["results"][1].clone();
    reshape(ToolId::GhGetHistoryItem, &mut reply, &Value::Null);
    assert!(reply.get("shared").is_none());
    assert_eq!(reply["results"][1], piece);
    assert_eq!(reply["results"][1].pointer(path), piece.pointer(path));
}

#[test]
fn mixed_pr_sections_share_only_their_equal_header_and_rebuild_review_threads() {
    let mut reply = batch();
    let pr = &mut reply["results"][1]["data"]["pullRequests"][0];
    pr.as_object_mut().unwrap().remove("files");
    pr["reviewComments"] = json!([
        {"id":"7","author":"A","body":"Why?","createdAt":"2026-01-01","path":"src/foo.rs","line":20},
        {"id":"8","author":"B","body":"Fix","createdAt":"2026-01-02","path":"src/foo.rs","line":20,"inReplyToId":"7"}
    ]);
    let before = pr.clone();
    reshape(ToolId::GhGetHistoryItem, &mut reply, &Value::Null);
    let pr = &reply["results"][1]["data"]["pullRequests"][0];
    assert_eq!(
        reply["shared"]["pullRequest"]["headCommitSha"],
        before["headCommitSha"]
    );
    assert!(pr.get("headCommitSha").is_none());
    assert_eq!(pr["title"], before["title"]);
    check_history_table(&pr["reviewComments"], &before["reviewComments"]);
}

fn check_history_table(table: &Value, before: &Value) {
    let columns = table["columns"].as_array().unwrap();
    let rows = table["rows"].as_array().unwrap();
    assert!(table.to_string().len() < before.to_string().len());
    assert_eq!(rows.len(), before.as_array().unwrap().len());
    for (row, expected) in rows.iter().zip(before.as_array().unwrap()) {
        let mut restored = json!({});
        for (key, value) in columns.iter().zip(row.as_array().unwrap()) {
            restored[key.as_str().unwrap()] = value.clone();
        }
        assert_eq!(restored, *expected);
    }
}

#[test]
fn discussion_tables_round_trip_and_incompatible_entries_keep_their_names() {
    let comments = json!([
        {"id":"1","author":"A","body":"first","createdAt":"2026-01-01"},
        {"id":"2","author":"B","body":"second","createdAt":"2026-01-02"},
        {"id":"3","author":"A","body":"third","createdAt":"2026-01-03"}
    ]);
    let reviews = json!([
        {"id":"1","author":"A","state":"COMMENTED","body":"first","submittedAt":"2026"},
        {"id":"2","author":"B","state":"APPROVED","body":"ok","submittedAt":"2026"}
    ]);
    let commits = json!([
        {"commitSha":"A","messageHeadline":"first","messageBody":"a"},
        {"commitSha":"B","messageHeadline":"second","messageBody":"b"}
    ]);
    let mut reply = json!({"results":[
        {"index":0,"data":{"issues":[{"comments":comments}]}},
        {"index":1,"data":{"pullRequests":[{"comments":comments,"reviews":reviews,"commits":commits}]}},
        {"index":2,"data":{"pullRequests":[{"comments":comments,"reviews":reviews}]}}
    ]});
    let mixed = &mut reply["results"][2]["data"]["pullRequests"][0];
    mixed["comments"][1]["bodyPagination"] = json!({"offset":1});
    mixed["reviews"][0].as_object_mut().unwrap().remove("body");
    let original = mixed.clone();
    reshape(ToolId::GhGetHistoryItem, &mut reply, &Value::Null);
    check_history_table(
        &reply["results"][0]["data"]["issues"][0]["comments"],
        &comments,
    );
    let pr = &reply["results"][1]["data"]["pullRequests"][0];
    for (key, rows) in [
        ("comments", comments),
        ("reviews", reviews),
        ("commits", commits),
    ] {
        check_history_table(&pr[key], &rows);
    }
    assert_eq!(reply["results"][2]["data"]["pullRequests"][0], original);
}
