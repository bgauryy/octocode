//! A declared field sent one level from where it goes: `matchIn` beside
//! `operation`, where `filters` takes it, or `limit` inside `filters`, where
//! the row takes it. The contract's schema alone says where a field goes, so
//! no field is listed here. The field is read in its place only when
//!
//! - its own object does not declare it;
//! - exactly one object one level away (the one holding its object, or one
//!   its object holds) declares it for the row's operation;
//! - that place is empty;
//! - the row, read so, has no issue at that place and one issue less.
//!
//! A field whose place holds a value already is sent twice. The copy that says
//! the same, as its place reads it (`"60000"` for `60000`, `"a"` for `["a"]`),
//! is left out silently. One that says something else is left out, and said,
//! only when the field cannot change which rows come back (`responseChars`,
//! `view`, `sort`): what its own place holds is read.
//!
//! Between a request and its rows one value is said of every row: a request
//! field the rows that hold it agree on goes beside `queries`, and a row field
//! beside `queries` goes in each row that does not set it, when every row
//! takes it.
//!
//! Anything else stays as sent, for validation to refuse: two places, another
//! value for a filter already there, a value of another kind, a list of
//! several items (which one is meant?), rows that disagree. Private progress
//! is no place: only an issued cursor carries it. Every such reading is
//! stated, so a field that widens what a call reads (`includeIgnored`) never
//! takes effect unseen.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use serde_json::{Map, Value};

use super::super::schema_facts::{
    additional_schemas, always_required, child_schemas, forbids, item_schemas, property_names,
    property_schemas, resolve_ref,
};
use super::{Note, notes};
use crate::contracts::field_effects::{narrows, request_narrows};
use crate::contracts::issue::ValidationIssue;
use crate::contracts::validate::BatchIssues;
use crate::id::ToolId;

/// How a call is tried.
pub(super) struct Judge<'a> {
    /// The call as its values are read.
    pub(super) read: &'a dyn Fn(&Value) -> Value,
    /// What validation refuses of a call so read; `None` when it cannot say.
    pub(super) issues: &'a dyn Fn(&Value) -> Option<Rc<BatchIssues>>,
}

/// One field read in its place: the paths it was sent at and the paths it goes
/// to, each from the request. Several between the request and its rows, or a
/// list's items.
#[derive(Debug)]
struct Move {
    from: Vec<Vec<String>>,
    to: Vec<Vec<String>>,
}

/// A call after one [`Move`].
struct Step {
    sent: Value,
    read: Value,
    issues: usize,
    /// The readings as the call's warning states them; none for a copy.
    said: Vec<String>,
}

/// Each misplaced field of `request` set in its one place, and the notes that
/// say so; `None` when none was. `request` is refused, and `read` is it as its
/// values are read.
pub(super) fn read_misplaced(
    id: ToolId,
    request: &mut Value,
    read: &Value,
    judge: &Judge<'_>,
) -> Option<Vec<Note>> {
    let count = request.get("queries")?.as_array()?.len();
    let contract = Contract::of(id)?;
    let mut settled = settle(&contract, request, (read.clone(), 0), judge, &|call, _| {
        contract.across(call, judge)
    });
    let mut said: Vec<Note> = settled.said.drain(..).map(|said| (None, said)).collect();
    let mut made = settled.any;
    // Below the request each row is read alone, so one row's issues never
    // hide what another's field fits.
    for index in 0..count {
        let mut call = serde_json::json!({ "queries": [request["queries"][index]] });
        let read = (judge.read)(&call);
        let moved = settle(
            &contract,
            &mut call,
            (read, ROW_DEPTH),
            judge,
            &|_, read| contract.within_row(read),
        );
        if moved.any {
            made = true;
            request["queries"][index] = call["queries"][0].take();
            said.extend(moved.said.into_iter().map(|said| (Some(index), said)));
        }
    }
    made.then_some(said)
}

