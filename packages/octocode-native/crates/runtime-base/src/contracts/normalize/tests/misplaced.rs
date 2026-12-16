//! A declared field sent one level from where it goes reads as the same
//! request as when it is sent in its place, for every such field the contract
//! has, and nothing without one place is moved. Sent in both places, it is
//! read once when both say the same, and refused, or said, when they do not.
use super::narrowing::{Place, narrows, on_every_tool, places, shapes};
use super::*;
use crate::contracts::schema_facts::{
    always_required, item_schemas, property_names, property_schemas, resolve_ref,
};
use crate::contracts::validate::sample;
use std::collections::{BTreeMap, BTreeSet};

/// The fields of an object, each with its schemas.
pub(super) type Fields = BTreeMap<&'static str, Vec<&'static Value>>;

/// One form of a tool's rows as its schema declares it, found here apart from
/// the code under test: core's example of it, the fields its operation takes,
/// and the fields of each object a row field holds.
pub(super) struct Form {
    pub(super) tool: ToolId,
    pub(super) row: Value,
    defs: &'static Value,
    pub(super) fields: Fields,
    /// Each object-valued row field: its members and whether it is a list.
    pub(super) objects: BTreeMap<&'static str, (Fields, bool)>,
}

fn fields_of(schemas: &[&'static Value], defs: &'static Value) -> Fields {
    let mut fields = Fields::new();
    for schema in schemas {
        for name in property_names(schema, defs) {
            let declared = property_schemas(schema, defs, name);
            // `rule` forbids `stopBy`, which only its relations take.
            if !declared.iter().any(|schema| schema["not"] == json!({})) {
                fields.entry(name).or_default().extend(declared);
            }
        }
    }
    fields
}

fn object_of(schemas: &[&'static Value], defs: &'static Value) -> Option<(Fields, bool)> {
    let own = fields_of(schemas, defs);
    if !own.is_empty() {
        return Some((own, false));
    }
    let items: Vec<&Value> = schemas
        .iter()
        .flat_map(|schema| item_schemas(schema, defs))
        .collect();
    let own = fields_of(&items, defs);
    (!own.is_empty()).then_some((own, true))
}

/// Every form of every tool that does not bill, apart from a tool written as
/// one text, whose rows hold no object.
pub(super) fn forms() -> Vec<Form> {
    let mut forms = all_forms();
    forms.retain(|form| !bills(form.tool));
    forms
}

/// [`forms`], and those of the tool that bills: its calls are read as sent,
/// and refused as any other's.
pub(super) fn all_forms() -> Vec<Form> {
    examples()
        .into_iter()
        .filter(|(tool, _)| crate::contracts::text_query::field(*tool).is_none())
        .map(|(tool, row)| {
            let contract: &'static Value = crate::contracts::tool_contract(tool).expect("contract");
            let query = &contract["querySchema"];
            let defs = &query["$defs"];
            let branches = ["anyOf", "oneOf"]
                .iter()
                .find_map(|key| query.get(*key)?.as_array())
                .map_or_else(|| vec![query], |branches| branches.iter().collect());
            let running: Vec<&Value> = branches
                .into_iter()
                .filter(|form| {
                    let operations = property_schemas(form, defs, "operation");
                    match row.get("operation") {
                        None => !always_required(form, defs).contains(&"operation"),
                        Some(sent) => operations.iter().any(|schema| {
                            let schema = resolve_ref(schema, defs);
                            schema["const"] == *sent
                                || schema["enum"]
                                    .as_array()
                                    .is_some_and(|literals| literals.contains(sent))
                        }),
                    }
                })
                .collect();
            assert!(!running.is_empty(), "{tool:?} {row}");
            let private = crate::contracts::state_fields(tool);
            let mut fields = fields_of(&running, defs);
            fields.retain(|name, _| !private.contains(*name));
            let objects = fields
                .iter()
                .filter_map(|(name, schemas)| Some((*name, object_of(schemas, defs)?)))
                .collect();
            Form {
                tool,
                row,
                defs,
                fields,
                objects,
            }
        })
        .collect()
}

impl Form {
    pub(super) fn defs(&self) -> &'static Value {
        self.defs
    }

    pub(super) fn named(&self) -> String {
        format!("{:?} {}", self.tool, self.row["operation"])
    }

    /// A value one of `schemas` accepts for the field `name`, written here
    /// where the schema's own words make no valid one.
    pub(super) fn value(&self, schemas: &[&Value], name: &str) -> Option<Value> {
        match name {
            "license" => Some(json!("mit")),
            "registryUrl" => Some(json!("https://registry.npmjs.org")),
            "permissions" => Some(json!("644")),
            "url" => Some(json!("https://example.com")),
            _ => schemas
                .iter()
                .find_map(|schema| sample(schema, self.defs, name)),
        }
    }

    pub(super) fn runs(&self, row: &Value) -> bool {
        let (input, _) = normalized_readings(self.tool.as_str(), request(row));
        runs(self.tool, &input)
    }

    /// The example with `object.member` set, in the first spelling that runs:
    /// beside what the example holds there, beside the members the object
    /// requires, or on a row of its own fields alone. A member that takes the
    /// kind of object it sits in (`rule.has`) holds a copy of the example's.
    pub(super) fn with_member(&self, object: &str, member: &str) -> Option<Value> {
        let (members, listed) = &self.objects[object];
        let held = match &self.row[object] {
            Value::Array(items) => items.first().cloned(),
            Value::Object(fields) => Some(Value::Object(fields.clone())),
            _ => None,
        };
        let required: Map<String, Value> = members
            .iter()
            .filter(|(name, _)| {
                self.fields[object].iter().any(|schema| {
                    let items = item_schemas(schema, self.defs);
                    std::iter::once(schema)
                        .chain(&items)
                        .any(|schema| always_required(schema, self.defs).contains(name))
                })
            })
            .filter_map(|(name, schemas)| Some(((*name).to_owned(), self.value(schemas, name)?)))
            .collect();
        let values = [
            self.value(&members[member], member),
            held.clone(),
            held.as_ref().map(|held| json!([held])),
        ];
        let insides = [
            held.unwrap_or_else(|| json!({})),
            Value::Object(required),
            json!({}),
        ];
        values.into_iter().flatten().find_map(|value| {
            insides
                .iter()
                .map(|inside| {
                    let mut inside = inside.clone();
                    inside[member] = value.clone();
                    let inside = if *listed { json!([inside]) } else { inside };
                    with(&self.row, object, inside)
                })
                .find(|row| self.runs(row))
        })
    }
}

/// `row` with `object.member` beside `object` instead, and the member.
fn lifted(row: &Value, object: &str, member: &str) -> Value {
    let mut row = row.clone();
    let inside = match &mut row[object] {
        Value::Array(items) => &mut items[0],
        inside => inside,
    };
    let value = inside
        .as_object_mut()
        .expect("an object")
        .shift_remove(member)
        .expect("held");
    if inside.as_object().is_some_and(Map::is_empty) {
        row.as_object_mut().expect("a row").shift_remove(object);
    }
    with(&row, member, value)
}

/// `object` of a row as a note names it.
fn named_in(object: &str, listed: bool) -> String {
    if listed {
        format!("{object}[0]")
    } else {
        object.to_owned()
    }
}

/// `sent` reads as `placed` does, in a warning a caller sees that names
/// `reading`. Whether the row takes a meaning from every field it holds: a
/// field it drops, in either place, is tried on the tool's other forms too.
fn assert_read_as(tool: ToolId, sent: &Value, placed: &Value, reading: &str) -> bool {
    let (read, notes) = normalized_input(tool.as_str(), sent.clone());
    let (meant, _) = normalized_input(tool.as_str(), placed.clone());
    assert_eq!(read, meant, "{tool:?} {sent}: {notes:?}");
    assert_eq!(refusal(tool, &read), None, "{tool:?} {sent}");
    assert!(
        notes.iter().any(|note| note.contains(reading)),
        "{tool:?} {sent}: {reading:?} is not said: {notes:?}"
    );
    !notes.iter().any(|note| note.contains(" dropped: "))
}

/// `sent` is refused, and still holds `at` as sent.
fn assert_left(tool: ToolId, sent: &Value, at: &str) {
    let (read, notes) = normalized_input(tool.as_str(), sent.clone());
    assert!(
        !runs(tool, &read),
        "{tool:?} {sent} runs as {read}: {notes:?}"
    );
    assert!(
        read.pointer(at).is_some(),
        "{tool:?} {sent}: {at} was moved: {read}"
    );
    assert!(
        !notes.iter().any(|note| note.contains(" as ")),
        "{tool:?} {sent}: {notes:?}"
    );
}

/// A value no declared field takes.
pub(super) fn unfit() -> Value {
    json!({"zzUndeclared": {"deep": true}})
}

/// Another value than `value`, of its kind.
fn other(value: &Value) -> Value {
    match value {
        Value::Null => json!(1),
        Value::Bool(flag) => json!(!flag),
        Value::Number(number) => json!(number.as_f64().expect("a number") + 1.0),
        Value::String(text) => json!(format!("{text}x")),
        Value::Array(items) => items.iter().map(other).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, held)| (name.clone(), other(held)))
            .collect(),
    }
}

