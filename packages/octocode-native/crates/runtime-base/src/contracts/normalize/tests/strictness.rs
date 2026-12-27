//! What is never read: a call that bills, an undeclared field, a field with
//! no one free place that declares it (`misplaced` holds what is read).
use super::*;

/// Nothing turns an invalid request into a billed one: a clasify request
/// runs only as sent, in every lenient form a row of another tool is read in.
#[test]
fn nothing_is_read_into_a_call_that_bills() {
    let lenient = |row: &Value| {
        let one_row = json!({ "queries": row });
        let text = json!({ "queries": json!([row]).to_string() });
        [row.clone(), json!([row]), one_row, text]
    };
    let mut billed = 0;
    for (tool, row) in examples()
        .into_iter()
        .filter(|(tool, _)| *tool == ToolId::Clasify)
    {
        for sent in lenient(&row) {
            assert_eq!(
                normalized_readings(tool.as_str(), sent.clone()),
                (sent, Vec::new()),
                "{tool:?}"
            );
            billed += 1;
        }
    }
    assert!(billed > 0, "clasify was tried");
}

/// A row that still fails is judged as read, so its refusal names only what
/// is still wrong with it: a discriminator in another case no longer hides
/// the field at fault behind "not allowed in this form". It states no note
/// (the refusal is its answer), while the other rows of the batch are read.
#[test]
fn a_row_that_still_fails_is_refused_for_what_is_still_wrong() {
    let lenient = json_fixture(r#"{"operation": "files", "path": ".", "exclude": "target"}"#);
    let failing = with(&lenient, "undeclaredField", json!(1));
    let sent = json!({"queries": [failing, lenient]});
    let (input, notes) = normalized_readings("structureSearch", sent);
    assert_eq!(input["queries"][0]["undeclaredField"], 1);
    assert_eq!(input["queries"][1]["exclude"], json!(["target"]));
    assert!(
        matches!(notes.as_slice(), [note] if note.starts_with("read queries[1]: ")),
        "{notes:?}"
    );
    let shown = refusal(ToolId::StructureSearch, &input).expect("row 0 is refused");
    assert!(shown.contains("'undeclaredField'"), "{shown}");

    // R6: a miscased form selector beside a value outside its enum.
    let sent = json!({"queries": [{"operation": "MATCH", "view": "Filez", "path": "src",
        "rule": {"pattern": "export const $A = $B"}}]});
    let (input, notes) = normalized_readings("structureSearch", sent);
    assert_eq!(notes, Vec::<String>::new());
    let shown = refusal(ToolId::StructureSearch, &input).expect("the row is refused");
    assert!(
        shown.contains("view") && shown.contains("\"Filez\"") && shown.contains("paths"),
        "{shown}"
    );
    assert!(
        !shown.contains("MATCH") && !shown.contains("'rule'"),
        "{shown}"
    );
}

/// A value the schema gives no single typed reading stays as sent: a text
/// for an object of counts (which member?), a number for a text, a list of
/// several or of none for one value.
/// Its refusal still says the form to send.
#[test]
fn a_value_without_one_typed_reading_is_refused() {
    for (field, value) in [
        ("contextLines", json!("some")),
        ("path", json!(5)),
        ("path", json!(["src", "docs"])),
        ("limit", json!([5, 6])),
        ("limit", json!([])),
        ("limit", json!(["many"])),
    ] {
        let row = with(
            &json_fixture(r#"{"path": "a.rs", "matchString": ["x"]}"#),
            field,
            value,
        );
        let sent = request(&row);
        assert_eq!(
            normalized_readings("localFetch", sent.clone()),
            (sent.clone(), Vec::new()),
            "{field}"
        );
        let shown = refusal(ToolId::LocalFetch, &sent).expect("refused");
        assert!(shown.contains(field), "{shown}");
    }
}

/// A row field beside `queries` with a value the rows do not hold is never
/// given to them: the request is refused, and the refusal says where the
/// field goes. Held for the first field of every example. (A copy every row
/// already holds is dropped instead:
/// `a_row_field_repeated_beside_queries_with_the_rows_value_is_dropped`.)
#[test]
fn a_row_field_beside_queries_is_refused_saying_where_it_goes() {
    for (tool, row) in examples() {
        let fields = row.as_object().expect("a row");
        let Some((field, value)) = fields
            .iter()
            .find(|(field, _)| !envelope_fields(tool).contains(field))
        else {
            continue;
        };
        let mut sent = request(&row);
        sent[field] = differs(value);
        assert_eq!(
            normalized_readings(tool.as_str(), sent.clone()),
            (sent.clone(), Vec::new()),
            "{tool:?}"
        );
        let shown = refusal(tool, &sent).expect("refused");
        assert!(
            shown.contains(&format!("'{field}' goes inside each query")),
            "{tool:?}: {shown}"
        );
    }
}

/// A request field the rows disagree on is never moved beside `queries`,
/// where one value holds for every row: the row is refused, and the refusal
/// says where the field goes (`misplaced` holds the value the rows agree on).
/// A tool that takes one row refuses the second first. The call's brief
/// is the exception that has no effect on a row: it is dropped and said
/// (`a_call_brief_stays_and_a_row_brief_is_dropped_naming_the_call`), but
/// on clasify, whose judge reads it, a row's goal is refused.
#[test]
fn a_request_field_in_a_row_is_refused_saying_where_it_goes() {
    for (tool, row) in examples() {
        for field in envelope_fields(tool) {
            if crate::contracts::query_declares(tool, &field)
                || field == "cursor"
                || (crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
                    && !(tool == ToolId::Clasify && field == "mainGoal"))
            {
                continue;
            }
            let rows = [2000, 3000].map(|size| with(&row, &field, json!(size)));
            let sent = json!({ "queries": rows });
            assert_eq!(
                normalized_readings(tool.as_str(), sent.clone()),
                (sent.clone(), Vec::new()),
                "{tool:?}"
            );
            let shown = refusal(tool, &sent).expect("refused");
            assert!(
                shown.contains(&format!("'{field}' is a request field"))
                    || (tool == ToolId::GraphBuild && shown.contains("exceeds the maximum of 1")),
                "{tool:?}: {shown}"
            );
        }
    }
}

/// Whether an object a row field of `tool` holds declares `word`: sent in
/// the row, it is a declared field in another place (`misplaced`).
fn object_declares(tool: ToolId, word: &str) -> bool {
    use crate::contracts::schema_facts::{item_schemas, property_names, property_schemas};
    let query = &crate::contracts::tool_contract(tool).expect("contract")["querySchema"];
    let defs = &query["$defs"];
    property_names(query, defs)
        .into_iter()
        .flat_map(|owner| property_schemas(query, defs, owner))
        .flat_map(|schema| std::iter::once(schema).chain(item_schemas(schema, defs)))
        .any(|schema| property_names(schema, defs).contains(word))
}

/// An undeclared field is never read as another: the row stays as sent and
/// is refused in one line that names the field sent and a declared field of
/// that tool to use, or lists the declared fields. Another tool's word for a
/// field ([`FOREIGN_WORDS`](crate::contracts::foreign_words::FOREIGN_WORDS)),
/// sent in place of that field, names it on a tool that declares it, and
/// every pair of the table is used by some tool.
#[test]
fn an_undeclared_field_is_refused_naming_a_declared_one() {
    use crate::contracts::foreign_words::FOREIGN_WORDS;
    let used = on_each_tool(
        examples(),
        |(tool, _)| *tool,
        |rows| {
            let mut used: Vec<&str> = Vec::new();
            for (tool, row) in rows {
                let foreign = FOREIGN_WORDS.iter().map(|(word, meant)| (*word, *meant));
                for (word, meant) in foreign.chain([("zzNothingNear", &[][..])]) {
                    if crate::contracts::query_declares(tool, word) || object_declares(tool, word) {
                        continue;
                    }
                    // The word beside the row's fields, and in place of each field
                    // it may mean.
                    let mut sent = vec![with(&row, word, json!("x"))];
                    for field in meant.iter().filter(|field| row.get(**field).is_some()) {
                        let mut replaced = row.as_object().expect("a row").clone();
                        let value = replaced.remove(*field).expect("held");
                        replaced.insert(word.to_owned(), value);
                        sent.push(Value::Object(replaced));
                    }
                    for sent in sent.iter().map(request) {
                        assert_eq!(
                            normalized_readings(tool.as_str(), sent.clone()),
                            (sent.clone(), Vec::new()),
                            "{tool:?} {word}"
                        );
                        let shown = refusal(tool, &sent).expect("refused");
                        let Some(line) = shown
                            .lines()
                            .find(|line| line.contains(&format!("'{word}'")))
                        else {
                            panic!("{tool:?} {word} is not named: {shown}");
                        };
                        let Some((_, named)) = line.split_once("; use ") else {
                            assert!(
                                line.contains("Allowed fields: ")
                                    || line.contains(" is a field of "),
                                "{tool:?} {word} names no declared field: {shown}"
                            );
                            continue;
                        };
                        let named: Vec<&str> = named.split('\'').skip(1).step_by(2).collect();
                        assert!(!named.is_empty(), "{shown}");
                        for name in &named {
                            assert!(
                                crate::contracts::query_declares(tool, name),
                                "{tool:?} {word}: `{name}` is not declared: {shown}"
                            );
                        }
                        if meant.contains(&named[0]) && !used.contains(&word) {
                            used.push(word);
                        }
                    }
                }
            }
            used
        },
    )
    .concat();
    for (word, _) in FOREIGN_WORDS {
        assert!(used.contains(word), "no tool is told what `{word}` means");
    }
}

/// A value of the same JSON kind that differs from `value`.
fn differs(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(format!("{text}-other")),
        Value::Number(number) => serde_json::json!(number.as_f64().unwrap_or_default() + 1.0),
        Value::Bool(flag) => Value::Bool(!flag),
        Value::Array(items) if items.is_empty() => serde_json::json!([null]),
        Value::Array(_) => serde_json::json!([]),
        Value::Object(_) => serde_json::json!({"other": true}),
        Value::Null => serde_json::json!(true),
    }
}

/// A field sent in the row that belongs inside an object field is refused
/// with a hint naming that object in a form it accepts: with every member
/// the object requires, whatever its form (`sort:{"by":…,"order":…}`, not
/// `sort:{"order":…}`, which lacks the `by` a sort requires). Held for every
/// row field whose object requires a member, on each example.
#[test]
fn a_misplaced_members_hint_names_the_members_its_object_requires() {
    use crate::contracts::schema_facts::{always_required, property_names, property_schemas};
    let mut hinted: Vec<(ToolId, String)> = Vec::new();
    for (tool, row) in examples() {
        let contract = crate::contracts::tool_contract(tool).expect("contract");
        let query = &contract["querySchema"];
        let defs = &query["$defs"];
        let row_fields = property_names(query, defs);
        for owner in &row_fields {
            let schemas = property_schemas(query, defs, owner);
            let Some((first, rest)) = schemas.split_first() else {
                continue;
            };
            let required: Vec<&str> = always_required(first, defs)
                .into_iter()
                .filter(|name| {
                    rest.iter()
                        .all(|other| always_required(other, defs).contains(name))
                })
                .collect();
            if required.is_empty() {
                continue;
            }
            let members: Vec<&str> = schemas
                .iter()
                .flat_map(|schema| property_names(schema, defs))
                .filter(|member| !row_fields.contains(member) && !required.contains(member))
                .collect();
            for member in members {
                let sent = request(&with(&row, member, json!("x")));
                let shown = refusal(tool, &sent).expect("refused");
                let Some(form) = shown
                    .lines()
                    .filter(|line| line.contains(&format!("'{member}' is a field of")))
                    .find_map(|line| line.split_once(&format!("{owner}:{{")))
                    .and_then(|(_, form)| form.split_once('}'))
                    .map(|(form, _)| form)
                else {
                    continue;
                };
                for name in required.iter().chain([&member]) {
                    assert!(
                        form.contains(&format!("\"{name}\":…")),
                        "{tool:?} {member}: the hint lacks `{owner}.{name}`: {shown}"
                    );
                }
                let at = (tool, format!("{owner}.{member}"));
                if !hinted.contains(&at) {
                    hinted.push(at);
                }
            }
        }
    }
    // `sort.by` has a default now, so a misplaced `order` needs no sibling.
    assert!(
        !hinted.is_empty(),
        "a misplaced member is hinted: {hinted:?}"
    );
}

/// A member of an object field sent at the row's top level that is not read
/// in its place is refused with the form it belongs in, and the first message
/// pins that hint.
#[test]
fn a_misplaced_member_is_hinted_with_its_form() {
    let sent = request(&json!({"operation": "files", "path": ".", "order": "desc"}));
    let shown = refusal(ToolId::StructureSearch, &sent).expect("refused");
    assert_eq!(
        shown,
        "'order' is a field of sort, not of queries[0]: send sort:{\"order\":…}."
    );
}

/// One field, one validation (D1, 2026-12-16): a clasify source's query is
/// read as its own tool reads the same row, so `ranges` sent as a text
/// holding its array is that array both in a direct ghGetFileContent call
/// and as a source, a `resources` entry or an asset's source; the reading is
/// silent in both. A query the tool would read with a stated reading, or by
/// adding or dropping a field, stays as sent, and the billed row is refused
/// for it as before.
#[test]
fn a_source_query_reads_as_its_own_tool_reads_it() {
    let ranges = json!([{"startLine": 516, "endLine": 722}, {"startLine": 786, "endLine": 900}]);
    let query = json!({"owner": "langchain-ai", "repo": "langchainjs",
        "path": "libs/langchain/src/agents/ReactAgent.ts", "ranges": ranges.to_string()});
    let (direct, said) = normalized_input("ghGetFileContent", json!({"queries": [query.clone()]}));
    assert_eq!(direct["queries"][0]["ranges"], ranges, "{direct}");
    assert!(said.is_empty(), "{said:?}");
    let source = json!({"tool": "ghGetFileContent", "query": query});
    let question = json!({"q": {"type": "noul", "instructions": "The part adds a node."}});
    let rows = [
        json!({"operation": "evaluate", "source": source, "questions": question}),
        json!({"operation": "evaluate", "resources": {"a": source}, "questions": question}),
    ];
    for row in rows {
        let (billed, notes) = normalized_readings("clasify", json!({"queries": [row.clone()]}));
        let read = billed["queries"][0]
            .get("source")
            .unwrap_or(&billed["queries"][0]["resources"]["a"]);
        assert_eq!(read["query"], direct["queries"][0], "{billed}");
        assert!(notes.is_empty(), "{notes:?}");
        assert!(refusal(ToolId::Clasify, &billed).is_none(), "{billed}");
    }
    // A field the source does not take is neither read nor dropped.
    let mut wider = source.clone();
    wider["query"]["matchString"] = json!(["StateGraph"]);
    let row =
        json!({"queries": [{"operation": "evaluate", "source": wider, "questions": question}]});
    let (billed, _) = normalized_readings("clasify", row.clone());
    assert_eq!(
        billed["queries"][0]["source"]["query"]["matchString"],
        json!(["StateGraph"])
    );
    assert!(refusal(ToolId::Clasify, &billed).is_some());
}