/// Whether `value`, what a row holds as `name`, holds a field that place does
/// not declare, in any shape a value is read from (an object, a list of them,
/// either as JSON text): dropping `name` would drop that field with it.
pub(super) fn holds_another_field(id: ToolId, name: &str, value: &Value) -> bool {
    Contract::of(id).is_some_and(|contract| {
        let schemas = property_schemas(contract.query, contract.defs, name);
        contract.undeclared(&schemas, value)
    })
}

/// The segments of a row's own path (`queries.<n>`).
const ROW_DEPTH: usize = 2;

/// What [`settle`] did: whether any field was placed or left out, and the
/// readings to say.
#[derive(Default)]
struct Settled {
    any: bool,
    said: Vec<String>,
}

/// `call` with every misplaced field in its place, one at a time: a field
/// that needs another (`endLine` without its `startLine`) is tried again once
/// that one is placed. Each step leaves fewer issues, so the steps end. The
/// call is judged as it is read without the fields still beside its rows
/// ([`Contract::judged`]), so one of them never hides what another reads as.
/// Where no one move helps (an object the row does not take, holding several
/// of its fields), they are tried together.
/// The call's paths are said from `depth` on.
fn settle(
    contract: &Contract<'_>,
    call: &mut Value,
    (mut read, depth): (Value, usize),
    judge: &Judge<'_>,
    moves: &dyn Fn(&Value, &Value) -> Vec<Move>,
) -> Settled {
    let mut made = Settled::default();
    let mut steps = moves(call, &read);
    // Most refused calls hold nothing out of place: they are judged no more.
    if steps.is_empty() {
        return made;
    }
    let Some((_, issues, beside)) = contract.judged(call, judge) else {
        return made;
    };
    let mut issues = issues.iter().count() + beside;
    while issues > 0 {
        let step = steps
            .iter()
            .find_map(|step| step.tried(contract, call, (&read, depth), judge, issues))
            .or_else(|| together(&steps, contract, call, (&read, depth), judge, issues));
        let Some(step) = step else {
            break;
        };
        (*call, read, issues) = (step.sent, step.read, step.issues);
        made.any = true;
        made.said.extend(step.said);
        steps = moves(call, &read);
    }
    made
}

/// The call after every one of `moves` to a place that is free, judged as one
/// [`Move::tried`].
fn together(
    moves: &[Move],
    contract: &Contract<'_>,
    call: &Value,
    (read, depth): (&Value, usize),
    judge: &Judge<'_>,
    issues: usize,
) -> Option<Step> {
    let mut sent = call.clone();
    let mut said = Vec::new();
    let mut places = Vec::new();
    for step in moves {
        if step.to.iter().any(|to| held(&sent, to).is_some()) {
            continue;
        }
        sent = step.applied(&sent, read, false)?;
        said.push(step.reading(depth));
        places.extend(&step.to);
    }
    let (after, left, beside) = contract.judged(&sent, judge)?;
    let count = left.iter().count() + beside;
    let in_place = |issue: &ValidationIssue| places.iter().any(|to| issue.path.starts_with(to));
    let runs = said.len() > 1 && count < issues && !left.iter().any(in_place);
    runs.then_some(Step {
        sent,
        read: after,
        issues: count,
        said,
    })
}

impl Move {
    /// The call after this move, when it leaves fewer than `issues` and none
    /// at the field's place, and loses nothing the call asked for.
    fn tried(
        &self,
        contract: &Contract<'_>,
        call: &Value,
        (read, depth): (&Value, usize),
        judge: &Judge<'_>,
        issues: usize,
    ) -> Option<Step> {
        let taken = self.to.iter().all(|to| held(call, to).is_some());
        let sent = self.applied(call, read, taken)?;
        let (after, left, beside) = contract.judged(&sent, judge)?;
        let in_place = |issue: &ValidationIssue| {
            let mut places = self.to.iter();
            places.any(|to| issue.path.starts_with(to))
        };
        let count = left.iter().count() + beside;
        if count >= issues || left.iter().any(in_place) {
            return None;
        }
        let said = if taken {
            let others = self.others(contract, call, &sent, judge)?;
            if !others.is_empty() && self.narrows(contract.id) {
                return None;
            }
            let dropped = || {
                let beside = match self.to.as_slice() {
                    [place] if place.len() == 1 => " beside queries",
                    _ => "",
                };
                format!(
                    "{} dropped: {}{beside} is read instead",
                    named(&others, depth),
                    named(&self.to, depth)
                )
            };
            (!others.is_empty()).then(dropped).into_iter().collect()
        } else {
            vec![self.reading(depth)]
        };
        Some(Step {
            sent,
            read: after,
            issues: count,
            said,
        })
    }

