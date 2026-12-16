//! The hoist stage: each form on its own (holders, omitted values, the
//! batch), then the invariants every hoisted response keeps (VC4): every
//! emitted call runs unchanged, every cited value reads back by the one
//! reading rule, and a page of a hoisted response reads alone.
use super::pattern::Pattern;
use super::plan::{Batch, Holder, Keyed, Omit, Piece, Plan, When};
use super::*;
use serde_json::{Value, json};

mod batch;
mod holder;
mod invariants;
mod omit;
mod secrets;

/// A plan for tests: the entries given, nothing else.
fn plan(omit: Vec<Omit>, holders: Vec<Holder>, batch: Batch) -> Plan {
    Plan {
        omit,
        holders,
        batch,
        ..Plan::default()
    }
}

fn holder(at: &str, fields: &[&str], after: &[&str]) -> Holder {
    Holder {
        at: Pattern::parse(at),
        fields: fields.iter().map(|field| (*field).to_owned()).collect(),
        after: after.iter().map(|field| (*field).to_owned()).collect(),
    }
}

fn omitted(at: &str, when: When) -> Omit {
    Omit {
        at: Pattern::parse(at),
        when,
    }
}

/// The value at `path` of result row `row`'s `data` as a reader recovers it
/// from a hoisted `envelope` by the one reading rule: the item's own, else
/// the value its omission rule derives, else its nearest holder's (out to
/// `data`), else the envelope's `shared.data`.
fn recovered(plan: &Plan, envelope: &Value, row: usize, path: &[String]) -> Option<Value> {
    let data = &envelope["results"][row]["data"];
    if let Some(value) = data.pointer(&crate::json_pointer::of(path)) {
        return Some(value.clone());
    }
    // A hit the stage wrote as a hit string reads back from it.
    if let Some(at) = path.iter().position(|step| step == "matches")
        && path.len() > at + 2
        && let Some(Value::String(text)) = data.pointer(&crate::json_pointer::of(&path[..at + 2]))
        && let Some(value) = crate::response::symbol_outline::hit_row(text).and_then(|hit| {
            hit.pointer(&crate::json_pointer::of(&path[at + 2..]))
                .cloned()
        })
    {
        return Some(value);
    }
    for entry in &plan.omit {
        let Some(bound) = bound_by(&entry.at, path) else {
            continue;
        };
        let source = |pattern: &Pattern| recovered(plan, envelope, row, &pattern.bind(&bound)?);
        let derived = match &entry.when {
            When::Const(value) => Some(value.clone()),
            When::Equals(pattern) => source(pattern),
            When::CountOf(pattern) => source(pattern)?
                .as_array()
                .map(|items| Value::from(items.len())),
            When::Template(pieces) => pieces
                .iter()
                .map(|piece| match piece {
                    Piece::Text(text) => Some(text.clone()),
                    Piece::Field(pattern) => source(pattern)?.as_str().map(str::to_owned),
                })
                .collect::<Option<String>>()
                .map(Value::String),
        };
        if derived.is_some() {
            return derived;
        }
    }
    let (field, parent) = path.split_last()?;
    let mut holder = parent.to_vec();
    while !holder.is_empty() {
        holder.pop();
        let mut at = holder.clone();
        at.push(field.clone());
        if let Some(value) = data.pointer(&crate::json_pointer::of(&at)) {
            return Some(value.clone());
        }
    }
    envelope
        .pointer(&format!("/shared/data{}", crate::json_pointer::of(path)))
        .cloned()
}

/// The token each `*` of `pattern` takes to name `path`, or `None` when the
/// pattern does not name it.
fn bound_by(pattern: &Pattern, path: &[String]) -> Option<Vec<String>> {
    if pattern.tokens().len() != path.len() {
        return None;
    }
    let mut bound = Vec::new();
    for (token, step) in pattern.tokens().iter().zip(path) {
        if token == "*" {
            bound.push(step.clone());
        } else if token != step {
            return None;
        }
    }
    Some(bound)
}

/// Every leaf of `value` outside the calls it offers, as a path.
fn leaves(value: &Value) -> Vec<Vec<String>> {
    fn walk(value: &Value, path: &mut Vec<String>, found: &mut Vec<Vec<String>>) {
        match value {
            Value::Object(object) if super::pattern::is_call(object) => {}
            Value::Object(object) => {
                for (key, child) in object {
                    if matches!(key.as_str(), "next" | "related") {
                        continue;
                    }
                    path.push(key.clone());
                    walk(child, path, found);
                    path.pop();
                }
            }
            Value::Array(items) => {
                for (index, child) in items.iter().enumerate() {
                    path.push(index.to_string());
                    walk(child, path, found);
                    path.pop();
                }
            }
            _ => found.push(path.clone()),
        }
    }
    let mut found = Vec::new();
    walk(value, &mut Vec::new(), &mut found);
    found
}

