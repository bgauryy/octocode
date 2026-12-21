use super::*;

fn page(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("an envelope")
}

/// Short rows and a long cursor: a page over its target by fixed parts.
#[test]
fn fixed_parts_never_flag_a_page() {
    let long = "x".repeat(300);
    let rows = page(json!({
        "results": [{"index":0,"data":{"files":[{"path":"a","matches":[{"line":1,"value":"short"}]}]}}],
        "next": {"kind":"continue","tool":"localSearch","input":{"cursor":long}}
    }));
    assert!(!holds_value_over(&rows, ToolId::LocalSearch, 100));
    let warnings = page(json!({"warnings":vec!["short"; 40]}));
    assert!(!holds_value_over(&warnings, ToolId::LocalSearch, 100));
}

/// Free text a page windows, kept whole or cut, is no indivisible value.
#[test]
fn free_text_is_split_on_purpose() {
    let long = "y".repeat(300);
    let hit = page(json!({"results": [{"index":0,
        "data": {"files":[{"path":"a","matches":[{"line":2,"value":long}]}]}}]}));
    assert!(!holds_value_over(&hit, ToolId::LocalSearch, 100));
    let read = page(json!({"results": [{"index":0,"data":{"content":long}}]}));
    assert!(!holds_value_over(&read, ToolId::LocalFetch, 100));
}

/// An identity every part repeats, and an executable call, run whole.
#[test]
fn identities_and_calls_are_indivisible() {
    let long = "z".repeat(300);
    let path = page(json!({"results": [{"index":0,
        "data": {"files":[{"path":long,"matches":[{"line":2,"value":"v"}]}]}}]}));
    assert!(holds_value_over(&path, ToolId::LocalSearch, 100));
    assert!(
        !holds_value_over(&path, ToolId::LocalSearch, 300),
        "at the target it fits"
    );
    let call = page(json!({"results": [{"index":0,"data":{
        "related":[{"kind":"related","tool":"localFetch","input":{"queries":[{"path":long}]}}]
    }}]}));
    assert!(holds_value_over(&call, ToolId::LocalSearch, 100));
}

#[test]
fn unflagging_rejudges_what_the_page_still_holds() {
    let long = "p".repeat(50);
    let mut over =
        json!({"results": [{"index":0,"data":{"files":[{"path":long}]}}], "oversized": true});
    unflag_fitting(&mut over, ToolId::LocalSearch, 10, true);
    assert_eq!(over["oversized"], true);
    unflag_fitting(&mut over, ToolId::LocalSearch, 100, true);
    assert!(over.get("oversized").is_none());
}

/// A member of a declared collection that declares nothing below it travels
/// whole: a file's many line answers wider than the target are indivisible
/// and flag the page, while the same member within the target does not.
#[test]
fn a_whole_collection_member_wider_than_the_target_is_indivisible() {
    let lines: Map<String, Value> = (1..=12)
        .map(|line| (line.to_string(), json!({"keep": {"noul": 0.9}})))
        .collect();
    let hits = page(json!({"results": [{"index":0,
        "data": {"files": {"dense.txt": lines}}}]}));
    let width =
        octocode_engine::json_size::utf16_units(&hits["results"][0]["data"]["files"]["dense.txt"])
            .expect("width");
    assert!(holds_value_over(&hits, ToolId::Clasify, width - 1));
    assert!(!holds_value_over(&hits, ToolId::Clasify, width));
}

/// A member that declares a collection below it is split there, never flagged
/// for its width.
#[test]
fn a_member_with_a_declared_collection_below_it_is_not_whole() {
    let matches: Vec<Value> = (0..20)
        .map(|line| json!({"line": line, "value": "v"}))
        .collect();
    let hit = page(json!({"results": [{"index":0,
        "data": {"files":[{"path":"a","matches":matches}]}}]}));
    assert!(!holds_value_over(&hit, ToolId::LocalSearch, 50));
}

/// A preview can carry arbitrary JSON. Its nested values have no collection
/// or text routes, so a tree of short leaves may be one indivisible value.
#[test]
fn opaque_json_is_measured_as_one_value() {
    let strings = vec!["🦀"; 40];
    for content in [json!({"rows":strings}), json!(strings)] {
        let width = octocode_engine::json_size::utf16_units(&content).expect("width");
        let rows = page(json!({"results": [{"index":0,"data":{
            "preview":{"selection":{"content":content}}
        }}]}));
        assert!(holds_value_over(&rows, ToolId::Clasify, width - 1));
        assert!(!holds_value_over(&rows, ToolId::Clasify, width));
    }
}

#[test]
fn open_extension_branches_do_not_hide_a_declared_free_form_record() {
    let edges = json!({"calls":8,"contains":19,"imports":6,"inherits":2,"uses":6});
    let width = octocode_engine::json_size::utf16_units(&edges).expect("width");
    let rows = page(json!({"results": [{"index":0,"data":{
        "counts":{"edgesByKind":edges}
    }}]}));
    assert!(holds_value_over(&rows, ToolId::GraphQuery, width - 1));
    assert!(!holds_value_over(&rows, ToolId::GraphQuery, width));
}
