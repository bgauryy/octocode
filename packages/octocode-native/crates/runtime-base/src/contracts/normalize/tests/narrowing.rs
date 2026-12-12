//! A field that narrows an answer (a filter, a scope, a path, a ref) is
//! applied or refuses its call, for every field of every tool, under every
//! operation, whatever shape it is sent in: dropped, the call would answer
//! with more than was asked for. Only a field that cannot change which rows
//! come back is dropped, and said.
use super::misplaced::{Form, forms};
use super::*;
use crate::contracts::schema_facts::{item_schemas, resolve_ref};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The effects that cannot change which rows come back.
const SHAPING: [&str; 3] = ["view", "ordering", "execution"];

/// Whether the reviewed index says `path` (`sort`, `filters.state`) of `tool`
/// can change which rows come back; read here apart from the code under test.
pub(super) fn narrows(tool: ToolId, path: &str) -> bool {
    static INDEX: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../field-effect-coverage.json")).expect("the index")
    });
    let fields = &INDEX["tools"][tool.as_str()]["fields"];
    let own = fields.get(path);
    let effects = own.or_else(|| fields.get(path.split(['.', '[']).next()?));
    let effects = effects
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{tool:?} {path} has reviewed effects"));
    !effects
        .iter()
        .all(|effect| SHAPING.iter().any(|shaping| effect == shaping))
}

/// A matcher's settings narrow nothing where no text is matched: the field
/// that narrows is `matchString`.
fn sets_an_absent_matcher(path: &str, row: &Value) -> bool {
    matches!(path, "caseMode" | "regexEngine") && row.get("matchString").is_none()
}

/// Where a field sits in a row: its object, when it is a member of one.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    pub(super) object: Option<&'static str>,
    pub(super) name: &'static str,
}

impl Place {
    pub(super) fn path(&self) -> String {
        self.object.map_or_else(
            || self.name.to_owned(),
            |object| format!("{object}.{}", self.name),
        )
    }

    /// The row's own field: the object, for a member of one.
    fn field(&self) -> &'static str {
        self.object.unwrap_or(self.name)
    }

    fn pointer(&self) -> String {
        format!("/{}", self.path().replace('.', "/"))
    }

    /// `row` with `value` here.
    pub(super) fn set(&self, row: &Value, value: Value) -> Value {
        let mut row = row.clone();
        match self.object {
            Some(object) if row[object].is_object() => row[object][self.name] = value,
            Some(object) => row[object] = json!({ self.name: value }),
            None => row[self.name] = value,
        }
        row
    }
}

/// The fields `form`'s operation takes, and the members of the objects they
/// hold that are no list, each with a value it accepts.
pub(super) fn places(form: &Form) -> BTreeMap<Place, Value> {
    let own = form
        .fields
        .iter()
        .map(|(name, schemas)| (None, *name, schemas));
    let members = form
        .objects
        .iter()
        .filter(|(_, (_, listed))| !listed)
        .flat_map(|(object, (members, _))| {
            members
                .iter()
                .map(|(name, schemas)| (Some(*object), *name, schemas))
        });
    own.chain(members)
        .filter(|(_, name, _)| *name != "operation")
        .filter_map(|(object, name, schemas)| {
            let value = match name {
                "parserGlobs" => json!({"typescript": ["*.tmpl"]}),
                "rule" => json!({"pattern": "f($A)"}),
                "all" | "any" if object == Some("rule") => json!([{"pattern": "f($A)"}]),
                "ref" => json!("6879efc2c1596d11a6a6ad296f80063b558d5e0f"),
                _ => form.value(schemas, name)?,
            };
            // An empty object says what an absent one does; its members are
            // places of their own.
            if value.as_object().is_some_and(Map::is_empty) {
                return None;
            }
            let value = match object {
                None => unlike_default(form, name, schemas, value),
                Some(_) => value,
            };
            Some((Place { object, name }, value))
        })
        .collect()
}

/// The default the row field `name` declares in every form that has one.
fn default_of(tool: ToolId, name: &str) -> Option<&'static Value> {
    crate::contracts::query_schema_value(tool, None, name, "default")
}

