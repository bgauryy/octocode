use super::super::{ToolId, reshape};
use serde_json::{Value, json};

#[test]
fn batch_shares_only_proven_full_tree_commits() {
    let pin = "12ab".repeat(10);
    let listing =
        json!({"commitSha":pin,"files":["a (1)"],"summary":{"fileCount":1,"dirCount":0,"bytes":1}});
    let rows = json!({"results":[{"index":0,"data":listing},{"index":1,"data":listing}]});
    let mut compact = rows.clone();
    reshape(ToolId::GhStructure, &mut compact, &Value::Null);
    assert_eq!(compact["shared"]["data"]["commitSha"], pin);
    assert!(compact.to_string().len() < rows.to_string().len());
    for index in 0..2 {
        let row = &compact["results"][index];
        assert_eq!(row["index"], index);
        assert!(row["data"].get("commitSha").is_none());
        assert_eq!(row["data"]["files"], listing["files"]);
    }
    for pointer in ["/results/1/data/commitSha", "/results/0/data/commitSha"] {
        for bad in [json!("ab"), json!("ef".repeat(20)), Value::Null] {
            let mut mixed = rows.clone();
            *mixed.pointer_mut(pointer).expect("field") = bad;
            check_unchanged(mixed);
        }
    }
    for field in ["rowPart", "status", "extra"] {
        let mut mixed = rows.clone();
        mixed["results"][1][field] = json!("keep");
        check_unchanged(mixed);
    }
    for field in ["next", "shared", "warnings"] {
        let mut mixed = rows.clone();
        mixed[field] = json!({"keep":true});
        check_unchanged(mixed);
    }
    let mut paused = rows;
    paused["results"][1]["data"] = json!({"commitSha":pin,"partialReasons":["walkDeadline"]});
    check_unchanged(paused);
}

fn check_unchanged(expected: Value) {
    let mut actual = expected.clone();
    reshape(ToolId::GhStructure, &mut actual, &Value::Null);
    assert_eq!(actual, expected);
}

#[test]
fn ambiguous_symlink_targets_never_prove_the_summary() {
    for files in [
        json!([{"pkg/":["link (link ->  (3)"]},"a (1)"]),
        json!(["link (link ->  (3)", "a (1)"]),
    ] {
        let mut page = json!({"results":[{"index":0,"data":{"files":files,
            "summary":{"fileCount":2,"dirCount":0,"bytes":4}}}]});
        reshape(ToolId::GhStructure, &mut page, &json!({"queries":[{}]}));
        assert_eq!(page["data"]["summary"]["bytes"], 4);
    }
}

#[test]
fn tree_batch_missing_summary_preserves_its_listing() {
    let pin = "ab".repeat(20);
    let listing = json!({"commitSha":pin,"files":["a (1)"]});
    let mut reply = json!({"results":[{"index":0,"data":listing},{"index":1,"data":listing}]});
    reshape(ToolId::GhStructure, &mut reply, &Value::Null);
    assert_eq!(reply["results"][0]["data"]["files"], listing["files"]);
    assert_eq!(reply["shared"]["data"]["commitSha"], pin);
}