/// What became of a field sent both in its place and beside it.
#[derive(Default)]
struct Both {
    /// The spellings of its value read as the one in its place.
    repeated: usize,
    /// The fields whose other value refused the call.
    refused: BTreeSet<String>,
    /// The fields whose own place was read, and the other value said.
    kept: BTreeSet<String>,
}

/// A field sent in two places: the request with it in its own place, and with
/// a second copy where it was misplaced.
struct Twice<'a> {
    tool: ToolId,
    /// The row's own field, or the request's, that says what it can change.
    field: &'a str,
    /// The call with the value in its own place alone.
    placed: &'a dyn Fn(Value) -> Value,
    /// The call with `value` in its own place and this one where it is
    /// misplaced.
    both: &'a dyn Fn(Value) -> Value,
    value: &'a Value,
    /// Where the second copy sits, as a pointer and as a note names it.
    at: (&'a str, &'a str),
}

impl Both {
    /// Takes in what another tool's checks counted.
    fn add(&mut self, other: Self) {
        self.repeated += other.repeated;
        self.refused.extend(other.refused);
        self.kept.extend(other.kept);
    }

    /// Each field that moves was sent twice, and what its other value did is
    /// shown by name: `refused` and `kept` hold fields known to be of each.
    fn covers<const R: usize, const K: usize>(
        &self,
        moved: &BTreeSet<String>,
        refused: [&str; R],
        kept: [&str; K],
    ) {
        println!(
            "{} repeated; refused {:?}; kept {:?}",
            self.repeated, self.refused, self.kept
        );
        assert!(
            self.repeated >= moved.len(),
            "{} of {moved:?}",
            self.repeated
        );
        for (names, known) in [
            (&self.refused, refused.as_slice()),
            (&self.kept, kept.as_slice()),
        ] {
            for name in known {
                assert!(names.contains(*name), "{name} is not in {names:?}");
            }
        }
    }

