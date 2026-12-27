//! The repair a refusal states is one that runs: for every declared field of
//! every tool, sent to each operation in each place it may be mistaken to go,
//! each change the first line offers, made, gives a call that is not refused
//! again.
use super::misplaced::{Form, all_forms};
use super::narrowing::{Place, on_tools, places};
use super::*;
use regex::{Captures, Regex};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// A call with one field out of place, and where that field sits.
struct Sent {
    call: Value,
    at: String,
    field: &'static str,
    value: Value,
}

/// `call` without what sits at `at`, and without an object that leaves empty.
fn without(call: &Value, at: &str) -> Value {
    let mut call = call.clone();
    let (holder, field) = at.rsplit_once('/').expect("a pointer");
    let Some(fields) = call.pointer_mut(holder).and_then(Value::as_object_mut) else {
        return call;
    };
    fields.shift_remove(field);
    if fields.is_empty() && holder.matches('/').count() > 2 {
        return without(&call, holder);
    }
    call
}

/// `call` with `field` set to `value` in every row.
fn in_rows(call: &Value, field: &str, value: &Value) -> Value {
    let mut call = call.clone();
    for row in call["queries"].as_array_mut().expect("rows") {
        row[field] = value.clone();
    }
    call
}

/// Reads a refusal's line by its words alone, and makes each change it
/// offers.
struct Reader<'a> {
    line: &'a str,
    sent: &'a Sent,
    /// The call without the field.
    plain: Value,
    /// One value of each field of the tool, and its forms' own rows.
    values: &'a BTreeMap<Place, Value>,
    forms: &'a [Form],
}

