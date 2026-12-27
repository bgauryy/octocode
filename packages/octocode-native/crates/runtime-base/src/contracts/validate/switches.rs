//! What else a refused row must change to take the field it was refused for.
//! A refusal that names an operation, a view or a place is followed as it is
//! written, so each change is tried first on the row as it would be read, and
//! named with the rest of what makes it run: `operation:"get" without
//! filters`, `parser without path`.

use std::collections::HashSet;

use serde_json::{Map, Value, json};

use super::union::render_selector;
use super::{ValidationIssue, refused, sample};
use crate::contracts::normalize::normalized_input;
use crate::contracts::query_schema_value;
use crate::contracts::schema_facts::{operations, property_schemas};
use crate::id::ToolId;

/// Whether a row runs with a field where it holds it, and reads it there.
pub(super) enum Fit {
    Runs,
    Needs(Needs),
    /// No change tried makes it run. `taken`: the row takes the field, so it
    /// is the value that is at fault.
    Never {
        taken: bool,
    },
}

/// The least a row must change to take a field.
pub(super) struct Needs {
    /// The selectors to set (`operation one of "issues", "drift"`).
    selectors: Option<String>,
    changes: Changes,
}

/// The fields a row must add and the ones it must leave out, and the number
/// of faults it has either way that are left.
#[derive(Default, PartialEq, Eq)]
struct Changes {
    with: Vec<String>,
    without: Vec<String>,
    left: usize,
}

impl Changes {
    fn count(&self) -> usize {
        self.with.len() + self.without.len() + self.left
    }
}

impl Needs {
    /// The change as a refusal says it, after "it requires". `missing` is how
    /// the union names the fields a row lacks, their values with them.
    pub(super) fn said(&self, missing: Option<&str>) -> String {
        let Changes { with, without, .. } = &self.changes;
        let mut said = match (&self.selectors, with.as_slice()) {
            (Some(selectors), []) => selectors.clone(),
            (Some(selectors), with) => format!("{selectors} with {}", with.join(", ")),
            (None, []) => "a query".to_owned(),
            (None, with) => missing.map_or_else(|| with.join(" and "), str::to_owned),
        };
        if !without.is_empty() {
            said.push_str(&format!(" without {}", without.join(", ")));
        }
        said
    }
}

/// Whether the row's own operation takes the field at `path` within it
/// (`["filters","state"]`). A tool without operations takes what its forms
/// declare.
pub(crate) fn takes(tool: ToolId, row: &Value, path: &[String]) -> bool {
    let operations = operations(tool);
    operation(tool, row).is_none_or(|operation| {
        !operations.all.contains(&operation) || operations.taking(&place(path)).contains(&operation)
    })
}

/// The operations that take the field at `path` within a row, as a refusal
/// names them.
pub(super) fn taking(tool: ToolId, path: &[String]) -> String {
    let literals: Vec<Value> = operations(tool)
        .taking(&place(path))
        .iter()
        .map(|operation| json!(operation))
        .collect();
    render_selector("operation", &literals)
}

/// The operation `row` runs: the one it sends, else its contract's default.
fn operation(tool: ToolId, row: &Value) -> Option<&str> {
    row.get("operation")
        .or_else(|| query_schema_value(tool, None, "operation", "default"))
        .and_then(Value::as_str)
}

/// Whether `row`, which holds a field at `path`, runs, or the least it must
/// change to: the selectors that admit the field, the fields that form
/// requires and the ones it does not take. Of the selectors that need as few
/// changes, the ones that need the same are named together. A fault the row
/// has without the field is another refusal's to repair, and one a selector
/// repairs too makes that selector the better.
pub(super) fn fit(tool: ToolId, row: &Value, path: &[String]) -> Fit {
    let Some(own) = faults(tool, row) else {
        return Fit::Never { taken: true };
    };
    let mut plain = row.clone();
    remove(&mut plain, path);
    // An object it alone filled is no fault the row has without it.
    if let [holder, _, ..] = path
        && plain[holder].as_object().is_some_and(Map::is_empty)
    {
        remove(&mut plain, std::slice::from_ref(holder));
    }
    let others: HashSet<Fault> = faults(tool, &plain)
        .unwrap_or_default()
        .iter()
        .map(fault)
        .collect();
    let own: Vec<_> = own
        .into_iter()
        .filter(|issue| !others.contains(&fault(issue)))
        .collect();
    if own.is_empty() && keeps(tool, row, path) {
        return Fit::Runs;
    }
    let mut best: Option<(Changes, Vec<Map<String, Value>>)> = None;
    for selectors in candidates(tool, row, path, &own) {
        let mut row = row.clone();
        for (name, literal) in &selectors {
            row[name] = literal.clone();
        }
        let Some(changes) = changes(tool, row, path, &others) else {
            continue;
        };
        match &mut best {
            Some((known, named)) if *known == changes => named.push(selectors),
            Some((known, _)) if known.count() <= changes.count() => {}
            _ => best = Some((changes, vec![selectors])),
        }
    }
    let Some((changes, named)) = best else {
        let unknown = |issue: &ValidationIssue| {
            is_unknown(issue) && issue.path.get(2..).is_some_and(|at| path.starts_with(at))
        };
        return Fit::Never {
            taken: !own.iter().any(unknown),
        };
    };
    Fit::Needs(Needs {
        selectors: rendered(&named),
        changes,
    })
}