    /// The same value, in any shape its place reads, is read once, silently.
    /// Another value refuses the call when the field can change which rows
    /// come back; else its own place is read and the other value is said.
    fn check(&mut self, twice: &Twice<'_>) {
        let Twice { tool, field, .. } = *twice;
        let read = |call: Value| normalized_input(tool.as_str(), call);
        let meant = read((twice.placed)(twice.value.clone()));
        let others = [other(twice.value), unfit()];
        for value in shapes(twice.value).into_iter().chain(others) {
            let sent = (twice.both)(value.clone());
            if read((twice.placed)(value)).0 == meant.0 {
                assert_eq!(read(sent.clone()), meant, "{tool:?} {sent}");
                self.repeated += 1;
                continue;
            }
            let shaping = match field {
                PAGE_SIZE => true,
                _ => !narrows(tool, field),
            };
            let name = format!("{tool:?} {}", twice.at.1);
            if !shaping {
                assert_left(tool, &sent, twice.at.0);
                self.refused.insert(name);
                continue;
            }
            let (input, notes) = read(sent.clone());
            assert_eq!(input, meant.0, "{tool:?} {sent}: {notes:?}");
            assert_eq!(refusal(tool, &input), None, "{tool:?} {sent}");
            let said = format!("{} dropped: ", twice.at.1);
            assert!(
                notes.iter().any(|note| note.contains(&said)),
                "{tool:?} {sent}: {said:?} is not said: {notes:?}"
            );
            self.kept.insert(name);
        }
    }
}

/// Every field an object of a row declares, sent beside that object instead:
/// the same request when that object alone declares it, for its operation.
/// Held by two objects, or of a kind its place does not take, it stays and
/// is refused. Sent in both places, [`Both`] says what it reads as.
#[test]
fn a_member_sent_beside_its_object_reads_as_sent_inside_it() {
    let (mut moved, mut ambiguous) = (BTreeSet::new(), BTreeSet::new());
    let (mut unused, mut unsampled) = (BTreeSet::new(), BTreeSet::new());
    let mut twice = Both::default();
    let found = on_each_tool(
        forms(),
        |form| form.tool,
        |forms| {
            let (mut moved, mut ambiguous) = (BTreeSet::new(), BTreeSet::new());
            let (mut unused, mut unsampled) = (BTreeSet::new(), BTreeSet::new());
            let mut twice = Both::default();
            for form in forms {
                for (object, (members, listed)) in &form.objects {
                    for member in members.keys() {
                        if form.fields.contains_key(member) {
                            continue;
                        }
                        let at = format!("{} {object}.{member}", form.named());
                        if moved.contains(&at) || ambiguous.contains(&at) {
                            continue;
                        }
                        let Some(placed) = form.with_member(object, member) else {
                            unsampled.insert(at);
                            continue;
                        };
                        let sent = lifted(&placed, object, member);
                        let beside = format!("/queries/0/{member}");
                        let takers = form
                            .objects
                            .values()
                            .filter(|(members, _)| members.contains_key(member))
                            .count();
                        if takers > 1 {
                            assert_left(form.tool, &request(&sent), &beside);
                            ambiguous.insert(at);
                            continue;
                        }
                        let reading = format!("{member} as {}.{member}", named_in(object, *listed));
                        let used =
                            assert_read_as(form.tool, &request(&sent), &request(&placed), &reading);
                        let in_place = |value: Value| {
                            let mut placed = placed.clone();
                            let inside = if *listed {
                                &mut placed[*object][0]
                            } else {
                                &mut placed[*object]
                            };
                            inside[*member] = value;
                            request(&placed)
                        };
                        twice.check(&Twice {
                            tool: form.tool,
                            field: object,
                            placed: &in_place,
                            both: &|value| request(&with(&placed, member, value)),
                            value: &sent[*member],
                            at: (&beside, member),
                        });
                        let ill_typed = request(&with(&sent, member, unfit()));
                        let mut placed_so = placed.clone();
                        let inside = if *listed {
                            &mut placed_so[*object][0]
                        } else {
                            &mut placed_so[*object]
                        };
                        inside[*member] = unfit();
                        if form.runs(&placed_so) {
                            // The row takes no meaning from that object, whatever it
                            // holds: it is dropped and said, in either place.
                            let reading = format!("{object} dropped: ");
                            assert_read_as(form.tool, &ill_typed, &request(&placed_so), &reading);
                        } else {
                            assert_left(form.tool, &ill_typed, &beside);
                        }
                        if used {
                            moved.insert(at);
                        } else {
                            unused.insert(at);
                        }
                    }
                }
            }
            (moved, ambiguous, unused, unsampled, twice)
        },
    );
    for (tool_moved, tool_ambiguous, tool_unused, tool_unsampled, both) in found {
        moved.extend(tool_moved);
        ambiguous.extend(tool_ambiguous);
        unused.extend(tool_unused);
        unsampled.extend(tool_unsampled);
        twice.add(both);
    }
    unsampled.retain(|at| !moved.contains(at) && !ambiguous.contains(at));
    unused.retain(|at| !moved.contains(at));
    assert_eq!(
        unused,
        BTreeSet::new(),
        "fields no form takes a meaning from"
    );
    assert_eq!(unsampled, BTreeSet::new(), "fields no row was built for");
    assert!(
        moved.iter().any(|at| at.ends_with("filters.matchIn")) && !ambiguous.is_empty(),
        "moved {moved:?}; ambiguous {ambiguous:?}"
    );
    twice.covers(
        &moved,
        ["GhSearchHistory state", "LocalFetch startLine"],
        ["GhSearchHistory by"],
    );
}