/// `value`, or another the field takes when it is the field's default, which
/// says what leaving the field out says.
fn unlike_default(form: &Form, name: &str, schemas: &[&'static Value], value: Value) -> Value {
    let Some(default) = default_of(form.tool, name).filter(|default| **default == value) else {
        return value;
    };
    let literals = |schema: &'static Value| {
        let schema = resolve_ref(schema, form.defs());
        let literals = schema["enum"].as_array().into_iter().flatten();
        literals.chain(schema.get("const"))
    };
    let items = schemas
        .iter()
        .flat_map(|schema| item_schemas(schema, form.defs()))
        .flat_map(literals)
        .map(|literal| json!([literal]));
    let own = schemas.iter().copied().flat_map(literals).cloned();
    if let Some(literal) = own.chain(items).find(|literal| literal != default) {
        return literal;
    }
    let other = match &value {
        Value::Bool(flag) => Some(json!(!flag)),
        Value::Number(number) => number.as_u64().map(|number| json!(number + 1)),
        Value::Object(_) if value.get("order").is_some() => {
            Some(with(&value, "order", json!("desc")))
        }
        Value::Object(fields) => Some(
            fields
                .iter()
                .map(|(name, held)| (name.clone(), json!(held.as_u64().map(|held| held + 1))))
                .collect(),
        ),
        Value::String(text) if text == "." => Some(json!("src")),
        _ => None,
    };
    other.unwrap_or_else(|| panic!("{:?} {name}: only its default {default}", form.tool))
}

/// The shapes one value is sent in: as it is, one value for a list and a list
/// of one, and as JSON text.
pub(super) fn shapes(value: &Value) -> Vec<Value> {
    let mut shapes = vec![value.clone()];
    match value {
        Value::Array(items) => shapes.extend(match items.as_slice() {
            [item] => Some(item.clone()),
            _ => None,
        }),
        other => shapes.push(json!([other])),
    }
    if !value.is_string() {
        shapes.push(json!(value.to_string()));
    }
    shapes
}

/// The fields that choose among items, on an operation that reads the one its
/// row names: left out, the item is read whole, so the answer is no wider.
/// Reviewed here apart from the code under test; any other narrowing field
/// an operation does not take and that goes is lost.
const RESTATED: [(ToolId, &str, &[&str]); 10] = [
    (
        ToolId::SecurityCheck,
        "advisory",
        &["ecosystem", "packageName", "url"],
    ),
    (
        ToolId::SecurityCheck,
        "commit",
        &["ecosystem", "packageName", "release", "url", "version"],
    ),
    (ToolId::SecurityCheck, "package", &["owner", "repo", "url"]),
    (ToolId::SecurityCheck, "repository", &["url"]),
    (
        ToolId::SecurityCheck,
        "url",
        &["ecosystem", "owner", "packageName", "repo"],
    ),
    (
        ToolId::GhGetHistoryItem,
        "pullRequest",
        &["baseRef", "headRef", "ref"],
    ),
    (ToolId::GhGetHistoryItem, "compare", &["ref"]),
    (ToolId::GhGetHistoryItem, "workflowRun", &["headRef", "ref"]),
    (ToolId::ArtifactSearch, "resolve", &["keywords"]),
    (
        ToolId::StructureSearch,
        "syntaxTree",
        &[
            "defaultExcludes",
            "exclude",
            "extensions",
            "include",
            "includeHidden",
            "includeIgnored",
        ],
    ),
];

/// Whether `place` chooses among items where `form`'s row names its one.
fn restates(form: &Form, place: &Place) -> bool {
    RESTATED.iter().any(|(tool, operation, fields)| {
        *tool == form.tool && form.row["operation"] == *operation && fields.contains(&place.field())
    })
}

/// Whether `row` reads nothing `field`, which its operation takes, applies
/// to, so the answer is the same without it. Reviewed here apart from the
/// code under test, as [`RESTATED`] is.
fn idle(tool: ToolId, row: &Value, field: &str) -> bool {
    let sections = || row["sections"].as_array().into_iter().flatten();
    match tool {
        ToolId::StructureSearch => {
            row["operation"] == "match"
                && row.get("content").is_some()
                && !["rule", "parser", "scope", "path"].contains(&field)
        }
        ToolId::LspSearch => {
            row["operation"] == "diagnostic" && ["locals", "maxDepth"].contains(&field)
        }
        ToolId::GhGetHistoryItem => {
            field == "bots"
                && !sections().any(|section| {
                    ["comments", "reviewComments", "reviews"]
                        .iter()
                        .any(|discussion| section == discussion)
                })
        }
        _ => false,
    }
}

/// What became of a narrowing field.
#[derive(Debug, PartialEq, Eq)]
enum Fate {
    Refused,
    Applied,
    /// Left out and said, where the answer is the same without it.
    Moot,
}

/// `sent` without `place`'s field, its values read.
fn read_row(form: &Form, sent: &Value, place: &Place) -> Value {
    let mut row = sent.clone();
    if let Some(fields) = row.as_object_mut() {
        fields.shift_remove(place.field());
    }
    let (input, _) = normalized_input(form.tool.as_str(), request(&row));
    input["queries"][0].clone()
}

