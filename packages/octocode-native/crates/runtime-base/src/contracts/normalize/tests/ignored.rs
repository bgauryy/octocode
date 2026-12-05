//! Values read as absent: empty optionals, and fields a form gives no
//! meaning. Each call replays one a model sent and a tool refused.
use super::*;

/// The call as normalized and the refusal it still draws, if any.
fn run(tool: &str, sent: Value) -> (Value, Vec<String>, Option<String>) {
    let (input, notes) = normalized_input(tool, sent);
    let refused = refusal(ToolId::from_name(tool).expect("tool"), &input);
    (input, notes, refused)
}

#[test]
fn empty_optional_refs_are_absent() {
    for (kind, target) in [
        ("commit", json!({"ref": "abc"})),
        ("pullRequest", json!({"number": 1})),
    ] {
        let mut row =
            json!({"owner": "a", "repo": "b", "operation": kind, "baseRef": "", "headRef": ""});
        row.as_object_mut()
            .expect("row")
            .extend(target.as_object().expect("target").clone());
        let (input, notes, refused) = run("ghGetHistoryItem", json!({ "queries": [row] }));
        assert_eq!(refused, None, "{kind}");
        assert!(input["queries"][0].get("baseRef").is_none(), "{input}");
        assert!(notes.is_empty(), "{notes:?}");
    }
}

#[test]
fn an_empty_value_a_form_requires_is_still_refused() {
    let sent =
        json!({"queries": [{"owner": "", "repo": "b", "operation": "commit", "ref": "abc"}]});
    let (input, _, refused) = run("ghGetHistoryItem", sent.clone());
    assert_eq!(input, sent);
    assert!(refused.expect("refused").contains("owner"));
}

#[test]
fn an_empty_object_is_not_read_into_a_call_that_bills() {
    let sent = json!({"queries": [{"resources": {}}]});
    assert_eq!(
        normalized_input("clasify", sent.clone()),
        (sent, Vec::new())
    );
}

#[test]
fn unique_outside_match_only_is_dropped_and_said() {
    let sent = json!({"queries": [{"path": ".", "matchString": ["x"],
        "contextLines": {"before": 8, "after": 16}, "unique": "list"}]});
    let (input, notes, refused) = run("localSearch", sent);
    assert_eq!(refused, None);
    assert!(input["queries"][0].get("unique").is_none());
    assert!(
        notes.iter().any(|note| note.contains("unique dropped")),
        "{notes:?}"
    );
    // With matchOnly it is the caller's and stays.
    let kept = json!({"queries": [{"path": ".", "matchString": ["x"], "view": "matchOnly", "unique": "list"}]});
    let (input, notes, refused) = run("localSearch", kept.clone());
    assert_eq!((input, notes, refused), (kept, Vec::new(), None));
}

#[test]
fn sort_on_a_tree_is_dropped_and_said() {
    let sent = json!({"queries": [{"operation": "tree", "path": ".", "sort": {"by": "name"}}]});
    let (input, notes, refused) = run("structureSearch", sent);
    assert_eq!(refused, None);
    assert!(input["queries"][0].get("sort").is_none());
    assert!(
        notes.iter().any(|note| note.contains("sort dropped")),
        "{notes:?}"
    );
}

#[test]
fn a_spelled_out_sort_direction_is_read_as_its_literal() {
    for (sent, meant) in [("descending", "desc"), ("Ascending", "asc")] {
        let row =
            json!({"operation": "files", "path": ".", "sort": {"by": "bytes", "order": sent}});
        let (input, _, refused) = run("structureSearch", json!({ "queries": [row] }));
        assert_eq!(refused, None, "{sent}");
        assert_eq!(input["queries"][0]["sort"]["order"], meant);
    }
}

