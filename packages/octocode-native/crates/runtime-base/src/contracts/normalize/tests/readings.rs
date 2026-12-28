//! Each lenient reading holds for every field of the schema shape it is
//! derived from, on every tool that does not bill.
use super::*;

/// One lenient form of an example row: what it is, and the request sent.
struct Form {
    kind: &'static str,
    /// The row field re-formed; `None`: the envelope.
    field: Option<String>,
    sent: Value,
}

/// Every lenient form of `row`'s request: its rows without their envelope,
/// and each field's value as one item for its list, as JSON text, and as a
/// literal in another case and separator style.
fn forms(row: &Value) -> Vec<Form> {
    let whole = request(row);
    let mut forms = vec![
        ("bare row", row.clone()),
        ("bare list", json!([row])),
        ("one row for queries", json!({ "queries": row })),
        (
            "queries as JSON text",
            json!({ "queries": whole["queries"].to_string() }),
        ),
    ]
    .into_iter()
    .map(|(kind, sent)| Form {
        kind,
        field: None,
        sent,
    })
    .collect::<Vec<_>>();
    for (field, value) in row.as_object().expect("a row") {
        let mut reform = |kind, value: Value| {
            forms.push(Form {
                kind,
                field: Some(field.clone()),
                sent: request(&with(row, field, value)),
            });
        };
        match value {
            Value::Array(items) if items.len() == 1 => {
                reform("one value for a list", items[0].clone());
                reform("JSON text", json!(value.to_string()));
            }
            Value::String(literal) => {
                let mut cased = String::new();
                for character in literal.chars() {
                    if character.is_uppercase() {
                        cased.push('_');
                    }
                    cased.extend(character.to_uppercase());
                }
                reform("literal in another case", json!(cased));
            }
            Value::Null => {}
            other => reform("JSON text", json!(other.to_string())),
        }
    }
    forms
}

/// Whether the schema gives `form` its one reading: the form is refused as
/// sent, and by nothing but its own value (a type, or a literal outside its
/// enum with one literal spelled so).
fn has_one_reading(tool: ToolId, form: &Form) -> bool {
    let issues = issues(tool, &form.sent);
    let Some(field) = &form.field else {
        return !issues.is_empty();
    };
    let at = ["queries", "0", field.as_str()];
    !issues.is_empty()
        && issues.iter().all(|issue| {
            issue.path == at && matches!(issue.rule_id.as_str(), "schema.type" | "schema.enum")
        })
}

/// Every lenient form of every example that the schema gives one reading is
/// read as the example itself, with one warning that names the field and
/// the form to send. A form that is valid as sent is untouched. Each kind of
/// reading is exercised on more than one tool.
#[test]
fn a_form_with_one_typed_reading_is_read_as_the_declared_form() {
    let mut read: std::collections::BTreeMap<&str, Vec<ToolId>> = Default::default();
    for (tool, row) in examples() {
        if bills(tool) {
            continue;
        }
        for form in forms(&row) {
            let (input, notes) = normalized_readings(tool.as_str(), form.sent.clone());
            if !has_one_reading(tool, &form) {
                assert_eq!(
                    (&input, notes.len()),
                    (&form.sent, 0),
                    "{tool:?} {}: {}",
                    form.kind,
                    form.sent
                );
                continue;
            }
            assert_eq!(
                input,
                request(&row),
                "{tool:?} {}: {}",
                form.kind,
                form.sent
            );
            let [note] = notes.as_slice() else {
                panic!("{tool:?} {}: one warning, not {notes:?}", form.kind);
            };
            // The reading is stated, never an instruction: the call ran as read.
            assert!(
                note.starts_with("read ") && !note.contains("next time"),
                "{note}"
            );
            if let Some(field) = &form.field {
                assert!(
                    note.starts_with(&format!("read queries[0]: {field}")),
                    "{note}"
                );
            }
            let tools = read.entry(form.kind).or_default();
            if !tools.contains(&tool) {
                tools.push(tool);
            }
        }
    }
    for kind in [
        "bare row",
        "bare list",
        "one row for queries",
        "queries as JSON text",
        "one value for a list",
        "JSON text",
        "literal in another case",
    ] {
        assert!(
            read.get(kind).is_some_and(|tools| tools.len() > 1),
            "{kind} is read on several tools: {read:?}"
        );
    }
}

