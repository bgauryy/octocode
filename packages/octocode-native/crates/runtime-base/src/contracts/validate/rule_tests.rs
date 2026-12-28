//! The one rule every repair example keeps, over every tool: it runs, it
//! holds what the caller sent, it adds only what the call cannot run
//! without, and it never shows a stand-in where the caller sent a value. A
//! field or value a refusal names is one the tool takes.
use super::messages::core_examples;
use super::sample::placeholder;
use crate::contracts::foreign_words::FOREIGN_WORDS;
use crate::contracts::{ContractValidationError, format_input_error, prepare_rows};
use crate::id::ToolId;
use serde_json::{Map, Value, json};

/// Why `tool` refuses the one `row`; `None` when it runs.
fn refusal(tool: &str, row: &Value) -> Option<ContractValidationError> {
    match prepare_rows(tool, json!({"queries": [row]})) {
        Err(error) => Some(error),
        Ok(rows) => rows.into_iter().find_map(Result::err),
    }
}

/// The lines `tool` refuses `row` with; `None` when it runs.
fn refused(tool: &str, row: &Value) -> Option<Vec<String>> {
    let error = refusal(tool, row)?;
    let envelope = format_input_error(tool, &error, &json!({"queries": [row]}));
    Some(
        std::iter::once(&envelope["error"])
            .chain(envelope["details"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}

/// The row of the example in `lines`.
fn example(lines: &[String]) -> Option<Map<String, Value>> {
    let request: Value = lines
        .iter()
        .find_map(|line| line.strip_prefix("Example: "))
        .map(|line| serde_json::from_str(line).expect("a request"))?;
    request["queries"][0].as_object().cloned()
}

/// The example `tool` answers the refused `row` with, if any.
fn shown(tool: &str, row: &Value) -> Option<Value> {
    let lines = refused(tool, row).unwrap_or_else(|| panic!("{tool} refuses {row}"));
    example(&lines).map(Value::Object)
}

/// The fields of `row` an issue of its refusal names.
fn faulted(tool: &str, row: &Value) -> Vec<String> {
    refusal(tool, row)
        .into_iter()
        .flat_map(|error| error.issues)
        .filter_map(|issue| issue.path.get(2).cloned())
        .collect()
}

/// `value` as text a placeholder would be.
fn is_stand_in(field: &str, value: &Value) -> bool {
    placeholder(field, value).as_ref() == Some(value)
}

/// Checks the rule for the example of one refused `row`.
fn assert_rule(tool: &str, row: &Value) {
    let Some(lines) = refused(tool, row) else {
        return;
    };
    let Some(shown) = example(&lines) else {
        return;
    };
    let case = || {
        format!(
            "{tool}: {row}\n  shown {}\n  {lines:#?}",
            Value::Object(shown.clone())
        )
    };
    assert!(
        refused(tool, &Value::Object(shown.clone())).is_none(),
        "it runs: {}",
        case()
    );
    let sent = row.as_object().expect("a row");
    let at_fault = faulted(tool, row);
    for (field, value) in sent {
        assert!(
            !shown
                .get(field)
                .is_some_and(|held| is_stand_in(field, held)),
            "a stand-in for the {field} sent: {}",
            case()
        );
        if !at_fault.contains(field) && field != "operation" {
            assert_eq!(shown.get(field), Some(value), "{field}: {}", case());
        }
    }
    for field in shown.keys().filter(|field| !sent.contains_key(*field)) {
        let mut without = shown.clone();
        without.shift_remove(field);
        // A field the tool calls by another name than the caller did holds
        // what the caller sent.
        let held = |value: &Value| {
            sent.values().any(|sent| {
                value
                    .to_string()
                    .contains(sent.to_string().trim_matches('"'))
            })
        };
        assert!(
            refused(tool, &Value::Object(without)).is_some() || held(&shown[field]),
            "{field} was not asked for: {}",
            case()
        );
    }
}

/// Each tool's own examples, refused for one thing at a time: a field no
/// tool has, each field with a value it cannot take, and each field left
/// out beside an unknown one.
#[test]
fn every_example_keeps_the_call_and_adds_only_what_it_needs() {
    let mut shown = 0;
    for tool in ToolId::ALL {
        let tool = tool.as_str();
        for core in core_examples(tool) {
            let mut rows = vec![core.clone()];
            for field in core.as_object().expect("a row").keys() {
                for refused in [json!("\u{1}"), json!({"noSuchField": "x"}), json!([[]])] {
                    let mut row = core.clone();
                    row[field] = refused;
                    rows.push(row);
                }
                let mut row = core.clone();
                row.as_object_mut().expect("a row").shift_remove(field);
                rows.push(row);
            }
            for mut row in rows {
                assert_rule(tool, &row);
                row["noSuchField"] = json!("x");
                assert_rule(tool, &row);
                shown += usize::from(refused(tool, &row).is_some_and(|l| example(&l).is_some()));
            }
        }
    }
    assert!(shown > 0, "some refusal shows an example");
}

/// A value sent in a form the field does not take is shown in the one it
/// does, a field the row's form lacks under the one that asks the same, and
/// a word for a value as that value.
#[test]
fn an_example_holds_what_the_caller_sent_where_the_tool_takes_it() {
    let pull = |field: &str, value: Value| {
        let mut row =
            json!({"operation": "pullRequest", "owner": "cli", "repo": "cli", "number": 9208});
        row[field] = value;
        row
    };
    let resolve = |ecosystem: &str, name: &str| json!({"operation": "resolve", "ecosystem": ecosystem, "packageName": name});
    let package = |ecosystem: &str, name: &str| json!({"operation": "package", "ecosystem": ecosystem, "packageName": name});
    let lsp = |operation: &str| json!({"operation": operation, "path": "a.ts", "symbolName": "x"});
    let symbols = |field: &str, value: Value| {
        let mut row = json!({"operation": "symbols", "path": "src"});
        row[field] = value;
        row
    };
    let rule = json!({"pattern": "f($A)"});
    for (tool, sent, expected) in [
        // H6
        (
            "ghGetHistoryItem",
            pull("path", json!("git/client.go")),
            pull("include", json!(["git/client.go"])),
        ),
        (
            "ghGetHistoryItem",
            pull("file", json!(["git/client.go"])),
            pull("include", json!(["git/client.go"])),
        ),
        (
            "ghGetHistoryItem",
            pull("files", json!(["a.go", "b.go"])),
            pull("include", json!(["a.go", "b.go"])),
        ),
        // L12
        ("lspSearch", lsp("findReferences"), lsp("references")),
        ("lspSearch", lsp("goToDefinition"), lsp("definition")),
        ("lspSearch", lsp("incomingCalls"), lsp("callers")),
        // ART-6
        (
            "artifactSearch",
            resolve("gem", "rack"),
            resolve("rubygems", "rack"),
        ),
        (
            "artifactSearch",
            resolve("golang", "golang.org/x/net"),
            resolve("go", "golang.org/x/net"),
        ),
        (
            "artifactSearch",
            resolve("rust", "serde"),
            resolve("crates", "serde"),
        ),
        // SEC-9
        (
            "securityCheck",
            package("rust", "time"),
            package("crates", "time"),
        ),
        (
            "securityCheck",
            package("actions", "actions/checkout"),
            package("GitHub Actions", "actions/checkout"),
        ),
        // ART-5: what it resolves without a version is the newest.
        (
            "artifactSearch",
            json!({"operation": "resolve", "ecosystem": "go", "packageName": "golang.org/x/net", "version": ">=0.7"}),
            resolve("go", "golang.org/x/net"),
        ),
        (
            "artifactSearch",
            json!({"operation": "resolve", "ecosystem": "nuget", "packageName": "Newtonsoft.Json", "version": "[12.0,13.0)"}),
            resolve("nuget", "Newtonsoft.Json"),
        ),
        // GR-5
        (
            "ghSearchRepo",
            json!({"operation": "search", "owner": "cli", "sort": {"by": "updatedAt"}}),
            json!({"operation": "search", "owner": "cli", "sort": {"by": "pushedAt"}}),
        ),
        (
            "ghSearchRepo",
            json!({"operation": "search", "owner": "cli", "sort": {"by": "zzz"}}),
            json!({"operation": "search", "owner": "cli"}),
        ),
        // GR-6
        (
            "ghSearchCode",
            json!({"matchString": ["func New.*Root"], "owner": "cli", "repo": "cli", "regexEngine": "rust"}),
            json!({"matchString": ["func New.*Root"], "owner": "cli", "repo": "cli"}),
        ),
        // S5
        (
            "structureSearch",
            json!({"operation": "match", "path": "src", "rule": rule, "nameRegex": "sem"}),
            json!({"operation": "match", "path": "src", "rule": rule, "include": ["*sem*"]}),
        ),
        (
            "structureSearch",
            symbols("nameRegex", json!(r"^sem.*\.rs$")),
            symbols("include", json!(["sem*.rs"])),
        ),
        (
            "structureSearch",
            symbols("name", json!("Semaphore")),
            symbols("symbolFilter", json!({"terms": ["Semaphore"]})),
        ),
        (
            "structureSearch",
            symbols("symbolFilter", json!(["Semaphore"])),
            symbols("symbolFilter", json!({"terms": ["Semaphore"]})),
        ),
        (
            "structureSearch",
            symbols("symbolFilter", json!("Semaphore")),
            symbols("symbolFilter", json!({"terms": ["Semaphore"]})),
        ),
        (
            "structureSearch",
            json!({"operation": "files", "path": "src", "sort": {"by": "size"}}),
            json!({"operation": "files", "path": "src", "sort": {"by": "bytes"}}),
        ),
        (
            "structureSearch",
            json!({"operation": "files", "path": "src", "name": "*.rs"}),
            json!({"operation": "files", "path": "src", "include": ["*.rs"]}),
        ),
    ] {
        assert_eq!(shown(tool, &sent), Some(expected), "{tool}: {sent}");
    }
}

/// Where no reading of a value the caller sent asks the same question, an
/// example would ask another: none is shown.
#[test]
fn a_call_whose_question_would_change_gets_no_example() {
    let files = |field: &str, value: Value| {
        let mut row = json!({"operation": "files", "path": "src"});
        row[field] = value;
        row
    };
    let history = |operation: &str, filters: Value| json!({"operation": operation, "owner": "a", "repo": "b", "filters": filters});
    for (tool, row) in [
        // A selector nothing is near.
        (
            "lspSearch",
            json!({"operation": "rename", "path": "a.ts", "symbolName": "x"}),
        ),
        (
            "artifactSearch",
            json!({"operation": "resolve", "ecosystem": "zzz", "packageName": "serde"}),
        ),
        // A required value no reading repairs.
        (
            "ghGetFileContent",
            json!({"owner": "a b", "repo": "b", "path": "c"}),
        ),
        (
            "artifactSearch",
            json!({"operation": "resolve", "ecosystem": "maven", "packageName": "log4j-core"}),
        ),
        // A filter: without it the call lists everything.
        (
            "ghSearchRepo",
            json!({"operation": "search", "owner": "cli", "stars": 10}),
        ),
        (
            "ghSearchCode",
            json!({"matchString": ["x"], "owner": "cli", "path": "pkg/*.go"}),
        ),
        ("structureSearch", files("modifiedAt", json!("P1D"))),
        (
            "structureSearch",
            files("modifiedAt", json!({"after": "yesterday"})),
        ),
        ("structureSearch", files("permissions", json!("rwxr-xr-x"))),
        (
            "structureSearch",
            json!({"operation": "match", "path": "src", "rule": {"pattern": "f($A)"}, "nameRegex": "(a|b)+"}),
        ),
        (
            "ghSearchHistory",
            history("pullRequest", json!({"createdAt": "last week"})),
        ),
        (
            "ghSearchHistory",
            history("issue", json!({"state": "merged"})),
        ),
    ] {
        assert_eq!(shown(tool, &row), None, "{tool}: {row}");
    }
}

/// Every `use '<field>'` names a field the row's own operation takes: with
/// it sent instead, the row is refused for its value at most, never for a
/// field the form does not have.
#[test]
fn a_field_a_refusal_names_is_one_the_row_takes() {
    let mut named = 0;
    for tool in ToolId::ALL {
        let tool = tool.as_str();
        for core in core_examples(tool) {
            for (word, _) in FOREIGN_WORDS {
                if core.get(word).is_some() {
                    continue;
                }
                for value in [json!("*.rs"), json!(["a.rs"])] {
                    let mut row = core.clone();
                    row[*word] = value;
                    let Some(lines) = refused(tool, &row) else {
                        continue;
                    };
                    let Some(field) = lines[0]
                        .split_once("; use '")
                        .and_then(|(_, after)| after.split_once("'."))
                        .map(|(field, _)| field)
                        .filter(|field| !field.contains('\''))
                    else {
                        continue;
                    };
                    named += 1;
                    let fields = row.as_object_mut().expect("a row");
                    let value = fields.shift_remove(*word).expect("the word");
                    fields.insert(field.to_owned(), value);
                    let unknown = refusal(tool, &row).is_some_and(|error| {
                        error.issues.iter().any(|issue| {
                            issue.rule_id == "schema.unknown-field"
                                && issue.path.last().is_some_and(|at| at == field)
                        })
                    });
                    assert!(!unknown, "{tool}: {word} → {field}: {lines:?}");
                }
            }
        }
    }
    assert!(named > 0, "some word names a field");
}

/// Every `use "<value>"` names a value the field takes.
#[test]
fn a_value_a_refusal_names_is_one_the_field_takes() {
    let mut words = [
        "findReferences",
        "goToDefinition",
        "size",
        "updated",
        "updatedAt",
        "modified",
        "merged",
        "files",
        "file",
        "tags",
        "refs",
        "pr",
        "pulls",
        "issues",
        "rust",
        "git",
    ]
    .map(str::to_owned)
    .to_vec();
    let contract = crate::contracts::security::security_contract().expect("security block");
    words.extend(contract.ecosystems.purl_types.keys().cloned());
    words.extend(contract.ecosystems.github_ecosystems.keys().cloned());
    let mut named = 0;
    for tool in ToolId::ALL {
        let tool = tool.as_str();
        for core in core_examples(tool) {
            for path in text_paths(&core) {
                // A field of listed values refuses a word none of them is near.
                let refuses = |row: &Value| {
                    refusal(tool, row).is_some_and(|error| {
                        error.issues.iter().any(|issue| {
                            issue.rule_id == "schema.enum"
                                && crate::json_pointer::of(&issue.path[2..]) == path
                        })
                    })
                };
                let mut far = core.clone();
                *far.pointer_mut(&path).expect("a value") = json!("zzqxzzqx");
                if !refuses(&far) {
                    continue;
                }
                for word in &words {
                    let mut row = core.clone();
                    *row.pointer_mut(&path).expect("a value") = json!(word);
                    let Some(lines) = refused(tool, &row) else {
                        continue;
                    };
                    let Some(value) = lines
                        .iter()
                        .find_map(|line| line.split_once("; use \"")?.1.split_once("\"; allowed"))
                        .map(|(value, _)| value)
                        .filter(|value| !value.contains('"'))
                    else {
                        continue;
                    };
                    named += 1;
                    *row.pointer_mut(&path).expect("a value") = json!(value);
                    assert!(!refuses(&row), "{tool} {path}: {word} → {value}: {lines:?}");
                }
            }
        }
    }
    assert!(named > 0, "some word names a value");
}

/// The pointers of the texts in `value`.
fn text_paths(value: &Value) -> Vec<String> {
    fn walk(value: &Value, at: &str, found: &mut Vec<String>) {
        match value {
            Value::String(_) => found.push(at.to_owned()),
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    walk(item, &format!("{at}/{index}"), found);
                }
            }
            Value::Object(fields) => {
                for (name, item) in fields {
                    let name = name.replace('~', "~0").replace('/', "~1");
                    walk(item, &format!("{at}/{name}"), found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(value, "", &mut found);
    found
}