#[test]
fn the_retired_symbol_fuzzy_is_an_unknown_field_that_lists_symbol_name() {
    // Not a field of any form: the allowed list names symbolName.
    let sent = json!({"queries": [{"operation": "references", "symbolFuzzy": "callSmallModel"}]});
    let (_, _, refused) = run("lspSearch", sent);
    assert_eq!(
        refused.expect("refused"),
        "Unknown field 'symbolFuzzy' in queries[0]. Allowed fields: contextLines, includeDeclaration, limit, line, occurrence, operation, path, symbolName, testCode, view, workspaceRoot."
    );
}

/// The live probes (P4-shaped): each field of another operation or form runs
/// and says "<field> dropped: it needs <condition>".
#[test]
fn a_field_of_another_operation_is_dropped_and_said() {
    for (tool, row, field, why) in [
        (
            "ghSearchRepo",
            json!({"operation": "list", "owner": "a", "keywords": ["x"]}),
            "keywords",
            "it needs operation search",
        ),
        (
            "ghGetHistoryItem",
            json!({"owner": "a", "repo": "b", "operation": "issue", "number": 1,
                "include": ["*.rs"]}),
            "include",
            "it needs operation pullRequest or commit or compare",
        ),
        (
            "ghStructure",
            json!({"owner": "a", "repo": "b", "operation": "languages", "maxDepth": 2}),
            "maxDepth",
            "it needs operation tree",
        ),
        (
            "localFetch",
            json!({"path": "a.ts", "regexEngine": "rust"}),
            "regexEngine",
            "it needs matchString",
        ),
        (
            "structureSearch",
            json!({"operation": "tree", "path": ".", "sort": {"order": "asc"}}),
            "sort",
            "a tree has no sort",
        ),
    ] {
        let (input, notes, refused) = run(tool, json!({ "queries": [row] }));
        assert_eq!(refused, None, "{tool} {field}");
        assert!(input["queries"][0].get(field).is_none(), "{input}");
        let said = format!("{field} dropped: {why}");
        assert!(notes.iter().any(|note| note.contains(&said)), "{notes:?}");
    }
}

/// A ghSearchRepo listing that names one `repo` is that repository's read:
/// the row is read as `get` (not the owner's whole listing), the listing's
/// own fields dropped, each said.
#[test]
fn a_listing_that_names_its_repository_is_read_as_get() {
    let (input, notes, refused) = run(
        "ghSearchRepo",
        json!({"queries": [{"operation": "list", "owner": "microsoft", "repo": "vscode",
            "limit": 3}]}),
    );
    assert_eq!(refused, None, "{notes:?}");
    assert_eq!(
        input["queries"][0],
        json!({"operation": "get", "owner": "microsoft", "repo": "vscode"})
    );
    for said in ["operation list read as get", "limit dropped"] {
        assert!(notes.iter().any(|note| note.contains(said)), "{notes:?}");
    }
}

/// A filter its operation's form lacks is dropped from `filters` and said,
/// as a field of another operation is; the filters it has stay.
#[test]
fn a_filter_of_another_operation_is_dropped_and_said() {
    let row = json!({"operation": "commit", "owner": "a", "repo": "b", "path": "x",
        "filters": {"state": "open", "reviewedBy": "u", "author": "me"}});
    let (input, notes, refused) = run("ghSearchHistory", json!({ "queries": [row] }));
    assert_eq!(refused, None, "{input}");
    assert_eq!(input["queries"][0]["filters"], json!({"author": "me"}));
    for said in [
        "filters.state dropped: it needs operation pullRequest or issue",
        "filters.reviewedBy dropped: it needs operation pullRequest",
    ] {
        assert!(notes.iter().any(|note| note.contains(said)), "{notes:?}");
    }
    let issue = json!({"operation": "issue", "owner": "a", "repo": "b",
        "filters": {"state": "open", "isMerged": true}});
    let (input, _, refused) = run("ghSearchHistory", json!({ "queries": [issue] }));
    assert_eq!(refused, None, "{input}");
    assert_eq!(input["queries"][0]["filters"], json!({"state": "open"}));
}

