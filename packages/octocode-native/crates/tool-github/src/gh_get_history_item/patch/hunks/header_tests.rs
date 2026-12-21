use crate::gh_get_history_item::{HistoryItemRequest, inventory::file_inventory};
use serde_json::{Value, json};

fn inventory(mut row: Value, patch: &str) -> Value {
    row["owner"] = json!("a");
    row["repo"] = json!("b");
    row["sections"] = json!(["hunks"]);
    let request = HistoryItemRequest::from_row(row).unwrap();
    let file = json!({"filename":"a.rs","status":"modified","patch":patch});
    let mut out = json!({});
    let rows = file_inventory(&mut out, &[file], &request);
    assert_eq!(rows.len(), 1);
    rows.into_iter().next().unwrap()
}

#[test]
fn history_headers_keep_each_hit_once_without_neighboring_context() {
    let headers = [
        "@@ -1 +1 @@ key",
        "@@ -9,2 +9,2 @@",
        "@@ -22 +22 @@",
        "@@ -35 +35 @@",
    ];
    let [a, b, c, d] = headers;
    let patch = format!("{a}\n unchanged\n{b}\n KEY\n other\n{c}\n-key\n+key\n{d}\n token");
    for mut row in [
        json!({"operation":"commit","ref":"sha"}),
        json!({"operation":"compare","baseRef":"a","headRef":"b"}),
        json!({"operation":"pullRequest","number":1}),
    ] {
        assert_eq!(
            inventory(row.clone(), &patch),
            format!("M a.rs\n{}", headers.join("\n"))
        );
        row["matchString"] = json!(["key", "tok.n", "10  other"]);
        row["regexEngine"] = json!("literal");
        row["caseMode"] = json!("sensitive");
        assert_eq!(inventory(row.clone(), &patch), format!("M a.rs\n{a}\n{c}"));
        row["regexEngine"] = json!("rust");
        row["caseMode"] = json!("insensitive");
        row["matchString"] = json!(["key", "tok.n"]);
        assert_eq!(
            inventory(row, &patch),
            format!("M a.rs\n{}", headers.join("\n"))
        );
    }
}

#[test]
fn header_selection_uses_whole_patch_offsets_and_discloses_unmapped_hits() {
    let mut row = json!({"operation":"commit","ref":"sha","matchString":["a.b"]});
    let patch = "@@ -1 +1 @@\n λa.b\n@@ -8 +8 @@\n axb";
    assert_eq!(inventory(row.clone(), patch), "M a.rs\n@@ -1 +1 @@");
    row["matchString"] = json!(["λa.b\n@@"]);
    assert_eq!(
        inventory(row.clone(), patch),
        "M a.rs\n@@ -1 +1 @@\n@@ -8 +8 @@"
    );
    assert_eq!(inventory(row, "+λa.b\n@@ broken"), "M !unverified a.rs");
}