/// D4: readings of one row are independent. The fields of an example that
/// are each read alone in another letter case are read together when all
/// are sent so, in one warning that names each, on every tool that has two
/// such fields: a discriminator's case is read before its form judges the
/// rest.
#[test]
fn every_independent_reading_of_one_row_is_made_together() {
    let mut tools = Vec::new();
    for (tool, row) in examples() {
        if bills(tool) {
            continue;
        }
        let cased: Vec<Form> = forms(&row)
            .into_iter()
            .filter(|form| form.kind == "literal in another case")
            .filter(|form| {
                form.sent != request(&row)
                    && normalized_readings(tool.as_str(), form.sent.clone()).0 == request(&row)
            })
            .collect();
        if cased.len() < 2 {
            continue;
        }
        let mut all = row.clone();
        for form in &cased {
            let field = form.field.as_deref().expect("a field form");
            all[field] = form.sent["queries"][0][field].clone();
        }
        let (input, notes) = normalized_readings(tool.as_str(), request(&all));
        assert_eq!(input, request(&row), "{tool:?}: {all}");
        let [note] = notes.as_slice() else {
            panic!("{tool:?}: one warning, not {notes:?}");
        };
        for form in &cased {
            let field = form.field.as_deref().expect("a field form");
            assert!(note.contains(field), "{tool:?} names {field}: {note}");
        }
        if !tools.contains(&tool) {
            tools.push(tool);
        }
    }
    assert!(tools.len() > 1, "several tools read two fields: {tools:?}");
}

/// An object sent without a member it requires is refused as sent, never
/// filled from the object's default: that default says what omitting the
/// whole object means, and the member it lacks can decide what the members
/// it holds mean (`sort:{"order":"desc"}` read as a path sort ranked a
/// structureSearch meant by `modifiedAt` by path, silently, on 2026-11-24).
/// The refusal names the member. Held for every row field whose schema
/// states an object default, on each example whose form takes the field.
#[test]
fn a_missing_required_member_is_refused_not_filled_from_the_default() {
    use crate::contracts::schema_facts::{child_schemas, property_names, schema_keyword};
    let (mut checked, mut accepted) = (0_usize, 0_usize);
    for (tool, row) in examples() {
        if bills(tool) {
            continue;
        }
        let contract = crate::contracts::tool_contract(tool).expect("contract");
        let query = &contract["querySchema"];
        let defs = &query["$defs"];
        for field in property_names(query, defs) {
            let defaults: Vec<&Value> = child_schemas(query, defs, field)
                .into_iter()
                .filter_map(|schema| schema_keyword(schema, defs, "default"))
                .collect();
            let [default, rest @ ..] = defaults.as_slice() else {
                continue;
            };
            let Some(members) = default.as_object().filter(|members| members.len() > 1) else {
                continue;
            };
            let whole = request(&with(&row, field, (*default).clone()));
            if rest.iter().any(|other| other != default) || !issues(tool, &whole).is_empty() {
                continue;
            }
            for member in members.keys() {
                let mut partial = members.clone();
                partial.remove(member);
                let sent = request(&with(&row, field, Value::Object(partial)));
                // Whatever validation says of it, normalization never fills
                // the member from the default: what is sent is what is read.
                assert_eq!(
                    normalized_readings(tool.as_str(), sent.clone()),
                    (sent.clone(), Vec::new()),
                    "{tool:?} {sent}"
                );
                checked += 1;
                // A member the form requires is named when it is missing; a
                // member the form defaults (a sort's `by`) is accepted as sent.
                if issues(tool, &sent).is_empty() {
                    accepted += 1;
                    continue;
                }
                let shown = refusal(tool, &sent).expect("refused");
                assert!(
                    shown.contains(&format!("{field}.{member}")),
                    "{tool:?} {sent} names no member: {shown}"
                );
            }
        }
    }
    assert!(checked > 0, "no object default was checked");
    assert!(accepted <= checked, "{accepted} of {checked}");
}

/// A command that names several paths searches each, as rg does: one query per
/// path, in their order, with what the row holds beside its command, and said.
#[test]
fn a_command_of_several_paths_is_one_query_per_path() {
    let sent = json!({"queries": [
        {"rgCommand": "rg x a"},
        {"rgCommand": "rg -l -g '*.rs' -e 'y z' -e w b 'c d' e.rs", "minify": true},
        {"rgCommand": "rg x f"},
    ]});
    let (read, said) = normalized_input("localSearch", sent);
    assert_eq!(read["queries"][0], json!({"rgCommand": "rg x a"}));
    assert_eq!(read["queries"].as_array().expect("rows").len(), 5, "{read}");
    assert_eq!(read["queries"][4], json!({"rgCommand": "rg x f"}));
    for (row, path) in [(1, "b"), (2, "c d"), (3, "e.rs")] {
        let row = &read["queries"][row];
        assert_eq!(row["minify"], true);
        let one = crate::contracts::rg_command::decode(row["rgCommand"].as_str().expect("text"))
            .expect("it reads");
        assert_eq!(one["path"], path);
        assert_eq!(one["matchString"], json!(["y z", "w"]));
        assert_eq!(one["include"], json!(["*.rs"]));
        assert_eq!(one["view"], "files");
    }
    assert_eq!(
        said,
        [
            "read a command of 3 paths as one query per path, queries[1] to queries[3]; the query sent after it is queries[4]"
        ]
    );
    prepare_rows("localSearch", read).expect("every row runs");
}

