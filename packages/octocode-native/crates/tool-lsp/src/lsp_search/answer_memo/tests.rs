use super::keeps;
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
