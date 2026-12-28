//! One key order per list. Every element of a list a row states, and every
//! object inside one that the output schema gives named properties, states
//! its keys in one order: the order the list's first elements built them in,
//! so two rows of one list never differ by how they were built. The embedded
//! output schema lists properties by name, not by declaration, so it says
//! which objects have a shape and the rows say in what order. A record (a
//! map the schema types by value alone, whose order may rank its entries) is
//! never touched, nor is an object the schema does not describe.
//!
//! A call a row emits (`next.*`, `related[]`, a row's own lead) states each
//! query of its input in the order the target tool publishes its fields; a
//! field it does not publish keeps its place after them.
//!
//! A result row states whether it holds evidence before the evidence: its
//! `status` (and `rowPart`) before its `data`; in its `data`, after its
//! identity, the disclosures and totals its contract leads with
//! (`hoistPlan.lead`: why it is short, its other disclosures, its counts),
//! then everything else in the order it was built.
//!
//! The pass moves keys and nothing else: no key or value is added, dropped
//! or changed.
use crate::contracts::output_fields::executable_call;
use crate::contracts::{child_schemas, item_schemas, property_order};
use crate::id::ToolId;
use serde_json::{Map, Value};
use std::collections::HashMap;

type Schema = &'static Value;

/// The schemas that describe one place of a value, with what they say of
/// its keys and of the places below it, read once per pass.
struct Place {
    schemas: Vec<Schema>,
    /// The keys the schemas declare, in their published order.
    declared: Option<Vec<&'static str>>,
    /// The keys the objects read here stated, first seen first.
    stated: Vec<String>,
    members: HashMap<String, usize>,
    items: Option<usize>,
}

/// The places of one root schema (a tool's output rows, or its queries),
/// found as a value walks them.
struct Places {
    defs: Schema,
    places: Vec<Place>,
}

/// The place every value starts at.
const ROOT: usize = 0;

impl Places {
    fn new(defs: Schema, root: Vec<Schema>) -> Self {
        let mut places = Self {
            defs,
            places: Vec::new(),
        };
        places.add(root);
        places
    }

    fn add(&mut self, schemas: Vec<Schema>) -> usize {
        self.places.push(Place {
            schemas,
            declared: None,
            stated: Vec::new(),
            members: HashMap::new(),
            items: None,
        });
        self.places.len() - 1
    }

    /// The place of the member `key` of an object at `at`.
    fn member(&mut self, at: usize, key: &str) -> usize {
        if let Some(found) = self.places[at].members.get(key) {
            return *found;
        }
        let schemas = self.places[at]
            .schemas
            .iter()
            .flat_map(|schema| child_schemas(schema, self.defs, key))
            .collect();
        let found = self.add(schemas);
        self.places[at].members.insert(key.to_owned(), found);
        found
    }

    /// The place of an element of a list at `at`.
    fn item(&mut self, at: usize) -> usize {
        if let Some(found) = self.places[at].items {
            return found;
        }
        let schemas = self.places[at]
            .schemas
            .iter()
            .flat_map(|schema| item_schemas(schema, self.defs))
            .collect();
        let found = self.add(schemas);
        self.places[at].items = Some(found);
        found
    }

    /// The keys the schemas at `at` declare, in the order they publish them.
    fn declared(&mut self, at: usize) -> &[&'static str] {
        let defs = self.defs;
        let place = &mut self.places[at];
        place.declared.get_or_insert_with(|| {
            let mut declared = Vec::new();
            for schema in &place.schemas {
                for name in property_order(schema, defs) {
                    if !declared.contains(&name) {
                        declared.push(name);
                    }
                }
            }
            declared
        })
    }

    /// The key order at `at` once `map` is read there: the order earlier
    /// objects stated their keys in, with each key `map` adds placed right
    /// after the key `map` states before it, or after every stated key when
    /// `map` states none before it. An element that holds a key the earlier
    /// ones lacked keeps it where it built it: a file's `declarations` after
    /// its `path`, before its `matches`, even when the list's first file has
    /// no declarations. The keys earlier objects stated keep their order.
    /// Empty where the schemas name no property: a record, or a value they
    /// do not reach.
    fn stated(&mut self, at: usize, map: &Map<String, Value>) -> &[String] {
        if self.declared(at).is_empty() {
            return &[];
        }
        let stated = &mut self.places[at].stated;
        let mut after = None;
        for key in map.keys() {
            let place = match stated.iter().position(|known| known == key) {
                Some(place) => place,
                None => {
                    let place = after.map_or(stated.len(), |before: usize| before + 1);
                    stated.insert(place, key.clone());
                    place
                }
            };
            after = Some(place);
        }
        stated
    }
}