impl Reader<'_> {
    fn captures(&self, pattern: &str) -> Option<Captures<'_>> {
        static COMPILED: LazyLock<std::sync::Mutex<BTreeMap<String, Regex>>> =
            LazyLock::new(std::sync::Mutex::default);
        let pattern = COMPILED
            .lock()
            .expect("patterns")
            .entry(pattern.to_owned())
            .or_insert_with(|| Regex::new(pattern).expect("a pattern"))
            .clone();
        pattern.captures(self.line)
    }

    /// `call` with each of `fields`, a comma-separated list, added.
    fn added(&self, call: &Value, fields: &str) -> Value {
        let mut call = call.clone();
        for field in fields.split(", ").filter(|field| !field.is_empty()) {
            let row = call["queries"][0].clone();
            let (object, name) = match field.split_once('.') {
                Some((object, member)) => (Some(object), member),
                None => (None, field),
            };
            // A field the row's operation requires is the one its example has.
            let of_form = self
                .forms
                .iter()
                .filter(|form| form.row.get("operation") == row.get("operation"))
                .find_map(|form| form.row.get(name).filter(|_| object.is_none()).cloned());
            let within = object.and_then(|object| {
                let whole = |place: &&Place| place.object.is_none() && place.name == object;
                let place = self.values.keys().find(whole)?;
                self.values[place].get(name).cloned()
            });
            let value = of_form.or(within).or_else(|| {
                self.values
                    .iter()
                    .find(|(place, _)| place.object == object && place.name == name)
                    .map(|(_, value)| value.clone())
            });
            let value = value.unwrap_or_else(|| panic!("no {field}: {}", self.line));
            match object {
                Some(object) => call["queries"][0][object][name] = value,
                None => call["queries"][0][name] = value,
            }
        }
        call
    }

    /// The field inside `owner` as `form` shows it, beside what the row holds
    /// there and the other members shown.
    fn inside(&self, owner: &str, form: &str) -> Value {
        let mut call = self.plain.clone();
        let listed = form.starts_with('[');
        let held = &mut call["queries"][0][owner];
        if held.is_null() {
            *held = if listed { json!([{}]) } else { json!({}) };
        }
        let held = if held.is_array() { &mut held[0] } else { held };
        held[self.sent.field] = self.sent.value.clone();
        let shown = Regex::new(r#""(\w+)":…"#).expect("a pattern");
        let missing: Vec<String> = shown
            .captures_iter(form)
            .map(|member| member[1].to_owned())
            .filter(|member| held.get(member).is_none())
            .map(|member| format!("{owner}.{member}"))
            .collect();
        self.added(&call, &missing.join(", "))
    }

    /// The calls a requirement asks for of `call`, which holds the field in
    /// its place: `A or B with x, y without z`.
    fn required(&self, call: &Value, requires: &str) -> Vec<Value> {
        let (change, gone) = requires.split_once(" without ").unwrap_or((requires, ""));
        let (change, added) = change.split_once(" with ").unwrap_or((change, ""));
        let clause = Regex::new(r#"^(\w+)(?::("[^"]*"| ?\d+)| one of (.+))?$"#).expect("a pattern");
        let mut calls = Vec::new();
        for alternative in change.split(" or ") {
            let mut made = vec![call.clone()];
            for text in alternative.split(" and ").filter(|text| *text != "a query") {
                let clause = clause
                    .captures(text)
                    .unwrap_or_else(|| panic!("{text:?} of {}", self.line));
                let named = clause.get(2).or(clause.get(3)).map(|named| named.as_str());
                let Some(literals) = named else {
                    made = made
                        .iter()
                        .map(|call| self.added(call, &clause[1]))
                        .collect();
                    continue;
                };
                made = literals
                    .split(", ")
                    .map(|literal| serde_json::from_str(literal.trim()).expect("a literal"))
                    .flat_map(|literal: Value| {
                        made.iter()
                            .map(|call| in_rows(call, &clause[1], &literal))
                            .collect::<Vec<_>>()
                    })
                    .collect();
            }
            calls.extend(made);
        }
        calls
            .into_iter()
            .map(|call| self.added(&call, added))
            .map(|call| {
                gone.split(", ")
                    .filter(|field| !field.is_empty())
                    .fold(call, |call, field| {
                        without(&call, &format!("/queries/0/{}", field.replace('.', "/")))
                    })
            })
            .collect()
    }

    /// Every change the line offers, as the call it makes.
    fn offered(&self) -> Vec<(String, Value)> {
        let Sent { field, value, .. } = self.sent;
        let mut offered = Vec::new();
        if self.line.contains("drop it") {
            offered.push(("drop it".to_owned(), self.plain.clone()));
        }
        // Where the field goes, and the call with it there.
        let mut placed = None;
        if let Some(form) =
            self.captures(r"(?:send|meant, as|, as) (\w+):([{\[].*?[}\]]+)(?:[,.;]| inside)")
        {
            placed = Some((form[0].to_owned(), self.inside(&form[1], &form[2])));
        } else if let Some(beside) = self.captures(r"put it beside (\w+)") {
            let call = if &beside[1] == "queries" {
                with(&self.plain, field, value.clone())
            } else {
                in_rows(&self.plain, field, value)
            };
            placed = Some((beside[0].to_owned(), call));
        } else if self.line.contains("goes inside each query") {
            let call = in_rows(&self.plain, field, value);
            placed = Some(("inside each query".to_owned(), call));
        }
        if self.line.contains("; use '") {
            // The requirement is of the other name, below.
        } else if let Some(requires) =
            self.captures(r"it requires (.+?), or (?:drop it|use '\w+')\.")
        {
            let call = placed.map_or_else(|| self.sent.call.clone(), |(_, call)| call);
            for call in self.required(&call, &requires[1]) {
                offered.push((requires[0].to_owned(), call));
            }
        } else if let Some(placed) = placed {
            offered.push(placed);
        }
        if let Some(named) = self.captures(r"(?:;|, or) use '(\w+)'") {
            let (holder, _) = self.sent.at.rsplit_once('/').expect("a pointer");
            let mut call = self.sent.call.clone();
            let held = call.pointer_mut(holder).expect("held");
            held.as_object_mut()
                .expect("an object")
                .shift_remove(*field);
            held[&named[1]] = value.clone();
            let requires = self.captures(r"; use '\w+'; it requires (.+?), or drop it\.");
            let calls = match &requires {
                Some(requires) => self.required(&call, &requires[1]),
                None => vec![call],
            };
            offered.extend(calls.into_iter().map(|call| (named[0].to_owned(), call)));
        }
        if let Some(named) = self.captures(r#"(?:;|, or) use (\w+):(\[[^]]*\])"#)
            && let Ok(value) = serde_json::from_str::<Value>(&named[2])
        {
            let (holder, _) = self.sent.at.rsplit_once('/').expect("a pointer");
            let mut call = self.plain.clone();
            call.pointer_mut(holder).expect("held")[&named[1]] = value;
            offered.push((named[0].to_owned(), call));
        }
        if let Some(operation) =
            self.captures(r#"requires? (operation(?::"\w+"| one of "\w+"(?:, "\w+")*))\)"#)
        {
            let calls = self.required(&self.sent.call, &operation[1]);
            return calls
                .into_iter()
                .map(|call| (operation[1].to_owned(), call))
                .collect();
        }
        if let Some(forms) = self
            .captures(r"`(\w+)` and `(\w+)` belong to different forms")
            .or_else(|| self.captures(r"`(\w+)` cannot be combined with `(\w+(?:`, `\w+)*)`"))
        {
            for field in [&forms[1], &forms[2]] {
                offered.push((
                    format!("without {field}"),
                    field
                        .split("`, `")
                        .fold(self.sent.call.clone(), |call, name| {
                            without(&call, &format!("/queries/0/{name}"))
                        }),
                ));
            }
        }
        for pattern in [
            r"Missing required field: (\w+)",
            r"; or send (\w+)[^.]* instead",
            r"^queries\.0\.\w+: \w+ requires (\w+)[.:]",
        ] {
            if let Some(missing) = self.captures(pattern) {
                offered.push((
                    missing[0].to_owned(),
                    self.added(&self.sent.call, &missing[1]),
                ));
            }
        }
        offered
    }
}

/// `form`'s row with `place`'s field in each place it may be taken to go: its
/// own, beside its object, inside each object a row can hold, beside
/// `queries`.
fn misplacements(form: &Form, place: &Place, value: &Value) -> Vec<Sent> {
    let field = place.name;
    let sent = |call: Value, at: String| Sent {
        call,
        at,
        field,
        value: value.clone(),
    };
    let mut all = Vec::new();
    let own = format!("/{}", place.path().replace('.', "/"));
    if form.row.pointer(&own).is_none() {
        all.push(sent(
            request(&place.set(&form.row, value.clone())),
            format!("/queries/0{own}"),
        ));
    }
    if form.row.get(field).is_none() {
        all.push(sent(
            request(&with(&form.row, field, value.clone())),
            format!("/queries/0/{field}"),
        ));
        all.push(sent(
            with(&request(&form.row), field, value.clone()),
            format!("/{field}"),
        ));
    }
    for (object, (members, listed)) in &form.objects {
        if members.contains_key(field) || *listed || form.row.get(field).is_some() {
            continue;
        }
        // The object as the row keeps it, with a field of its own.
        let kept = |row: &Value| {
            let (input, _) = normalized_input(form.tool.as_str(), request(row));
            input["queries"][0].get(object).is_some()
        };
        let holding = members
            .keys()
            .find_map(|member| form.with_member(object, member))
            .filter(kept);
        if let Some(mut row) = holding {
            row[*object][field] = value.clone();
            all.push(sent(request(&row), format!("/queries/0/{object}/{field}")));
        }
    }
    all
}

/// The fields `form` takes, each with a value it runs with where it goes.
fn valued(form: &Form) -> BTreeMap<Place, Value> {
    places(form)
        .into_iter()
        .filter(|(place, value)| form.runs(&place.set(&form.row, value.clone())))
        .collect()
}

/// The fields no one value makes a row run with: a member its object needs
/// others beside, a rank whose sample is out of range, and a field each form
/// of `evaluate` takes in the shape its example holds.
const UNSENT: [&str; 5] = [
    "GraphQuery minTier",
    "Clasify questions",
    "StructureSearch scope.start",
    "StructureSearch scope.end",
    "StructureSearch scope.mode",
];

/// Each field of a tool, sent to each operation in each place it may be taken
/// to go: where the call is refused, its first line offers a change, and the
/// call with it, whichever the line offers, runs. Only inside an object that
/// is no place of its own may it list what that object takes instead.
#[test]
fn every_repair_a_refusal_states_runs() {
    on_tools(all_forms(), |forms, wrong| {
        let tool = forms[0].tool;
        let mut values: BTreeMap<Place, Value> = BTreeMap::new();
        let runs: Vec<_> = forms.iter().map(valued).collect();
        for (place, value) in runs.iter().flatten() {
            values.entry(place.clone()).or_insert_with(|| value.clone());
        }
        // A field no value was found for is not checked: none goes unnamed.
        for place in forms.iter().flat_map(|form| places(form).into_keys()) {
            let at = format!("{tool:?} {}", place.path());
            if !values.contains_key(&place) && !UNSENT.contains(&at.as_str()) {
                wrong.push(format!("{at}: no value runs"));
            }
        }
        let mut seen = BTreeSet::new();
        let (mut refused, mut made, mut listed) = (0, 0, 0);
        for (form, own) in forms.iter().zip(&runs) {
            // Out of place, a value is still one the operation takes where it
            // takes the field: a wrong value is another refusal's.
            let taken = places(form);
            let sent = values.iter().filter_map(|(place, value)| {
                let other = (!taken.contains_key(place)).then_some(value);
                Some((place, own.get(place).or(other)?))
            });
            for (place, value) in sent {
                for sent in misplacements(form, place, value) {
                    if !seen.insert(sent.call.to_string()) {
                        continue;
                    }
                    let (input, _) = normalized_input(tool.as_str(), sent.call.clone());
                    let Some(shown) = refusal(tool, &input) else {
                        continue;
                    };
                    refused += 1;
                    let line = shown.lines().next().unwrap_or_default();
                    let sent = Sent {
                        call: input,
                        ..sent
                    };
                    let reader = Reader {
                        line,
                        plain: without(&sent.call, &sent.at),
                        sent: &sent,
                        values: &values,
                        forms,
                    };
                    let offered = reader.offered();
                    if offered.is_empty() {
                        listed += 1;
                        let inside = sent.at.matches('/').count() > 3;
                        let lists = line.contains("llowed fields: ") && inside
                            || line.contains("allowed: ");
                        if !lists {
                            wrong.push(format!("{tool:?} {}: offers nothing: {line}", sent.call));
                        }
                    }
                    for (change, call) in offered {
                        made += 1;
                        let (input, _) = normalized_input(tool.as_str(), call.clone());
                        if let Some(again) = refusal(tool, &input) {
                            let again = again.lines().next().unwrap_or_default().to_owned();
                            wrong.push(format!(
                                "{tool:?} {}: {line}\n    [{change}] {call}: {again}",
                                sent.call
                            ));
                        }
                    }
                }
            }
        }
        println!(
            "{tool:?}: {refused} refusals, {made} repairs made, {listed} list what is allowed; {} fields",
            values.len()
        );
    });
}

/// A field sent beside `queries` that some of the rows take: the line names
/// those, and the call with it in them runs. One no row takes is dropped.
#[test]
fn a_field_beside_the_queries_is_sent_to_the_rows_that_take_it() {
    let tree = json!({"operation": "tree", "path": "."});
    let files = json!({"operation": "files", "path": "."});
    let line = |rows: Value| {
        let call = json!({"queries": rows, "testCode": "exclude"});
        let (input, _) = normalized_input("structureSearch", call);
        let shown = refusal(ToolId::StructureSearch, &input).expect("refused");
        shown.lines().next().unwrap_or_default().to_owned()
    };
    assert_eq!(
        line(json!([files, tree, files])),
        "'testCode' goes inside the queries that take it: queries[0,2]."
    );
    let placed = with(&files, "testCode", json!("exclude"));
    let (input, _) = normalized_input(
        "structureSearch",
        json!({"queries": [placed, tree, placed]}),
    );
    assert_eq!(refusal(ToolId::StructureSearch, &input), None);
    assert_eq!(
        line(json!([tree])),
        r#"'testCode' goes inside each query; it requires operation one of "files", "symbols", or drop it."#
    );
}

/// The object a stray field goes in may hold any kind of value: the refusal
/// still says where the field goes.
#[test]
fn a_stray_member_beside_a_misshapen_object_is_refused() {
    for held in [
        json!("x"),
        json!(1),
        json!([1]),
        json!([]),
        json!(null),
        json!(true),
    ] {
        for stray in ["queries", "row"] {
            let mut row = json!({"operation": "pullRequest", "owner": "o", "repo": "r"});
            row["filters"] = held.clone();
            let mut call = request(&row);
            match stray {
                "queries" => call["state"] = json!("open"),
                _ => call["queries"][0]["state"] = json!("open"),
            }
            let (input, _) = normalized_input("ghSearchHistory", call.clone());
            let shown = refusal(ToolId::GhSearchHistory, &input);
            assert!(
                shown.is_some_and(|shown| !shown.is_empty()),
                "{call} runs as {input}"
            );
        }
    }
}

/// The reviewed calls: a field whose object the row's other field rules out,
/// and one whose object goes unread on this operation.
#[test]
fn a_place_the_row_does_not_read_is_named_with_what_it_needs() {
    let questions = json!({"q1": {"type": "noul", "instructions": "ok?"}});
    let clasify = json!({"queries": [{"operation": "evaluate", "content": "hi", "questions": questions,
        "url": "https://example.com"}]});
    let commit = json!({"queries": [{"operation": "commit", "owner": "o", "repo": "r",
        "by": "updated"}]});
    for (tool, call, named) in [
        (ToolId::Clasify, clasify, ["source", "without content"]),
        (
            ToolId::GhSearchHistory,
            commit,
            ["sort in operation", "\"pullRequest\""],
        ),
    ] {
        let (input, _) = normalized_input(tool.as_str(), call);
        let shown = refusal(tool, &input).expect("refused");
        let line = shown.lines().next().unwrap_or_default();
        println!("{line}");
        for word in named {
            assert!(line.contains(word), "{word:?} is not in {line}");
        }
    }
}

/// Multiple reader forms accept ranges in the same view. The caller needs
/// each switch once, independent of how many forms implement it.
#[test]
fn range_repair_names_each_compatible_view_once() {
    let request = json!({"queries":[{
        "path":"a.ts","view":"symbols","ranges":[{"startLine":2,"endLine":3}]
    }]});
    let refusal = refusal(ToolId::LocalFetch, &request).expect("symbols reads the whole outline");
    let advice = refusal.lines().next().expect("repair");
    for view in ["content", "compact", "auto"] {
        assert_eq!(
            advice.matches(&format!("\"{view}\"")).count(),
            1,
            "{advice}"
        );
    }
}