/// A command no path can run (a pattern that does not compile or needs
/// `-U`, a type ripgrep does not know) stays one query: its one refusal
/// answers it, not the same one per path. The query after it still runs.
#[test]
fn a_command_no_path_can_run_is_one_query() {
    for flags in [
        "'foo('",
        "-P '(?<x'",
        "-t nosuchtype foo",
        "'a\\nb'",
        "-e ok -e 'foo('",
    ] {
        let sent = json!({"queries": [
            {"rgCommand": format!("rg {flags} a b c")},
            {"rgCommand": "rg x f"},
        ]});
        let (read, said) = normalized_input("localSearch", sent);
        let rows = read["queries"].as_array().expect("rows");
        assert_eq!(rows.len(), 2, "{flags}: {read}");
        assert_eq!(rows[1], json!({"rgCommand": "rg x f"}));
        assert!(said.is_empty(), "{flags}: {said:?}");
    }
}

/// One count of context lines is that many on each side (rg's `-C 2`), in
/// every tool that takes the field; a count no side takes stays refused.
#[test]
fn one_count_of_context_lines_is_both_sides() {
    for (tool, row) in [
        ("localFetch", json!({"path": "a.rs", "matchString": ["x"]})),
        (
            "ghGetFileContent",
            json!({"owner": "o", "repo": "r", "path": "a.rs", "matchString": ["x"]}),
        ),
    ] {
        let sent = |lines: Value| {
            let mut row = row.clone();
            row["contextLines"] = lines;
            json!({"queries": [row]})
        };
        let (read, said) = normalized_input(tool, sent(json!(2)));
        assert_eq!(
            read["queries"][0]["contextLines"],
            json!({"before": 2, "after": 2}),
            "{tool}"
        );
        assert!(said.is_empty(), "{tool}: {said:?}");
        prepare_rows(tool, read).expect("it runs");
        for refused in [json!(-1), json!(1_000_000)] {
            let (read, _) = normalized_input(tool, sent(refused.clone()));
            let runs = prepare_rows(tool, read).is_ok_and(|rows| rows.iter().all(Result::is_ok));
            assert!(!runs, "{tool}: {refused}");
        }
    }
}

/// A lone value where an object is declared is the one field it fills: a
/// rule's text is its pattern, a sort key its `by`. A value that fits no
/// field stays refused.
#[test]
fn a_lone_value_is_the_object_field_it_fills() {
    let read = |row: Value| {
        let (read, _) = normalized_input("structureSearch", json!({"queries": [row]}));
        let runs = prepare_rows("structureSearch", read.clone()).is_ok_and(|rows| rows[0].is_ok());
        (read["queries"][0].clone(), runs)
    };
    let (row, runs) = read(json!({"operation": "match", "path": "src", "rule": "f($$$)"}));
    assert_eq!(row["rule"], json!({"pattern": "f($$$)"}));
    assert!(runs, "{row}");
    let (row, runs) = read(json!({"operation": "files", "path": "src", "sort": "bytes"}));
    assert_eq!(row["sort"], json!({"by": "bytes"}));
    assert!(runs, "{row}");
    let (row, runs) = read(json!({"operation": "files", "path": "src", "sort": "sideways"}));
    assert!(!runs, "{row}");
    let sent = json!({"queries": [{"operation": "search", "keywords": ["x"], "sort": "stars"}]});
    let (read, _) = normalized_input("ghSearchRepo", sent);
    assert_eq!(read["queries"][0]["sort"], json!({"by": "stars"}));
}

/// A range as GitHub's search writes it is its two ends, a plain date the day
/// it names; a text with no one reading stays refused.
#[test]
fn a_range_as_github_writes_it_is_its_two_ends() {
    let read = |tool: &str, row: Value| {
        let (read, said) = normalized_input(tool, json!({"queries": [row]}));
        let runs = prepare_rows(tool, read.clone()).is_ok_and(|rows| rows[0].is_ok());
        (read["queries"][0]["filters"].clone(), runs, said)
    };
    let (filters, runs, said) = read(
        "ghSearchRepo",
        json!({"operation": "search", "keywords": ["x"],
               "filters": {"stars": ">500", "forks": "10..50", "pushedAt": ">=2025-01-01"}}),
    );
    assert_eq!(filters["stars"], json!({"min": 501}));
    assert_eq!(filters["forks"], json!({"min": 10, "max": 50}));
    assert_eq!(filters["pushedAt"], json!({"from": "2025-01-01T00:00:00Z"}));
    assert!(runs, "{filters} {said:?}");
    let (filters, runs, _) = read(
        "ghSearchRepo",
        json!({"operation": "search", "keywords": ["x"], "filters": {"stars": "lots"}}),
    );
    assert!(!runs, "{filters}");
}