/// The schemas of one result row's `data` in `tool`'s output contract.
fn output_places(tool: ToolId) -> Option<Places> {
    let schema = &crate::contracts::tool_contract(tool).ok()?["outputSchema"];
    let defs = &schema["$defs"];
    let data = child_schemas(schema, defs, "results")
        .into_iter()
        .flat_map(|results| item_schemas(results, defs))
        .flat_map(|row| child_schemas(row, defs, "data"))
        .collect();
    Some(Places::new(defs, data))
}

/// The schemas of one query of `tool`, as its published input lists them.
fn query_places(tool: ToolId) -> Option<Places> {
    let schema = crate::contracts::published_input_schema(tool)?;
    let defs = &schema["$defs"];
    let query = child_schemas(schema, defs, "queries")
        .into_iter()
        .flat_map(|queries| item_schemas(queries, defs))
        .collect();
    Some(Places::new(defs, query))
}

struct Pass {
    output: Places,
    /// The query places of each tool a call of this response names.
    queries: HashMap<ToolId, Option<Places>>,
}

impl Pass {
    /// Orders what `value` (at `at` of the output schema) holds. `listed`:
    /// the value is an element of a list or sits inside one, so its own keys
    /// take the list's order as well.
    fn order(&mut self, value: &mut Value, at: usize, listed: bool) {
        match value {
            Value::Array(items) => {
                let at = self.output.item(at);
                for item in items {
                    self.order(item, at, true);
                }
            }
            Value::Object(map) => {
                if listed {
                    reorder(map, self.output.stated(at, map));
                }
                if executable_call(map) {
                    self.order_call(map);
                    return;
                }
                for (key, member) in map.iter_mut() {
                    if member.is_array() || member.is_object() {
                        let at = self.output.member(at, key);
                        self.order(member, at, listed);
                    }
                }
            }
            _ => {}
        }
    }

    /// Orders each query of a call's input as its target tool declares it.
    fn order_call(&mut self, call: &mut Map<String, Value>) {
        let Some(target) = call
            .get("tool")
            .and_then(Value::as_str)
            .and_then(ToolId::from_name)
        else {
            return;
        };
        let Some(places) = self
            .queries
            .entry(target)
            .or_insert_with(|| query_places(target))
        else {
            return;
        };
        let queries = call
            .get_mut("input")
            .and_then(|input| input.get_mut("queries"))
            .and_then(Value::as_array_mut);
        for query in queries.into_iter().flatten() {
            order_declared(query, places, ROOT);
        }
    }
}

/// Orders `value` and everything below it as `places` publishes from `at`.
fn order_declared(value: &mut Value, places: &mut Places, at: usize) {
    match value {
        Value::Array(items) => {
            let at = places.item(at);
            for item in items {
                order_declared(item, places, at);
            }
        }
        Value::Object(map) => {
            reorder(map, places.declared(at));
            for (key, member) in map.iter_mut() {
                if member.is_array() || member.is_object() {
                    let at = places.member(at, key);
                    order_declared(member, places, at);
                }
            }
        }
        _ => {}
    }
}

/// Moves the keys `order` names to the front of `map`, in that order; the
/// rest keep their own order after them.
fn reorder(map: &mut Map<String, Value>, order: &[impl AsRef<str>]) {
    let rank = |key: &str| {
        order
            .iter()
            .position(|name| name.as_ref() == key)
            .unwrap_or(order.len())
    };
    let mut last = 0;
    let ordered = map.keys().all(|key| {
        let rank = rank(key);
        let holds = rank >= last;
        last = rank;
        holds
    });
    if ordered {
        return;
    }
    let mut entries: Vec<(String, Value)> = std::mem::take(map).into_iter().collect();
    entries.sort_by_key(|(key, _)| rank(key));
    map.extend(entries);
}

