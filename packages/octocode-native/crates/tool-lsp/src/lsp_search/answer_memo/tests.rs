use super::{Kept, keeps, kept_bytes, store_kept};
use octocode_tools_shared::page_memo::{PageMemo, test_budget};
use serde_json::json;

#[test]
fn only_settled_single_page_rows_are_kept() {
    assert!(keeps(
        &json!({"files": [], "partialReasons": ["cfgGatedFiles"]})
    ));
    assert!(!keeps(&json!({"status": "error"})));
    assert!(!keeps(&json!({"pagination": {"hasMore": true}})));
    assert!(!keeps(&json!({"next": {"nextImporterWindow": {}}})));
    assert!(!keeps(
        &json!({"partialReasons": ["languageServerIndexing"]})
    ));
    assert!(!keeps(
        &json!({"coverage": {"reason": "importerRequestFailed"}})
    ));
    assert!(keeps(&json!({"next": {}})));
}

#[test]
fn kept_weight_charges_exact_value_heap_without_rendering_json() {
    let row = json!({
        "status": "hasResults",
        "files": [
            {"path": "src/lib.rs", "matches": [{"line": 12, "value": "pub fn run(\"x\\n😀\")"}]},
            {"path": "src/main.rs", "matches": [{"line": 4, "value": "lib::run(\"y\")"}]},
        ],
        "partialReasons": ["cfgGatedFiles"],
    });
    let about = vec!["src/lib.rs".to_owned(), "src/generated/types.rs".to_owned()];
    let about_heap: usize = about
        .iter()
        .map(|s| std::mem::size_of::<String>() + s.len())
        .sum();
    let wire_bytes = serde_json::to_vec(&row).expect("json bytes").len();

    let weight = kept_bytes(&row, &about);
    assert_eq!(
        weight,
        std::mem::size_of::<Kept>() + octocode_engine::json_size::heap_bytes(&row) + about_heap
    );
    assert!(
        weight > wire_bytes,
        "retained Value heap weight ({weight}) must exceed compact wire JSON ({wire_bytes})"
    );

    let memo = PageMemo::with_budget(test_budget!(4_096));
    let key = "lsp-answer:k1:state1".to_owned();
    let policy = "policy-1".to_owned();
    store_kept(&memo, key.clone(), policy.clone(), &row, about.clone());
    assert_eq!(
        memo.contents().1,
        weight + key.len() + policy.len(),
        "stored memo entry must record exact Value heap weight plus key and policy"
    );

    // An object with many small fields fits 1 KiB of compact wire JSON, yet its
    // retained Value Map/String heap exceeds 1 KiB and is properly rejected.
    let mut dense = serde_json::Map::new();
    for idx in 0..16 {
        dense.insert(format!("k{idx:02}"), json!(idx));
    }
    let dense_row = serde_json::Value::Object(dense);
    let dense_wire = serde_json::to_vec(&dense_row).expect("dense bytes").len();
    let tight = PageMemo::with_budget(test_budget!(1_024));
    assert!(dense_wire < tight.budget_limit());
    assert!(kept_bytes(&dense_row, &[]) > tight.budget_limit());
    store_kept(
        &tight,
        "lsp-answer:dense".into(),
        "p".into(),
        &dense_row,
        vec![],
    );
    assert!(tight.contents().0.is_empty());
}