/// The selectors to try: each operation that takes the field, when the row's
/// own does not, else the row as it is and the ones the union names.
fn candidates(
    tool: ToolId,
    row: &Value,
    path: &[String],
    issues: &[ValidationIssue],
) -> Vec<Map<String, Value>> {
    if !takes(tool, row, path) {
        return operations(tool)
            .taking(&place(path))
            .iter()
            .map(|operation| Map::from_iter([("operation".to_owned(), json!(operation))]))
            .collect();
    }
    let alternatives = issues
        .iter()
        .filter_map(|issue| issue.schema.as_ref()?["siblingSwitches"].as_array())
        .flatten()
        .filter_map(Value::as_object);
    let mut tried = vec![Map::new()];
    for alternative in alternatives {
        let mut sets = vec![Map::new()];
        for (name, literals) in alternative {
            sets = sets
                .iter()
                .flat_map(|set| {
                    literals.as_array().into_iter().flatten().map(|literal| {
                        let mut set = set.clone();
                        set.insert(name.clone(), literal.clone());
                        set
                    })
                })
                .collect();
        }
        // Distinct forms may be selected by the same change. Validate it
        // once and keep the contract's order in the suggested repairs.
        for set in sets {
            if !tried.contains(&set) {
                tried.push(set);
            }
        }
    }
    tried
}

/// The sets of selectors as a refusal says them: one selector's values in
/// one list, others as alternatives. `None` when nothing is selected.
fn rendered(sets: &[Map<String, Value>]) -> Option<String> {
    let mut lists: Vec<(&String, Vec<&Value>)> = Vec::new();
    let mut several = Vec::new();
    for set in sets {
        let mut selectors = set.iter();
        match (selectors.next(), selectors.next()) {
            (None, _) => return None,
            (Some((name, literal)), None) => {
                match lists.iter_mut().find(|(known, _)| *known == name) {
                    Some((_, literals)) => literals.push(literal),
                    None => lists.push((name, vec![literal])),
                }
            }
            _ => several.push(
                set.iter()
                    .map(|(name, literal)| render_selector(name, &[literal]))
                    .collect::<Vec<_>>()
                    .join(" and "),
            ),
        }
    }
    let said: Vec<String> = lists
        .iter()
        .map(|(name, literals)| render_selector(name, literals))
        .chain(several)
        .collect();
    Some(said.join(" or "))
}

/// What identifies a fault: its rule and where it is.
type Fault = (String, Vec<String>);

fn fault(issue: &ValidationIssue) -> Fault {
    (issue.rule_id.clone(), issue.path.clone())
}

fn is_unknown(issue: &ValidationIssue) -> bool {
    issue.rule_id == "schema.unknown-field"
}

/// What validation refuses of the one row, as it is read.
fn faults(tool: ToolId, row: &Value) -> Option<Vec<ValidationIssue>> {
    let (read, _) = normalized_input(tool.as_str(), json!({ "queries": [row] }));
    Some(refused(tool.as_str(), &read)?.iter().cloned().collect())
}