/// A repository named in one value is the row's `owner` and `repo`, on every
/// tool that takes both; a row that names two stays refused.
#[test]
fn a_repository_named_in_one_value_is_its_owner_and_name() {
    let read = |tool: &str, row: Value| {
        let (read, said) = normalized_input(tool, json!({"queries": [row]}));
        let runs = prepare_rows(tool, read.clone()).is_ok_and(|rows| rows[0].is_ok());
        assert!(said.is_empty(), "{tool}: {said:?}");
        (read["queries"][0].clone(), runs)
    };
    for (tool, rest) in [
        ("ghSearchCode", json!({"keywords": ["x"]})),
        ("ghStructure", json!({})),
        ("ghGetFileContent", json!({"path": "a.rs"})),
        ("ghSearchHistory", json!({"operation": "commit"})),
        (
            "ghGetHistoryItem",
            json!({"operation": "commit", "ref": "v1"}),
        ),
        ("ghSearchRepo", json!({"operation": "get"})),
        ("ghCloneRepo", json!({})),
    ] {
        for named in [
            json!({"repo": "o/r"}),
            json!({"owner": "O", "repo": "o/r"}),
            json!({"owner": "o/r"}),
            json!({"repo": "https://github.com/o/r"}),
        ] {
            let mut row = rest.clone();
            for (field, value) in named.as_object().expect("fields") {
                row[field] = value.clone();
            }
            let (read, runs) = read(tool, row);
            assert_eq!((&read["owner"], &read["repo"]), (&json!("o"), &json!("r")));
            assert!(runs, "{tool}: {read}");
        }
        let mut row = rest.clone();
        row["owner"] = json!("someone");
        row["repo"] = json!("o/r");
        let (read, runs) = read(tool, row);
        assert!(!runs && read["owner"] == "someone", "{tool}: {read}");
    }
}

/// A cap on each file's hits (`-m 2`) is left out and said: a reply holds
/// every hit and pages it by size, so nothing the caller asked is missing.
#[test]
fn a_capped_command_runs_without_its_cap_and_says_so() {
    let sent = json!({"queries": [{"rgCommand": "rg x a"}, {"rgCommand": "rg -n -m 2 x b"}]});
    let (read, said) = normalized_input("localSearch", sent);
    assert_eq!(read["queries"][1], json!({"rgCommand": "rg x b"}));
    let [said] = said.as_slice() else {
        panic!("one warning: {said:?}");
    };
    assert!(said.contains("queries[1]") && said.contains("-m"), "{said}");
    prepare_rows("localSearch", read).expect("every row runs");
}

/// A path named twice is one search: rg's second answer repeats the first.
#[test]
fn a_path_named_twice_is_searched_once() {
    for (paths, searched) in [
        ("docs docs/", vec!["docs"]),
        ("./src lib src", vec!["./src", "lib"]),
    ] {
        let sent = json!({"queries": [{"rgCommand": format!("rg x {paths}")}]});
        let (read, _) = normalized_input("localSearch", sent);
        let rows = read["queries"].as_array().expect("rows");
        let read: Vec<_> = rows
            .iter()
            .map(|row| {
                let text = row["rgCommand"].as_str().expect("text");
                crate::contracts::rg_command::decode(text).expect("it reads")["path"].clone()
            })
            .collect();
        assert_eq!(read, searched, "{paths}");
    }
}

/// A call takes so many queries: paths past that are refused with the limit,
/// and none of them is left out unsaid.
#[test]
fn a_command_of_more_paths_than_a_call_takes_queries_is_refused_with_the_limit() {
    let limit = crate::contracts::schema_facts::batch_limit(ToolId::LocalSearch).expect("limit");
    for (paths, runs) in [(limit, true), (limit + 1, false)] {
        let named = (0..paths).map(|n| format!(" p{n}")).collect::<String>();
        let sent = json!({"queries": [{"rgCommand": format!("rg x{named}")}]});
        let (read, said) = normalized_input("localSearch", sent.clone());
        assert_eq!(said.is_empty(), !runs, "{said:?}");
        assert_eq!(read == sent, !runs);
        match prepare_rows("localSearch", read) {
            Ok(rows) => assert!(runs && rows.len() == paths),
            Err(error) => {
                let message = &error.issues[0].message;
                assert!(
                    !runs && message.contains(&format!("at most {limit} queries")),
                    "{message}"
                );
            }
        }
    }
}