/// Every field a row declares, sent inside each object of the row that does
/// not declare it: the same request as beside that object, unless its value
/// fits no place. Held by the row too, [`Both`] says what it reads as.
#[test]
fn a_row_field_sent_inside_an_object_reads_as_sent_beside_it() {
    let mut moved = BTreeSet::new();
    let mut twice = Both::default();
    let found = on_each_tool(
        forms(),
        |form| form.tool,
        |forms| {
            let mut moved = BTreeSet::new();
            let mut twice = Both::default();
            for form in forms {
                for (field, schemas) in &form.fields {
                    if *field == "operation" {
                        continue;
                    }
                    let Some(value) = form
                        .row
                        .get(*field)
                        .cloned()
                        .or_else(|| form.value(schemas, field))
                    else {
                        continue;
                    };
                    let placed = with(&form.row, field, value.clone());
                    if !form.runs(&placed) {
                        continue;
                    }
                    for (object, (members, listed)) in &form.objects {
                        let also = members
                            .values()
                            .filter_map(|schemas| object_of(schemas, form.defs))
                            .any(|(inner, _)| inner.contains_key(field));
                        let name = format!("{} {object}.{field}", form.named());
                        if object == field
                            || members.contains_key(field)
                            || also
                            || moved.contains(&name)
                        {
                            continue;
                        }
                        let mut sent = placed.clone();
                        sent.as_object_mut().expect("a row").shift_remove(*field);
                        match &mut sent[*object] {
                            Value::Null => {
                                sent[*object] = json!({ *field: value });
                                if *listed {
                                    sent[*object] = json!([sent[*object]]);
                                }
                            }
                            Value::Array(items) => items[0][*field] = value.clone(),
                            inside => inside[*field] = value.clone(),
                        }
                        let inside = named_in(object, *listed);
                        let at = if *listed {
                            format!("/queries/0/{object}/0/{field}")
                        } else {
                            format!("/queries/0/{object}/{field}")
                        };
                        let reading = format!("{inside}.{field} as {field}");
                        let used =
                            assert_read_as(form.tool, &request(&sent), &request(&placed), &reading);
                        twice.check(&Twice {
                            tool: form.tool,
                            field,
                            placed: &|value| request(&with(&form.row, field, value)),
                            both: &|value| {
                                let mut both = request(&with(&sent, field, placed[*field].clone()));
                                *both.pointer_mut(&at).expect("held") = value;
                                both
                            },
                            value: &value,
                            at: (&at, &format!("{inside}.{field}")),
                        });
                        if used {
                            moved.insert(name);
                        }
                    }
                }
            }
            (moved, twice)
        },
    );
    for (tool_moved, both) in found {
        moved.extend(tool_moved);
        twice.add(both);
    }
    assert!(
        moved
            .iter()
            .any(|at| at.contains("workflowRun") && at.ends_with("filters.limit")),
        "{moved:?}"
    );
    twice.covers(
        &moved,
        ["GhSearchHistory filters.keywords"],
        ["GhSearchHistory filters.limit"],
    );
}

