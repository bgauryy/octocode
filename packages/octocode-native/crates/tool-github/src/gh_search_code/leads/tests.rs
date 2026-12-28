//! Top-hit reads, broadening variants and the leads a code page offers.
use super::*;
use octocode_test_support::json_fixture;

/// An empty search offers one broader variant per narrowing it can
/// drop; a bare single-keyword search has nothing to drop.
#[test]
fn empty_search_broadens_by_dropping_one_narrowing() {
    let query: GhSearchCodeQuery = serde_json::from_value(json_fixture(
        r#"{
            "owner": "o",
            "repo": "r",
            "keywords": ["alpha", "beta"],
            "path": "src"
        }"#,
    ))
    .expect("query");
    let lead = broaden_search(&query, 10).expect("variants");
    assert_eq!(lead["tool"], "ghSearchCode");
    let rows = lead["input"]["queries"].as_array().expect("rows");
    assert_eq!(rows.len(), 2, "at most two variants: {lead}");
    assert_eq!(rows[0].get("path"), None, "{lead}");
    assert_eq!(rows[1]["keywords"], json_fixture(r#"["alpha"]"#), "{lead}");
    assert!(rows.iter().all(|row| row.get("pageSize").is_none()));
    let bare: GhSearchCodeQuery =
        serde_json::from_value(json_fixture(r#"{"owner": "o", "keywords": ["alpha"]}"#))
            .expect("query");
    assert!(broaden_search(&bare, 10).is_none());
}

/// Code search indexes only the default branch: a broader variant of a
/// ref-scoped empty search drops the `ref` instead of repeating it.
#[test]
fn broadened_rows_drop_the_requested_ref() {
    let query: GhSearchCodeQuery = serde_json::from_value(json_fixture(
        r#"{
            "owner": "o",
            "repo": "r",
            "keywords": ["alpha", "beta"],
            "ref": "v2",
            "path": "src"
        }"#,
    ))
    .expect("query");
    let lead = broaden_search(&query, 10).expect("variants");
    let rows = lead["input"]["queries"].as_array().expect("rows");
    assert!(!rows.is_empty(), "{lead}");
    assert!(rows.iter().all(|row| row.get("ref").is_none()), "{lead}");
}

/// Every variant is one more code search in a 10-per-minute window: a
/// variant is offered only when the window has a slot for it.
#[test]
fn broadening_never_offers_more_searches_than_the_window_has_room_for() {
    let query: GhSearchCodeQuery = serde_json::from_value(json_fixture(
        r#"{
            "owner": "o",
            "repo": "r",
            "keywords": ["alpha", "beta"],
            "path": "src"
        }"#,
    ))
    .expect("query");
    let variants = |room| {
        broaden_search(&query, room)
            .map(|lead| lead["input"]["queries"].as_array().map_or(0, Vec::len))
    };
    assert_eq!(variants(0), None, "a full window offers no search");
    assert_eq!(variants(1), Some(1));
    assert_eq!(variants(2), Some(2));
    assert_eq!(variants(usize::MAX), Some(2));
}

/// An exclusion is dropped with its `NOT`, and never left as the whole
/// search.
#[test]
fn a_broadened_search_drops_an_exclusion_whole() {
    let query: GhSearchCodeQuery = serde_json::from_value(json_fixture(
        r#"{"owner": "o", "repo": "r", "keywords": ["alpha", "NOT", "beta"]}"#,
    ))
    .expect("query");
    let lead = broaden_search(&query, 10).expect("variants");
    let keywords: Vec<_> = lead["input"]["queries"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["keywords"].clone())
        .collect();
    assert_eq!(keywords, [json_fixture(r#"["alpha"]"#)], "{lead}");
}

/// The step after each way to a refused search's files names only fields of
/// that way: what its tool's reply returns where the files are, or its input.
#[test]
fn each_way_without_a_token_names_fields_its_own_call_has() {
    use octocode_runtime_base::contracts::{parsed_contract, tool_contract};
    /// Whether `schema`, or any form of it, has the field at `path`.
    fn has(schema: &Value, path: &[&str], defs: &Value) -> bool {
        let Some((field, rest)) = path.split_first() else {
            return true;
        };
        let referred = schema["$ref"]
            .as_str()
            .and_then(|name| defs.get(name.rsplit('/').next()?));
        referred.is_some_and(|form| has(form, path, defs))
            || ["anyOf", "oneOf", "allOf"].iter().any(|key| {
                let forms = schema[*key].as_array().into_iter().flatten();
                forms.into_iter().any(|form| has(form, path, defs))
            })
            || schema["properties"]
                .get(*field)
                .is_some_and(|field| has(field, rest, defs))
    }
    let query: GhSearchCodeQuery =
        serde_json::from_value(json_fixture(r#"{"owner":"a","repo":"b","keywords":["x"]}"#))
            .expect("query");
    let ways = without_token(&query).expect("ways");
    let mut on_disk = Vec::new();
    for (name, way) in ways.as_object().expect("ways") {
        if way["oneOf"]["then"] != "localSearch" {
            continue;
        }
        let tool = ToolId::from_name(way["tool"].as_str().expect("tool")).expect("tool");
        let hint = way["oneOf"]["hint"].as_str().expect("hint");
        let field = hint.split('`').nth(1).expect("the hint names the field");
        let output = &tool_contract(tool).expect("contract")["outputSchema"];
        let defs = match output.get("$defs") {
            Some(defs) => defs,
            None => &parsed_contract().expect("contract")["$defs"],
        };
        let reply = output["anyOf"][0]["properties"]["results"]["items"].clone();
        let mut path = vec!["data"];
        path.extend(field.split('.'));
        assert!(
            has(&reply, &path, defs),
            "{name}: {tool:?} has no `{field}`"
        );
        on_disk.push(tool);
    }
    assert_eq!(on_disk, [ToolId::GhCloneRepo, ToolId::GhStructure]);
}

/// A generated filename filter can exceed the listing's length contract.
/// Omitting it must not lift the caller's explicit exclusions or test scope.
#[test]
fn an_oversized_name_glob_preserves_explicit_filters_on_recovery() {
    let query: GhSearchCodeQuery = serde_json::from_value(json!({
        "owner":"o", "repo":"r", "nameContains":"a".repeat(super::super::query::SEARCH_BYTES),
        "exclude":["vendor/**"], "testCode":"only", "pathRegex":"^tests/",
    }))
    .expect("search query");
    let lead = scope_listing(&query, "src", true).expect("valid fallback");
    let tree = &lead["input"]["queries"][0];
    assert!(tree.get("include").is_none(), "{tree}");
    assert_eq!(tree["exclude"], json!(["vendor/**"]));
    assert_eq!(tree["testCode"], "only");
    assert_eq!(tree["pathRegex"], "^tests/");
}

/// Globs are read below the listed `path`: the listing that checks an empty
/// search sends a glob that restates `path` without that prefix, and leaves
/// every other glob as written.
#[test]
fn the_scope_listing_rebases_include_globs_that_restate_path() {
    let query: GhSearchCodeQuery = serde_json::from_value(json!({
        "owner":"o", "repo":"r", "keywords":["x"], "path":"packages/zod/src",
        "include":["packages/zod/src/v4/classic/*.ts", "*.md"],
    }))
    .expect("search query");
    let lead = scope_listing(&query, "packages/zod/src", true).expect("listing");
    let tree = &lead["input"]["queries"][0];
    assert_eq!(tree["path"], "packages/zod/src", "{tree}");
    assert_eq!(
        tree["include"],
        json!(["v4/classic/*.ts", "*.md"]),
        "{tree}"
    );
    let plain: GhSearchCodeQuery = serde_json::from_value(json!({
        "owner":"o", "repo":"r", "keywords":["x"], "path":"src", "include":["v4/*.ts"],
    }))
    .expect("search query");
    let lead = scope_listing(&plain, "src", true).expect("listing");
    assert_eq!(lead["input"]["queries"][0]["include"], json!(["v4/*.ts"]));
}

#[test]
fn unresolved_hits_keep_literal_terms_context_and_revision() {
    let input = json!({
        "owner":"o", "repo":"r", "ref":"main", "matchString":["^Export.*function"],
        "contextLines":{"before":3,"after":2}
    });
    let query = serde_json::from_value(input.clone()).expect("search");
    let row = json!({"path":"src/a.ts"});
    let sha = "b".repeat(40);
    let hit = hits_read(&query, row.as_object().expect("row"), &sha).expect("hit");
    let read = serde_json::to_value(hit).expect("read");
    assert_eq!(read["path"], row["path"]);
    assert_eq!(read["ref"], sha);
    assert_eq!(read["matchString"], input["matchString"]);
    assert_eq!(read["regexEngine"], "literal");
    assert_eq!(read["caseMode"], "insensitive");
    assert_eq!(read["contextLines"], input["contextLines"]);
    octocode_runtime_base::contracts::validate_saved("ghGetFileContent", json!({"queries":[read]}))
        .expect("executable read");
}