/// One warning per call: a reading is said once for the rows that share it,
/// and a value read from its JSON text is named, not quoted.
#[test]
fn a_reading_is_said_once_for_the_rows_that_share_it() {
    let terms: Vec<String> = (0..40).map(|at| format!("term{at}")).collect();
    let row = json!({"path": ".", "matchString": ["x"], "exclude": json!(terms).to_string()});
    let sent = json!({"queries": [row, {"path": ".", "matchString": ["y"]}, row]});
    let (input, notes) = normalized_readings("localSearch", sent);
    assert_eq!(input["queries"][0]["exclude"], json!(terms));
    let [note] = notes.as_slice() else {
        panic!("one warning: {notes:?}");
    };
    assert_eq!(note, "read queries[0,2]: exclude from JSON text");
    assert!(
        note.chars().count() < json!(terms).to_string().chars().count(),
        "the value is quoted by its ends: {note}"
    );
}

/// Fields of one row read the same way are named together, once per way:
/// the warning lists each field, never repeats the reading.
#[test]
fn fields_read_the_same_way_share_one_reading() {
    let row = json!({
        "path": ".",
        "matchString": "x",
        "include": json!(["*.rs"]).to_string(),
        "exclude": json!(["target"]).to_string()
    });
    let (input, notes) = normalized_readings("localSearch", json!({"queries": [row]}));
    assert_eq!(input["queries"][0]["include"], json!(["*.rs"]));
    assert_eq!(input["queries"][0]["matchString"], json!(["x"]));
    let [note] = notes.as_slice() else {
        panic!("one warning: {notes:?}");
    };
    assert_eq!(note.matches("from JSON text").count(), 1, "{note}");
    assert!(
        note.contains("include") && note.contains("exclude"),
        "{note}"
    );
    assert!(note.contains("matchString as a list"), "{note}");
}

/// A `[start, end]` pair where a range `{startLine, endLine}` is declared
/// reads as that range, its first item the start (the contract's `x-order`
/// names the lower); an object without a declared order (`contextLines`)
/// has no such reading.
#[test]
fn a_pair_reads_as_the_ordered_object() {
    let sent = json!({"queries": [{"path": "a.rs", "ranges": [[3, 9], {"startLine": 20, "endLine": 22}]}]});
    let (input, notes) = normalized_readings("localFetch", sent);
    assert_eq!(
        input["queries"][0]["ranges"],
        json!([{"startLine": 3, "endLine": 9}, {"startLine": 20, "endLine": 22}])
    );
    let [note] = notes.as_slice() else {
        panic!("one warning: {notes:?}");
    };
    assert!(note.contains("ranges[0]"), "{note}");
    let context =
        json!({"queries": [{"path": "a.rs", "matchString": ["x"], "contextLines": [2, 4]}]});
    let (input, _) = normalized_readings("localFetch", context.clone());
    assert_eq!(input, context, "contextLines declares no order");
}

/// One range's two ends sent as the list itself, and the `A-B` span a reply
/// row opens with, read as that range; two numbers that do not ascend are
/// no range.
#[test]
fn the_ends_of_one_range_read_as_that_range() {
    let sent = |ranges: serde_json::Value| json!({"queries": [{"path": "a.rs", "ranges": ranges}]});
    for spelling in [
        json!([130, 137]),
        json!("[130,137]"),
        json!(["130-137"]),
        json!("130-137"),
    ] {
        let (input, notes) = normalized_readings("localFetch", sent(spelling.clone()));
        assert_eq!(
            input["queries"][0]["ranges"],
            json!([{"startLine": 130, "endLine": 137}]),
            "{spelling}"
        );
        assert!(
            notes.iter().any(|note| note.contains("ranges")),
            "{spelling}: {notes:?}"
        );
    }
    let descending = sent(json!([137, 130]));
    assert_eq!(
        normalized_readings("localFetch", descending.clone()).0,
        descending
    );
}

/// A regex item that compiles only with an unpaired bracket read as text is
/// read so, and the call says how; one that fails for another reason, and
/// a literal row, stay as sent.
#[test]
fn an_unpaired_bracket_in_a_regex_reads_as_text() {
    let sent = json!({"queries": [{"path": "a.py", "regexEngine": "rust", "matchString": ["^class ", "def route(", "def map[|def imap"]}]});
    let (input, notes) = normalized_readings("localFetch", sent);
    assert_eq!(
        input["queries"][0]["matchString"],
        json!(["^class ", "def route\\(", "def map\\[|def imap"])
    );
    let [note] = notes.as_slice() else {
        panic!("one warning: {notes:?}");
    };
    assert!(
        note.contains("matchString[1] `def route(` as `def route\\(`"),
        "{note}"
    );
    let (structure, structure_notes) = normalized_readings(
        "structureSearch",
        json!({"queries": [{"operation": "files", "nameRegex": "foo("}]}),
    );
    assert_eq!(structure["queries"][0]["nameRegex"], json!("foo\\("));
    assert!(
        structure_notes[0].contains("nameRegex `foo(` as `foo\\(`"),
        "{structure_notes:?}"
    );
    for kept in [
        json!({"path": "a.py", "regexEngine": "rust", "matchString": ["(?:x"]}),
        json!({"path": "a.py", "matchString": ["def route("]}),
    ] {
        let sent = json!({"queries": [kept]});
        let (input, notes) = normalized_readings("localFetch", sent.clone());
        assert_eq!(input, sent);
        assert!(notes.is_empty(), "{notes:?}");
    }
}