/// The operation is compared as the contract spells it, after the row's
/// values are read: another case of it still drops the other form's field.
#[test]
fn a_misspelled_operation_is_read_before_its_fields_are_judged() {
    let sent = json!({"queries": [{"operation": "LIST", "owner": "a", "keywords": ["x"]}]});
    let (input, notes, refused) = run("ghSearchRepo", sent);
    assert_eq!(refused, None);
    assert_eq!(input["queries"][0]["operation"], "list");
    assert!(input["queries"][0].get("keywords").is_none(), "{input}");
    assert!(
        notes.iter().any(|note| note.contains("keywords dropped")),
        "{notes:?}"
    );
}

#[test]
fn a_leading_dot_extension_is_read_as_the_suffix_and_said() {
    for tool in ["structureSearch", "ghSearchCode"] {
        let row = if tool == "ghSearchCode" {
            json!({"owner": "a", "repo": "b", "keywords": ["x"], "extensions": [".ts", "rs"]})
        } else {
            json!({"operation": "files", "path": ".", "extensions": [".ts", "rs"]})
        };
        let (input, notes, refused) = run(tool, json!({ "queries": [row] }));
        assert_eq!(refused, None, "{tool}");
        assert_eq!(input["queries"][0]["extensions"], json!(["ts", "rs"]));
        assert!(
            notes
                .iter()
                .any(|note| note.contains("extensions[0] as `ts`")),
            "{notes:?}"
        );
    }
    // A listing reads a `*.ts` glob as its suffix too, and says so.
    let sent = json!({"queries": [{"operation": "files", "path": ".", "extensions": ["*.ts"]}]});
    let (input, notes, refused) = run("structureSearch", sent);
    assert_eq!(refused, None);
    assert_eq!(input["queries"][0]["extensions"], json!(["ts"]));
    assert!(
        notes
            .iter()
            .any(|note| note.contains("extensions[0] as `ts`")),
        "{notes:?}"
    );
    // `d.ts` and other globs stay refused.
    for bad in ["d.ts", "*.d.ts", "f*.ts"] {
        let sent = json!({"queries": [{"operation": "files", "path": ".", "extensions": [bad]}]});
        let (_, _, refused) = run("structureSearch", sent);
        assert!(refused.is_some(), "{bad}");
    }
}

/// Clasify bills: a row's `reasoning`, which nothing reads, is dropped and
/// said; a row's `mainGoal`, which its judge reads, is never dropped, so
/// the call is refused and the refusal names the call's place for it.
#[test]
fn clasify_drops_a_row_reasoning_and_refuses_a_row_goal_naming_the_call() {
    let sent = json!({"queries": [{"operation": "models", "reasoning": "why"}]});
    let (input, notes, refused) = run("clasify", sent);
    assert_eq!(refused, None);
    assert!(input["queries"][0].get("reasoning").is_none());
    assert!(
        notes
            .iter()
            .any(|note| note.contains("reasoning dropped") && note.contains("beside queries")),
        "{notes:?}"
    );
    let sent = json!({"queries": [{"operation": "models", "mainGoal": "g"}]});
    let (input, _, refused) = run("clasify", sent);
    assert_eq!(input["queries"][0]["mainGoal"], "g", "{input}");
    let refused = refused.expect("a row goal is refused");
    assert!(
        refused.contains("'mainGoal' is a request field: put it beside queries"),
        "{refused}"
    );
    let sent = json!({"mainGoal": "g", "queries": [{"operation": "models"}]});
    let (input, notes, refused) = run("clasify", sent);
    assert_eq!(refused, None, "{notes:?}");
    assert_eq!(input["mainGoal"], "g");
}