    /// The field read in its place, as a warning states it.
    fn reading(&self, depth: usize) -> String {
        format!("{} as {}", named(&self.from, depth), named(&self.to, depth))
    }

    /// The paths of `from` whose value, in the field's place, makes another
    /// request than the one there makes. `sent` is `call` without them.
    fn others(
        &self,
        contract: &Contract<'_>,
        call: &Value,
        sent: &Value,
        judge: &Judge<'_>,
    ) -> Option<Vec<Vec<String>>> {
        let (alone, _) = contract.alone(sent)?;
        let meant = (judge.read)(&alone);
        let mut others = Vec::new();
        for path in &self.from {
            let value = held(call, path)?;
            let mut copied = alone.clone();
            for to in &self.to {
                *copied.pointer_mut(&crate::json_pointer::of(to))? = value.clone();
            }
            if (judge.read)(&copied) != meant {
                others.push(path.clone());
            }
        }
        Some(others)
    }

    /// Whether the field can change which rows come back.
    fn narrows(&self, id: ToolId) -> bool {
        self.to.iter().any(|to| match to.as_slice() {
            [field] => request_narrows(field),
            [_, _, field, ..] => narrows(id, field),
            _ => true,
        })
    }

    /// `call` with the field moved. An object on the way written as JSON text,
    /// or as the one item of its list, is taken as `read` holds it, and an
    /// object the field leaves empty is left out, as it is when the field is
    /// sent in its place. A place `taken` keeps what it holds.
    fn applied(&self, call: &Value, read: &Value, taken: bool) -> Option<Value> {
        let mut call = call.clone();
        for path in self.from.iter().chain(&self.to) {
            for depth in 1..path.len() {
                let at = crate::json_pointer::of(&path[..depth]);
                let (Some(sent), Some(meant)) = (call.pointer_mut(&at), read.pointer(&at)) else {
                    continue;
                };
                if std::mem::discriminant(&*sent) != std::mem::discriminant(meant) {
                    *sent = meant.clone();
                }
            }
        }
        let mut value = Value::Null;
        for path in &self.from {
            let (field, holder) = path.split_last()?;
            value = call
                .pointer_mut(&crate::json_pointer::of(holder))?
                .as_object_mut()?
                .shift_remove(field)?;
        }
        if !taken {
            for path in &self.to {
                set(&mut call, path, value.clone())?;
            }
        }
        for path in &self.from {
            drop_emptied(&mut call, &path[..path.len() - 1]);
        }
        Some(call)
    }
}

/// One field's `paths` as a note names them, from `depth` on: `matchIn`,
/// `queries[0,2].view`.
fn named(paths: &[Vec<String>], depth: usize) -> String {
    let (Some(first), Some(at)) = (paths.first(), differing(paths)) else {
        return paths
            .first()
            .map_or_else(String::new, |path| notes::label(&path[depth..]));
    };
    let mut path = first.clone();
    let several: Vec<&str> = paths.iter().map(|path| path[at].as_str()).collect();
    let (holder, below) = (notes::label(&path[depth..at]), path.split_off(at + 1));
    format!("{holder}[{}].{}", several.join(","), notes::label(&below))
}