/// A cursor sent in the one row of `queries` reads as the cursor call, and
/// the call says so; the row's other fields stand beside the cursor, for the
/// saved query to read. A cursor among several rows stays for validation to
/// refuse.
#[test]
fn a_cursor_in_the_one_row_reads_as_the_cursor_call() {
    let (input, notes) =
        normalized_readings("securityCheck", json!({"queries": [{"cursor": "issued"}]}));
    assert_eq!(input, json!({"cursor": "issued"}));
    let [note] = notes.as_slice() else {
        panic!("one warning: {notes:?}");
    };
    assert!(note.starts_with("read queries[0].cursor"), "{note}");
    let (input, _) = normalized_readings(
        "securityCheck",
        json!({"queries": [{"operation": "package", "view": "details", "cursor": "issued"}]}),
    );
    assert_eq!(
        input,
        json!({"operation": "package", "view": "details", "cursor": "issued"})
    );
    let kept = json!({"queries": [{"cursor": "issued"}, {"cursor": "other"}]});
    let (input, _) = normalized_readings("localSearch", kept.clone());
    assert_eq!(input, kept);
}

/// What a call states: a reading that changes no value or meaning (JSON
/// text, a one-item list, an integral float, an ordered pair, a cursor in
/// its row, bare fields as one row) is made silently; a regex bracket read
/// as text changes the pattern, so the call says it. Bare fields were said
/// until 2026-12-02: after the warning, agents still sent bare fields in
/// 166 of 176 calls over two benchmark rounds, so it bought no batching.
#[test]
fn only_a_reading_that_changes_meaning_is_stated() {
    for (tool, sent) in [
        (
            "localSearch",
            json!({"queries": [{"path": ".", "matchString": "x", "exclude": "[\"target\"]"}]}),
        ),
        (
            "localFetch",
            json!({"queries": [{"path": "a.rs", "ranges": [[3, 9]]}]}),
        ),
        (
            "localFetch",
            json!({"queries": [{"path": "a.rs", "limit": 3.0}]}),
        ),
        ("securityCheck", json!({"queries": [{"cursor": "issued"}]})),
        ("localFetch", json!({"path": "a.rs", "ranges": [[3, 9]]})),
    ] {
        let (read, said) = normalized_input(tool, sent.clone());
        assert_ne!(read, sent, "{tool}: read");
        assert!(said.is_empty(), "{tool}: {said:?}");
    }
    let (_, said) = normalized_input(
        "localFetch",
        json!({"path": "a.py", "regexEngine": "rust", "matchString": ["def route("]}),
    );
    let [note] = said.as_slice() else {
        panic!("one warning: {said:?}");
    };
    assert!(
        note.contains("matchString[0] `def route(` as `def route\\(`"),
        "{note}"
    );
    assert!(!note.contains("bare fields"), "{note}");
}

/// The brief is the call's: stated beside `queries` it stays as sent, on
/// every tool. Sent in a row it is dropped and said, and the note names where
/// it goes.
#[test]
fn a_call_brief_stays_and_a_row_brief_is_dropped_naming_the_call() {
    for tool in ["localSearch", "localFetch", "ghSearchCode", "lspSearch"] {
        let call = json!({"mainGoal": "g", "reasoning": "r"});
        let row = json!({"path": ".", "owner": "o", "repo": "r", "matchString": ["x"], "keywords": ["x"]});
        let mut sent = call.clone();
        sent["queries"] = json!([row]);
        let (read, said) = normalized_input(tool, sent.clone());
        assert_eq!(read["mainGoal"], call["mainGoal"], "{tool}: {read}");
        assert_eq!(read["reasoning"], call["reasoning"], "{tool}: {read}");
        assert!(
            said.iter().all(|note| !note.contains("mainGoal")),
            "{tool}: {said:?}"
        );
        let mut in_row = json!({"queries": [row]});
        in_row["queries"][0]["mainGoal"] = json!("g");
        in_row["queries"][0]["reasoning"] = json!("r");
        let (read, said) = normalized_input(tool, in_row);
        assert!(
            read["queries"][0].get("mainGoal").is_none()
                && read["queries"][0].get("reasoning").is_none(),
            "{tool}: {read}"
        );
        assert!(read.get("mainGoal").is_none(), "moved, not dropped: {read}");
        let note = said.join(" ");
        assert!(
            note.contains("mainGoal, reasoning dropped")
                && note.contains("once per call, beside queries"),
            "{tool}: {note}"
        );
    }
}

