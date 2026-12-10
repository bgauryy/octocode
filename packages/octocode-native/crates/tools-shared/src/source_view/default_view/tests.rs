use super::*;
use serde_json::json;

#[test]
fn an_omitted_view_follows_the_setting_and_a_stated_one_stays() {
    let mut row = json!({"path": "a.rs", "matchString": ["x"]});
    state_default_view(ToolId::LocalFetch, &mut row, true);
    assert_eq!(row["view"], json!(MINIFIED_VIEW));
    let mut row = json!({"owner": "o", "repo": "r", "path": "a.rs"});
    state_default_view(ToolId::GhGetFileContent, &mut row, true);
    assert_eq!(row["view"], json!(MINIFIED_VIEW));
    let mut row = json!({"path": "a.rs"});
    state_default_view(ToolId::LocalFetch, &mut row, false);
    assert!(row.get("view").is_none(), "{row}");
    for view in ["content", "symbols", "compact"] {
        let mut row = json!({"path": "a.rs", "view": view});
        state_default_view(ToolId::LocalFetch, &mut row, true);
        assert_eq!(row["view"], json!(view));
    }
    // localSearch's own `view` is no reader view.
    let mut row = json!({"path": "src", "keywords": ["x"]});
    state_default_view(ToolId::LocalSearch, &mut row, true);
    assert!(row.get("view").is_none(), "{row}");
}
