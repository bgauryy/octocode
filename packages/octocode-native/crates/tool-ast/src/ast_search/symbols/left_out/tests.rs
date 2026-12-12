use super::*;
use octocode_test_support::json_fixture;

#[test]
fn fresh_symbol_filter_leads_drop_all_saved_progress_and_keep_scope() {
    let query: StructureSearchQuerySymbols = serde_json::from_value(json_fixture(
        r#"{
                "operation": "symbols",
                "path": "src",
                "rowOffset": 3,
                "snapshot": "previous",
                "scanOffset": 17,
                "symbolFilter": {"terms": ["Widget"], "mode": "exact"},
                "symbolKinds": ["function"],
                "includeHidden": true,
                "exclude": ["vendor/**"]
            }"#,
    ))
    .expect("saved symbols query");
    let kinds = KindsLeftOut {
        names: vec!["Widget".into()],
        count: 1,
        kinds: vec!["class".into()],
    };
    let leads = [Suppressed::lead(&query), kinds.lead(&query)];
    for lead in &leads {
        assert_eq!(lead["kind"], "related");
        octocode_runtime_base::contracts::validate("structureSearch", lead["input"].clone())
            .expect("authored fresh request");
        let row = &lead["input"]["queries"][0];
        for field in octocode_runtime_base::contracts::state_fields(ToolId::StructureSearch) {
            assert!(row.get(field).is_none(), "{field}: {lead}");
        }
        assert_eq!(row["path"], "src");
        assert_eq!(row["exclude"], json_fixture(r#"["vendor/**"]"#));
        assert_eq!(row["includeHidden"], true);
        assert_eq!(row["symbolFilter"]["terms"], json_fixture(r#"["Widget"]"#));
    }
    assert_eq!(
        leads[0]["input"]["queries"][0]["symbolFilter"]["mode"],
        "substring"
    );
    assert_eq!(
        leads[1]["input"]["queries"][0]["symbolKinds"],
        json_fixture(r#"["function", "class"]"#)
    );
}

/// Every field name a tool's published row declares (the MCP input schema
/// hosts list: one closed object, each field once, no references), with each
/// nested field also as its dotted path (`symbolFilter.terms`).
fn declared_fields(tool: ToolId) -> std::collections::BTreeSet<String> {
    fn walk(node: &Value, prefix: &str, out: &mut std::collections::BTreeSet<String>) {
        match node {
            Value::Object(map) => {
                if let Some(Value::Object(properties)) = map.get("properties") {
                    for (name, child) in properties {
                        out.insert(name.clone());
                        let path = if prefix.is_empty() {
                            name.clone()
                        } else {
                            format!("{prefix}.{name}")
                        };
                        out.insert(path.clone());
                        walk(child, &path, out);
                    }
                }
                for (key, child) in map {
                    if key != "properties" {
                        walk(child, prefix, out);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, prefix, out)),
            _ => {}
        }
    }
    let presentation = octocode_runtime_base::contracts::cli_presentation().expect("presentation");
    let listed = presentation["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["name"] == tool.as_str())
        .expect("a listed tool");
    let row = &listed["mcp"]["inputSchema"]["properties"]["queries"]["items"];
    let mut out = std::collections::BTreeSet::new();
    walk(row, "", &mut out);
    out
}

/// A notice names the fields the call can change by the names the tool
/// takes: structureSearch has no `symbolName` or `kinds` (2026-12-05 truth audit:
/// the exact-name notice named `symbolName`). Every camelCase or dotted
/// field path a notice names is a field of structureSearch, and each notice names
/// the field the call changes.
#[test]
fn symbol_notices_name_only_fields_structuresearch_takes() {
    let query: StructureSearchQuerySymbols = serde_json::from_value(json_fixture(
        r#"{"operation": "symbols", "symbolFilter": {"terms": ["prune"], "mode": "exact"},
            "symbolKinds": ["function"]}"#,
    ))
    .expect("symbols query");
    let suppressed = Suppressed {
        exact: vec!["prune".into()],
        count: 2,
        names: vec!["prunes".into(), "pruned".into()],
    };
    let kinds = KindsLeftOut {
        names: vec!["prune".into()],
        count: 1,
        kinds: vec!["method".into()],
    };
    let own = declared_fields(ToolId::StructureSearch);
    for notice in [suppressed.notice(), kinds.notice(&query)] {
        // A field path reads as one: camelCase or dotted; a plain word is
        // prose (the field each notice must name is asserted below).
        let fields = notice
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
            .map(|word| word.trim_end_matches('.'))
            .filter(|word| {
                word.contains('.')
                    || word
                        .char_indices()
                        .any(|(at, c)| at > 0 && c.is_ascii_uppercase())
            })
            .filter(|word| word.chars().next().is_some_and(|c| c.is_ascii_lowercase()))
            .collect::<Vec<_>>();
        for field in &fields {
            assert!(
                own.contains(*field),
                "{field} is no structureSearch field: {notice}"
            );
        }
    }
    assert!(
        suppressed.notice().contains("symbolFilter.terms"),
        "{}",
        suppressed.notice()
    );
    assert!(
        kinds.notice(&query).contains("symbolKinds"),
        "{}",
        kinds.notice(&query)
    );
}