/// A bare row sent with the brief: the brief is read as the call's, the
/// row's fields as its one row, silently.
#[test]
fn a_bare_row_with_a_brief_reads_the_brief_as_the_calls() {
    let (read, said) = normalized_input(
        "localFetch",
        json!({"path": "a.rs", "mainGoal": "g", "reasoning": "r"}),
    );
    assert_eq!(
        read,
        json!({"queries": [{"path": "a.rs"}], "mainGoal": "g", "reasoning": "r"})
    );
    assert!(said.is_empty(), "{said:?}");
}

/// An empty `queries` beside row fields holds no row: the bare fields are
/// its one reading, made silently like any bare fields (2026-11-24: workflow
/// W3's first call was refused this way in 3 of 3 runs).
#[test]
fn an_empty_queries_beside_row_fields_reads_as_the_bare_row() {
    let sent = json!({"operation": "pullRequest", "owner": "o", "repo": "r", "queries": []});
    let (input, said) = normalized_input("ghSearchHistory", sent);
    assert_eq!(
        input,
        json!({"queries": [{"operation": "pullRequest", "owner": "o", "repo": "r"}]})
    );
    assert!(said.is_empty(), "{said:?}");
    let kept = json!({"queries": []});
    assert_eq!(normalized_input("ghSearchHistory", kept.clone()).0, kept);
}

/// A bare row's unknown field travels with the row: the call is refused in
/// queries[0], beside that row's own repair, not as a request field with a
/// generic example (2026-11-24: an agent dropped a read after the generic one).
#[test]
fn a_bare_rows_unknown_field_is_refused_in_the_row() {
    let sent = json!({"owner": "o", "repo": "r", "path": "a.js", "limit": 1});
    let (input, _) = normalized_input("ghGetFileContent", sent);
    assert_eq!(input["queries"][0]["limit"], 1, "{input}");
    let error = match crate::contracts::prepare_rows("ghGetFileContent", input) {
        Err(error) => error,
        Ok(rows) => rows
            .into_iter()
            .find_map(Result::err)
            .expect("the row is refused"),
    };
    let shown = crate::contracts::format_input_error("ghGetFileContent", &error, &Value::Null);
    let line = shown["error"].as_str().unwrap_or_default();
    assert!(
        line.starts_with("Unknown field 'limit' in queries[0]; use 'ranges'"),
        "{line}"
    );
}

/// A row field repeated beside `queries` with the value every row already
/// holds says nothing new: it is dropped and the rows run (2026-11-24: 4 of
/// 11 failed calls sent `operation` both beside and inside the rows). A
/// differing value still goes to validation's refusal.
#[test]
fn a_row_field_repeated_beside_queries_with_the_rows_value_is_dropped() {
    let rows = json!([{"operation": "match", "path": "src", "rule": {"pattern": "fn $F()"}}]);
    let (input, _) = normalized_input(
        "structureSearch",
        json!({"operation": "match", "queries": rows.clone()}),
    );
    assert_eq!(input, json!({"queries": rows}));
    let kept = json!({"operation": "symbols", "queries": [{"operation": "match", "path": "src", "rule": {"pattern": "x"}}]});
    let (input, _) = normalized_input("structureSearch", kept.clone());
    assert_eq!(input, kept);
    // The one operation that takes the row is the one beside it.
    let beside =
        json!({"operation": "match", "queries": [{"path": "src", "rule": {"pattern": "x"}}]});
    let (input, _) = normalized_input("structureSearch", beside);
    assert_eq!(
        input,
        json!({"queries": [{"operation": "match", "path": "src", "rule": {"pattern": "x"}}]})
    );
}