/// graphQuery flags native parses whatever the operation (`depth`, `edges`,
/// `kind`, …) run on an operation that does not use them: dropped and said,
/// the rest of the row kept. A value no form could serve is still refused.
#[test]
fn a_graph_flag_the_operation_does_not_use_is_dropped_and_said() {
    for (row, field, why) in [
        (
            json!({"operation": "stats", "depth": 2}),
            "depth",
            "operation stats does not take it",
        ),
        (
            json!({"operation": "stats", "edges": ["imports"]}),
            "edges",
            "operation stats does not take it",
        ),
        (
            json!({"operation": "cycles", "kind": "file", "limit": 5}),
            "kind",
            "operation cycles does not take it",
        ),
        (
            json!({"operation": "hubs", "depth": 2, "rankBy": "degree"}),
            "depth",
            "operation hubs does not take it",
        ),
    ] {
        let (input, notes, refused) = run("graphQuery", json!({ "queries": [row.clone()] }));
        assert_eq!(refused, None, "{row}");
        assert!(input["queries"][0].get(field).is_none(), "{input}");
        let said = format!("{field} dropped: {why}");
        assert!(notes.iter().any(|note| note.contains(&said)), "{notes:?}");
        // The rest of the row is untouched.
        for (key, value) in row.as_object().expect("row") {
            if key != field {
                assert_eq!(&input["queries"][0][key], value, "{key} of {row}");
            }
        }
    }
}

/// R16: a field a row's form cannot use runs without it, said in the P4
/// shape, and the rest of the row is kept. The fields whose absence changes
/// the call's meaning (`path` with `content`, `parser`) are still refused.
#[test]
fn a_field_a_servable_row_cannot_use_is_dropped_and_said() {
    for (tool, row, field, why) in [
        (
            "ghSearchCode",
            json!({"owner": "a", "keywords": ["x"], "ref": "main"}),
            "ref",
            "it needs repo",
        ),
        (
            "lspSearch",
            json!({"operation": "diagnostic", "path": "a.ts", "locals": true}),
            "locals",
            "it needs operation documentSymbols",
        ),
        (
            "lspSearch",
            json!({"operation": "diagnostic", "path": "a.ts", "maxDepth": 1}),
            "maxDepth",
            "it needs operation documentSymbols",
        ),
        (
            "astSearch",
            json!({"operation": "syntaxTree", "content": "let a = 1", "parser": "typescript", "maxDepth": 2}),
            "maxDepth",
            "content is one source, not a walk",
        ),
        (
            "astSearch",
            json!({"operation": "syntaxTree", "content": "let a = 1", "parser": "typescript", "includeProvenance": true}),
            "includeProvenance",
            "content has no file bytes: it needs path",
        ),
    ] {
        let (input, notes, refused) = run(tool, json!({ "queries": [row.clone()] }));
        assert_eq!(refused, None, "{tool} {row}");
        assert!(input["queries"][0].get(field).is_none(), "{input}");
        let said = format!("{field} dropped: {why}");
        assert!(notes.iter().any(|note| note.contains(&said)), "{notes:?}");
        for (key, value) in row.as_object().expect("row") {
            if key != field {
                assert_eq!(&input["queries"][0][key], value, "{key} of {row}");
            }
        }
    }
    // Still refused: a snippet and a path at once, and a snippet with no grammar.
    // A billed call (clasify) runs only as sent: `each` on text stays refused.
    let each = json!({"operation": "evaluate", "questions": {"q": {"type": "noul", "instructions": "x"}}, "content": "text", "each": true});
    assert!(run("clasify", json!({"queries": [each]})).2.is_some());
    for row in [
        json!({"operation": "syntaxTree", "content": "x", "parser": "typescript", "path": "a.ts"}),
        json!({"operation": "syntaxTree", "content": "x"}),
    ] {
        let (_, _, refused) = run("astSearch", json!({ "queries": [row.clone()] }));
        assert!(refused.is_some(), "{row}");
    }
}