/// Asserts every leaf of every row of `original` reads back from `hoisted`.
fn assert_recovers(plan: &Plan, original: &Value, hoisted: &Value) {
    for (row, result) in original["results"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        for path in leaves(&result["data"]) {
            if matches!(path[0].as_str(), "hints" | "warnings") {
                continue;
            }
            assert_eq!(
                recovered(plan, hoisted, row, &path).as_ref(),
                result["data"].pointer(&crate::json_pointer::of(&path)),
                "row {row} {}: {hoisted}",
                crate::json_pointer::of(&path)
            );
        }
        // A row's notes are its own and the envelope's: warnings hold for
        // every row, hints for every empty or failed row.
        for (key, applies) in [
            ("warnings", true),
            (
                "hints",
                matches!(
                    result["status"].as_str(),
                    Some("error" | "empty" | "outOfRange")
                ),
            ),
        ] {
            let held = |value: &Value| value.as_array().cloned().unwrap_or_default();
            let mut read = held(&hoisted["results"][row]["data"][key]);
            if applies {
                read.extend(held(&hoisted[key]));
            }
            for note in held(&result["data"][key]) {
                assert!(read.contains(&note), "row {row} {key} {note}: {hoisted}");
            }
        }
    }
}

/// Every executable call under `value`, with its path: what a reader runs.
fn calls(value: &Value) -> Vec<Value> {
    let mut found = Vec::new();
    fn walk(value: &Value, found: &mut Vec<Value>) {
        match value {
            Value::Object(object) if super::pattern::is_call(object) => found.push(value.clone()),
            Value::Object(object) => object.values().for_each(|child| walk(child, found)),
            Value::Array(items) => items.iter().for_each(|child| walk(child, found)),
            _ => {}
        }
    }
    walk(value, &mut found);
    found
}

/// [`apply`] with a test `plan` and `declared` page context.
fn hoisted(plan: &Plan, envelope: &Value, declared: &dyn Fn(&str) -> Option<PageContext>) -> Value {
    let mut envelope = envelope.clone();
    for row in envelope["results"].as_array_mut().into_iter().flatten() {
        if let Some(data) = row.get_mut("data") {
            super::omit::apply(&plan.omit, data);
            super::omit::through(&plan.refs, &plan.omit, data);
            super::holder::apply(&plan.holders, data, declared);
            super::outline::apply(&plan.outline, data);
        }
    }
    super::batch::apply(&plan.batch, &mut envelope);
    envelope
}

use crate::contracts::output_fields::PageContext;

/// Page context that lets every item omit any field and declares each on
/// every holder: the tests' plans decide what moves.
fn optional(_: &str) -> Option<PageContext> {
    Some(PageContext::Optional)
}

#[test]
fn every_tool_reads_its_plan_from_the_embedded_contract() {
    for tool in ToolId::ALL {
        let plan = plan::of(tool);
        for holder in &plan.holders {
            assert!(!holder.fields.is_empty(), "{tool}: an empty holder group");
        }
        for group in &plan.batch.keyed {
            assert!(group.by.starts_with("/data/"), "{tool}: {}", group.by);
        }
    }
    // Today's contract states identity once on GitHub listings and graph
    // traversals, and keys graph snapshot facts.
    assert!(!plan::of(ToolId::GhSearchCode).holders.is_empty());
    assert!(!plan::of(ToolId::GraphQuery).batch.keyed.is_empty());
    assert!(plan::of(ToolId::LocalFetch).holders.is_empty());
}

/// A unit fixture's own [`Keyed`] group, for the batch tests.
fn keyed_group(by: &str, fields: &[&str]) -> Keyed {
    Keyed {
        by: by.to_owned(),
        fields: fields.iter().map(|field| (*field).to_owned()).collect(),
    }
}