/// A text `keywords` holding whitespace reads as the one keyword it is, and
/// says so: the caller may have meant each word as its own keyword, which
/// searches differently. A one-word text reads as a list silently.
#[test]
fn a_keywords_text_with_whitespace_is_read_as_one_keyword_and_said() {
    for tool in ["ghSearchCode", "ghSearchRepo"] {
        let row = |keywords: &str| match tool {
            "ghSearchRepo" => json!({"operation": "search", "keywords": keywords}),
            _ => json!({"owner": "o", "keywords": keywords}),
        };
        let (read, said) = normalized_input(tool, json!({"queries": [row("cache redis")]}));
        assert_eq!(
            read["queries"][0]["keywords"],
            json!(["cache redis"]),
            "{tool}"
        );
        let [note] = said.as_slice() else {
            panic!("{tool}: one warning: {said:?}");
        };
        assert!(note.contains("keywords"), "{tool}: {note}");
        assert!(note.contains(r#"["cache","redis"]"#), "{tool}: {note}");
        let (read, said) = normalized_input(tool, json!({"queries": [row("cache")]}));
        assert_eq!(read["queries"][0]["keywords"], json!(["cache"]), "{tool}");
        assert!(said.is_empty(), "{tool}: {said:?}");
    }
}

/// A row without its `operation` reads as the one operation that takes it,
/// silently; a row two operations take, or none, is refused as sent.
#[test]
fn a_missing_operation_is_the_one_that_takes_the_row() {
    for (tool, row, operation) in [
        (
            "artifactSearch",
            json!({"ecosystem": "npm", "packageName": "zod"}),
            "resolve",
        ),
        (
            "artifactSearch",
            json!({"ecosystem": "npm", "keywords": "zod"}),
            "search",
        ),
        (
            "securityCheck",
            json!({"ecosystem": "npm", "packageName": "zod"}),
            "package",
        ),
        (
            "ghGetHistoryItem",
            json!({"owner": "o", "repo": "r", "baseRef": "a", "headRef": "b"}),
            "compare",
        ),
        ("ghSearchRepo", json!({"keywords": ["zod"]}), "search"),
    ] {
        let (read, said) = normalized_input(tool, json!({ "queries": [row.clone()] }));
        assert_eq!(read["queries"][0]["operation"], operation, "{tool} {row}");
        assert!(said.is_empty(), "{tool}: {said:?}");
        let id = ToolId::from_name(tool).expect("tool");
        assert!(issues(id, &read).is_empty(), "{tool} {read}");
    }
    for (tool, row) in [
        // An issue and a pull request both take a number.
        (
            "ghGetHistoryItem",
            json!({"owner": "o", "repo": "r", "number": 1}),
        ),
        (
            "ghSearchHistory",
            json!({"owner": "o", "repo": "r", "keywords": ["x"]}),
        ),
        // No operation takes it.
        ("artifactSearch", json!({"packageName": "zod"})),
    ] {
        let sent = json!({ "queries": [row] });
        assert_eq!(
            normalized_readings(tool, sent.clone()),
            (sent, vec![]),
            "{tool}"
        );
    }
}

/// For every example row of every tool, an `operation` is filled in only
/// where it is the one the example names.
#[test]
fn an_implied_operation_is_never_another_one() {
    let mut read = 0;
    for (tool, row) in examples() {
        let Some(named) = row.get("operation").cloned() else {
            continue;
        };
        let mut bare = row.clone();
        bare.as_object_mut().expect("row").remove("operation");
        let (input, _) = normalized_input(tool.as_str(), request(&bare));
        if let Some(implied) = input["queries"][0].get("operation") {
            assert_eq!(*implied, named, "{tool:?} {bare}");
            read += 1;
        }
    }
    assert!(read > 0, "some example names its operation by its fields");
}

/// The operation is implied by a row whose fields or values also need a
/// reading: they are read together, the way a row that names it is.
#[test]
fn an_operation_is_implied_beside_the_other_readings() {
    let sent = json!({"queries": [
        {"keywords": ["x"], "language": "Rust", "stars": ">500", "sort": "stars"}
    ]});
    let (read, said) = normalized_input("ghSearchRepo", sent);
    assert_eq!(
        read["queries"][0],
        json!({"operation": "search", "keywords": ["x"],
               "filters": {"language": "Rust", "stars": {"min": 501}}, "sort": {"by": "stars"}}),
        "{said:?}"
    );
    prepare_rows("ghSearchRepo", read).expect("it runs");
}

/// A value outside an enum that is the name of a flag beside it
/// (`state:"merged"`, as `gh pr list` spells it, and `isMerged`) is that flag,
/// said, in its place or on the row; on a form without the flag it stays
/// refused.
#[test]
fn a_value_that_names_a_flag_beside_it_is_that_flag() {
    let read = |row: Value| {
        let (read, said) = normalized_input("ghSearchHistory", json!({"queries": [row]}));
        let runs = prepare_rows("ghSearchHistory", read.clone()).is_ok_and(|rows| rows[0].is_ok());
        (read["queries"][0]["filters"].clone(), said.join(" "), runs)
    };
    let pulls = json!({"operation": "pullRequest", "owner": "o", "repo": "r"});
    for row in [
        with(&pulls, "filters", json!({"state": "merged"})),
        with(&pulls, "state", json!("MERGED")),
    ] {
        let (filters, said, runs) = read(row);
        assert_eq!(filters, json!({"isMerged": true}));
        assert!(said.contains("filters.isMerged:true"), "{said}");
        assert!(runs);
    }
    for (operation, state) in [("issue", "merged"), ("pullRequest", "draft-ish")] {
        let (filters, _, runs) = read(json!({"operation": operation, "owner": "o", "repo": "r",
            "filters": {"state": state}}));
        assert_eq!(filters, json!({"state": state}));
        assert!(!runs, "{operation}");
    }
}