/// A field between the request and its rows, in every tool that does not
/// bill, the one whose row is a text too: a row's field beside `queries`
/// reads as sent in every row, and a page size in the rows as sent beside
/// them.
#[test]
fn a_field_between_the_request_and_its_rows_reads_as_sent_in_its_place() {
    let mut tools = BTreeSet::new();
    let mut twice = Both::default();
    let mut rows = examples();
    rows.retain(|(tool, _)| !bills(*tool));
    let found = on_each_tool(
        rows,
        |(tool, _)| *tool,
        |rows| {
            let mut tools = BTreeSet::new();
            let mut twice = Both::default();
            for (tool, row) in rows {
                let batches = runs(tool, &json!({"queries": [row, row]}));
                let rows = if batches { vec![&row; 3] } else { vec![&row] };
                for (field, value) in row.as_object().expect("a row") {
                    twice.check(&Twice {
                        tool,
                        field,
                        placed: &|value| {
                            let rows: Vec<Value> = rows
                                .iter()
                                .map(|row| with(row, field, value.clone()))
                                .collect();
                            json!({ "queries": rows })
                        },
                        both: &|value| with(&json!({ "queries": rows }), field, value),
                        value,
                        at: (&format!("/{field}"), field),
                    });
                    // Without its selector the row names no form.
                    if field == "operation" {
                        continue;
                    }
                    let mut rest = row.clone();
                    rest.as_object_mut().expect("a row").shift_remove(field);
                    let mut sent = request(&rest);
                    sent[field] = value.clone();
                    let reading = format!("{field} as queries[0].{field}");
                    assert_read_as(tool, &sent, &request(&row), &reading);
                    tools.insert(format!("{tool:?}"));
                    if !batches {
                        continue;
                    }
                    sent["queries"] = json!([rest, row, rest]);
                    let placed = json!({"queries": [row, row, row]});
                    let reading = format!("{field} as queries[0,2].{field}");
                    assert_read_as(tool, &sent, &placed, &reading);
                }
                let sized = |size: usize| with(&row, PAGE_SIZE, json!(size));
                let mut placed = request(&row);
                placed[PAGE_SIZE] = json!(2000);
                let reading = format!("queries[0].{PAGE_SIZE} as {PAGE_SIZE}");
                assert_read_as(tool, &request(&sized(2000)), &placed, &reading);
                twice.check(&Twice {
                    tool,
                    field: PAGE_SIZE,
                    placed: &|value| with(&request(&row), PAGE_SIZE, value),
                    both: &|value| {
                        with(
                            &request(&with(&row, PAGE_SIZE, value)),
                            PAGE_SIZE,
                            json!(2000),
                        )
                    },
                    value: &json!(2000),
                    at: (
                        &format!("/queries/0/{PAGE_SIZE}"),
                        &format!("queries[0].{PAGE_SIZE}"),
                    ),
                });
                if !batches {
                    continue;
                }
                // One value is said of every row: the rows that state it agree.
                placed["queries"] = json!([row, row, row]);
                let agreed = json!({"queries": [sized(2000), row, sized(2000)]});
                let reading = format!("queries[0,2].{PAGE_SIZE} as {PAGE_SIZE}");
                assert_read_as(tool, &agreed, &placed, &reading);
                let disagreed = json!({"queries": [sized(2000), sized(3000)]});
                assert_left(tool, &disagreed, &format!("/queries/0/{PAGE_SIZE}"));
                // Beside its own, the rows' are dropped, and only another one is said.
                let mut both = disagreed;
                both[PAGE_SIZE] = json!(2000);
                let mut placed = json!({"queries": [row, row]});
                placed[PAGE_SIZE] = json!(2000);
                let reading = format!("read queries[1].{PAGE_SIZE} dropped: ");
                assert_read_as(tool, &both, &placed, &reading);
            }
            (tools, twice)
        },
    );
    for (read, both) in found {
        tools.extend(read);
        twice.add(both);
    }
    assert_eq!(tools.len(), ToolId::ALL.len() - 1, "{tools:?}");
    twice.covers(
        &tools,
        ["StructureSearch operation", "GhSearchHistory owner"],
        ["GhSearchHistory queries[0].responseChars"],
    );
}

/// A row field beside `queries` fills the rows that do not set it and leaves
/// the one that does; a row that does not take it refuses the call.
#[test]
fn a_row_field_beside_the_rows_fills_those_that_take_it() {
    let sent = json!({"queries": [{"path": "a.rs"}, {"path": "b.rs", "view": "compact"}],
        "view": "Symbols"});
    let (input, notes) = normalized_input("localFetch", sent);
    assert_eq!(
        input,
        json!({"queries": [{"path": "a.rs", "view": "symbols"},
            {"path": "b.rs", "view": "compact"}]})
    );
    assert_eq!(notes, ["read view as queries[0].view"]);
    let row = |operation: &str| json!({"operation": operation, "owner": "a", "repo": "b"});
    let sent = json!({"queries": [row("issue"), row("workflowRun")], "keywords": ["x"]});
    assert_left(ToolId::GhSearchHistory, &sent, "/keywords");
    let sent = json!({"queries": [row("issue"), row("pullRequest")], "keywords": ["x"]});
    assert!(
        refusal(
            ToolId::GhSearchHistory,
            &normalized_input("ghSearchHistory", sent).0
        )
        .is_none()
    );
}