/// A batch that repeats a query states each repeated row exactly as it
/// states that row alone: rows equal apart from their own calls read the
/// first one's statement and keep their own `next`, and the envelope is,
/// as text, the one stating every row on its own.
#[test]
fn repeated_rows_are_stated_as_each_alone() {
    let tool = ToolId::StructureSearch;
    let row = |path: &str, handle: &str| {
        json!({"index": 0, "data": {"files": [{"path": path, "symbols": [
            {"line": 3, "kind": "function", "symbolName": "run", "end": 9},
            {"line": 12, "kind": "struct", "symbolName": "Plan", "end": 20, "members": [
                {"line": 13, "kind": "field", "symbolName": "omit"}
            ]}
        ]}], "next": {"nextPage": {"kind": "continue", "tool": "structureSearch", "input": {"cursor": handle}}}}})
    };
    let mut rows = vec![
        row("a.rs", "h0"),
        row("b.rs", "h1"),
        row("a.rs", "h2"),
        row("a.rs", "h3"),
    ];
    for (index, row) in rows.iter_mut().enumerate() {
        row["index"] = json!(index);
    }
    let mut hoisted = json!({ "results": rows.clone() });
    apply(tool, &mut hoisted);
    let mut alone = json!({ "results": rows });
    let tool_plan = super::plan::of(tool);
    assert!(!tool_plan.names_calls());
    for row in alone["results"].as_array_mut().unwrap() {
        state_row(tool, tool_plan, &mut row["data"]);
    }
    super::batch::apply(&tool_plan.batch, &mut alone);
    assert_eq!(hoisted.to_string(), alone.to_string());
    assert_eq!(
        hoisted["results"][2]["data"]["next"]["nextPage"]["input"]["cursor"],
        "h2"
    );
    assert_eq!(
        hoisted["results"][0]["data"]["files"],
        hoisted["results"][3]["data"]["files"]
    );
}

