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

#[test]
fn without_minifying_only_github_reads_that_quote_or_load_a_file_go_auto() {
    let gh = |extra: Value| {
        let mut row = json!({"owner": "o", "repo": "r", "path": "a.rs"});
        row.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        state_default_view(ToolId::GhGetFileContent, &mut row, false);
        row.get("view").cloned()
    };
    let auto = Some(json!(AUTO_VIEW));
    assert_eq!(gh(json!({})), auto, "whole file");
    assert_eq!(
        gh(json!({"ranges": [{"startLine": 1, "endLine": 3}]})),
        auto
    );
    assert_eq!(gh(json!({"matchString": ["x"], "block": true})), auto);
    assert_eq!(gh(json!({"matchString": ["x"]})), None, "a quoted match");
    assert_eq!(gh(json!({"matchString": ["x"], "block": false})), None);
    assert_eq!(gh(json!({"view": "content"})), Some(json!("content")));
    // localFetch reads stay exact: an edit needs the exact text.
    for row in [
        json!({"path": "a.rs"}),
        json!({"path": "a.rs", "block": true}),
    ] {
        let mut row = row;
        state_default_view(ToolId::LocalFetch, &mut row, false);
        assert!(row.get("view").is_none(), "{row}");
    }
    let mut row = json!({"owner": "o", "repo": "r", "path": "a.rs", "matchString": ["x"]});
    state_default_view(ToolId::GhGetFileContent, &mut row, true);
    assert_eq!(row["view"], json!(MINIFIED_VIEW), "minifyDefault wins");
}