/// A plain date is that UTC day at either end of a time range, on GitHub and
/// in the local listing, said of the call; a date the calendar lacks, and one
/// in place of the range, stay and are refused.
#[test]
fn a_plain_date_is_read_as_the_day_it_names() {
    let history = |operation: &str, field: &str, range: Value| json!({"operation": operation, "owner": "a", "repo": "b", "filters": {field: range}});
    let rows = |range: Value| {
        [
            (
                "ghSearchRepo",
                json!({"operation": "search", "keywords": ["x"], "filters": {"pushedAt": range}}),
                "/filters/pushedAt",
            ),
            (
                "ghSearchHistory",
                history("pullRequest", "mergedAt", range.clone()),
                "/filters/mergedAt",
            ),
            (
                "ghSearchHistory",
                history("commit", "committedAt", range.clone()),
                "/filters/committedAt",
            ),
            (
                "ghSearchHistory",
                history("workflowRun", "createdAt", range.clone()),
                "/filters/createdAt",
            ),
            (
                "structureSearch",
                json!({"operation": "files", "path": ".", "modifiedAt": range}),
                "/modifiedAt",
            ),
            (
                "structureSearch",
                json!({"operation": "files", "path": ".", "accessedAt": range}),
                "/accessedAt",
            ),
        ]
    };
    for (tool, row, at) in rows(json!({"from": "2026-03-31", "to": "2026-03-31"})) {
        let (input, notes) = normalized_input(tool, request(&row));
        assert_eq!(
            input["queries"][0].pointer(at),
            Some(&json!({"from": "2026-03-31T00:00:00Z", "to": "2026-03-31T23:59:59.999999999Z"})),
            "{tool} {at}"
        );
        let label = at[1..].replace('/', ".");
        assert_eq!(
            notes,
            [format!(
                "read queries[0]: {label}.from as 2026-03-31T00:00:00Z, {label}.to as 2026-03-31T23:59:59.999999999Z"
            )]
        );
        let tool = ToolId::from_name(tool).expect("tool");
        assert_eq!(refusal(tool, &input), None);
    }
    for left in [
        json!({"from": "2025-02-30"}),
        json!({"to": "2026-13-01"}),
        json!({"from": "2026-3-1"}),
        json!("2026-03-31"),
    ] {
        for (tool, row, _) in rows(left) {
            let sent = request(&row);
            let (input, notes) = normalized_input(tool, sent.clone());
            assert_eq!((&input, notes), (&sent, Vec::new()), "{tool}");
            let tool = ToolId::from_name(tool).expect("tool");
            assert!(!runs(tool, &input), "{sent}");
        }
    }
}

/// The calls small models sent (2026-12-12, 108 tasks of one call each): a
/// title search beside `filters`, a page size inside it.
#[test]
fn the_measured_calls_run_as_their_refusal_said_to_send_them() {
    let row = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "keywords": ["x"],
        "matchIn": ["title"], "filters": {"state": "closed", "limit": 5}});
    let (input, notes) = normalized_input("ghSearchHistory", request(&row));
    assert_eq!(
        input["queries"][0],
        json!({"operation": "pullRequest", "owner": "a", "repo": "b", "keywords": ["x"],
            "filters": {"state": "closed", "matchIn": ["title"]}, "limit": 5})
    );
    assert_eq!(
        notes,
        ["read queries[0]: matchIn as filters.matchIn, filters.limit as limit"]
    );
}

/// A misplaced field's value is read as it is in its place: one text for a
/// list, JSON text for the object, a selector in another letter case.
#[test]
fn a_moved_value_is_read_as_its_place_reads_it() {
    for (tool, sent, meant) in [
        (
            "ghSearchHistory",
            json!({"operation": "PullRequest", "owner": "a", "repo": "b", "keywords": ["x"],
                "matchIn": "title", "filters": "{\"state\":\"Closed\"}"}),
            json!({"operation": "pullRequest", "owner": "a", "repo": "b", "keywords": ["x"],
                "filters": {"state": "closed", "matchIn": ["title"]}}),
        ),
        (
            "localFetch",
            json!({"path": "a.rs", "endLine": 9.0, "startLine": 3}),
            json!({"path": "a.rs", "ranges": [{"startLine": 3, "endLine": 9}]}),
        ),
        (
            "localFetch",
            json!({"path": "a.rs", "ranges": {"startLine": 3}, "endLine": 9}),
            json!({"path": "a.rs", "ranges": [{"startLine": 3, "endLine": 9}]}),
        ),
    ] {
        let (input, notes) = normalized_input(tool, request(&sent));
        assert_eq!(input["queries"][0], meant, "{notes:?}");
        assert_eq!(
            refusal(ToolId::from_name(tool).expect("tool"), &input),
            None
        );
    }
}