/// What became of a narrowing field sent in `row`; `Err` when the row runs
/// wider than it was asked to.
fn fate(form: &Form, place: &Place, value: &Value, sent: &Value) -> Result<Fate, String> {
    let (input, notes) = normalized_input(form.tool.as_str(), request(sent));
    if !issues(form.tool, &input).is_empty() {
        return Ok(Fate::Refused);
    }
    let path = place.path();
    if input["queries"][0].pointer(&place.pointer()) == Some(value) {
        return Ok(Fate::Applied);
    }
    let said = format!("{} dropped: ", place.field());
    let moot = restates(form, place)
        || idle(form.tool, &read_row(form, sent, place), place.field())
        || sets_an_absent_matcher(&path, sent);
    if moot && notes.iter().any(|note| note.contains(&said)) {
        return Ok(Fate::Moot);
    }
    Err(format!(
        "{:?} {path} is lost: {sent} runs as {} {notes:?}",
        form.tool, input["queries"][0]
    ))
}

/// Runs `check` on each tool's forms at once, and fails with every finding.
pub(super) fn on_every_tool(check: fn(&[Form], &mut Vec<String>)) {
    on_tools(forms(), check);
}

/// [`on_every_tool`] over these `forms`, a tool's together.
pub(super) fn on_tools(forms: Vec<Form>, check: fn(&[Form], &mut Vec<String>)) {
    let mut by_tool: Vec<Vec<Form>> = Vec::new();
    for form in forms {
        match by_tool.last_mut() {
            Some(forms) if forms[0].tool == form.tool => forms.push(form),
            _ => by_tool.push(vec![form]),
        }
    }
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let running: Vec<_> = by_tool
            .iter()
            .map(|forms| {
                scope.spawn(move || {
                    let mut wrong = Vec::new();
                    check(forms, &mut wrong);
                    wrong
                })
            })
            .collect();
        running
            .into_iter()
            .flat_map(|tool| {
                tool.join()
                    .unwrap_or_else(|_| vec!["a tool's check panicked".to_owned()])
            })
            .collect()
    });
    assert!(
        wrong.is_empty(),
        "{} findings\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Each field another operation of its tool takes, sent to one that does not,
/// in each shape a value is read from. A narrowing one refuses the call in
/// one line that names it and an operation that takes it (or is applied: a
/// listing that names one repository is that repository's read; or only says
/// again which item the row names). Any other is dropped, said, and changes
/// nothing else in the row.
#[test]
fn a_field_the_operation_does_not_take_never_widens_the_answer() {
    on_every_tool(|forms, wrong| {
        let tool = forms[0].tool;
        let all: BTreeMap<Place, Value> = forms.iter().flat_map(places).collect();
        let mut taking: BTreeMap<&Place, Vec<&str>> = BTreeMap::new();
        for form in forms {
            let own = places(form);
            for (place, _) in all.iter().filter(|(place, _)| own.contains_key(*place)) {
                let operation = form.row["operation"].as_str().unwrap_or_default();
                taking.entry(place).or_default().push(operation);
            }
        }
        let narrowing = all
            .keys()
            .filter(|place| narrows(tool, &place.path()))
            .count();
        let mut counts: BTreeMap<String, [usize; 4]> = BTreeMap::new();
        for form in forms {
            let own = places(form);
            // Each field has a value here, or members that have one.
            for field in form.fields.keys().filter(|field| **field != "operation") {
                if !own.keys().any(|place| place.field() == *field) {
                    wrong.push(format!("{} {field}: no value to send", form.named()));
                }
            }
            let [refused, applied, moot, dropped] = counts.entry(form.named()).or_default();
            for (place, value) in all.iter().filter(|(place, _)| !own.contains_key(*place)) {
                let path = place.path();
                let sent = place.set(&form.row, value.clone());
                if narrows(tool, &path) {
                    for shape in shapes(value) {
                        match fate(form, place, value, &place.set(&form.row, shape)) {
                            Ok(Fate::Refused) => *refused += 1,
                            Ok(Fate::Applied) => *applied += 1,
                            Ok(Fate::Moot) => *moot += 1,
                            Err(lost) => wrong.push(lost),
                        }
                    }
                    let (input, _) = normalized_input(tool.as_str(), request(&sent));
                    let Some(shown) = refusal(tool, &input) else {
                        continue;
                    };
                    let line = shown.lines().next().unwrap_or_default();
                    let repaired = taking[place]
                        .iter()
                        .any(|operation| line.contains(operation));
                    let named = [place.name, place.field()];
                    if !named.iter().any(|name| line.contains(name)) || !repaired {
                        wrong.push(format!("{tool:?} {sent}: no repair for {path}: {line}"));
                    }
                    println!("{} {path}: {line}", form.named());
                    continue;
                }
                let (input, notes) = normalized_input(tool.as_str(), request(&sent));
                let (plain, _) = normalized_input(tool.as_str(), request(&form.row));
                if input != plain || !issues(tool, &input).is_empty() {
                    wrong.push(format!("{tool:?} {sent} runs as {input}"));
                }
                // A switch sent off asked for nothing.
                let said = format!("{} dropped: ", place.field());
                if value != &json!(false) && !notes.iter().any(|note| note.contains(&said)) {
                    wrong.push(format!("{tool:?} {path} is dropped and not said: {sent}"));
                }
                *dropped += 1;
            }
        }
        let refused: usize = counts.values().map(|[refused, ..]| refused).sum();
        if counts.len() > 1 && refused < narrowing {
            wrong.push(format!(
                "{tool:?}: {refused} refusals for {narrowing} fields"
            ));
        }
        let mut shown = format!("{tool:?}: {narrowing} of {} fields narrow", all.len());
        for (operation, [refused, applied, moot, dropped]) in counts {
            write!(
                shown,
                "\n  {operation}: {refused} refused, {applied} applied, {moot} moot, {dropped} dropped"
            )
            .expect("text");
        }
        println!("{shown}");
    });
}

/// Each narrowing field its operation takes, beside each view or section that
/// can leave it nothing to narrow, and on a snippet: the row keeps it or is
/// refused, and either way alike whichever shape the field beside it is sent
/// in.
#[test]
fn a_narrowing_field_is_kept_whatever_stands_beside_it() {
    on_every_tool(|forms, wrong| {
        let tool = forms[0].tool;
        let mut checked = 0;
        let mut seen = BTreeSet::new();
        for form in forms {
            for (beside, base) in beside(form) {
                if !seen.insert(request(&base).to_string())
                    || !issues(tool, &request(&base)).is_empty()
                {
                    continue;
                }
                for (place, value) in places(form) {
                    let path = place.path();
                    if !narrows(tool, &path) || beside.contains(&place.name) {
                        continue;
                    }
                    let sent = place.set(&base, value.clone());
                    let plain = match fate(form, &place, &value, &sent) {
                        Ok(fate) => fate,
                        Err(lost) => {
                            wrong.push(lost);
                            continue;
                        }
                    };
                    checked += 1;
                    for field in &beside {
                        let held = sent.get(*field).into_iter().flat_map(shapes);
                        for shape in held.skip(1) {
                            let reshaped = with(&sent, field, shape);
                            match fate(form, &place, &value, &reshaped) {
                                Ok(fate) if fate == plain => {}
                                Ok(fate) => wrong.push(format!(
                                    "{tool:?} {sent}: {plain:?}, but {reshaped}: {fate:?}"
                                )),
                                Err(lost) => wrong.push(lost),
                            }
                        }
                    }
                }
            }
        }
        println!("{tool:?}: {checked} rows keep or refuse their narrowing field");
        if checked == 0 {
            wrong.push(format!("{tool:?}: nothing was checked"));
        }
    });
}

/// `form`'s row as it is and beside each field that decides what its other
/// fields can narrow: every literal of `view` and `sections`, and a snippet.
fn beside(form: &Form) -> Vec<(Vec<&'static str>, Value)> {
    let mut rows = vec![(Vec::new(), form.row.clone())];
    for field in ["view", "sections"] {
        for schema in form.fields.get(field).into_iter().flatten() {
            let items = item_schemas(schema, form.defs());
            let listed = !items.is_empty();
            for schema in items.iter().chain([schema]) {
                let schema = resolve_ref(schema, form.defs());
                let own = schema["enum"].as_array().into_iter().flatten();
                for literal in own.chain(schema.get("const")) {
                    let value = if listed {
                        json!([literal])
                    } else {
                        literal.clone()
                    };
                    rows.push((vec![field], with(&form.row, field, value)));
                }
            }
        }
    }
    if form.fields.contains_key("content") {
        let mut snippet = with(&form.row, "content", json!("foo(1)"));
        snippet["parser"] = json!("typescript");
        for field in ["path", "testCode"] {
            snippet.as_object_mut().expect("a row").shift_remove(field);
        }
        rows.push((vec!["content", "parser", "path"], snippet));
    }
    rows
}

/// A narrowing field sent inside an object the row drops whole (`sort` with
/// a `path` in it): the row holds it in its place, or is refused.
#[test]
fn a_narrowing_field_inside_a_dropped_object_is_not_lost_with_it() {
    on_every_tool(|forms, wrong| {
        let tool = forms[0].tool;
        let all: BTreeMap<Place, Value> = forms.iter().flat_map(places).collect();
        let objects: Vec<(&Place, &Value)> = all
            .iter()
            .filter(|(place, value)| {
                place.object.is_none() && value.is_object() && !narrows(tool, place.name)
            })
            .collect();
        let mut checked = 0;
        for form in forms {
            for (object, held) in &objects {
                let inside = all
                    .iter()
                    .filter(|(place, _)| place.object.is_none() && narrows(tool, place.name))
                    .filter(|(place, _)| held.get(place.name).is_none());
                for (place, value) in inside {
                    let mut holds = (*held).clone();
                    holds[place.name] = value.clone();
                    let mut base = form.row.clone();
                    base.as_object_mut()
                        .expect("a row")
                        .shift_remove(place.name);
                    for shape in [holds.clone(), json!(holds.to_string())] {
                        let sent = with(&base, object.name, shape);
                        if let Err(lost) = fate(form, place, value, &sent) {
                            wrong.push(lost);
                        }
                        checked += 1;
                    }
                }
            }
        }
        println!("{tool:?}: {checked} rows with a narrowing field in an object that shapes");
    });
}

/// Another operation's default is what that operation does unasked. One that
/// shapes an answer goes silently. One that narrows it is refused like any
/// other value (this operation answers without that filter), or said where
/// the row names its one item.
#[test]
fn a_default_of_another_operation_never_widens_unsaid() {
    on_every_tool(|forms, wrong| {
        let tool = forms[0].tool;
        for form in forms {
            for field in forms.iter().flat_map(|other| other.fields.keys()) {
                let Some(default) = default_of(tool, field) else {
                    continue;
                };
                if form.fields.contains_key(field) || *field == "operation" {
                    continue;
                }
                let place = Place {
                    object: None,
                    name: field,
                };
                let sent = with(&form.row, field, default.clone());
                if narrows(tool, field) {
                    wrong.extend(fate(form, &place, default, &sent).err());
                    continue;
                }
                let (input, notes) = normalized_input(tool.as_str(), request(&sent));
                let (plain, said) = normalized_input(tool.as_str(), request(&form.row));
                if input != plain || notes != said {
                    wrong.push(format!("{tool:?} {sent} runs as {input} {notes:?}"));
                }
            }
        }
    });
}

/// What narrows a match over a snippet is the code, the rule, its parser and
/// its scope. A filter the contract adds to a match is either one of these or
/// has nothing to filter there, and is listed as ignored.
#[test]
fn a_snippet_keeps_only_the_filters_that_read_its_code() {
    let mut kept = BTreeSet::new();
    for form in forms()
        .iter()
        .filter(|form| form.row["operation"] == "match")
    {
        let Some((_, snippet)) = beside(form)
            .into_iter()
            .find(|(_, row)| row.get("content").is_some())
        else {
            continue;
        };
        for (place, value) in places(form) {
            let sent = place.set(&snippet, value);
            let (input, _) = normalized_input(form.tool.as_str(), request(&sent));
            if place.object.is_none()
                && narrows(form.tool, place.name)
                && issues(form.tool, &input).is_empty()
                && input["queries"][0].get(place.name).is_some()
            {
                kept.insert(place.name);
            }
        }
    }
    assert_eq!(kept, BTreeSet::from(["content", "parser", "rule", "scope"]));
}

/// An extension in each shape it is written in is the one suffix.
#[test]
fn an_extension_reads_as_its_suffix_in_every_shape() {
    for (tool, row) in [
        (
            "ghSearchCode",
            json!({"owner": "a", "repo": "b", "keywords": ["x"]}),
        ),
        (
            "structureSearch",
            json!({"operation": "files", "path": "."}),
        ),
    ] {
        for shape in [
            json!("ts"),
            json!(".ts"),
            json!([".ts"]),
            json!(["ts"]),
            json!("[\".ts\"]"),
        ] {
            let sent = request(&with(&row, "extensions", shape.clone()));
            let (input, _) = normalized_input(tool, sent);
            assert_eq!(
                input["queries"][0]["extensions"],
                json!(["ts"]),
                "{tool} {shape}"
            );
            let tool = ToolId::from_name(tool).expect("tool");
            assert_eq!(refusal(tool, &input), None, "{shape}");
        }
    }
}
