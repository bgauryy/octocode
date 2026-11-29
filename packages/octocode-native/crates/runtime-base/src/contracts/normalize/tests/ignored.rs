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
    // `d.ts` and globs stay refused.
    for bad in ["d.ts", "*.ts"] {
        let sent = json!({"queries": [{"operation": "files", "path": ".", "extensions": [bad]}]});
        let (_, _, refused) = run("structureSearch", sent);
        assert!(refused.is_some(), "{bad}");
    }
}

#[test]
fn clasify_reasoning_is_dropped_and_said() {
    let sent = json!({"queries": [{"operation": "models", "reasoning": "why"}]});
    let (input, notes, refused) = run("clasify", sent);
    assert_eq!(refused, None);
    assert!(input["queries"][0].get("reasoning").is_none());
    assert!(
        notes.iter().any(|note| note.contains("reasoning dropped")),
        "{notes:?}"
    );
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