/// The calls a small model sent (2026-12-12, two of 80): a page size in the
/// row and beside `queries`, as a text in one of them, and a filter beside
/// `filters` that holds it.
#[test]
fn the_measured_calls_that_said_a_field_twice_run() {
    let row = json!({"operation": "tree", "path": "src"});
    let sent = json!({"queries": [with(&row, PAGE_SIZE, json!(60000))], PAGE_SIZE: "60000"});
    assert_eq!(
        normalized_input("structureSearch", sent),
        (json!({"queries": [row], PAGE_SIZE: 60000}), Vec::new())
    );
    let row = json!({"operation": "issue", "owner": "a", "repo": "b", "keywords": ["x"],
        "filters": {"state": "open", "commentsCount": {"min": 1}}});
    assert_eq!(
        normalized_input(
            "ghSearchHistory",
            request(&with(&row, "state", json!("Open")))
        ),
        (request(&row), Vec::new())
    );
    let other = request(&with(&row, "state", json!("closed")));
    assert_left(ToolId::GhSearchHistory, &other, "/queries/0/state");
}

/// A field in one item of a list is said of the row when the row holds it
/// too, and one beside a list of several when every item holds it. An item
/// left empty stays: a list is never read as the fewer items it then has.
#[test]
fn a_field_repeated_around_a_list_of_several_is_read_once() {
    let call = |ranges: Value, fields: Value| {
        let mut row = json!({"path": "a.rs", "ranges": ranges});
        row.as_object_mut()
            .expect("a row")
            .extend(fields.as_object().expect("fields").clone());
        request(&row)
    };
    let two = json!([{"startLine": 1, "endLine": 9}, {"startLine": 5, "endLine": 9}]);
    let mut viewed = two.clone();
    viewed[1]["view"] = json!("compact");
    let view = json!({"view": "compact"});
    for sent in [
        call(viewed, view.clone()),
        call(two.clone(), json!({"view": "compact", "endLine": 9})),
    ] {
        assert_eq!(
            normalized_input("localFetch", sent.clone()),
            (call(two.clone(), view.clone()), Vec::new()),
            "{sent}"
        );
    }
    let sent = call(json!([{"startLine": 1}, {"view": "compact"}]), view);
    let (input, _) = normalized_input("localFetch", sent);
    assert_eq!(
        input["queries"][0]["ranges"].as_array().map(Vec::len),
        Some(2)
    );
    assert!(!runs(ToolId::LocalFetch, &input), "{input}");
}

/// A cursor names the page to answer with: two that differ are two pages,
/// and neither is dropped for the other.
#[test]
fn two_cursors_are_never_read_as_one() {
    let sent = json!({"cursor": "one", "queries": [{"cursor": "two", "path": "a.rs"}]});
    let (input, _) = normalized_input("localFetch", sent.clone());
    assert_eq!(input, sent);
    assert!(!runs(ToolId::LocalFetch, &input));
}

/// Several items of a list are no one place, above or below.
#[test]
fn a_list_of_several_items_takes_and_gives_no_field() {
    let two = json!([{"startLine": 1, "endLine": 2}, {"startLine": 5}]);
    let below = json!({"path": "a.rs", "ranges": two, "endLine": 9});
    assert_left(ToolId::LocalFetch, &request(&below), "/queries/0/endLine");
    // A range requires its `startLine`, and the one sent holds its own.
    let lone = json!({"path": "a.rs", "endLine": 9});
    assert_left(ToolId::LocalFetch, &request(&lone), "/queries/0/endLine");
    let taken = json!({"path": "a.rs", "ranges": [{"startLine": 5}], "startLine": 3});
    assert_left(ToolId::LocalFetch, &request(&taken), "/queries/0/startLine");
    let mut above = json!({"path": "a.rs", "ranges": two});
    above["ranges"][1]["view"] = json!("compact");
    assert_left(
        ToolId::LocalFetch,
        &request(&above),
        "/queries/0/ranges/1/view",
    );
}

/// A row refused for another reason is refused as read, and states no note;
/// the other rows of the batch state theirs.
#[test]
fn a_moved_field_of_a_row_that_still_fails_states_no_note() {
    let row = json!({"operation": "issue", "owner": "a", "repo": "b", "state": "open"});
    let failing = with(&row, "zzUndeclared", json!(1));
    let (input, notes) = normalized_input("ghSearchHistory", json!({"queries": [failing, row]}));
    assert_eq!(notes, ["read queries[1]: state as filters.state"]);
    assert_eq!(input["queries"][0]["filters"]["state"], "open");
    let shown = refusal(ToolId::GhSearchHistory, &input).expect("row 0 is refused");
    assert!(shown.contains("'zzUndeclared'"), "{shown}");
    assert!(!shown.contains("'state'"), "{shown}");
}

