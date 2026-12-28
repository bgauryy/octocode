//! Values read as absent: empty optionals, and fields a form gives no
//! meaning. Each call replays one a model sent and a tool refused.
use super::*;
use crate::contracts::schema_facts::resolve_ref;

/// The call as normalized and the refusal it still draws, if any.
fn run(tool: &str, sent: Value) -> (Value, Vec<String>, Option<String>) {
    let (input, notes) = normalized_input(tool, sent);
    let refused = refusal(ToolId::from_name(tool).expect("tool"), &input);
    (input, notes, refused)
}

#[test]
fn inline_match_keeps_its_test_code_scope() {
    for scope in ["only", "exclude"] {
        let row = json!({"operation":"match", "parser":"rust",
            "rule":{"kind":"function_item"}, "content":"fn run() {}", "testCode":scope});
        let (input, notes, refused) = run("structureSearch", json!({"queries":[row]}));
        assert_eq!(refused, None);
        assert_eq!(input["queries"][0]["testCode"], scope, "{notes:?}");
    }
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

/// A context window signals a targeted read. Losing its match must never turn
/// the request into an unrestricted read of a file or history section.
#[test]
fn context_requires_a_match_on_evidence_reads() {
    for (tool, mut row) in [
        ("localFetch", json!({"path": "a.ts"})),
        (
            "ghGetFileContent",
            json!({"owner":"a","repo":"b","path":"a.ts"}),
        ),
        (
            "ghGetHistoryItem",
            json!({"owner":"a","repo":"b","operation":"pullRequest","number":1}),
        ),
    ] {
        row["contextLines"] = json!({"before": 2, "after": 3});
        let (_, _, refused) = run(tool, request(&row));
        let why = refused.unwrap_or_else(|| panic!("{tool} widened {row}"));
        assert!(why.contains("matchString"), "{tool}: {why}");
        row["matchString"] = json!(["run"]);
        let (input, _, refused) = run(tool, request(&row));
        assert_eq!(refused, None, "{tool}");
        assert_eq!(
            input["queries"][0]["contextLines"], row["contextLines"],
            "{tool}"
        );
    }
}

/// An empty text for what the call reads is no read of everything: without
/// the `path` it stands instead of, an empty `content` is refused, and beside
/// one it is a filler.
#[test]
fn an_empty_source_never_widens_a_call() {
    for row in [
        json!({"operation": "match", "content": "", "parser": "rust", "rule": {"pattern": "fn $F()"}}),
        json!({"operation": "match", "content": "", "path": "", "rule": {"pattern": "f($A)"}}),
        json!({"operation": "syntaxTree", "content": "", "parser": "rust"}),
    ] {
        let (input, _, refused) = run("structureSearch", json!({ "queries": [row] }));
        assert_eq!(input["queries"][0]["content"], "", "{row}");
        let refused = refused.unwrap_or_else(|| panic!("{row} runs as {input}"));
        assert!(refused.contains("content"), "{row}: {refused}");
    }
    let row = json!({"operation": "match", "content": "", "path": "src", "parser": "rust",
        "rule": {"pattern": "fn $F()"}});
    let (input, notes, refused) = run("structureSearch", json!({ "queries": [row] }));
    assert_eq!((refused, notes), (None, Vec::new()), "{input}");
    assert!(input["queries"][0].get("content").is_none(), "{input}");
}

/// Every text a form takes, sent empty: the call is refused, or runs as
/// without it and says so when it could have narrowed the answer. One of a
/// list of literals picks none of them, silently.
#[test]
fn an_empty_text_that_narrows_never_goes_unsaid() {
    super::narrowing::on_every_tool(|forms, wrong| {
        let tool = forms[0].tool;
        for form in forms {
            for (place, value) in super::narrowing::places(form) {
                let listed = |schemas: &Vec<&Value>| {
                    let mut schemas = schemas.iter();
                    schemas.any(|schema| resolve_ref(schema, form.defs()).get("enum").is_some())
                };
                let literal = form.fields.get(place.name).is_some_and(listed);
                if place.object.is_some() || !value.is_string() || literal {
                    continue;
                }
                let mut without = form.row.clone();
                let held = without
                    .as_object_mut()
                    .expect("a row")
                    .shift_remove(place.name);
                if held.is_some() && !runs(tool, &request(&without)) {
                    continue;
                }
                let sent = request(&with(&form.row, place.name, json!("")));
                let (input, notes) = normalized_input(tool.as_str(), sent.clone());
                // Refused, or a value its contract takes (a tree's root).
                if !runs(tool, &input) || input["queries"][0][place.name] == "" {
                    continue;
                }
                let dropped = format!("{} dropped", place.name);
                let said = notes.iter().any(|note| note.contains(&dropped));
                let instead = crate::contracts::schema_facts::alternatives(tool, place.name)
                    .iter()
                    .any(|other| form.row.get(*other).is_some());
                println!("{tool:?} {sent}: {notes:?}");
                if super::narrowing::narrows(tool, place.name) != said && !instead {
                    wrong.push(format!("{tool:?} {sent} runs as {input}: {notes:?}"));
                }
            }
        }
    });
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

/// The search tools' `fields` sent to a read of one item is dropped and said,
/// naming what picks parts there: the read shows what was asked and more.
/// Replays `fields` sent to ghGetHistoryItem. Another tool's field that
/// narrows or caps an answer is still refused.
#[test]
fn a_searchs_fields_on_a_read_are_dropped_and_said() {
    let pull = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 1});
    let file = json!({"owner": "a", "repo": "b", "path": "src/a.js"});
    let sent = |row: &Value, field: &str, value: Value| {
        let mut row = row.clone();
        row[field] = value;
        json!({ "queries": [row] })
    };
    for (tool, row, instead) in [
        ("ghGetHistoryItem", &pull, "sections"),
        ("ghGetFileContent", &file, "ranges"),
    ] {
        let (input, notes, refused) = run(tool, sent(row, "fields", json!(["mergeCommitSha"])));
        assert_eq!(refused, None, "{input}");
        assert_eq!(input, json!({ "queries": [row] }));
        assert!(
            matches!(notes.as_slice(), [note]
                if note.contains("fields dropped") && note.contains(instead)),
            "{notes:?}"
        );
        for (field, value) in [
            ("filters", json!({"isMerged": true})),
            ("keywords", json!(["x"])),
            ("limit", json!(1)),
            ("unknownField", json!(1)),
        ] {
            let (input, _, refused) = run(tool, sent(row, field, value));
            assert!(refused.is_some(), "{field}: {input}");
            assert!(input["queries"][0].get(field).is_some(), "{input}");
        }
    }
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

/// The live probes (P4-shaped): each field of another operation or form that
/// cannot change which rows come back is left out, and the row runs and says
/// "<field> dropped: it needs <condition>".
#[test]
fn a_field_of_another_operation_is_dropped_and_said() {
    for (tool, row, field, why) in [
        (
            "ghSearchRepo",
            json!({"operation": "get", "owner": "a", "repo": "b", "limit": 3}),
            "limit",
            "it needs operation search or list",
        ),
        (
            "ghStructure",
            json!({"owner": "a", "repo": "b", "operation": "languages",
                "sort": {"by": "path", "order": "desc"}}),
            "sort",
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
            "it needs operation files or match",
        ),
    ] {
        let (input, notes, refused) = run(tool, json!({ "queries": [row] }));
        assert_eq!(refused, None, "{tool} {field}");
        assert!(input["queries"][0].get(field).is_none(), "{input}");
        let said = format!("{field} dropped: {why}");
        assert!(notes.iter().any(|note| note.contains(&said)), "{notes:?}");
    }
}

/// A field of another operation beside a value read another way: the row
/// runs, so both are said. Two words as one keyword searches differently, and
/// the drop beside it must not hide that.
#[test]
fn a_dropped_field_hides_no_other_reading_of_its_row() {
    let row = json!({"operation": "commit", "owner": "a", "repo": "b",
        "keywords": "fix cache", "sort": {"by": "createdAt"}});
    let (input, notes, refused) = run("ghSearchHistory", json!({ "queries": [row] }));
    assert_eq!(refused, None, "{input}");
    assert_eq!(input["queries"][0]["keywords"], json!(["fix cache"]));
    for said in ["sort dropped", "one keyword"] {
        assert!(notes.iter().any(|note| note.contains(said)), "{notes:?}");
    }
}

/// The structureSearch forms (core's variants) and the operations whose
/// forms take `field`.
fn structure_forms(field: &str) -> (Vec<Value>, std::collections::BTreeSet<String>) {
    let presentation = crate::contracts::cli_presentation().expect("presentation");
    let forms = presentation["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["name"] == "structureSearch")
        .and_then(|tool| tool["views"]["variants"]["variants"].as_array())
        .expect("structureSearch forms")
        .clone();
    let operations = forms
        .iter()
        .filter(|form| takes(form, field))
        .flat_map(|form| form["operations"].as_array().cloned().unwrap_or_default())
        .filter_map(|operation| operation.as_str().map(str::to_owned))
        .collect();
    (forms, operations)
}

/// Whether `form` declares `field`.
fn takes(form: &Value, field: &str) -> bool {
    form["fields"]
        .as_array()
        .is_some_and(|fields| fields.iter().any(|known| known == field))
}

/// A structureSearch filter or selector (it picks which rows come back) of
/// another operation is never dropped: dropped, the row would run
/// unfiltered, a tree with its tests or a listing of every file. Validation
/// refuses it on every form that lacks it, naming an operation that takes it,
/// and a field one operation takes repairs to that operation. Each row is
/// core's example of a form, sent with the field.
#[test]
fn a_structure_filter_of_another_operation_is_refused_never_dropped() {
    let scope = json!({"start": {"line": 1}, "end": {"line": 20}});
    let mut runnable_examples = 0;
    for (field, value) in [
        ("testCode", json!("exclude")),
        ("scope", scope),
        ("line", json!(3)),
        ("symbolFilter", json!({"terms": ["main"]})),
        ("symbolKinds", json!(["function"])),
    ] {
        let (forms, operations) = structure_forms(field);
        assert!(!operations.is_empty(), "a form takes {field}");
        let mut refused_rows = 0;
        for form in forms.iter().filter(|form| !takes(form, field)) {
            let row = with(&form["example"], field, value.clone());
            let request = json!({ "queries": [row] });
            let (input, notes) = normalized_input("structureSearch", request.clone());
            assert!(
                !notes
                    .iter()
                    .any(|note| note.contains(&format!("{field} dropped: it needs operation"))),
                "{field} dropped for {}'s operation: {notes:?}",
                form["name"]
            );
            let error = match prepare_rows("structureSearch", input.clone()) {
                Err(error) => error,
                Ok(rows) => rows
                    .into_iter()
                    .find_map(Result::err)
                    .unwrap_or_else(|| panic!("{field} on {} runs: {input}", form["name"])),
            };
            // A contract refusal of the row's input: the caller corrects it.
            let shown = format_input_error("structureSearch", &error, &input);
            let line = shown["error"].as_str().expect("an error line");
            assert!(line.contains(&format!("'{field}'")), "{line}");
            // The operations the row runs with by the switch alone, or with
            // the least else (`repairs` makes each change).
            let named = |operation: &String| line.contains(&format!("\"{operation}\""));
            assert!(operations.iter().any(named), "{line}");
            // The repair's example runs: switched to the one operation that
            // takes the field, the field kept, when the row's other fields
            // make that operation's row; else the row's own form without it.
            let example = shown["details"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find_map(|detail| detail.strip_prefix("Example: "))
                .and_then(|example| serde_json::from_str::<Value>(example).ok());
            let Some(example) = example else {
                assert!(
                    crate::contracts::field_effects::filters(
                        crate::id::ToolId::StructureSearch,
                        field
                    ),
                    "a runnable example: {shown}"
                );
                assert!(line.contains("drop it"), "{line}");
                refused_rows += 1;
                continue;
            };
            let repaired = &example["queries"][0];
            runnable_examples += 1;
            if operations.contains(repaired["operation"].as_str().unwrap_or_default()) {
                assert_eq!(operations.len(), 1, "{shown}");
                assert_eq!(repaired[field], value, "{shown}");
            } else {
                assert_eq!(repaired["operation"], row["operation"], "{shown}");
                assert!(repaired.get(field).is_none(), "{shown}");
            }
            refused_rows += 1;
        }
        assert!(refused_rows > 0, "{field} is refused somewhere");
    }
    assert!(runnable_examples > 0, "no runnable repairs");
}

/// A tool's forms (core's variants) and the operations whose forms take
/// `field`.
fn tool_forms(tool: &str, field: &str) -> (Vec<Value>, std::collections::BTreeSet<String>) {
    let presentation = crate::contracts::cli_presentation().expect("presentation");
    let forms = presentation["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|known| known["name"] == tool)
        .and_then(|known| known["views"]["variants"]["variants"].as_array())
        .unwrap_or_else(|| panic!("{tool} forms"))
        .clone();
    let operations = forms
        .iter()
        .filter(|form| takes(form, field))
        .flat_map(|form| form["operations"].as_array().cloned().unwrap_or_default())
        .filter_map(|operation| operation.as_str().map(str::to_owned))
        .collect();
    (forms, operations)
}

/// D8: one rule for a field an operation's form lacks, in every tool. A field
/// that would narrow or pick the rows that operation answers with (a node,
/// file, path, symbol, location, ref, the test side, a date) is refused,
/// never dropped: dropped, the row would run unfiltered and read as filtered.
/// The refusal names the field and every operation that takes it, and its
/// example runs. (What cannot change which rows come back is dropped and said:
/// `a_field_of_another_operation_is_dropped_and_said`; the sweep over every
/// field is `narrowing`.) Each row is core's
/// example of a form that lacks the field, sent with it; a `filters.` key is
/// sent inside the row's `filters`.
#[test]
fn a_field_that_narrows_another_operation_is_refused_in_every_tool() {
    let cases: &[(&str, &str, Value)] = &[
        ("lspSearch", "symbolName", json!("run")),
        ("lspSearch", "line", json!(3)),
        ("lspSearch", "occurrence", json!(1)),
        ("lspSearch", "testCode", json!("exclude")),
        ("ghSearchRepo", "keywords", json!(["cli"])),
        ("ghSearchHistory", "path", json!("src")),
        ("ghSearchHistory", "ref", json!("main")),
        (
            "ghSearchHistory",
            "filters.createdAt",
            json!({"from": "2026-01-01"}),
        ),
        (
            "ghSearchHistory",
            "filters.updatedAt",
            json!({"from": "2026-01-01"}),
        ),
        ("graphQuery", "kind", json!("file")),
        ("graphQuery", "target", json!("src/a.ts")),
        ("graphQuery", "edges", json!(["imports"])),
        ("graphQuery", "confidence", json!("low")),
        ("graphQuery", "to", json!("src/b.ts")),
        ("graphQuery", "symbolName", json!("run")),
        ("graphQuery", "changed", json!(["src/a.ts"])),
        ("graphQuery", "since", json!("main")),
        ("artifactSearch", "packageName", json!("zod")),
        ("artifactSearch", "version", json!("4.0.0")),
        ("securityCheck", "ref", json!("main")),
    ];
    for (tool, field, value) in cases {
        let (key, filter) = match field.strip_prefix("filters.") {
            Some(key) => (key, true),
            None => (*field, false),
        };
        let (forms, mut operations) = tool_forms(tool, if filter { "filters" } else { field });
        if filter {
            operations = filter_operations(tool, key);
        }
        assert!(!operations.is_empty(), "{tool}: a form takes {field}");
        let mut refused_rows = 0;
        for form in &forms {
            let operation = form["example"]["operation"].as_str().unwrap_or_default();
            // A form with no `filters` at all refuses the object, not the key.
            let lacks = if filter {
                takes(form, "filters") && !operations.contains(operation)
            } else {
                !takes(form, field)
            };
            if !lacks || operations.contains(operation) {
                continue;
            }
            let row = if filter {
                let mut row = form["example"].clone();
                row["filters"][key] = value.clone();
                row
            } else {
                with(&form["example"], field, value.clone())
            };
            let request = json!({ "queries": [row] });
            let (input, notes) = normalized_input(tool, request.clone());
            assert!(
                !notes
                    .iter()
                    .any(|note| note.contains(&format!("{key} dropped"))),
                "{tool} {field} dropped on {operation}: {notes:?}"
            );
            let error = match prepare_rows(tool, input.clone()) {
                Err(error) => error,
                Ok(rows) => rows
                    .into_iter()
                    .find_map(Result::err)
                    .unwrap_or_else(|| panic!("{tool} {field} on {operation} runs: {input}")),
            };
            let shown = format_input_error(tool, &error, &input);
            let line = shown["error"].as_str().expect("an error line");
            assert!(line.contains(key), "{tool} {operation}: {line}");
            // It names the operations that take the field beside the row's
            // other fields (a view the row sent can leave one of them), and
            // only those.
            let id = ToolId::from_name(tool).expect("tool");
            let named = crate::contracts::schema_facts::operations(id)
                .all
                .iter()
                .filter(|operation| line.contains(&format!("\"{operation}\"")))
                .collect::<Vec<_>>();
            assert!(!named.is_empty(), "{tool} {field}: {line}");
            for operation in named {
                assert!(operations.contains(*operation), "{tool} {field}: {line}");
            }
            // The refusal's example runs.
            if let Some(example) = shown["details"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find_map(|detail| detail.strip_prefix("Example: "))
            {
                let example: Value = serde_json::from_str(example).expect("example JSON");
                crate::contracts::validate_query(tool, example["queries"][0].clone())
                    .unwrap_or_else(|error| panic!("{tool} {field}: {shown}: {error:?}"));
            }
            refused_rows += 1;
        }
        assert!(refused_rows > 0, "{tool} {field} is refused somewhere");
    }
}

/// The operations whose form's `filters` takes `key`.
fn filter_operations(tool: &str, key: &str) -> std::collections::BTreeSet<String> {
    let contract = crate::contracts::parsed_contract().expect("contract");
    let defs = &contract["$defs"];
    let resolve = |mut schema: &Value| {
        while let Some(reference) = schema["$ref"].as_str() {
            schema = &defs[reference.rsplit('/').next().unwrap_or_default()];
        }
        schema.clone()
    };
    let spec = crate::contracts::tool_contract_named(tool)
        .expect("tool")
        .expect("its contract");
    let query = resolve(&spec["querySchema"]);
    query["anyOf"]
        .as_array()
        .into_iter()
        .flatten()
        .map(resolve)
        .filter(|form| {
            resolve(&form["properties"]["filters"])["properties"]
                .get(key)
                .is_some()
        })
        .filter_map(|form| {
            form["properties"]["operation"]["const"]
                .as_str()
                .map(str::to_owned)
        })
        .collect()
}

/// A view knob has nothing to shape on a listing (tree and files list no
/// match): it is dropped and said, and the listing runs.
#[test]
fn a_view_knob_on_a_listing_is_dropped_and_said() {
    for (field, value) in [
        ("includeCaptures", json!(true)),
        ("includeProvenance", json!(true)),
    ] {
        let (forms, operations) = structure_forms(field);
        let listings = forms
            .iter()
            .filter(|form| {
                form["operations"]
                    .as_array()
                    .is_some_and(|ops| ops.iter().all(|op| op == "tree" || op == "files"))
            })
            .collect::<Vec<_>>();
        assert!(!listings.is_empty(), "tree and files forms");
        for form in listings {
            assert!(!takes(form, field), "{} takes {field}", form["name"]);
            let row = with(&form["example"], field, value.clone());
            let (input, notes, refused) = run("structureSearch", json!({ "queries": [row] }));
            assert_eq!(refused, None, "{field} on {}: {notes:?}", form["name"]);
            assert!(input["queries"][0].get(field).is_none(), "{input}");
            let said = format!("{field} dropped: it needs operation");
            let note = notes
                .iter()
                .find(|note| note.contains(&said))
                .unwrap_or_else(|| panic!("{said}: {notes:?}"));
            for operation in &operations {
                assert!(note.contains(operation.as_str()), "{note}");
            }
        }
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
    let listed = json!({"operation": "list", "owner": "microsoft", "repo": ["vscode"]});
    let (input, _, refused) = run("ghSearchRepo", json!({ "queries": [listed] }));
    assert_eq!(refused, None, "a list of one name is that name");
    assert_eq!(
        input["queries"][0],
        json!({"operation": "get", "owner": "microsoft", "repo": "vscode"})
    );
    // Several names, the words of a search or a filter of the listing are no
    // one read: the row stays a listing, refused with the change that keeps
    // all it says: a search takes a repository with words and filters.
    for (row, repair) in [
        (
            json!({"operation": "list", "owner": "microsoft", "repo": ["vscode", "playwright"]}),
            "drop it; only operation one of \"search\", \"get\" takes it",
        ),
        (
            json!({"operation": "list", "owner": "microsoft", "repo": "vscode",
                "keywords": ["editor"]}),
            "it requires operation:\"search\", or drop it",
        ),
        (
            json!({"operation": "list", "owner": "microsoft", "repo": "vscode",
                "filters": {"archive": "exclude"}}),
            "it requires operation:\"search\", or drop it",
        ),
    ] {
        let (input, notes, refused) = run("ghSearchRepo", json!({ "queries": [row] }));
        assert_eq!(input["queries"][0], row, "kept as sent: {notes:?}");
        let refused = refused.unwrap_or_else(|| panic!("{row} runs"));
        for named in ["'repo'", repair] {
            assert!(refused.contains(named), "{row}: {refused}");
        }
    }
}

/// A filter its operation does not take refuses the call and names the
/// operations that take it: dropped, the rows would come back unfiltered.
#[test]
fn a_filter_of_another_operation_is_refused_and_named() {
    let commit = json!({"operation": "commit", "owner": "a", "repo": "b", "path": "x",
        "filters": {"state": "open", "author": "me"}});
    let issue = json!({"operation": "issue", "owner": "a", "repo": "b",
        "filters": {"state": "open", "isMerged": true}});
    let run_list = json!({"operation": "workflowRun", "owner": "a", "repo": "b",
        "filters": {"mergedAt": {"from": "2026-12-01T00:00:00Z"}}});
    for (row, field) in [
        (commit, "state"),
        (issue, "isMerged"),
        (run_list, "mergedAt"),
    ] {
        let (input, notes, refused) = run("ghSearchHistory", json!({ "queries": [row] }));
        assert_eq!(input["queries"][0], row, "kept as sent: {notes:?}");
        let refused = refused.unwrap_or_else(|| panic!("{row} runs"));
        for named in [field, "\"pullRequest\""] {
            assert!(refused.contains(named), "{refused}");
        }
    }
    // Beside `filters`: one line says the place and the operations, for this
    // operation's own `filters` takes no `state`.
    let beside = json!({"operation": "workflowRun", "owner": "a", "repo": "b", "state": "open"});
    let (_, _, refused) = run("ghSearchHistory", json!({ "queries": [beside] }));
    let refused = refused.expect("a run has no state filter");
    let line = refused.lines().next().unwrap_or_default();
    println!("{line}");
    for named in [
        "a field of filters",
        "it requires operation",
        "\"pullRequest\"",
    ] {
        assert!(line.contains(named), "{line}");
    }
}

/// The operation is compared as the contract spells it, after the row's
/// values are read: another case of it still drops the other form's field.
#[test]
fn a_misspelled_operation_is_read_before_its_fields_are_judged() {
    let sent = json!({"queries": [{"operation": "GET", "owner": "a", "repo": "b", "limit": 3}]});
    let (input, notes, refused) = run("ghSearchRepo", sent);
    assert_eq!(refused, None);
    assert_eq!(input["queries"][0]["operation"], "get");
    assert!(input["queries"][0].get("limit").is_none(), "{input}");
    assert!(
        notes.iter().any(|note| note.contains("limit dropped")),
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

/// A graphQuery order or page knob (`rankBy`, `limit`) on an operation that
/// does not use it is dropped and said, the rest of the row kept. A field that
/// picks rows (`edges`, `kind`, `depth`, `direction`) is refused instead
/// (`a_field_that_narrows_another_operation_is_refused_in_every_tool`).
#[test]
fn a_graph_flag_the_operation_does_not_use_is_dropped_and_said() {
    for (row, field, why) in [
        (
            json!({"operation": "stats", "limit": 2}),
            "limit",
            "operation stats does not take it",
        ),
        (
            json!({"operation": "cycles", "rankBy": "pageRank", "limit": 5}),
            "rankBy",
            "it needs operation hubs",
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

/// R16: a field a row's form has nothing to apply to runs without it, said
/// in the P4 shape, and the rest of the row is kept: the answer is the same.
/// The fields whose absence changes the call's meaning (`path` with
/// `content`, `parser`) are still refused, and so is a depth on a syntax
/// tree, which would come back whole.
#[test]
fn a_field_a_servable_row_cannot_use_is_dropped_and_said() {
    for (tool, row, field, why) in [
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
            "structureSearch",
            json!({"operation": "syntaxTree", "content": "let a = 1", "parser": "typescript", "includeProvenance": true}),
            "includeProvenance",
            "content has no file bytes: it needs path",
        ),
        (
            "structureSearch",
            json!({"operation": "syntaxTree", "path": "a.ts", "extensions": ["ts"]}),
            "extensions",
            "it needs operation tree or files or match or symbols",
        ),
        (
            "ghGetHistoryItem",
            json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 1,
                "sections": ["files"], "bots": false}),
            "bots",
            "it needs a discussion section",
        ),
        (
            "structureSearch",
            json!({"operation": "match", "content": "let a = 1", "parser": "typescript",
                "rule": {"pattern": "let $A = $B"}, "extensions": ["ts"]}),
            "extensions",
            "content is one source, not a walk",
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
        json!({"operation": "syntaxTree", "content": "x", "parser": "typescript", "maxDepth": 2}),
        json!({"operation": "syntaxTree", "path": "a.ts", "maxDepth": 2}),
    ] {
        let (_, _, refused) = run("structureSearch", json!({ "queries": [row.clone()] }));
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

/// The operations a field is judged by are the ones core's own list of forms
/// states for it, for every tool that has operations.
#[test]
fn the_operations_that_take_a_field_are_the_ones_core_lists() {
    let mut checked = 0;
    for id in ToolId::ALL {
        let operations = crate::contracts::schema_facts::operations(id);
        if operations.all.is_empty() {
            continue;
        }
        let query = &crate::contracts::tool_contract(id).expect("contract")["querySchema"];
        for field in crate::contracts::property_names(query, &query["$defs"]) {
            if crate::contracts::state_fields(id).contains(field) {
                continue;
            }
            let (_, listed) = tool_forms(id.as_str(), field);
            let taking: std::collections::BTreeSet<String> = operations
                .taking(field)
                .iter()
                .map(|operation| (*operation).to_owned())
                .collect();
            assert_eq!(taking, listed, "{id:?} {field}");
            checked += 1;
        }
    }
    assert!(checked > 0);
}

/// A call that names one item still answers when another field says again
/// which one, with a note (both calls are models' own): the item is read
/// whole, so nothing widens.
#[test]
fn a_field_that_restates_the_named_item_is_dropped_and_said() {
    let sha = "6879efc2c1596d11a6a6ad296f80063b558d5e0f";
    for (tool, item, restated) in [
        (
            "securityCheck",
            json!({"operation": "advisory", "id": "CVE-2021-44228"}),
            json!({"ecosystem": "maven"}),
        ),
        (
            "securityCheck",
            json!({"operation": "commit", "owner": "actions", "repo": "checkout", "ref": sha}),
            json!({"ecosystem": "GitHub Actions", "packageName": "actions/checkout"}),
        ),
        (
            "ghGetHistoryItem",
            json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 1}),
            json!({"baseRef": "main", "headRef": "dev"}),
        ),
    ] {
        let mut row = item.clone();
        for (field, value) in restated.as_object().expect("fields") {
            row[field] = value.clone();
        }
        let (input, notes, refused) = run(tool, json!({ "queries": [row] }));
        assert_eq!(refused, None, "{row}");
        assert_eq!(input["queries"][0], item);
        for field in restated.as_object().expect("fields").keys() {
            let said = format!("{field} dropped: ");
            assert!(notes.iter().any(|note| note.contains(&said)), "{notes:?}");
        }
    }
}

/// An item named by the fields its operation requires is the only place a
/// field restates one: each listed operation requires what names its item and
/// does not take what restates it.
#[test]
fn an_item_is_named_by_what_its_operation_requires() {
    use crate::contracts::normalize::ignored::RESTATED;
    for (tool, operation, named_by, restated) in RESTATED {
        let operations = crate::contracts::schema_facts::operations(*tool);
        for form in super::misplaced::forms()
            .iter()
            .filter(|form| form.tool == *tool && form.row["operation"] == *operation)
        {
            for field in named_by
                .iter()
                .filter(|field| form.row.get(**field).is_some())
            {
                let mut row = form.row.clone();
                row.as_object_mut().expect("a row").shift_remove(*field);
                assert!(
                    !form.runs(&row),
                    "{tool:?} {operation} runs without {field}"
                );
            }
        }
        for field in *restated {
            let taking = operations.taking(field);
            assert!(!taking.is_empty(), "{tool:?} {field} is no field");
            assert!(
                !taking.contains(operation),
                "{tool:?} {operation} takes {field}"
            );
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
        let (input, notes, refused) = run("structureSearch", json!({ "queries": [row] }));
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
/// compare keeps it; on a pull request's commits it filters nothing, and the
/// call is refused with the sections it needs.
#[test]
fn compare_commits_keep_include() {
    let kept = json!({"queries": [{"owner": "a", "repo": "b", "operation": "compare",
        "baseRef": "v1", "headRef": "v2", "sections": ["commits"], "include": ["lib/**"]}]});
    let (input, notes, refused) = run("ghGetHistoryItem", kept.clone());
    assert_eq!((input, notes, refused), (kept, Vec::new(), None));
    let sent = json!({"queries": [{"owner": "a", "repo": "b", "operation": "pullRequest",
        "number": 1, "sections": ["commits"], "include": ["lib/**"]}]});
    let (input, notes, refused) = run("ghGetHistoryItem", sent.clone());
    assert_eq!((input, notes), (sent, Vec::new()));
    let refused = refused.expect("refused");
    assert!(
        ["files", "patches", "commitFiles", "reviewPath"]
            .iter()
            .all(|field| refused.contains(field)),
        "{refused}"
    );
}

/// A field that narrows is refused on the operations that do not take it,
/// whether or not they could have honored it. securityCheck: a version picks
/// the version a registry URL is checked at (else its latest stable is), the
/// verdict an advisory gives and the repository advisories that affect it.
/// ghSearchHistory: a commit status narrows pull requests (GitHub's
/// `status:`), a branch narrows commits, workflow runs and code scanning
/// alerts (their `ref`). ghSearchCode: the ref picks the commit hit lines are
/// read at, in one repository; without `repo` they would be the default
/// branch's lines.
#[test]
fn a_field_that_narrows_is_refused_where_the_operation_does_not_take_it() {
    let refused_rows = [
        (
            "securityCheck",
            json!({"operation": "url", "url": "https://www.npmjs.com/package/lodash", "version": "4.17.20"}),
            "version",
        ),
        (
            "securityCheck",
            json!({"operation": "advisory", "id": "GHSA-35jh-r3h4-6jhm", "version": "4.17.20"}),
            "version",
        ),
        (
            "securityCheck",
            json!({"operation": "repository", "owner": "lodash", "repo": "lodash", "version": "4.17.20"}),
            "version",
        ),
        (
            "securityCheck",
            json!({"operation": "url", "url": "pkg:deb/debian/openssl", "release": "12"}),
            "release",
        ),
        (
            "securityCheck",
            json!({"operation": "advisory", "id": "DSA-5000-1", "release": "12"}),
            "release",
        ),
        (
            "ghSearchHistory",
            json!({"operation": "pullRequest", "owner": "a", "repo": "b", "filters": {"status": "success"}}),
            "status",
        ),
        (
            "ghSearchHistory",
            json!({"operation": "commit", "owner": "a", "repo": "b", "filters": {"headRef": "dev"}}),
            "headRef",
        ),
        (
            "ghSearchHistory",
            json!({"operation": "codeScanningAlert", "owner": "a", "repo": "b", "filters": {"headRef": "dev"}}),
            "headRef",
        ),
        (
            "ghSearchHistory",
            json!({"operation": "workflowRun", "owner": "a", "repo": "b", "filters": {"headRef": "dev"}}),
            "headRef",
        ),
        (
            "ghSearchCode",
            json!({"owner": "a", "keywords": ["x"], "ref": "dev"}),
            "ref",
        ),
        (
            "ghSearchHistory",
            json!({"operation": "issue", "owner": "a", "repo": "b", "filters": {"status": "success"}}),
            "status",
        ),
        (
            "ghSearchHistory",
            json!({"operation": "issue", "owner": "a", "repo": "b", "filters": {"headRef": "dev"}}),
            "headRef",
        ),
    ];
    for (tool, row, field) in refused_rows {
        let (input, notes, refused) = run(tool, json!({ "queries": [row] }));
        assert!(
            !notes
                .iter()
                .any(|note| note.contains(&format!("{field} dropped"))),
            "{tool} {field} dropped: {notes:?}"
        );
        let refused = refused.unwrap_or_else(|| panic!("{tool} {field} runs: {input}"));
        assert!(refused.contains(field), "{tool}: {refused}");
    }
}

/// A view or provenance knob on a structureSearch form that has nothing
/// for it to shape changes nothing there, so it is dropped and said, as
/// on a listing: captures and provenance on a match that lists paths or
/// counts (no hit text), provenance on a tree or files listing (no file
/// bytes). `includeProvenance: false` is its default: dropped silently.
#[test]
fn a_knob_with_nothing_to_shape_is_dropped_and_said() {
    for (row, field, why) in [
        (
            json!({"operation": "match", "path": ".", "rule": {"pattern": "f($A)"}, "view": "paths", "includeCaptures": true}),
            "includeCaptures",
            "it needs view:content",
        ),
        (
            json!({"operation": "match", "path": ".", "rule": {"pattern": "f($A)"}, "view": "countMatches", "includeCaptures": true}),
            "includeCaptures",
            "it needs view:content",
        ),
        (
            json!({"operation": "match", "path": ".", "rule": {"pattern": "f($A)"}, "view": "paths", "includeProvenance": true}),
            "includeProvenance",
            "it needs view:content",
        ),
        (
            json!({"operation": "tree", "path": ".", "includeProvenance": true}),
            "includeProvenance",
            "it needs operation match or syntaxTree or symbols",
        ),
        (
            json!({"operation": "files", "path": ".", "includeProvenance": true}),
            "includeProvenance",
            "it needs operation match or syntaxTree or symbols",
        ),
    ] {
        let (input, notes, refused) = run("structureSearch", json!({ "queries": [row] }));
        assert_eq!(refused, None, "{field}: {input} {notes:?}");
        assert!(input["queries"][0].get(field).is_none(), "{input}");
        let said = format!("{field} dropped: {why}");
        assert!(
            notes.iter().any(|note| note.contains(&said)),
            "{said}: {notes:?}"
        );
    }
    let (input, notes, refused) = run(
        "structureSearch",
        json!({"queries": [{"operation": "tree", "path": ".", "includeProvenance": false}]}),
    );
    assert_eq!(refused, None, "{input}");
    assert!(
        input["queries"][0].get("includeProvenance").is_none(),
        "{input}"
    );
    assert!(notes.is_empty(), "{notes:?}");
}