/// The segment in which `paths`, of one length, differ: the index of a row
/// or of a list's item.
fn differing(paths: &[Vec<String>]) -> Option<usize> {
    let first = paths.first()?;
    (0..first.len()).find(|at| paths.iter().any(|path| path.get(*at) != first.get(*at)))
}

/// What `call` holds at `path`, an object on the way written as JSON text or
/// as its list's one item included.
fn held(call: &Value, path: &[String]) -> Option<Value> {
    let Some((name, rest)) = path.split_first() else {
        return Some(call.clone());
    };
    match call {
        Value::String(text) => held(&serde_json::from_str(text).ok()?, path),
        Value::Object(fields) => held(fields.get(name)?, rest),
        Value::Array(items) => match name.parse::<usize>() {
            Ok(index) => held(items.get(index)?, rest),
            Err(_) => match items.as_slice() {
                [only] => held(only, path),
                _ => None,
            },
        },
        _ => None,
    }
}

/// `value` set at `path` of `slot`, each object or one-item list on the way
/// made when it is absent; `None` when a value is there already.
fn set(slot: &mut Value, path: &[String], value: Value) -> Option<()> {
    let (name, rest) = path.split_first()?;
    let next = match slot {
        Value::Array(items) => {
            let index: usize = name.parse().ok()?;
            if index == items.len() {
                items.push(Value::Object(Map::new()));
            }
            items.get_mut(index)?
        }
        Value::Object(fields) => {
            let Some(below) = rest.first() else {
                return fields.insert(name.clone(), value).is_none().then_some(());
            };
            fields.entry(name.clone()).or_insert_with(|| {
                if below.parse::<usize>().is_ok() {
                    Value::Array(Vec::new())
                } else {
                    Value::Object(Map::new())
                }
            })
        }
        _ => return None,
    };
    set(next, rest, value)
}

/// The object or list at `path` removed when nothing is left in it, then the
/// one that held it. A row stays.
fn drop_emptied(call: &mut Value, path: &[String]) {
    let mut path = path;
    while let Some((name, holder)) = path.split_last()
        && holder.len() >= 2
    {
        let empty = match call.pointer(&crate::json_pointer::of(path)) {
            Some(Value::Object(fields)) => fields.is_empty(),
            Some(Value::Array(items)) => items.is_empty(),
            _ => false,
        };
        if !empty {
            return;
        }
        match call.pointer_mut(&crate::json_pointer::of(holder)) {
            Some(Value::Object(fields)) => {
                fields.shift_remove(name);
            }
            // One of several stays: without it the list would say less.
            Some(Value::Array(items)) if items.len() == 1 => items.clear(),
            _ => return,
        }
        path = holder;
    }
}

/// The fields an object declares, each with its schemas.
type Fields<'a> = BTreeMap<&'a str, Vec<&'a Value>>;

/// What a tool's contract declares of its request and rows.
struct Contract<'a> {
    id: ToolId,
    query: &'a Value,
    defs: &'a Value,
    /// The request's own fields, its rows aside.
    request: BTreeSet<&'a str>,
    private: &'a BTreeSet<String>,
}

/// One object of a call: where it sits, what it holds, the fields it
/// declares, and whether it is one of several items of a list, so that what
/// is said above it is said of all of them.
struct Object<'v, 'a> {
    at: Vec<String>,
    holds: &'v Map<String, Value>,
    declares: Fields<'a>,
    one_of_several: bool,
}

/// A place one level from a misplaced field that declares it: its path, or
/// one in each item of a list whose items all hold the field already; `None`
/// when it is one of several, or no object takes it.
type Place = Option<Vec<Vec<String>>>;

impl<'a> Contract<'a> {
    fn of(id: ToolId) -> Option<Self> {
        let tool: &'static Value = super::super::tool_contract(id).ok()?;
        let (input, query) = (&tool["inputSchema"], &tool["querySchema"]);
        Some(Self {
            id,
            query,
            defs: &query["$defs"],
            request: property_names(input, &input["$defs"]),
            private: super::super::state_fields(id),
        })
    }