/// What cannot be served is still refused after normalization: a malformed
/// line range is neither dropped nor repaired. A regex that cannot compile is
/// the search's to refuse (it names the engine's own error): normalization
/// reads it as sent and never "repairs" it into a different pattern.
#[test]
fn a_malformed_range_is_refused_and_an_uncompilable_regex_is_read_as_sent() {
    for row in [
        json!({"path": "a.ts", "ranges": [{"startLine": 5, "endLine": 2}]}),
        json!({"path": "a.ts", "ranges": [{"startLine": 0}]}),
    ] {
        let (input, _, refused) = run("localFetch", json!({"queries": [row.clone()]}));
        assert_eq!(input["queries"][0], row, "read as sent");
        assert!(refused.is_some(), "{row}");
    }
    let row = json!({"path": ".", "matchString": ["[z-a]"], "regexEngine": "rust"});
    let (input, notes, _) = run("localSearch", json!({"queries": [row.clone()]}));
    assert_eq!(input["queries"][0], row);
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn empty_required_field_is_not_dropped_when_paired_with_empty_optional_field() {
    let sent = json!({"queries": [{
        "owner": "",
        "repo": "b",
        "operation": "commit",
        "ref": "abc",
        "baseRef": ""
    }]});
    let (input, _, refused) = run("ghGetHistoryItem", sent);
    assert_eq!(input["queries"][0]["owner"], "");
    assert!(input["queries"][0].get("baseRef").is_none());
    let err = refused.expect("owner must still be refused");
    assert!(err.contains("owner"), "{err}");
}

#[test]
fn operation_and_filter_tables_match_embedded_contract_and_never_drop_valid_fields() {
    use crate::contracts::normalize::ignored::{FILTER_ONLY, OPERATION_ONLY, OPERATIONS};
    use std::collections::{BTreeMap, BTreeSet};

    fn collect_branch_props(
        defs: &Value,
        node: &Value,
        out: &mut BTreeMap<Option<String>, BTreeSet<String>>,
        filter_out: &mut BTreeMap<Option<String>, BTreeSet<String>>,
    ) {
        let node = crate::contracts::resolve_ref(node, defs);
        for keyword in ["anyOf", "oneOf"] {
            if let Some(branches) = node.get(keyword).and_then(Value::as_array) {
                for branch in branches {
                    collect_branch_props(defs, branch, out, filter_out);
                }
                return;
            }
        }
        let mut props = BTreeSet::new();
        let mut filter_props = BTreeSet::new();
        let mut ops: Vec<String> = Vec::new();
        let collect_obj = |obj: &Value,
                           props: &mut BTreeSet<String>,
                           filter_props: &mut BTreeSet<String>,
                           ops: &mut Vec<String>| {
            if let Some(p) = obj.get("properties").and_then(Value::as_object) {
                for (k, v) in p {
                    props.insert(k.clone());
                    if k == "operation" {
                        let v = crate::contracts::resolve_ref(v, defs);
                        if let Some(c) = v.get("const").and_then(Value::as_str) {
                            ops.push(c.to_owned());
                        } else if let Some(arr) = v.get("enum").and_then(Value::as_array) {
                            for item in arr {
                                if let Some(c) = item.as_str() {
                                    ops.push(c.to_owned());
                                }
                            }
                        }
                    } else if k == "filters" {
                        let f = crate::contracts::resolve_ref(v, defs);
                        if let Some(fp) = f.get("properties").and_then(Value::as_object) {
                            filter_props.extend(fp.keys().cloned());
                        }
                    }
                }
            }
        };
        collect_obj(node, &mut props, &mut filter_props, &mut ops);
        if let Some(all) = node.get("allOf").and_then(Value::as_array) {
            for part in all {
                let part = crate::contracts::resolve_ref(part, defs);
                collect_obj(part, &mut props, &mut filter_props, &mut ops);
            }
        }
        if !props.is_empty() {
            if ops.is_empty() {
                out.entry(None).or_default().extend(props);
                filter_out.entry(None).or_default().extend(filter_props);
            } else {
                for op in ops {
                    out.entry(Some(op.clone()))
                        .or_default()
                        .extend(props.iter().cloned());
                    filter_out
                        .entry(Some(op))
                        .or_default()
                        .extend(filter_props.iter().cloned());
                }
            }
        }
    }

    fn collect_x_check_forbidden(defs: &Value, node: &Value, out: &mut BTreeSet<(String, String)>) {
        let node = crate::contracts::resolve_ref(node, defs);
        if let Some(checks) = node.get("x-checks").and_then(Value::as_array) {
            for check in checks {
                let forbids = check.get("assert") == Some(&Value::Bool(false))
                    || check
                        .get("assert")
                        .and_then(|a| a.get("not"))
                        .and_then(Value::as_object)
                        .is_some_and(serde_json::Map::is_empty);
                if forbids
                    && let Some(when) = check.get("when")
                    && let Some(op) = when
                        .get("properties")
                        .and_then(|p| p.get("operation"))
                        .and_then(|o| o.get("const"))
                        .and_then(Value::as_str)
                    && let Some(path) = check.get("path").and_then(Value::as_array)
                    && let Some(field) = path.first().and_then(Value::as_str)
                {
                    out.insert((op.to_owned(), field.to_owned()));
                }
            }
        }
        for keyword in ["anyOf", "oneOf", "allOf"] {
            if let Some(branches) = node.get(keyword).and_then(Value::as_array) {
                for branch in branches {
                    collect_x_check_forbidden(defs, branch, out);
                }
            }
        }
        if let Some(items) = node
            .get("properties")
            .and_then(|p| p.get("queries"))
            .and_then(|q| q.get("items"))
        {
            collect_x_check_forbidden(defs, items, out);
        }
    }

    type OpProps = BTreeMap<Option<String>, BTreeSet<String>>;
    type RowSchemaProps = (OpProps, OpProps, BTreeSet<(String, String)>);

    fn row_schema_props(tool: ToolId) -> RowSchemaProps {
        let contract = crate::contracts::tool_contract(tool).expect("tool contract");
        let schema = &contract["querySchema"];
        let defs = &schema["$defs"];
        let mut out = BTreeMap::new();
        let mut filter_out = BTreeMap::new();
        collect_branch_props(defs, schema, &mut out, &mut filter_out);
        let mut forbidden = BTreeSet::new();
        collect_x_check_forbidden(defs, schema, &mut forbidden);
        let input = &contract["inputSchema"];
        collect_x_check_forbidden(&input["$defs"], input, &mut forbidden);
        (out, filter_out, forbidden)
    }

    for &(tool_name, ops) in OPERATIONS {
        let tool = ToolId::from_name(tool_name)
            .unwrap_or_else(|| panic!("OPERATIONS tool {tool_name} missing from contract"));
        let (by_op, _, _) = row_schema_props(tool);
        for &op in ops {
            assert!(
                by_op.contains_key(&Some(op.to_owned())),
                "OPERATIONS entry ({tool_name}, {op}) not found in schema branches: {:?}",
                by_op.keys().collect::<Vec<_>>()
            );
        }
    }

    for &(tool_name, field, allowed_ops) in OPERATION_ONLY {
        let tool = ToolId::from_name(tool_name)
            .unwrap_or_else(|| panic!("OPERATION_ONLY tool {tool_name} missing from contract"));
        let (by_op, _, forbidden) = row_schema_props(tool);
        let all_props: BTreeSet<&str> = by_op
            .values()
            .flat_map(|s| s.iter().map(String::as_str))
            .collect();
        assert!(
            all_props.contains(field),
            "OPERATION_ONLY field {tool_name}.{field} missing from contract schema"
        );
        for &op in allowed_ops {
            let props = by_op.get(&Some(op.to_owned())).unwrap_or_else(|| {
                panic!("OPERATION_ONLY ({tool_name}, {field}) references unknown op {op}")
            });
            assert!(
                props.contains(field),
                "OPERATION_ONLY ({tool_name}, {field}) lists op {op} that does not accept {field}"
            );
        }
        for (op_opt, props) in &by_op {
            if let Some(op) = op_opt
                && props.contains(field)
                && !forbidden.contains(&(op.clone(), field.to_owned()))
            {
                assert!(
                    allowed_ops.contains(&op.as_str()),
                    "OPERATION_ONLY ({tool_name}, {field}) would wrongly strip {field} from op {op} which accepts it"
                );
            }
        }
    }

    for &(tool_name, field, allowed_ops) in FILTER_ONLY {
        let tool = ToolId::from_name(tool_name)
            .unwrap_or_else(|| panic!("FILTER_ONLY tool {tool_name} missing from contract"));
        let (_, filters_by_op, _) = row_schema_props(tool);
        let all_filters: BTreeSet<&str> = filters_by_op
            .values()
            .flat_map(|s| s.iter().map(String::as_str))
            .collect();
        assert!(
            all_filters.contains(field),
            "FILTER_ONLY field {tool_name}.filters.{field} missing from contract schema"
        );
        for &op in allowed_ops {
            let props = filters_by_op.get(&Some(op.to_owned())).unwrap_or_else(|| {
                panic!("FILTER_ONLY ({tool_name}, {field}) references unknown op {op}")
            });
            assert!(
                props.contains(field),
                "FILTER_ONLY ({tool_name}, {field}) lists op {op} whose filters do not accept {field}"
            );
        }
        for (op_opt, props) in &filters_by_op {
            if let Some(op) = op_opt
                && props.contains(field)
            {
                assert!(
                    allowed_ops.contains(&op.as_str()),
                    "FILTER_ONLY ({tool_name}, {field}) would wrongly strip filters.{field} from op {op} which accepts it"
                );
            }
        }
    }
}

#[test]
fn ast_search_content_noop_defaults_drop_silently_without_warnings() {
    for row in [
        json!({
            "operation": "syntaxTree",
            "content": "let a = 1;",
            "parser": "typescript",
            "includeProvenance": false
        }),
        json!({
            "operation": "match",
            "content": "let a = 1;",
            "parser": "typescript",
            "rule": {"pattern": "let $A = $B"},
            "sort": {"by": "path", "order": "asc"}
        }),
    ] {
        let (input, notes, refused) = run("astSearch", json!({ "queries": [row] }));
        assert_eq!(refused, None, "{input}");
        assert!(
            input["queries"][0].get("includeProvenance").is_none(),
            "{input}"
        );
        assert!(input["queries"][0].get("sort").is_none(), "{input}");
        assert!(notes.is_empty(), "expected 0 warnings, got: {notes:?}");
    }
}

/// A comparison's `include` also scopes its commits, so a commits-only
/// compare keeps it; on a pull request's commits it filters nothing and is
/// dropped and said.
#[test]
fn compare_commits_keep_include() {
    let kept = json!({"queries": [{"owner": "a", "repo": "b", "operation": "compare",
        "baseRef": "v1", "headRef": "v2", "sections": ["commits"], "include": ["lib/**"]}]});
    let (input, notes, refused) = run("ghGetHistoryItem", kept.clone());
    assert_eq!((input, notes, refused), (kept, Vec::new(), None));
    let (input, notes, _) = run(
        "ghGetHistoryItem",
        json!({"queries": [{"owner": "a", "repo": "b", "operation": "pullRequest",
            "number": 1, "sections": ["commits"], "include": ["lib/**"]}]}),
    );
    assert!(input["queries"][0].get("include").is_none(), "{input}");
    assert!(
        notes.iter().any(|note| note.contains("include dropped")),
        "{notes:?}"
    );
}