/// Rows are matched as executed, member order included, before any is
/// stated; calls differ only where the plan reads none.
#[test]
fn rows_are_compared_as_executed_text() {
    let rows = vec![
        json!({"data": {"n": 1, "next": {"a": 1}}}),
        json!({"data": {"n": 2}}),
        json!({"data": {"n": 1, "next": {"a": 2}}}),
        json!({"status": "error"}),
        json!({"data": {"n": 2}}),
        json!({"data": {"x": {"a": 1, "b": 2}}}),
        serde_json::from_str(r#"{"data": {"x": {"b": 2, "a": 1}}}"#).unwrap(),
        json!({"data": {"next": {"a": 1}, "n": 1}}),
    ];
    assert_eq!(
        same_data(&rows, true),
        vec![None, None, Some(0), None, Some(1), None, None, None]
    );
    assert_eq!(
        same_data(&rows, false),
        vec![None, None, None, None, Some(1), None, None, None]
    );
}

/// A hit on its declaration's own line names nothing a reader lacks: the
/// declaration row states that line, so the hit leaves its `declares` tag
/// out; a hit inside a declaration keeps `in`, and one that declares a
/// declaration on another line keeps `declares`.
#[test]
fn a_hit_on_its_declarations_line_leaves_declares_out() {
    let mut data = json!({"files": [{
        "path": "src/key_order.rs",
        "declarations": [
            {"symbolName": "reorder", "kind": "function", "line": 254, "endLine": 274},
            {"symbolName": "Pass", "kind": "struct", "line": 160, "endLine": 164}
        ],
        "matches": [
            {"line": 254, "value": "fn reorder() {", "declaration": 0},
            {"line": 260, "value": "x", "enclosing": 0},
            {"line": 158, "value": "#[derive(Debug)]", "declaration": 1}
        ]
    }]});
    let data = data.as_object_mut().expect("data");
    apply_on(crate::id::ToolId::LocalSearch, data);
    assert_eq!(
        data["files"][0]["matches"],
        json!([
            "254:fn reorder() {",
            "260:x (in 0)",
            "158:#[derive(Debug)] (declares 1)"
        ]),
        "{data:?}"
    );
    assert_eq!(
        data["files"][0]["declarations"],
        json!(["254-274:function reorder", "160-164:struct Pass"]),
        "a declaration another hit names by index keeps its name"
    );
}

/// `in N` answers "which declaration is this hit in" in one step: only an
/// entry no hit names by index leaves its name to the hit that opens it.
/// A window several hits share says which declaration holds each by index or
/// not at all, so a declaration it opens keeps its name; a match over
/// several lines is one hit.
#[test]
fn only_an_entry_no_hit_refers_to_leaves_its_name_out() {
    let entries = |matches: serde_json::Value| {
        let mut data = json!({"files": [{
            "path": "src/a.rs",
            "declarations": [
                {"symbolName": "outer", "kind": "function", "line": 1, "endLine": 9},
                {"symbolName": "inner", "kind": "function", "line": 3, "endLine": 5}
            ],
            "matches": matches
        }]});
        let data = data.as_object_mut().expect("data");
        apply_on(crate::id::ToolId::LocalSearch, data);
        data["files"][0]["declarations"].clone()
    };
    let outer = json!({"line": 1, "value": "fn outer() {", "declaration": 0});
    let inner = json!({"line": 3, "value": "fn inner() {", "declaration": 1});
    assert_eq!(
        entries(json!([outer, inner])),
        json!(["1-9:function", "3-5:function"])
    );
    let mut held = inner.clone();
    held["enclosing"] = json!(0);
    assert_eq!(
        entries(json!([outer, held])),
        json!(["1-9:function outer", "3-5:function"]),
        "`in 0`"
    );
    assert_eq!(
        entries(
            json!([outer, {"line": 4, "value": "x", "enclosing": [0, 1], "matchedLines": [4, 7]}, inner])
        ),
        json!(["1-9:function outer", "3-5:function inner"]),
        "an index per hit line"
    );
    assert_eq!(
        entries(json!([{
            "line": 1, "value": "1:fn outer() {\n2:    x();", "declaration": 0, "matchedLines": [1, 2]
        }])),
        json!(["1-9:function outer", "3-5:function inner"]),
        "a window two hits share"
    );
    assert_eq!(
        entries(json!([{
            "line": 1, "endLine": 2, "value": "1:fn outer() {\n2:    x();", "declaration": 0
        }])),
        json!(["1-9:function", "3-5:function inner"]),
        "one match over two lines"
    );
}

/// An entry leaves its name to its hit only where the line itself says which
/// of its words is the declared one: the word its declaration head
/// introduces, or the only one it holds. A line that spells another
/// identifier the declaration could be keeps the entry's name.
#[test]
fn a_line_that_does_not_single_out_the_name_keeps_it() {
    let entry = |kind: &str, name: &str, line: &str| {
        let mut data = json!({"files": [{
            "path": "a",
            "declarations": [{"symbolName": name, "kind": kind, "line": 1, "endLine": 3}],
            "matches": [{"line": 1, "value": line, "declaration": 0}]
        }]});
        let data = data.as_object_mut().expect("data");
        apply_on(crate::id::ToolId::LocalSearch, data);
        assert_eq!(
            data["files"][0]["matches"],
            json!([format!("1:{line}")]),
            "{line}"
        );
        data["files"][0]["declarations"][0].clone()
    };
    for (kind, name, line) in [
        ("impl", "Config", "impl Display for Config {"),
        ("variable", "bar", "export { foo as bar };"),
        ("type", "Bar", "typedef struct Foo Bar;"),
        ("method", "other", "  other(inner: string) {}"),
        ("function", "main", "int main(void) {"),
    ] {
        assert_eq!(
            entry(kind, name, line),
            format!("1-3:{kind} {name}"),
            "{line}"
        );
    }
    for (kind, name, line) in [
        ("function", "merge", "pub(crate) fn merge<T>(a: T) -> T {"),
        (
            "class",
            "Merge",
            "export default class Merge extends Base {",
        ),
        ("method", "Merge", "func (r *T) Merge(x int) {"),
        ("impl", "Config", "impl Config {"),
        ("method", "inner", "  inner() {"),
        ("enumMember", "Red", "  Red,"),
        ("section", "Design notes", "## Design notes"),
        ("function", "größe_λ", "fn größe_λ() {"),
    ] {
        assert_eq!(entry(kind, name, line), format!("1-3:{kind}"), "{line}");
    }
}

/// A line that opens several declarations says by no kind which of them a hit
/// declares: the hit keeps `declares N` and the entry its name. The file
/// entry shows it by two entries on the line or two rows of it; a tool whose
/// line opens one the entry does not list says so with a one-item array,
/// published as the index.
#[test]
fn a_line_that_opens_several_declarations_keeps_the_index_and_the_name() {
    let stated = |tool, declarations: Value, matches: Value| {
        let mut data = json!({"files": [{
            "path": "a.ts", "declarations": declarations, "matches": matches
        }]});
        let data = data.as_object_mut().expect("data");
        apply_on(tool, data);
        data["files"][0].clone()
    };
    let alpha = json!({"symbolName": "alpha", "kind": "constant", "line": 1, "endLine": 1});
    let beta = json!({"symbolName": "beta", "kind": "constant", "line": 1, "endLine": 1});
    let line = "const alpha = 1, beta = 2;";
    for tool in [crate::id::ToolId::LocalSearch, crate::id::ToolId::LspSearch] {
        assert_eq!(
            stated(
                tool,
                json!([beta]),
                json!([{"line": 1, "value": line, "declaration": [0]}])
            ),
            json!({
                "path": "a.ts",
                "declarations": ["1:constant beta"],
                "matches": ["1:const alpha = 1, beta = 2; (declares 0)"]
            }),
            "{tool:?}: the line opens one the entry does not list"
        );
        assert_eq!(
            stated(
                tool,
                json!([alpha, beta]),
                json!([{"line": 1, "value": line, "enclosing": 0, "declaration": 1}])
            ),
            json!({
                "path": "a.ts",
                "declarations": ["1:constant alpha", "1:constant beta"],
                "matches": ["1:const alpha = 1, beta = 2; (in 0, declares 1)"]
            }),
            "{tool:?}: two entries on the line"
        );
        assert_eq!(
            stated(
                tool,
                json!([alpha]),
                json!([
                    {"line": 1, "column": 7, "value": "const alpha", "declaration": 0},
                    {"line": 1, "column": 900, "value": "needle()"}
                ])
            ),
            json!({
                "path": "a.ts",
                "declarations": ["1:constant alpha"],
                "matches": ["1:const alpha (declares 0, col 7)", "1:needle() (col 900)"]
            }),
            "{tool:?}: two rows of the line"
        );
    }
}

/// The rule is localSearch's alone: a lspSearch or structureSearch reader
/// is told no entry without a name, so each of theirs keeps it.
#[test]
fn the_other_hit_tools_keep_every_declaration_name() {
    for tool in [
        crate::id::ToolId::LspSearch,
        crate::id::ToolId::StructureSearch,
    ] {
        let mut data = json!({"files": [{
            "path": "src/a.rs",
            "declarations": [{"symbolName": "outer", "kind": "function", "line": 1, "endLine": 9}],
            "matches": [{"line": 1, "value": "fn outer() {", "declaration": 0}]
        }]});
        let data = data.as_object_mut().expect("data");
        apply_on(tool, data);
        assert_eq!(
            data["files"][0]["declarations"],
            json!(["1-9:function outer"]),
            "{tool:?}: {data:?}"
        );
        assert_eq!(
            data["files"][0]["matches"],
            json!(["1:fn outer() {"]),
            "{tool:?}: {data:?}"
        );
    }
}

/// A declaration a hit opens on its own line states only what that line
/// does not: its span and kind, and its name only when the hit's own line
/// does not spell it as a word (identifier characters, `_` and `$`
/// included, end a word). A hit declaring from another line (an attribute,
/// a decorator) keeps `declares` and the whole entry; so does a name only a
/// context row of the hit's window spells, and a hit whose text is not shown.
#[test]
fn a_self_declared_entry_leaves_out_the_name_its_line_spells() {
    let declaration = |name: &str, kind: &str, line: u64, end: u64| json!({"symbolName": name, "kind": kind, "line": line, "endLine": end});
    let mut data = json!({"files": [{
        "path": "src/a.ts",
        "declarations": [
            declaration("reorder", "function", 254, 274),
            declaration("Pass", "struct", 160, 164),
            declaration("get", "function", 300, 302),
            declaration("$get", "constant", 310, 310),
            declaration("helper", "function", 320, 330),
            declaration("anonymous", "function", 340, 344),
            declaration("term", "function", 350, 352)
        ],
        "matches": [
            {"line": 254, "value": "fn reorder() {", "declaration": 0},
            {"line": 158, "value": "#[derive(Debug)]", "declaration": 1},
            {"line": 300, "value": "function get_x() { return $get }", "declaration": 2},
            {"line": 310, "value": "const $get = 1;", "declaration": 3},
            {"line": 320, "value": "319-// helper below\n320:function other() {", "declaration": 4},
            {"line": 340, "value": "export default () => {", "declaration": 5},
            {"line": 350, "declaration": 6}
        ]
    }]});
    let data = data.as_object_mut().expect("data");
    apply_on(crate::id::ToolId::LocalSearch, data);
    assert_eq!(
        data["files"][0]["declarations"],
        json!([
            "254-274:function",
            "160-164:struct Pass",
            "300-302:function get",
            "310:constant",
            "320-330:function helper",
            "340-344:function anonymous",
            "350-352:function term"
        ]),
        "{data:?}"
    );
    assert_eq!(
        data["files"][0]["matches"][1],
        json!("158:#[derive(Debug)] (declares 1)"),
        "{data:?}"
    );
}