/// Gives every list of every result row of `tool` one key order, and every
/// emitted call's queries their target's published one (see the module text).
pub fn order_rows(tool: ToolId, structured: &mut Value) {
    let Some(rows) = structured.get_mut("results").and_then(Value::as_array_mut) else {
        return;
    };
    let Some(output) = output_places(tool) else {
        return;
    };
    let mut pass = Pass {
        output,
        queries: HashMap::new(),
    };
    let order = row_order(tool);
    for row in rows {
        if let Some(fields) = row.as_object_mut() {
            reorder(fields, &ROW_LEAD);
        }
        if let Some(data) = row.get_mut("data") {
            identity_first(data);
            lead_after_identity(data, order);
            pass.order(data, ROOT, false);
        }
    }
}

/// The keys a result row states before its `data`, in this order: which
/// question it answers, whether it holds evidence, which part of a split
/// row it is.
const ROW_LEAD: [&str; 3] = ["index", "status", "rowPart"];

/// A disclosure that pages (e.g. a checkout's skipped paths) belongs
/// after the evidence. Other disclosures and totals follow the identity.
#[derive(Default)]
struct RowOrder {
    lead: Vec<String>,
    paged: Vec<String>,
}

fn row_order(tool: ToolId) -> &'static RowOrder {
    static ORDERS: [std::sync::OnceLock<RowOrder>; ToolId::ALL.len()] =
        [const { std::sync::OnceLock::new() }; ToolId::ALL.len()];
    ORDERS[tool.index()].get_or_init(|| {
        let Ok(contract) = crate::contracts::tool_contract(tool) else {
            return RowOrder::default();
        };
        let paths = &crate::contracts::output_fields::page_context_fields(tool).fixed_paths;
        let (paged, lead) = contract["hoistPlan"]["lead"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .partition(|name| {
                paths
                    .iter()
                    .any(|path| path.strip_prefix("/data/") == Some(name.as_str()))
            });
        RowOrder { lead, paged }
    })
}

fn lead_after_identity(data: &mut Value, order: &RowOrder) {
    let Some(map) = data.as_object_mut() else {
        return;
    };
    let first: Vec<&str> = identity_names()
        .iter()
        .chain(&order.lead)
        .map(String::as_str)
        .collect();
    reorder(map, &first);
    for name in &order.paged {
        if let Some((key, value)) = map.shift_remove_entry(name) {
            map.insert(key, value);
        }
    }
}

/// The identity names every tool's rows may state (each tool's
/// `hoistPlan.batch.identity`, the contract's one vocabulary), in the
/// contract's reading order: owner, repo, ref, commit, root. Each tool lists
/// its own in that order, so each name joins right after the one its list
/// states before it.
fn identity_names() -> &'static [String] {
    static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: Vec<String> = Vec::new();
        for tool in ToolId::ALL {
            let Ok(contract) = crate::contracts::tool_contract(tool) else {
                continue;
            };
            let pointers = contract["hoistPlan"]["batch"]["identity"].as_array();
            let mut after: Option<usize> = None;
            for pointer in pointers.into_iter().flatten().filter_map(Value::as_str) {
                let Some(name) = pointer
                    .strip_prefix("/data/")
                    .filter(|name| !name.contains('/'))
                else {
                    continue;
                };
                let at = match names.iter().position(|known| known == name) {
                    Some(at) => at,
                    None => {
                        let at = after.map_or(0, |before| before + 1);
                        names.insert(at, name.to_owned());
                        at
                    }
                };
                after = Some(at);
            }
        }
        names
    })
}

/// A row's identity leads its data, in reading order: where the evidence is
/// (owner, repo, ref, commit, root) reads before the evidence, alike on
/// every tool. It moves keys only.
fn identity_first(data: &mut Value) {
    let Some(map) = data.as_object_mut() else {
        return;
    };
    let names = identity_names();
    if !names.iter().any(|name| map.contains_key(name)) {
        return;
    }
    let mut rest = std::mem::take(map);
    for name in names {
        if let Some(value) = rest.shift_remove(name) {
            map.insert(name.clone(), value);
        }
    }
    map.extend(rest);
}

#[cfg(test)]
mod tests;