/// What `row` must still change to hold the field at `path` and run, its
/// `others` faults aside. `None` when leaving fields out and adding the
/// required ones is not enough.
fn changes(
    tool: ToolId,
    mut row: Value,
    path: &[String],
    others: &HashSet<Fault>,
) -> Option<Changes> {
    let left = |row: &Value| -> Option<(Vec<ValidationIssue>, usize)> {
        let (other, own): (Vec<_>, Vec<_>) = faults(tool, row)?
            .into_iter()
            .partition(|issue| others.contains(&fault(issue)));
        Some((own, other.len()))
    };
    let mut changes = Changes::default();
    loop {
        let (issues, other) = left(&row)?;
        changes.left = other;
        let unknown = issues.iter().find(|issue| is_unknown(issue));
        let Some(issue) = unknown.or_else(|| issues.first()) else {
            return keeps(tool, &row, path).then_some(changes);
        };
        let at = issue.path.get(2..)?;
        // Each pass takes a field out or puts a required one in, once.
        let said = at.join(".");
        let absent = || row.pointer(&crate::json_pointer::of(at)).is_none();
        if is_unknown(issue) {
            if at.starts_with(path) || !remove(&mut row, at) {
                return None;
            }
            changes.without.push(said);
        } else if !at.is_empty() && absent() && !changes.with.contains(&said) {
            let (field, holder) = at.split_last()?;
            let value = example(tool, &row, at)?;
            row.pointer_mut(&crate::json_pointer::of(holder))?
                .as_object_mut()?
                .insert(field.clone(), value);
            changes.with.push(said);
        } else {
            // Two fields no one form takes together: the other one goes,
            // unless the field is read only beside it.
            let single = row
                .as_object()?
                .keys()
                .filter(|field| **field != path[0] && *field != "operation")
                .find(|field| {
                    let mut row = row.clone();
                    remove(&mut row, std::slice::from_ref(*field));
                    left(&row).is_some_and(|(issues, _)| issues.is_empty())
                        && keeps(tool, &row, path)
                });
            if let Some(field) = single {
                changes.without.push(field.clone());
                return Some(changes);
            }
            // A form may require dropping a whole group. Check the actual
            // normalized request before offering that change to the caller.
            if at != path {
                return None;
            }
            for conflict in issue.schema.as_ref()?["conflictingFields"].as_array()? {
                let field = conflict.as_str()?;
                if field == path[0] || field == "operation" {
                    return None;
                }
                row.as_object_mut()?.shift_remove(field)?;
                changes.without.push(field.to_owned());
            }
            if !left(&row)?.0.is_empty() || !keeps(tool, &row, path) {
                return None;
            }
            return Some(changes);
        }
    }
}

/// Whether `row`, as it is read, still holds the field at `path`.
fn keeps(tool: ToolId, row: &Value, path: &[String]) -> bool {
    let (read, _) = normalized_input(tool.as_str(), json!({ "queries": [row] }));
    read["queries"][0]
        .pointer(&crate::json_pointer::of(path))
        .is_some()
}

/// `row` without what sits at `path`. Whether anything did.
fn remove(row: &mut Value, path: &[String]) -> bool {
    let Some((field, holder)) = path.split_last() else {
        return false;
    };
    row.pointer_mut(&crate::json_pointer::of(holder))
        .and_then(Value::as_object_mut)
        .is_some_and(|holder| holder.shift_remove(field).is_some())
}

/// A value for the required field at `path` of `row`: the one core's example
/// of the row's operation holds, else one its schema accepts.
fn example(tool: ToolId, row: &Value, path: &[String]) -> Option<Value> {
    let at = crate::json_pointer::of(path);
    let shown = super::messages::core_examples(tool.as_str())
        .into_iter()
        .filter(|example| operation(tool, example) == operation(tool, row))
        .find_map(|example| example.pointer(&at).cloned());
    shown.or_else(|| {
        let (field, holder) = path.split_last()?;
        let query = &crate::contracts::tool_contract(tool).ok()?["querySchema"];
        let defs = &query["$defs"];
        sample::schemas_at(query, defs, holder)
            .into_iter()
            .flat_map(|holder| property_schemas(holder, defs, field))
            .find_map(|schema| sample::sample(schema, defs, field))
    })
}

/// `path` as [`operations`] names it: a field, or a member of the object or of
/// the list items it holds.
fn place(path: &[String]) -> String {
    let mut named = path
        .iter()
        .filter(|segment| segment.parse::<usize>().is_err())
        .map(String::as_str);
    let field = named.next().unwrap_or_default().to_owned();
    match named.next() {
        Some(member) => format!("{field}.{member}"),
        None => field,
    }
}