    /// `call` without the fields beside its rows that the request does not
    /// declare, and how many there are: one of them leaves the whole call
    /// unread.
    fn alone(&self, call: &Value) -> Option<(Value, usize)> {
        let mut alone = call.clone();
        let request = alone.as_object_mut()?;
        let sent = request.len();
        request.retain(|field, _| self.request.contains(field.as_str()));
        let beside = sent - request.len();
        Some((alone, beside))
    }

    /// `call` [`alone`](Self::alone) as it is read, what validation refuses of
    /// that, and the number of fields left beside its rows, each a fault of
    /// its own.
    fn judged(&self, call: &Value, judge: &Judge<'_>) -> Option<(Value, Rc<BatchIssues>, usize)> {
        let (alone, beside) = self.alone(call)?;
        let read = (judge.read)(&alone);
        let issues = (judge.issues)(&read)?;
        Some((read, issues, beside))
    }

    /// The moves between `call`'s request and its rows: a request field every
    /// row that holds it agrees on, or the request holds too, and a row field
    /// every row takes: for the rows that do not set it, or a copy of what
    /// they all set. The rows are judged as read alone, since a field
    /// beside them leaves the whole call unread.
    fn across(&self, call: &Value, judge: &Judge<'_>) -> Vec<Move> {
        let mut found = Vec::new();
        let (Some(request), Some(rows)) = (
            call.as_object(),
            call.get("queries").and_then(Value::as_array),
        ) else {
            return found;
        };
        let Some(rows) = rows
            .iter()
            .map(Value::as_object)
            .collect::<Option<Vec<_>>>()
        else {
            return found;
        };
        let path = |index: usize, field: &str| {
            vec!["queries".to_owned(), index.to_string(), field.to_owned()]
        };
        let holding = |field: &str, held: bool| -> Vec<usize> {
            (0..rows.len())
                .filter(|index| rows[*index].contains_key(field) == held)
                .collect()
        };
        let at = |indexes: Vec<usize>, field: &str| {
            indexes
                .into_iter()
                .map(|index| path(index, field))
                .collect::<Vec<_>>()
        };
        for field in self.request.iter().filter(|field| **field != "queries") {
            let holders = holding(field, true);
            let mut values = holders.iter().map(|index| &rows[*index][*field]);
            let Some(value) = values.next() else {
                continue;
            };
            if request.contains_key(*field) || values.all(|other| other == value) {
                found.push(Move {
                    from: at(holders, field),
                    to: vec![vec![(*field).to_owned()]],
                });
            }
        }
        let beside: Vec<&String> = request
            .keys()
            .filter(|field| !self.request.contains(field.as_str()))
            .collect();
        if beside.is_empty() {
            return found;
        }
        let read = (judge.read)(&serde_json::json!({ "queries": call["queries"] }));
        let declared: Vec<Option<Fields<'a>>> = (0..rows.len())
            .map(|index| self.row_fields(read["queries"][index].as_object()?))
            .collect();
        for field in beside {
            let open = holding(field, false);
            let every = declared.iter().all(|fields| {
                fields
                    .as_ref()
                    .is_some_and(|fields| fields.contains_key(field.as_str()))
            });
            if every && !rows.is_empty() {
                let rows = if open.is_empty() {
                    holding(field, true)
                } else {
                    open
                };
                found.push(Move {
                    from: vec![vec![field.clone()]],
                    to: at(rows, field),
                });
            }
        }
        found
    }

    /// The moves below the one row of `call`: each field its object does not
    /// declare with exactly one place, in the order sent.
    fn within_row(&self, call: &Value) -> Vec<Move> {
        let mut found = Vec::new();
        if let Some(row) = call.pointer("/queries/0").and_then(Value::as_object)
            && let Some(declares) = self.row_fields(row)
        {
            let row = Object {
                at: vec!["queries".to_owned(), "0".to_owned()],
                holds: row,
                declares,
                one_of_several: false,
            };
            self.visit(&row, None, &mut found);
        }
        found
    }