/// Private progress has no place a caller may reach, and a call that bills
/// runs only as sent.
#[test]
fn neither_private_progress_nor_a_billed_call_is_moved() {
    let private = json!({"operation": "pullRequest", "owner": "a", "repo": "b",
        "filters": {"state": "open", "page": 3}});
    assert!(crate::contracts::state_fields(ToolId::GhSearchHistory).contains("page"));
    assert_left(
        ToolId::GhSearchHistory,
        &request(&private),
        "/queries/0/filters/page",
    );
    let billed = examples()
        .into_iter()
        .find(|(tool, row)| *tool == ToolId::Clasify && row.get("source").is_some())
        .map(|(_, row)| row);
    let mut billed = billed.expect("a clasify row with a source");
    let tool = billed["source"]["tool"].take();
    billed["source"]
        .as_object_mut()
        .expect("source")
        .shift_remove("tool");
    billed["tool"] = tool;
    let sent = request(&billed);
    assert_eq!(
        normalized_readings("clasify", sent.clone()),
        (sent, Vec::new())
    );
}

/// `call` with the value at each `from` of `moves` taken out, and an object
/// left empty with it, then set at its `to`, as it is spelled there.
fn moved(call: &Value, moves: &[&(String, String, Value)]) -> Value {
    let mut call = call.clone();
    for (from, _, _) in moves {
        let (holder, field) = from.rsplit_once('/').expect("a pointer");
        let held = call.pointer_mut(holder).and_then(Value::as_object_mut);
        let held = held.expect("an object");
        held.shift_remove(field).expect("held");
        if held.is_empty() && holder != "/queries/0" {
            let (row, object) = holder.rsplit_once('/').expect("a pointer");
            let row = call.pointer_mut(row).and_then(Value::as_object_mut);
            row.expect("a row").shift_remove(object);
        }
    }
    for (_, to, value) in moves {
        let (holder, field) = to.rsplit_once('/').expect("a pointer");
        if call.pointer(holder).is_none() {
            let (row, object) = holder.rsplit_once('/').expect("a pointer");
            call.pointer_mut(row).expect("a row")[object] = json!({});
        }
        call.pointer_mut(holder).expect("an object")[field] = value.clone();
    }
    call
}

/// Two fields out of place at once, each in a spelling its place reads: where
/// each alone reads as sent in its place, so do both. Beside `queries`,
/// beside their object, or inside an object that takes neither.
#[test]
fn two_misplaced_fields_read_as_each_alone_does() {
    on_every_tool(|forms, wrong| {
        let tool = forms[0].tool;
        let read = |call: &Value| {
            let (input, _) = normalized_input(tool.as_str(), call.clone());
            runs(tool, &input).then_some(input)
        };
        let mut pairs = 0;
        for form in forms {
            let own: Vec<(Place, Value)> = places(form)
                .into_iter()
                .filter(|(place, value)| form.runs(&place.set(&form.row, value.clone())))
                .collect();
            for at in 0..own.len() {
                let two = [&own[at], &own[(at + 1) % own.len()]];
                let both = two.iter().fold(form.row.clone(), |row, (place, value)| {
                    place.set(&row, value.clone())
                });
                let placed = request(&both);
                let Some(meant) = read(&placed) else {
                    continue;
                };
                let neither = form.objects.iter().find(|(_, (members, listed))| {
                    !listed
                        && two
                            .iter()
                            .all(|(place, _)| !members.contains_key(place.name))
                });
                let beside = |place: &Place| match place.object {
                    None => format!("/{}", place.name),
                    Some(_) => format!("/queries/0/{}", place.name),
                };
                let inside = |place: &Place| match (place.object, neither) {
                    (None, Some((object, _))) => format!("/queries/0/{object}/{}", place.name),
                    _ => beside(place),
                };
                for shape in 0..2 {
                    for out in [&beside as &dyn Fn(&Place) -> String, &inside] {
                        let moves = two.map(|(place, value)| {
                            let shapes = shapes(value);
                            let from = format!("/queries/0/{}", place.path().replace('.', "/"));
                            let value = shapes[shape.min(shapes.len() - 1)].clone();
                            (from, out(place), value)
                        });
                        let alone = |one: &(String, String, Value)| {
                            read(&moved(&placed, &[one])).as_ref() == Some(&meant)
                        };
                        if moves[0].0 == moves[1].0 || !moves.iter().all(alone) {
                            continue;
                        }
                        pairs += 1;
                        let sent = moved(&placed, &[&moves[0], &moves[1]]);
                        if read(&sent).as_ref() != Some(&meant) {
                            let (input, notes) = normalized_input(tool.as_str(), sent.clone());
                            let refused = refusal(tool, &input).unwrap_or_default();
                            let line = refused.lines().next().unwrap_or_default();
                            wrong.push(format!("{tool:?} {sent}: {notes:?} {line}"));
                        }
                    }
                }
            }
        }
        println!("{tool:?}: {pairs} pairs");
    });
}

/// The measured pair: each needs its value read and its place found.
#[test]
fn two_row_fields_beside_the_queries_that_need_reading_run() {
    let sent = json!({"include": "*.rs", "exclude": "target/**",
        "queries": [{"operation": "files", "path": "src"}]});
    let (input, _) = normalized_input("structureSearch", sent);
    assert_eq!(
        input,
        json!({"queries": [{"operation": "files", "path": "src",
            "include": ["*.rs"], "exclude": ["target/**"]}]})
    );
    assert_eq!(refusal(ToolId::StructureSearch, &input), None);
}