    /// The fields the row's operation takes, over every form of it; `None`
    /// when its operation names no form. A tool taken as one text declares
    /// that text and the fields written beside it.
    fn row_fields(&self, row: &Map<String, Value>) -> Option<Fields<'a>> {
        if let Some(text) = crate::contracts::text_field(self.id) {
            let beside = crate::contracts::text_query::beside(self.id);
            return Some(
                std::iter::once(text)
                    .chain(beside.iter().map(String::as_str))
                    .map(|name| (name, Vec::new()))
                    .collect(),
            );
        }
        let mut forms = Vec::new();
        self.forms(self.query, &mut forms);
        let operation = row.get("operation");
        forms.retain(|form| match operation {
            Some(operation) => property_schemas(form, self.defs, "operation")
                .into_iter()
                .any(|schema| admits(resolve_ref(schema, self.defs), operation)),
            None => !always_required(form, self.defs).contains(&"operation"),
        });
        if forms.is_empty() {
            return None;
        }
        let mut fields = self.fields(&forms);
        fields.retain(|name, _| !self.private.contains(*name));
        Some(fields)
    }

    /// The forms a query schema is a union of.
    fn forms(&self, schema: &'a Value, forms: &mut Vec<&'a Value>) {
        let schema = resolve_ref(schema, self.defs);
        let union = ["anyOf", "oneOf"]
            .iter()
            .find_map(|key| schema.get(*key)?.as_array())
            .filter(|_| schema.get("properties").is_none());
        match union {
            Some(branches) => branches.iter().for_each(|form| self.forms(form, forms)),
            None => forms.push(schema),
        }
    }

    /// The fields `schemas` declare, each with the schemas it has in any. A
    /// part that forbids a field (`{"not": {}}`) declares it nowhere in its
    /// schema.
    fn fields(&self, schemas: &[&'a Value]) -> Fields<'a> {
        let mut fields = Fields::new();
        for schema in schemas {
            for name in property_names(schema, self.defs) {
                let declared = property_schemas(schema, self.defs, name);
                if !declared.iter().any(|schema| forbids(schema)) {
                    fields.entry(name).or_default().extend(declared);
                }
            }
        }
        fields
    }

    /// Whether `value` holds, at any depth, a key `schemas` do not declare
    /// where it stands.
    fn undeclared(&self, schemas: &[&'a Value], value: &Value) -> bool {
        match value {
            Value::Object(holds) => holds.iter().any(|(name, held)| {
                let inner: Vec<&Value> = schemas
                    .iter()
                    .flat_map(|schema| child_schemas(schema, self.defs, name))
                    .collect();
                inner.is_empty() || self.undeclared(&inner, held)
            }),
            Value::Array(items) => {
                let declared: Vec<&Value> = schemas
                    .iter()
                    .flat_map(|schema| item_schemas(schema, self.defs))
                    .collect();
                let inner = if declared.is_empty() {
                    schemas
                } else {
                    declared.as_slice()
                };
                items.iter().any(|item| self.undeclared(inner, item))
            }
            Value::String(text) => serde_json::from_str::<Value>(text)
                .ok()
                .filter(|held| held.is_object() || held.is_array())
                .is_some_and(|held| self.undeclared(schemas, &held)),
            _ => false,
        }
    }

    /// The fields of the object a field's `schemas` declare, and whether that
    /// object is the item of a list. `None` when it declares no object, or one
    /// of keys the caller names (a record).
    fn inside(&self, schemas: &[&'a Value]) -> Option<(Fields<'a>, bool)> {
        let open = |schemas: &[&'a Value]| {
            schemas
                .iter()
                .flat_map(|schema| additional_schemas(schema, self.defs))
                .any(|entry| entry.as_object().is_some_and(|entry| !entry.is_empty()))
        };
        let own = self.fields(schemas);
        if !own.is_empty() {
            return (!open(schemas)).then_some((own, false));
        }
        let items: Vec<&Value> = schemas
            .iter()
            .flat_map(|schema| item_schemas(schema, self.defs))
            .collect();
        let fields = self.fields(&items);
        (!fields.is_empty() && !open(&items)).then_some((fields, true))
    }

    /// The misplaced fields of `object`, below its row held by `holder`, then
    /// those of each object it holds.
    fn visit(
        &self,
        object: &Object<'_, 'a>,
        holder: Option<&Object<'_, 'a>>,
        found: &mut Vec<Move>,
    ) {
        let children: Vec<(&str, Fields<'a>, bool)> = object
            .declares
            .iter()
            .filter_map(|(name, schemas)| {
                let (fields, listed) = self.inside(schemas)?;
                Some((*name, fields, listed))
            })
            .collect();
        for field in undeclared(object) {
            let mut places: Vec<Place> = Vec::new();
            if let Some(holder) = holder.filter(|holder| holder.declares.contains_key(field)) {
                let clear = !object.one_of_several || holder.holds.contains_key(field);
                places.push(clear.then(|| vec![below(&holder.at, &[field])]));
            }
            for (name, fields, listed) in &children {
                if fields.contains_key(field) {
                    places.push(within(object, name, *listed, field));
                }
            }
            push_one(found, object, field, places);
        }
        for (name, fields, _) in children {
            let at = below(&object.at, &[name]);
            match object.holds.get(name) {
                Some(Value::Object(holds)) => self.visit(
                    &Object {
                        at,
                        holds,
                        declares: fields,
                        one_of_several: false,
                    },
                    Some(object),
                    found,
                ),
                Some(Value::Array(items)) => {
                    for (index, item) in items.iter().enumerate() {
                        let Some(holds) = item.as_object() else {
                            continue;
                        };
                        self.visit(
                            &Object {
                                at: below(&at, &[&index.to_string()]),
                                holds,
                                declares: fields.clone(),
                                one_of_several: items.len() > 1,
                            },
                            Some(object),
                            found,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether an `operation` schema admits `sent`: its literal, or one of them.
fn admits(schema: &Value, sent: &Value) -> bool {
    schema.get("const") == Some(sent)
        || schema
            .get("enum")
            .and_then(Value::as_array)
            .is_some_and(|literals| literals.contains(sent))
}

/// `object`'s fields it does not declare.
fn undeclared<'v>(object: &'v Object<'_, '_>) -> impl Iterator<Item = &'v str> {
    object
        .holds
        .keys()
        .map(String::as_str)
        .filter(|field| !object.declares.contains_key(field))
}

/// `at` with `names` below it.
fn below(at: &[String], names: &[&str]) -> Vec<String> {
    at.iter()
        .cloned()
        .chain(names.iter().map(|name| (*name).to_owned()))
        .collect()
}

/// `field` inside the object that `object` declares as `name`: in the one it
/// holds, or the one to make. Several items of a list are one place only when
/// each holds the field already.
fn within(object: &Object<'_, '_>, name: &str, listed: bool, field: &str) -> Place {
    let at = |names: &[&str]| below(&object.at, names);
    match object.holds.get(name) {
        None if listed => Some(vec![at(&[name, "0", field])]),
        None | Some(Value::Object(_)) => Some(vec![at(&[name, field])]),
        Some(Value::Array(items)) => {
            let clear = match items.as_slice() {
                [only] => only.is_object(),
                several => {
                    !several.is_empty() && several.iter().all(|item| item.get(field).is_some())
                }
            };
            clear.then(|| {
                (0..items.len())
                    .map(|index| at(&[name, &index.to_string(), field]))
                    .collect()
            })
        }
        Some(_) => None,
    }
}

/// `field` of `object` moved to its one place, when `places` is one.
fn push_one(found: &mut Vec<Move>, object: &Object<'_, '_>, field: &str, places: Vec<Place>) {
    if let Ok([Some(to)]) = <[Place; 1]>::try_from(places) {
        found.push(Move {
            from: vec![below(&object.at, &[field])],
            to,
        });
    }
}
