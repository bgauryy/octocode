use super::sample::{placeholder, sample, sampled, schemas_at};
use super::{ContractValidationError, ValidationIssue, query_label, sibling_requirement, switches};
use serde_json::Value;

/// Projects transport-neutral validation issues into the stable tool-error
/// envelope. `sent` is the request as the caller sent it: the example
/// shown is of the form its rejected row comes nearest. Every surface
/// receives the same cause and repair guidance.
#[must_use]
pub fn format_input_error(tool_name: &str, error: &ContractValidationError, sent: &Value) -> Value {
    // A request field inside a row explains every other issue of that row
    // (the row lacks its own fields because it was never a row).
    let misplaced = error
        .issues
        .iter()
        .filter(|issue| misplaced_request_field(tool_name, issue).is_some())
        .filter_map(|issue| issue.path.get(..2))
        .collect::<Vec<_>>();
    let renamed = renamed_row(tool_name, error, sent);
    let satisfied = sent_row(error, sent)
        .map(|rejected| satisfied_by_another_fix(tool_name, &rejected))
        .unwrap_or_default();
    let mut issues = error
        .issues
        .iter()
        .filter(|issue| {
            misplaced_request_field(tool_name, issue).is_some()
                || !misplaced.iter().any(|row| issue.path.starts_with(row))
        })
        // A rule the fix of another one satisfies is no cause of its own.
        .filter(|issue| !satisfied.contains(&issue.path))
        // A field a rename supplies is not also missing.
        .filter(|issue| {
            !(issue.rule_id == "schema.required"
                && renamed
                    .as_ref()
                    .is_some_and(|renamed| renamed.supplies(&issue.path)))
        })
        .collect::<Vec<_>>();
    // A request that mixes the form a field holds alone (`cursor`) with
    // queries is answered by that rule first: its rows' issues matter only
    // to a new request.
    if let Some(at) = issues
        .iter()
        .position(|issue| mixed_with_whole_request(tool_name, issue).is_some())
    {
        issues[..=at].rotate_right(1);
    }
    if let Some(at) = sent_value_lead(&issues) {
        issues[..=at].rotate_right(1);
    }
    // A value the input guard refused (a credential, an oversized fragment),
    // or a capability this surface's settings leave off (`availability.*`),
    // sits in a well-formed call: its cause names the whole repair, and an
    // example of the same call would only be refused again.
    let value_refused = !issues.is_empty()
        && issues.iter().all(|issue| {
            issue.rule_id.starts_with("security.") || issue.rule_id.starts_with("availability.")
        });
    // A source anchor or a time bound needs a caller-supplied value. The
    // diagnostic already names how to obtain or format it.
    let needs_input = issues.iter().any(|issue| {
        issue.rule_id == "schema.pattern"
            && issue
                .schema
                .as_ref()
                .and_then(|schema| schema["format"].as_str())
                == Some("date-time")
            || tool_name == "lspSearch"
                && issue.rule_id == "schema.required"
                && issue.path.get(2).is_some_and(|field| field == "line")
                && issue
                    .path
                    .get(1)
                    .and_then(|index| index.parse::<usize>().ok())
                    .and_then(|index| sent["queries"].get(index))
                    .is_some_and(|row| row["path"].is_string() || row["symbolName"].is_string())
    });
    let merged_state = issues
        .iter()
        .copied()
        .find(|issue| issue.rule_id == "history.pull-request-state");
    let details = issues
        .into_iter()
        .map(|issue| {
            let path = issue.path.join(".");
            // One wording for an unknown field, alone or beside other issues.
            if issue.rule_id == "schema.unknown-field" {
                return unknown_field_message(
                    tool_name,
                    issue,
                    Row {
                        unselected: unselected_row(error, issue),
                        operation: row_operation(issue, sent),
                        request: sent,
                    },
                );
            }
            if let Some(message) = mixed_with_whole_request(tool_name, issue) {
                return message;
            }
            if issue.rule_id == "schema.union"
                && let Some(forms) = forms_clause(tool_name, issue, &issue.path)
            {
                return format!("{path}: {}; {forms}.", issue.message);
            }
            let message = match required_guidance(issue) {
                Some(guidance) => format!("{} ({guidance})", issue.message),
                None => match picked_by(tool_name, issue, sent) {
                    Some(fields) => format!("{} ({} needs it)", issue.message, fields.join(", ")),
                    None => issue.message.clone(),
                },
            };
            if path.is_empty() {
                message
            } else {
                format!("{path}: {message}")
            }
        })
        .collect::<Vec<_>>();
    // Two rules (a union's branches) can name one cause: said once.
    let mut said = std::collections::HashSet::new();
    let details = details
        .into_iter()
        .filter(|line| said.insert(line.clone()))
        .collect::<Vec<_>>();
    // A request field sent inside a row, or a refused value, has one repair,
    // stated whole: a fresh example beside it would point away from it.
    let reference = if !misplaced.is_empty() || value_refused || needs_input {
        Vec::new()
    } else if let Some(issue) = merged_state {
        merged_state_example(tool_name, sent, issue)
            .into_iter()
            .collect()
    } else {
        match renamed {
            None => moved_items_example(tool_name, error, sent).map_or_else(
                || call_reference(tool_name, sent_row(error, sent).as_ref()),
                |example| vec![example],
            ),
            // A value that does not carry over to the field meant: an
            // example without the field would run something else.
            Some(Renamed { request: None, .. }) => Vec::new(),
            Some(Renamed {
                request: Some(request),
                ..
            }) => match super::validate(tool_name, request.clone()) {
                Ok(_) => vec![format!("{EXAMPLE}{request}")],
                // What else the row gets wrong, in the renamed row's terms.
                Err(rest) => call_reference(tool_name, sent_row(&rest, &request).as_ref()),
            },
        }
    };
    issues_error(details, reference)
}

/// Items a list field refuses that another field of the same form takes in
/// another spelling, as (field, field that takes them, prefix): an
/// extension with an inner dot (`d.ts`) is no suffix `extensions` takes,
/// but the include glob `*.d.ts` selects it. Data only.
const MOVED_ITEMS: &[(&str, &str, &str)] = &[("extensions", "include", "*.")];

/// The first rejected row's request with each refused item of a
/// [`MOVED_ITEMS`] field that still holds a `.` inside once its ends are
/// trimmed moved to the field that takes it (`extensions:["d.ts"]` →
/// `include:["*.d.ts"]`), the other refused items trimmed in place and the
/// row's other values kept: built from the caller's own values, and shown
/// only when the tool accepts it. `None` when no refused item needs moving.
fn moved_items_example(
    tool_name: &str,
    error: &ContractValidationError,
    sent: &Value,
) -> Option<String> {
    let (queries, index, field, to, prefix) = error.issues.iter().find_map(|issue| {
        let [queries, index, field, item] = issue.path.as_slice() else {
            return None;
        };
        item.parse::<usize>().ok()?;
        let (_, to, prefix) = MOVED_ITEMS.iter().find(|(from, ..)| from == field)?;
        Some((queries, index, field, *to, *prefix))
    })?;
    let refused = error
        .issues
        .iter()
        .filter_map(|issue| match issue.path.as_slice() {
            [q, n, f, item] if q == queries && n == index && f == field => {
                item.parse::<usize>().ok()
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut row = sent
        .get(queries)?
        .get(index.parse::<usize>().ok()?)?
        .as_object()?
        .clone();
    let ends = |c: char| c == '*' || c == '.';
    let mut kept = Vec::new();
    let mut moved = row
        .get(to)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut any_moved = false;
    for (at, item) in row.get(field)?.as_array()?.iter().enumerate() {
        if !refused.contains(&at) {
            kept.push(item.clone());
            continue;
        }
        let text = item.as_str()?.trim_matches(ends);
        if text.is_empty() {
            return None;
        }
        if text.contains('.') {
            let glob = Value::String(format!("{prefix}{text}"));
            if !moved.contains(&glob) {
                moved.push(glob);
            }
            any_moved = true;
        } else {
            kept.push(Value::String(text.to_owned()));
        }
    }
    if !any_moved {
        return None;
    }
    if kept.is_empty() {
        row.shift_remove(field.as_str());
    } else {
        row.insert(field.clone(), Value::Array(kept));
    }
    row.insert(to.to_owned(), Value::Array(moved));
    let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
    row.retain(|name, _| {
        !crate::contracts::BRIEF_FIELDS.contains(&name.as_str())
            && !state.is_some_and(|state| state.contains(name))
    });
    let request = serde_json::json!({ "queries": [row] });
    super::validate(tool_name, request.clone()).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// The owner and repository a row names in one value where the schema
/// takes two: `"owner/repo"`, or a github.com URL, sent as `repo` or
/// `owner`. `None` for a name alone or another host.
pub(crate) fn named_repository(row: &serde_json::Map<String, Value>) -> Option<(String, String)> {
    let name = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    ["repo", "owner"].into_iter().find_map(|field| {
        let text = row.get(field)?.as_str()?.trim();
        let (path, url) = match text.split_once("://") {
            Some((scheme, rest)) => {
                let (host, path) = rest.split_once('/')?;
                let github = matches!(scheme, "https" | "http")
                    && ["github.com", "www.github.com"]
                        .iter()
                        .any(|known| host.eq_ignore_ascii_case(known));
                github.then_some((path, true))?
            }
            None => (text.strip_prefix("github.com/").unwrap_or(text), false),
        };
        let mut segments = path.split('/').filter(|segment| !segment.is_empty());
        let owner = segments.next()?;
        let repo = segments.next()?;
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        // Bare text names exactly `owner/repo`; a URL may go on into the tree.
        if !url && segments.next().is_some() {
            return None;
        }
        (name(owner) && name(repo)).then(|| (owner.to_owned(), repo.to_owned()))
    })
}

/// Retain the explicit merged selection and drop the conflicting state.
fn merged_state_example(tool: &str, sent: &Value, issue: &ValidationIssue) -> Option<String> {
    let [queries, index, fields @ .., _] = issue.path.as_slice() else {
        return None;
    };
    if queries != "queries" {
        return None;
    }
    let mut row = sent[queries].get(index.parse::<usize>().ok()?)?.clone();
    row.pointer_mut(&crate::json_pointer::of(fields))?
        .as_object_mut()?
        .shift_remove("state");
    let request = serde_json::json!({ "queries": [row] });
    super::validate(tool, request.clone()).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// The first rejected row with each field its issues refuse by one declared
/// name (`…; use '<field>'.`) sent under that name.
struct Renamed {
    /// The row's path (`queries`, `<n>`).
    row: Vec<String>,
    /// The declared fields the renames supply, by their path in the row.
    places: Vec<Vec<String>>,
    /// The request of that row alone, each renamed field holding the value
    /// sent, as it is or in the one typed reading its schema gives
    /// ([`super::repair::lenient_value`]: the reading a declared field gets);
    /// `None` when a value carries over in neither.
    request: Option<Value>,
}

impl Renamed {
    /// Whether a rename supplies the field at `path`.
    fn supplies(&self, path: &[String]) -> bool {
        path.strip_prefix(self.row.as_slice())
            .is_some_and(|place| self.places.iter().any(|supplied| supplied == place))
    }
}

/// The one declared field an unknown field's `message` says to use
/// ([`unknown_field_message`]); `None` for a choice of several or any other
/// repair.
fn meant_field(message: &str) -> Option<&str> {
    let (_, after) = message.split_once("; use '")?;
    let (field, rest) = after.split_once('\'')?;
    let one = rest == "."
        || ["; it requires ", ": {", " ("]
            .iter()
            .any(|more| rest.starts_with(more));
    one.then_some(field)
}

/// [`Renamed`] of the first rejected row of `sent`; `None` when none of its
/// fields is refused by one declared name.
fn renamed_row(tool_name: &str, error: &ContractValidationError, sent: &Value) -> Option<Renamed> {
    let [queries, index, ..] = error.issues.first()?.path.as_slice() else {
        return None;
    };
    let row = sent
        .get(queries)?
        .get(index.parse::<usize>().ok()?)?
        .as_object()?;
    // Each rename: where the field was sent in the row, and the name meant.
    let renames = error
        .issues
        .iter()
        .filter(|issue| issue.rule_id == "schema.unknown-field")
        .filter_map(|issue| {
            let [at, n, place @ ..] = issue.path.as_slice() else {
                return None;
            };
            if at != queries || n != index {
                return None;
            }
            let message = unknown_field_message(
                tool_name,
                issue,
                Row {
                    unselected: unselected_row(error, issue),
                    operation: row_operation(issue, sent),
                    request: sent,
                },
            );
            Some((place.split_last()?, meant_field(&message)?.to_owned()))
        })
        .collect::<Vec<_>>();
    if renames.is_empty() {
        return None;
    }
    let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
    // The call's brief and page position describe the call, not its form.
    let mut shown = Value::Object(
        row.iter()
            .filter(|(field, _)| {
                !crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
                    && !state.is_some_and(|state| state.contains(*field))
            })
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect(),
    );
    let mut carried = true;
    let mut places = Vec::new();
    for ((field, holder), meant) in renames {
        let place = [holder, std::slice::from_ref(&meant)].concat();
        let at = crate::json_pointer::of(holder);
        if let Some(value) = shown.pointer(&at).and_then(|held| held.get(field)).cloned() {
            let stands = |candidate: &Value| match super::validate(
                tool_name,
                serde_json::json!({ "queries": [candidate] }),
            ) {
                Ok(_) => true,
                Err(error) => !error.issues.iter().any(|issue| {
                    issue
                        .path
                        .get(2..)
                        .is_some_and(|path| path.starts_with(&place))
                }),
            };
            let next = (!translated(field, &meant))
                .then(|| readings(tool_name, &place, &value))
                .into_iter()
                .flatten()
                .filter_map(|reading| renamed_at(&shown, &at, field, (&meant, reading)))
                .find(stands);
            match next {
                Some(next) => shown = next,
                None => carried = false,
            }
        }
        places.push(place);
    }
    Some(Renamed {
        row: vec![queries.clone(), index.clone()],
        places,
        request: carried.then(|| serde_json::json!({ "queries": [shown] })),
    })
}

/// `row` with `field` of its object at `at` sent as `meant`, in its place, so
/// the row reads as it was sent.
fn renamed_at(row: &Value, at: &str, field: &str, (meant, value): (&str, Value)) -> Option<Value> {
    let mut row = row.clone();
    let held = row.pointer_mut(at)?.as_object_mut()?;
    *held = std::mem::take(held)
        .into_iter()
        .map(|(name, held)| {
            if name == field {
                (meant.to_owned(), value.clone())
            } else {
                (name, held)
            }
        })
        .collect();
    Some(row)
}

/// `sent` as the field at `place` of a row of `tool_name` may hold it: as it
/// is, then in the one typed reading each schema of the field gives.
fn readings(tool_name: &str, place: &[String], sent: &Value) -> Vec<Value> {
    let mut readings = vec![sent.clone()];
    let Some(tool) = crate::id::ToolId::from_name(tool_name)
        .and_then(|id| crate::contracts::tool_contract(id).ok())
    else {
        return readings;
    };
    let schema = super::super::resolve_ref(&tool["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    for schema in schemas_at(schema, defs, place) {
        if let Some(read) = super::repair::lenient_value(schema, defs, sent)
            && !readings.contains(&read)
        {
            readings.push(read);
        }
    }
    readings
}

/// Whether the field at `place` of a row of `tool_name` takes `sent`, as it is
/// or as it is read.
fn takes_value(tool_name: &str, place: &[String], sent: &Value) -> bool {
    let Some(tool) = crate::id::ToolId::from_name(tool_name)
        .and_then(|id| crate::contracts::tool_contract(id).ok())
    else {
        return true;
    };
    let schema = super::super::resolve_ref(&tool["querySchema"], &Value::Null);
    let schemas = schemas_at(schema, &schema["$defs"], place);
    readings(tool_name, place, sent).iter().any(|reading| {
        schemas
            .iter()
            .any(|field| super::repair::fits(schema, field, reading))
    })
}

/// The row field that holds what narrows a search.
const FILTERS: &str = "filters";

/// The line a call reference starts with: one request the tool accepts.
const EXAMPLE: &str = "Example: ";

/// What repairs a rejected call when its causes alone do not: one request
/// the tool accepts, core's example of the form that takes the most fields
/// of the row sent, among the forms of the `operation` it names (the first
/// such form on a tie; with nothing sent, the tool's first form, the one
/// `schema <tool> --view variants` shows), in the row's own terms
/// ([`in_row_terms`]). Stated once per rejected call or row, after its
/// causes; empty for a name that is no tool, and left out where a misplaced
/// request field or a refused value (`security.*`) is the whole repair.
fn call_reference(tool_name: &str, rejected: Option<&Rejected<'_>>) -> Vec<String> {
    if tool_name == "clasify"
        && let Some(rejected) = rejected
        && rejected.faulted.iter().any(|field| field == "questions")
        && let Some(questions) = rejected.row.get("questions")
        && questions.as_object().is_none_or(|named| {
            named
                .values()
                .any(|item| item.is_string() || item.get("question").is_some())
        })
    {
        return question_example(rejected.row, questions)
            .into_iter()
            .collect();
    }
    // Fields another form admits are that form's: the row runs under it,
    // every field it asked kept, rather than stripped of them.
    if let Some(switched) = rejected.and_then(|rejected| switched_row(tool_name, rejected)) {
        return vec![format!(
            "{EXAMPLE}{}",
            serde_json::json!({ "queries": [switched] })
        )];
    }
    // Fields of one row field's objects sent on the row itself run as
    // meant inside it, with the values sent (`startLine` and `endLine` in
    // one `ranges` element).
    if let Some(relocated) = rejected.and_then(|rejected| relocated_row(tool_name, rejected)) {
        return vec![format!(
            "{EXAMPLE}{}",
            serde_json::json!({ "queries": [relocated] })
        )];
    }
    let row = rejected.map(|rejected| rejected.row);
    let example = rejected.and_then(|rejected| with_missing_fields(tool_name, rejected));
    let example = match example {
        Some(example) => example,
        None => {
            let form = tool_variants(tool_name)
                .and_then(|variants| nearest_form(variants, row)?.get("example"));
            let Some(form) = form else {
                return Vec::new();
            };
            in_row_terms(tool_name, form, rejected)
        }
    };
    // A required value the row never sent is shown only as a visible
    // placeholder ([`placeholder`]) or a literal its schema names. A literal
    // the row's other fields leave open (several of them stand) would read
    // as the caller's own choice, and may contradict what was sent (a
    // TypeScript parser beside a Rust snippet): such a refusal shows no
    // example and lists the values ([`open_choice`]).
    if let Some(listed) = rejected.and_then(|rejected| open_choice(tool_name, rejected, &example)) {
        return vec![listed];
    }
    // A number has no placeholder: any number reads as a real one (issue
    // `1`), so such a refusal shows no example and names the field.
    if rejected.is_some_and(|rejected| {
        rejected.missing.iter().any(|field| {
            example
                .get(field)
                .is_some_and(|shown| shown.is_number() && !rejected.row.contains_key(field))
        })
    }) {
        return Vec::new();
    }
    // An example applies the fix its causes state. Where a cause states
    // the form to send and the example does not hold the value sent (a
    // number for an object of several members: which one?), only the cause
    // can state the fix.
    if rejected.is_some_and(|rejected| !rejected.holds_mistyped(&example)) {
        return Vec::new();
    }
    if row.is_some_and(|row| loses_a_filter(row, &example) || loses_its_command(tool_name, row)) {
        return Vec::new();
    }
    // A sample question in a form may illustrate its shape, but cannot
    // stand in for a named question the caller actually sent.
    if tool_name == "clasify"
        && let Some(named) = row
            .and_then(|row| row.get("questions"))
            .and_then(Value::as_object)
        && named.iter().any(|(name, original)| {
            let Some(shown) = example["questions"].get(name) else {
                return true;
            };
            original
                .get("instructions")
                .is_some_and(|text| shown.get("instructions") != Some(text))
        })
    {
        return Vec::new();
    }
    vec![format!(
        "{EXAMPLE}{}",
        serde_json::json!({ "queries": [example] })
    )]
}

/// Whether `example` holds no filter for one `row` sent, under its name or as
/// the flag its value names (`state: "merged"` as `isMerged: true`): without it
/// the example would answer another question.
fn loses_a_filter(row: &serde_json::Map<String, Value>, example: &Value) -> bool {
    let none = serde_json::Map::new();
    let sent = row.get(FILTERS).and_then(Value::as_object).unwrap_or(&none);
    let shown = example[FILTERS].as_object().unwrap_or(&none);
    let lost = sent.keys().filter(|name| !shown.contains_key(*name));
    let flags = shown
        .iter()
        .filter(|(name, value)| !sent.contains_key(*name) && **value == Value::Bool(true));
    lost.count() > flags.count()
}

/// Whether `row` sent a search command that does not read and that nothing
/// rewrites ([`text_query::meant_text`](super::super::text_query::meant_text)):
/// the example would state another search, where the cause names what to
/// change in the one sent.
fn loses_its_command(tool_name: &str, row: &serde_json::Map<String, Value>) -> bool {
    use super::super::{rg_command, text_query};
    let Some(tool) = crate::id::ToolId::from_name(tool_name) else {
        return false;
    };
    let field = text_query::field(tool).filter(|field| *field == rg_command::FIELD);
    field
        .and_then(|field| row.get(field)?.as_str())
        .is_some_and(|command| {
            rg_command::decode(command).is_err() && text_query::meant_text(tool, row).is_none()
        })
}

/// The line naming a required field the row never sent whose value `example`
/// picked among several literals that each let the row stand: `parser: one
/// of typescript, rust, …`. `None` when every such field has one literal the
/// row admits (the form the row's fields select decides it, as `operation`).
fn open_choice(tool_name: &str, rejected: &Rejected<'_>, example: &Value) -> Option<String> {
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let contract = crate::contracts::tool_contract(tool).ok()?;
    let schema = super::super::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    rejected
        .missing
        .iter()
        .filter(|field| !rejected.row.contains_key(*field) && example.get(field.as_str()).is_some())
        .find_map(|field| {
            let mut literals = Vec::new();
            for schema in schemas_at(schema, defs, std::slice::from_ref(field)) {
                literals_of(schema, defs, &mut literals, 0);
            }
            let standing = literals
                .iter()
                .filter(|literal| {
                    let mut row = example.clone();
                    row[field.as_str()] = (*literal).clone();
                    super::validate(tool_name, serde_json::json!({ "queries": [row] })).is_ok()
                })
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            (standing.len() > 1).then(|| format!("{field}: one of {}", standing.join(", ")))
        })
}

/// Every literal `schema` names (`enum` members and `const` branches of its
/// unions), once each, in schema order.
fn literals_of(schema: &Value, defs: &Value, out: &mut Vec<Value>, depth: usize) {
    if depth > 4 {
        return;
    }
    let schema = super::super::resolve_ref(schema, defs);
    let found = schema["enum"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(schema.get("const"));
    for literal in found {
        if !out.contains(literal) {
            out.push(literal.clone());
        }
    }
    for union in ["anyOf", "oneOf"] {
        for branch in schema[union].as_array().into_iter().flatten() {
            literals_of(branch, defs, out, depth + 1);
        }
    }
}

/// `own`, the row's value of a field at fault, with each ordered pair a
/// fault names put in order: where an object declares its bounds' order
/// (`x-order` lower and upper) and holds both, the two swapped. Both bounds
/// stay: dropping the upper one asks another request (a range without
/// `endLine` reads to the end of the file). `None` when no pair is out of
/// order.
fn in_order(tool_name: &str, own: &Value, inside: &[&[String]]) -> Option<Value> {
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let contract = crate::contracts::tool_contract(tool).ok()?;
    let schema = super::super::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let mut value = own.clone();
    let mut swapped = false;
    for fault in inside {
        let Some((_, parent)) = fault.split_last() else {
            continue;
        };
        let Some(order) = schemas_at(schema, defs, parent)
            .into_iter()
            .find_map(|holder| super::super::resolve_ref(holder, defs).get("x-order"))
        else {
            continue;
        };
        let (Some(lower), Some(upper)) = (order["lower"].as_str(), order["upper"].as_str()) else {
            continue;
        };
        let Some(Value::Object(pair)) = value.pointer_mut(&crate::json_pointer::of(
            parent.get(1..).unwrap_or_default(),
        )) else {
            continue;
        };
        let (Some(low), Some(high)) = (pair.get(lower).cloned(), pair.get(upper).cloned()) else {
            continue;
        };
        pair.insert(lower.to_owned(), high);
        pair.insert(upper.to_owned(), low);
        swapped = true;
    }
    swapped.then_some(value)
}

/// Plain questions use the same yes/no form as classifier predicates. Keep
/// supplied names and typed questions; an unnamed list gets stable ordinal
/// names. Only replay this row: other rows in a batch may already have run.
fn question_example(row: &serde_json::Map<String, Value>, questions: &Value) -> Option<String> {
    let question = |value: &Value| match value {
        Value::String(text) => Some(serde_json::json!({"type":"noul", "instructions":text})),
        Value::Object(fields) if fields.contains_key("question") => {
            if fields.contains_key("instructions") {
                return None;
            }
            let mut fields = fields.clone();
            let text = fields.shift_remove("question")?;
            fields.insert("instructions".into(), text);
            Some(Value::Object(fields))
        }
        Value::Object(_) => Some(value.clone()),
        _ => None,
    };
    let mut named = serde_json::Map::new();
    match questions {
        Value::String(_) => {
            named.insert("q1".into(), question(questions)?);
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                named.insert(format!("q{}", index + 1), question(item)?);
            }
        }
        Value::Object(fields) => {
            for (key, item) in fields {
                named.insert(key.clone(), question(item)?);
            }
        }
        _ => return None,
    }
    let mut retry = row.clone();
    retry.insert("questions".into(), Value::Object(named));
    let request = serde_json::json!({"queries":[retry]});
    super::validate("clasify", request.clone()).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// The rejected row itself, when all it gets wrong is lacking required row
/// fields: each one set to a value its schema accepts ([`sample`]: a
/// placeholder for text, the first literal of a choice), every field sent
/// kept (its brief and page position aside). `None` when the row has any
/// other fault or the result is still refused.
fn with_missing_fields(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    if rejected.faults.is_empty()
        || !rejected
            .faults
            .iter()
            .all(|fault| matches!(fault.as_slice(), [field] if !rejected.row.contains_key(field)))
    {
        return None;
    }
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let contract = crate::contracts::tool_contract(tool).ok()?;
    let schema = super::super::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let state = crate::contracts::state_fields(tool);
    let mut shown = rejected
        .row
        .iter()
        .filter(|(field, _)| {
            !crate::contracts::BRIEF_FIELDS.contains(&field.as_str()) && !state.contains(*field)
        })
        .map(|(field, value)| (field.clone(), value.clone()))
        .collect::<serde_json::Map<_, _>>();
    for field in &rejected.missing {
        let value = schemas_at(schema, defs, std::slice::from_ref(field))
            .into_iter()
            .find_map(|schema| sample(schema, defs, field))?;
        shown.insert(field.clone(), value);
    }
    let accepted = |row: &serde_json::Map<String, Value>| {
        super::validate(tool_name, serde_json::json!({ "queries": [row] })).is_ok()
    };
    if !accepted(&shown) {
        return None;
    }
    // A field the fix of an earlier one makes needless is left out, the
    // later rules first: `owner`, which `repo` requires, also makes a
    // search runnable, so no keyword placeholder joins it.
    for field in rejected.missing.iter().rev() {
        let mut without = shown.clone();
        without.shift_remove(field);
        if accepted(&without) {
            shown = without;
        }
    }
    Some(Value::Object(shown))
}

/// The rejected row with each refused field moved into the one row field
/// whose objects declare it ([`owning_row_fields`]), its value as sent: the
/// fields one owner takes join one object, an array owner's one element
/// (`{"ranges":[{"startLine":3,"endLine":9}]}`). The brief and page
/// position stay out. `None` unless every issue is such a field, the row
/// sent no value of its owner, and the row so moved is accepted.
fn relocated_row(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    if rejected.faults.is_empty() {
        return None;
    }
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let state = crate::contracts::state_fields(tool);
    let row_fields = authored_row_fields(tool_name);
    let mut shown = rejected
        .row
        .iter()
        .filter(|(field, _)| {
            !crate::contracts::BRIEF_FIELDS.contains(&field.as_str()) && !state.contains(*field)
        })
        .map(|(field, value)| (field.clone(), value.clone()))
        .collect::<serde_json::Map<_, _>>();
    let mut owned: Vec<(&str, serde_json::Map<String, Value>)> = Vec::new();
    for fault in &rejected.faults {
        let [field] = fault.as_slice() else {
            return None;
        };
        let [owner] = owning_row_fields(tool_name, &row_fields, field)[..] else {
            return None;
        };
        if rejected.row.contains_key(owner) {
            return None;
        }
        let value = shown.shift_remove(field)?;
        match owned.iter_mut().find(|(known, _)| *known == owner) {
            Some((_, members)) => {
                members.insert(field.clone(), value);
            }
            None => owned.push((owner, std::iter::once((field.clone(), value)).collect())),
        }
    }
    let accepted = |row: &serde_json::Map<String, Value>| {
        super::validate(tool_name, serde_json::json!({ "queries": [row] })).is_ok()
    };
    for (owner, members) in owned {
        let members = Value::Object(members);
        let mut listed = shown.clone();
        listed.insert(owner.to_owned(), Value::Array(vec![members.clone()]));
        shown = if accepted(&listed) {
            listed
        } else {
            shown.insert(owner.to_owned(), members);
            shown
        };
    }
    accepted(&shown).then_some(Value::Object(shown))
}

/// The rejected row under the selector values that admit every field its
/// issues refuse ([`Rejected::switch`]), its brief and page position aside.
/// A field the switched form refuses (an issue search's `sort` under a
/// commit search) is left out while that leaves fewer issues; the fields the
/// switch is for always stay. `None` when no one switch admits them or the
/// switched row stays refused.
fn switched_row(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    let switch = rejected.switch?;
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let state = crate::contracts::state_fields(tool);
    let mut shown = rejected
        .row
        .iter()
        .filter(|(field, _)| {
            !crate::contracts::BRIEF_FIELDS.contains(&field.as_str()) && !state.contains(*field)
        })
        .map(|(field, value)| (field.clone(), value.clone()))
        .collect::<serde_json::Map<_, _>>();
    for (selector, literal) in switch {
        shown.insert(selector.clone(), literal.clone());
    }
    let issues = |row: &serde_json::Map<String, Value>| {
        super::validate(tool_name, serde_json::json!({ "queries": [row] }))
            .err()
            .map_or(0, |error| error.issues.len())
    };
    let mut left = issues(&shown);
    while left > 0 {
        let (fewer, count) = shown
            .keys()
            .filter(|field| !switch.contains_key(*field) && !rejected.faulted.contains(*field))
            .find_map(|field| {
                let mut without = shown.clone();
                without.shift_remove(field);
                let count = issues(&without);
                (count < left).then_some((without, count))
            })?;
        shown = fewer;
        left = count;
    }
    Some(Value::Object(shown))
}

/// The paths of the rejected row's missing-field issues that the repair
/// ([`with_missing_fields`]) leaves out: the fix of another rule already
/// satisfies them, so they are no cause of their own.
fn satisfied_by_another_fix(tool_name: &str, rejected: &Rejected<'_>) -> Vec<Vec<String>> {
    let Some(repaired) = with_missing_fields(tool_name, rejected) else {
        return Vec::new();
    };
    let satisfied = rejected
        .missing
        .iter()
        .filter(|field| repaired.get(field.as_str()).is_none())
        .map(|field| vec!["queries".to_owned(), rejected.index.clone(), field.clone()])
        .collect::<Vec<_>>();
    // Some fix is the cause the others give way to.
    if satisfied.len() < rejected.missing.len() {
        satisfied
    } else {
        Vec::new()
    }
}

/// The forms `tool_name` publishes (`schema <tool> --view variants`): each
/// one's `operations`, `fields`, `requires` and `example`.
fn tool_variants(tool_name: &str) -> Option<&'static [Value]> {
    let presentation = crate::contracts::cli_presentation().ok()?;
    let entry = presentation["tools"]
        .as_array()?
        .iter()
        .find(|entry| entry["name"] == tool_name)?;
    entry["views"]["variants"]["variants"]
        .as_array()
        .map(Vec::as_slice)
}

/// The row fields that picked the form a missing required field belongs
/// to: each one only forms that require the field take, sent in the row
/// that lacks it (clasify `each` needs `source`). `None` when the field
/// is required whatever the row sends, no sent field decided it, or the
/// issue already states why (the union names the sent field and the value
/// it requires, [`super::union`]): one reason, once.
fn picked_by(tool_name: &str, issue: &ValidationIssue, sent: &Value) -> Option<Vec<String>> {
    if issue.rule_id != "schema.required" {
        return None;
    }
    let [queries, index, field] = issue.path.as_slice() else {
        return None;
    };
    let row = sent
        .get(queries)?
        .get(index.parse::<usize>().ok()?)?
        .as_object()?;
    if row.contains_key(field) || issue.message != super::schema::missing_required_text(field) {
        return None;
    }
    let names = |variant: &Value, list: &str, name: &str| {
        variant[list]
            .as_array()
            .is_some_and(|names| names.iter().any(|known| known == name))
    };
    let operation = row.get("operation").and_then(Value::as_str);
    let variants = tool_variants(tool_name)?
        .iter()
        .filter(|variant| operation.is_none_or(|operation| names(variant, "operations", operation)))
        .collect::<Vec<_>>();
    let requires = |variant: &&Value| names(variant, "requires", field);
    if variants.iter().all(requires) {
        return None;
    }
    let picked = row
        .keys()
        .filter(|sent| {
            *sent != "operation"
                && !crate::contracts::BRIEF_FIELDS.contains(&sent.as_str())
                && variants
                    .iter()
                    .any(|variant| names(variant, "fields", sent))
                && variants
                    .iter()
                    .filter(|variant| names(variant, "fields", sent))
                    .all(requires)
        })
        .cloned()
        .collect::<Vec<_>>();
    (!picked.is_empty()).then_some(picked)
}

/// The row's own `value` of a field whose issues all lie inside it, as the
/// candidates an example may show, the plainest first: each key at fault
/// removed (`source.query.bogusField`); then with the keys the row lacks, filled with a visible placeholder
/// ([`placeholder`]) as text or a list of text, and an `http://` value
/// removed for its scheme spelled `https://` when its host is a name
/// ([`names_reachable_host`]). Empty when an issue names the
/// field itself or a fault is not an object key.
fn without_faults(value: &Value, faults: &[&[String]]) -> Vec<Value> {
    let mut plain = value.clone();
    let mut missing = Vec::new();
    let mut upgraded = Vec::new();
    for fault in faults {
        let Some((leaf, parents)) = fault.split_last() else {
            return Vec::new();
        };
        if parents.is_empty() {
            return Vec::new();
        }
        let mut at = &mut plain;
        for segment in &parents[1..] {
            at = match at {
                Value::Object(fields) => match fields.get_mut(segment) {
                    Some(next) => next,
                    None => return Vec::new(),
                },
                Value::Array(items) => match segment
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| items.get_mut(index))
                {
                    Some(next) => next,
                    None => return Vec::new(),
                },
                _ => return Vec::new(),
            };
        }
        let Some(fields) = at.as_object_mut() else {
            return Vec::new();
        };
        let removed = fields.shift_remove(leaf);
        if let Some(Value::String(text)) = &removed
            && let Some(rest) = text.strip_prefix("http://")
            && names_reachable_host(text)
        {
            upgraded.push((fault.to_vec(), Value::String(format!("https://{rest}"))));
        }
        if removed.is_none() {
            missing.push(fault.to_vec());
        }
    }
    let set = |base: &Value, path: &[String], leaf: Value| {
        let mut value = base.clone();
        let mut at = &mut value;
        for segment in &path[1..path.len() - 1] {
            at = match at {
                Value::Object(fields) => fields.get_mut(segment)?,
                Value::Array(items) => items.get_mut(segment.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        at.as_object_mut()?.insert(path.last()?.clone(), leaf);
        Some(value)
    };
    let mut candidates = vec![plain.clone()];
    let mut with_upgrades = plain.clone();
    for (path, scheme) in &upgraded {
        with_upgrades = set(&with_upgrades, path, scheme.clone()).unwrap_or(with_upgrades);
    }
    if !upgraded.is_empty() {
        candidates.push(with_upgrades);
    }
    for text in [true, false] {
        let mut shown = plain.clone();
        for path in &missing {
            let name = path.last().map(String::as_str).unwrap_or_default();
            let placeholder = if text {
                placeholder(name, &Value::String(String::new()))
            } else {
                placeholder(name, &serde_json::json!([""]))
            };
            if let Some(next) = placeholder.and_then(|leaf| set(&shown, path, leaf)) {
                shown = next;
            }
        }
        candidates.push(shown);
    }
    candidates
}

/// Whether `url` names its host: an address literal or `localhost` (RFC
/// 6761: always loopback) names a machine, which the runtime reaches only
/// when the address is public (`policy::network`, a layer above this one).
/// No example changes the scheme of such a url: the request could be
/// refused whatever its scheme.
fn names_reachable_host(url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name != "localhost" && !name.ends_with(".localhost")
        }
        Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) | None => false,
    }
}

/// `example` in the rejected row's own terms, so copying it runs what the
/// row asked: the row's value of each field the example sets that the row
/// sent without an issue (a graphBuild of `src` is shown a graphBuild of
/// `src`, not of the whole workspace), a placeholder or else the example's
/// value of a field at fault, no field the row did not send that the request runs without, and
/// each other field the row sent without an issue (a graphQuery `hubs` keeps
/// its `path`), apart from its brief ([`crate::contracts::BRIEF_FIELDS`]) and page position
/// (its state fields), which describe the call rather than its form. A
/// field at fault only by a value its message names the meaning of (`sort`
/// with `by: "modified"`, which means `modifiedAt`) is the row's own with
/// that value, so the example still asks what the row did. A text field at
/// fault as a whole shows a visible placeholder ([`placeholder`]), so the
/// example never pairs core's values with the row's own. Each change is
/// kept only while the request validates, so the example stays one the tool
/// accepts. A row at fault as a whole (two forms mixed) names no field at
/// fault: its own values stand wherever the request still validates, so a
/// commit row mixing `keywords` and `path` is shown its own repository's
/// search, not core's example repository. A field whose faults all lie
/// inside it is the row's own with those keys removed (a clasify
/// `source.query` keeps the tool it names). A required value the row lacks
/// is a visible placeholder ([`placeholder`]), never core's example value.
fn in_row_terms(tool_name: &str, example: &Value, rejected: Option<&Rejected<'_>>) -> Value {
    let (
        Some(Rejected {
            row,
            faulted,
            faults,
            meant,
            formed,
            ..
        }),
        Some(fields),
    ) = (rejected, example.as_object())
    else {
        return example.clone();
    };
    let accepted = |candidate: &serde_json::Map<String, Value>| {
        super::validate(tool_name, serde_json::json!({ "queries": [candidate] })).is_ok()
    };
    // A repository sent as one value names both fields the example sets.
    let named = named_repository(row);
    let mut shown = fields.clone();
    for (field, value) in fields {
        let derived = named
            .as_ref()
            .and_then(|(owner, repo)| match field.as_str() {
                "owner" => Some(owner),
                "repo" => Some(repo),
                _ => None,
            })
            .filter(|_| row.get(field).is_none() || faulted.contains(field))
            .map(|text| Value::String(text.clone()));
        // The tool's one text field shows the text the row means where its
        // own does not read ([`text_query::meant_text`]).
        let meant_text = crate::id::ToolId::from_name(tool_name)
            .filter(|tool| super::super::text_query::field(*tool) == Some(field.as_str()))
            .and_then(|tool| super::super::text_query::meant_text(tool, row));
        let candidates = derived
            .into_iter()
            .chain(meant_text)
            .chain(match row.get(field) {
                Some(own) if !faulted.contains(field) => vec![own.clone()],
                Some(own) => {
                    let inside = faults
                        .iter()
                        .filter(|fault| fault.first() == Some(field))
                        .map(Vec::as_slice)
                        .collect::<Vec<_>>();
                    // A value at fault as a whole shows a placeholder before
                    // core's example value, which beside the row's own values
                    // could name something that does not exist (core's owner
                    // with the row's repository). Where the field takes no
                    // placeholder (an object), the value sent in the shape the
                    // field takes stands in.
                    // An ordered pair sent out of order is shown in order, both
                    // bounds kept ([`in_order`]).
                    // A field refused only for its form keeps the value sent
                    // in the form the example runs.
                    let mut candidates = formed
                        .contains(field)
                        .then(|| own.clone())
                        .into_iter()
                        .collect::<Vec<_>>();
                    candidates.extend(in_order(tool_name, own, &inside));
                    // A list where the field takes one value holds the values
                    // sent: the example shows the first the field takes.
                    let listed = own.is_array() && !value.is_array();
                    if listed || !inside.iter().any(|fault| fault.len() == 1) {
                        candidates.extend(sampled(tool_name, row, own, &inside));
                    }
                    candidates.extend(without_faults(own, &inside));
                    if candidates.is_empty() {
                        candidates.extend(placeholder(field, value));
                    }
                    if candidates.is_empty() {
                        candidates.extend(sampled(tool_name, row, own, &inside));
                    }
                    candidates
                }
                // A row that sent inline source to a form that reads files
                // names the file it means: left out, the walk's default root
                // would read a whole repository.
                None if field == "path" && row.contains_key("content") => {
                    placeholder(field, value).into_iter().collect::<Vec<_>>()
                }
                // Left out, then a placeholder where the request needs it.
                None => std::iter::once(Value::Null)
                    .chain(placeholder(field, value))
                    .collect::<Vec<_>>(),
            });
        for value in candidates {
            let mut candidate = shown.clone();
            if value.is_null() {
                candidate.shift_remove(field);
            } else {
                candidate.insert(field.clone(), value);
            }
            if accepted(&candidate) {
                shown = candidate;
                break;
            }
        }
    }
    let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
    let is_of_the_call = |field: &String| {
        crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
            || state.is_some_and(|state| state.contains(field))
    };
    for (field, value) in row.iter() {
        if is_of_the_call(field) || shown.contains_key(field) || faulted.contains(field) {
            continue;
        }
        let mut candidate = shown.clone();
        candidate.insert(field.clone(), value.clone());
        if accepted(&candidate) {
            shown = candidate;
        }
    }
    // A field at fault that the example does not set stays in the example,
    // in a shape its schema accepts.
    for field in faulted {
        if shown.contains_key(field) || is_of_the_call(field) {
            continue;
        }
        let Some(own) = row.get(field) else {
            continue;
        };
        let inside = faults
            .iter()
            .filter(|fault| fault.first() == Some(field))
            .map(Vec::as_slice)
            .collect::<Vec<_>>();
        let mut candidates = sampled(tool_name, row, own, &inside);
        if !inside.iter().any(|fault| fault.len() == 1) {
            candidates.extend(without_faults(own, &inside));
        }
        for value in candidates {
            let mut candidate = shown.clone();
            candidate.insert(field.clone(), value);
            if accepted(&candidate) {
                shown = candidate;
                break;
            }
        }
    }
    // Inline source sent to a form that reads files names the file it means
    // even where the form's example sets no `path`: left out, the walk's
    // default root would read a whole repository.
    if row.contains_key("content")
        && faulted.iter().any(|field| field == "content")
        && !shown.contains_key("content")
        && !shown.contains_key("path")
    {
        let mut candidate = shown.clone();
        if let Some(path) = placeholder("path", &Value::String(String::new())) {
            candidate.insert("path".into(), path);
            if accepted(&candidate) {
                shown = candidate;
            }
        }
    }
    // A field the row lacks that fields it sent need (`view` for `unique`):
    // the first literal its schema names that lets one of them stand, with
    // every sent field that then stands.
    let pending = row
        .iter()
        .filter(|(field, _)| {
            !is_of_the_call(field) && !shown.contains_key(*field) && !faulted.contains(field)
        })
        .collect::<Vec<_>>();
    for field in faulted {
        if pending.is_empty()
            || shown.contains_key(field)
            || row.contains_key(field)
            || is_of_the_call(field)
        {
            continue;
        }
        for literal in super::sample::literals(tool_name, std::slice::from_ref(field)) {
            let mut candidate = shown.clone();
            candidate.insert(field.clone(), literal);
            let alone = candidate.len();
            for (name, value) in &pending {
                let mut with = candidate.clone();
                with.insert((*name).clone(), (*value).clone());
                if accepted(&with) {
                    candidate = with;
                }
            }
            if candidate.len() > alone {
                shown = candidate;
                break;
            }
        }
    }
    // A field at fault by values whose meaning the messages name: the
    // row's own, each such value replaced by the literal it means.
    let mut repaired = Value::Object((*row).clone());
    for (path, literal) in meant {
        repaired = with_literal(repaired.clone(), path, literal).unwrap_or(repaired);
    }
    for field in faulted {
        let Some(value) = repaired.get(field) else {
            continue;
        };
        if !meant.iter().any(|(path, _)| path.first() == Some(field)) {
            continue;
        }
        let mut candidate = shown.clone();
        candidate.insert(field.clone(), value.clone());
        if tool_name == "ghStructure"
            && field == "operation"
            && value == "refs"
            && !candidate.contains_key("refKinds")
            && let Some(sent_op) = row.get("operation").and_then(Value::as_str)
        {
            let kind = if super::repair::same_name(sent_op, "tag")
                || super::repair::same_name(sent_op, "tags")
            {
                Some("tags")
            } else if super::repair::same_name(sent_op, "branch")
                || super::repair::same_name(sent_op, "branches")
            {
                Some("branches")
            } else {
                None
            };
            if let Some(kind) = kind {
                let mut narrowed = candidate.clone();
                narrowed.insert("refKinds".into(), serde_json::json!([kind]));
                if accepted(&narrowed) {
                    candidate = narrowed;
                }
            }
        }
        if accepted(&candidate) {
            shown = candidate;
        }
    }
    Value::Object(shown)
}

/// The form of `variants` that takes the most fields of `row`, among those
/// of the `operation` it names when any form has it; on a tie, the one whose
/// example shares the most of the row's values (a Maven row is shown the
/// Maven example, not the first form's npm one); then the first.
fn nearest_form<'a>(
    variants: &'a [Value],
    row: Option<&serde_json::Map<String, Value>>,
) -> Option<&'a Value> {
    let names = |variant: &Value, list: &str, name: &str| {
        variant[list]
            .as_array()
            .is_some_and(|names| names.iter().any(|known| known == name))
    };
    // A list of operations names the first that is one.
    let operations = match row.and_then(|row| row.get("operation")) {
        Some(Value::Array(listed)) => listed.as_slice(),
        Some(one) => std::slice::from_ref(one),
        None => &[],
    };
    let of_operation = operations
        .iter()
        .filter_map(Value::as_str)
        .map(|operation| {
            variants
                .iter()
                .filter(|variant| names(variant, "operations", operation))
                .collect::<Vec<_>>()
        })
        .find(|forms| !forms.is_empty())
        .unwrap_or_default();
    let forms = if of_operation.is_empty() {
        variants.iter().collect()
    } else {
        of_operation
    };
    let taken = |variant: &Value| {
        row.map_or((0, 0), |row| {
            let fields = row
                .keys()
                .filter(|field| names(variant, "fields", field))
                .count();
            let shared = row
                .iter()
                .filter(|(field, value)| variant["example"].get(field.as_str()) == Some(value))
                .count();
            (fields, shared)
        })
    };
    let mut nearest: Option<(&Value, (usize, usize))> = None;
    for form in forms {
        let score = taken(form);
        if nearest.is_none_or(|(_, most)| score > most) {
            nearest = Some((form, score));
        }
    }
    nearest.map(|(form, _)| form)
}

/// A rejected row as it was sent, and the row fields its issues name.
struct Rejected<'a> {
    row: &'a serde_json::Map<String, Value>,
    /// The row's index in `queries`, as its issues' paths state it.
    index: String,
    /// The fields the row's issues name; none for an issue of the row as a
    /// whole, whose fields stand only where the request validates.
    faulted: Vec<String>,
    /// Each issue's path under the row (`source`, `query`, `bogusField`).
    faults: Vec<Vec<String>>,
    /// Each value outside its enum whose message names the one literal it
    /// means (`use "modifiedAt"`): its path under the row, and that literal.
    meant: Vec<(Vec<String>, Value)>,
    /// The row fields an issue names that the row lacks.
    missing: Vec<String>,
    /// Each text, number or boolean sent where another type is declared,
    /// whose message states the form to send (`…; send [\"x\"], not \"x\"`):
    /// its path under the row, and the value.
    mistyped: Vec<(Vec<String>, Value)>,
    /// The selector values (`{"operation":"search"}`) that admit every field
    /// the row's issues refuse, when each issue is such a field and one
    /// switch admits them all (`siblingSwitch`, set by union validation).
    switch: Option<&'a serde_json::Map<String, Value>>,
    /// The fields refused only because another form takes them
    /// (`siblingRequires`): their values are the caller's, and stand
    /// wherever the example runs that form.
    formed: Vec<String>,
}

impl Rejected<'_> {
    /// Whether `example` (a row) holds each mistyped value where it was
    /// sent, as it is or inside the value shown there (`"x"` in `["x"]`,
    /// `5` as `"5"`).
    fn holds_mistyped(&self, example: &Value) -> bool {
        fn text(value: &Value) -> String {
            match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            }
        }
        fn holds(shown: &Value, sent: &str) -> bool {
            match shown {
                Value::Array(items) => items.iter().any(|item| holds(item, sent)),
                Value::Object(fields) => fields.values().any(|value| holds(value, sent)),
                Value::Null => false,
                scalar => text(scalar) == sent,
            }
        }
        self.mistyped.iter().all(|(path, sent)| {
            example
                .pointer(&crate::json_pointer::of(path))
                .is_some_and(|shown| holds(shown, &text(sent)))
        })
    }
}

/// The one literal an enum issue's message says its value means
/// ([`super::literals::enum_message`]: `…; use "<literal>"; allowed: …`);
/// `None` for any other issue, or a choice of several.
fn meant_literal(issue: &ValidationIssue) -> Option<Value> {
    if issue.rule_id != "schema.enum" {
        return None;
    }
    let (_, after) = issue.message.split_once("; use \"")?;
    let (literal, _) = after.split_once("\"; allowed: ")?;
    (!literal.contains('"')).then(|| Value::String(literal.to_owned()))
}

/// `value` with `literal` at `path` under it (object keys, array indexes);
/// `None` when the path is not there.
fn with_literal(mut value: Value, path: &[String], literal: &Value) -> Option<Value> {
    let mut at = &mut value;
    for segment in path {
        at = match at {
            Value::Object(fields) => fields.get_mut(segment)?,
            Value::Array(items) => items.get_mut(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    *at = literal.clone();
    Some(value)
}

/// The first rejected row of `sent`, read at the row index its first issue's
/// path states (`queries.<n>.…`), with the fields that row's issues name. An
/// input guard's path names a value inside its field (`keywords[]`,
/// `outer.key`): the field is the one at fault.
fn sent_row<'a>(error: &'a ContractValidationError, sent: &'a Value) -> Option<Rejected<'a>> {
    let path = &error.issues.first()?.path;
    let [queries, index, ..] = path.as_slice() else {
        return None;
    };
    if queries != "queries" {
        return None;
    }
    let row = sent["queries"]
        .get(index.parse::<usize>().ok()?)?
        .as_object()?;
    let mut faulted = Vec::new();
    let mut faults = Vec::new();
    let mut meant = Vec::new();
    let mut missing = Vec::new();
    let mut mistyped = Vec::new();
    let mut switches = Vec::new();
    let mut formed = Vec::new();
    let mut misvalued = Vec::new();
    for issue in &error.issues {
        if let [queries, at, field, ..] = issue.path.as_slice()
            && queries == "queries"
            && at == index
        {
            let of_another_form = issue.path.len() == 3
                && issue
                    .schema
                    .as_ref()
                    .is_some_and(|schema| schema.get("siblingRequires").is_some());
            if of_another_form {
                formed.push(field.clone());
            } else {
                misvalued.push(field.clone());
            }
            switches.push(
                issue
                    .schema
                    .as_ref()
                    .and_then(|schema| schema["siblingSwitch"].as_object()),
            );
            if let Some(literal) = meant_literal(issue) {
                meant.push((issue.path[2..].to_vec(), literal));
            }
            if issue.path.len() == 3 && !row.contains_key(field) && !missing.contains(field) {
                missing.push(field.clone());
            }
            if issue.rule_id == "schema.type"
                && issue.message.contains("send ")
                && let Some(sent) = issue.received.as_ref()
                && (sent.is_string() || sent.is_number() || sent.is_boolean())
            {
                mistyped.push((issue.path[2..].to_vec(), sent.clone()));
            }
            let field = field.split(['.', '[']).next().unwrap_or(field);
            faulted.push(field.to_owned());
            let mut under = vec![field.to_owned()];
            under.extend(issue.path[3..].iter().cloned());
            faults.push(under);
        }
    }
    let switch = switches
        .first()
        .copied()
        .flatten()
        .filter(|first| switches.iter().all(|switch| *switch == Some(*first)));
    formed.retain(|field| !misvalued.contains(field));
    Some(Rejected {
        row,
        index: index.clone(),
        faulted,
        faults,
        meant,
        missing,
        mistyped,
        switch,
        formed,
    })
}

/// What an unknown field's message reads of the row holding it.
struct Row<'a> {
    /// The row lacks its form selector (`operation`): the fields of every
    /// form are its allowed ones ([`unselected_row`]).
    unselected: bool,
    /// The `operation` the row sent, when the request was sent.
    operation: Option<&'a str>,
    /// The request as sent (`null` when unknown).
    request: &'a Value,
}

/// The `operation` the row holding `issue` sent (`queries.<n>.…`).
fn row_operation<'a>(issue: &ValidationIssue, sent: &'a Value) -> Option<&'a str> {
    let [queries, index, ..] = issue.path.as_slice() else {
        return None;
    };
    (queries == "queries")
        .then(|| sent["queries"].get(index.parse::<usize>().ok()?)?["operation"].as_str())
        .flatten()
}

/// Whether some form of `tool_name` that runs `operation` takes `field`:
/// every form, when the row names no operation or no form lists it.
fn operation_takes(tool_name: &str, operation: Option<&str>, field: &str) -> bool {
    let Some(operation) = operation else {
        return true;
    };
    let variants = crate::contracts::cli_presentation()
        .ok()
        .and_then(|presentation| {
            presentation["tools"]
                .as_array()?
                .iter()
                .find(|entry| entry["name"] == tool_name)?["views"]["variants"]["variants"]
                .as_array()
        })
        .map_or(&[][..], Vec::as_slice);
    let names = |variant: &Value, list: &str, name: &str| {
        variant[list]
            .as_array()
            .is_some_and(|names| names.iter().any(|known| known == name))
    };
    let running = variants
        .iter()
        .filter(|variant| names(variant, "operations", operation))
        .collect::<Vec<_>>();
    running.is_empty()
        || running
            .iter()
            .any(|variant| names(variant, "fields", field))
}

/// The position of the issue that should lead when the first says only that
/// a form selector (`operation`) is missing: the same row's first wrong value.
/// That value is wrong under any form, and the fields a missing selector
/// leaves unknown are guesses from a form that was scored, not chosen.
fn sent_value_lead(issues: &[&ValidationIssue]) -> Option<usize> {
    let first = issues.first()?;
    let row = first.path.get(..first.path.len().checked_sub(1)?)?;
    let selector_missing = first.rule_id == "schema.required"
        && first
            .schema
            .as_ref()
            .is_some_and(|schema| schema.get("const").is_some() || schema.get("enum").is_some());
    selector_missing
        .then(|| {
            issues.iter().position(|issue| {
                issue.path.starts_with(row)
                    && !matches!(
                        issue.rule_id.as_str(),
                        "schema.required" | "schema.unknown-field"
                    )
            })
        })
        .flatten()
}

/// Whether the row holding `issue` lacks its form selector (`operation`):
/// the form its issues come from was then scored, not chosen, so its fields
/// are not the row's allowed fields.
fn unselected_row(error: &ContractValidationError, issue: &ValidationIssue) -> bool {
    let row = &issue.path[..issue.path.len().saturating_sub(1)];
    error.issues.iter().any(|other| {
        other.rule_id == "schema.required"
            && other.path.len() == row.len() + 1
            && other.path.starts_with(row)
            && other
                .schema
                .as_ref()
                .is_some_and(|schema| schema.get("const").is_some() || schema.get("enum").is_some())
    })
}

/// Words other tools and command lines use for a declared field, which no
/// spelling distance finds, each with the declared fields it may mean, most
/// likely first. Data only: a pair applies to a tool whose row declares the
/// target ([`unknown_field_message`]), and nothing is read by it.
pub(crate) const FOREIGN_WORDS: &[(&str, &[&str])] = &[
    (
        "pattern",
        &["matchString", "keywords", "nameRegex", "include"],
    ),
    ("query", &["matchString", "keywords"]),
    ("regex", &["matchString", "nameRegex"]),
    ("keywords", &["matchString"]),
    ("matchString", &["keywords"]),
    ("branch", &["ref"]),
    ("tag", &["ref"]),
    ("sha", &["ref"]),
    ("commit", &["ref"]),
    ("commitSha", &["ref"]),
    ("glob", &["include"]),
    ("globs", &["include"]),
    ("lang", &["fileType", "parser", "extensions"]),
    ("language", &["fileType", "parser", "extensions"]),
    ("file", &["path"]),
    ("filename", &["path"]),
    ("dir", &["path"]),
    ("directory", &["path"]),
    ("folder", &["path"]),
    ("lines", &["ranges"]),
    ("pr", &["number"]),
    ("issue", &["number"]),
    ("since", &["modifiedAt", "filters"]),
    ("until", &["modifiedAt", "filters"]),
    ("maxResults", &["limit"]),
    ("limit", &["ranges"]),
    ("code", &["content"]),
    ("snippet", &["content"]),
    ("context", &["background", "contextLines"]),
    ("baseBranch", &["baseRef"]),
    ("headBranch", &["headRef", "ref"]),
    ("headRef", &["ref"]),
    ("headSha", &["ref"]),
    ("headCommitSha", &["ref"]),
    ("repository", &["repo"]),
];

/// Declared fields that hold a regular expression: a text that does not
/// compile (a glob such as `*.md`) is no reading of them. Data only.
const REGEX_FIELDS: &[&str] = &["nameRegex"];

/// Meanings a word has only for a value of that field's shape: `pattern` is
/// an include glob only when its value is a glob (holds `*` or `?`). Data
/// only.
const SHAPED_MEANINGS: &[(&str, &str)] = &[("pattern", "include")];

/// Words whose value is another one in the field they mean, with what that
/// field holds instead: a language is no file suffix. Data only.
const TRANSLATED_WORDS: &[(&str, &str, &str)] = &[
    ("lang", "extensions", "file suffixes: rs, not Rust"),
    ("language", "extensions", "file suffixes: rs, not Rust"),
];

/// Whether `sent` means the field `meant` with another value
/// ([`TRANSLATED_WORDS`]).
fn translated(sent: &str, meant: &str) -> bool {
    values_of(sent, meant).is_some()
}

/// What `meant` holds where `sent` is one of [`TRANSLATED_WORDS`] for it.
fn values_of(sent: &str, meant: &str) -> Option<&'static str> {
    TRANSLATED_WORDS
        .iter()
        .find(|(word, field, _)| *field == meant && super::repair::same_name(word, sent))
        .map(|(_, _, values)| *values)
}

/// Whether `value` can stand in the declared field `meant` as it was sent: a
/// regex field takes only a text that compiles.
fn fits(meant: &str, value: &Value) -> bool {
    !REGEX_FIELDS.contains(&meant)
        || value
            .as_str()
            .is_some_and(|text| regex::Regex::new(text).is_ok())
}

/// Whether `meant` is one of the word `sent`'s [`SHAPED_MEANINGS`].
fn shaped(sent: &str, meant: &str) -> bool {
    SHAPED_MEANINGS
        .iter()
        .any(|(word, field)| *field == meant && super::repair::same_name(word, sent))
}

/// The declared fields `sent` may mean as another tool's word
/// ([`FOREIGN_WORDS`]), in any case or separator style.
fn foreign_word(sent: &str) -> &'static [&'static str] {
    FOREIGN_WORDS
        .iter()
        .find(|(word, _)| super::repair::same_name(word, sent))
        .map_or(&[], |(_, meant)| meant)
}

/// The words for the two ends of a time range.
const TIME_ENDS: [(&str, &str); 2] = [("since", "from"), ("until", "to")];

/// The time ranges `holder` (`filters`) takes in the operation of `row`.
fn time_ranges(
    tool: crate::id::ToolId,
    row: &Value,
    holder: &str,
) -> std::collections::BTreeSet<&'static str> {
    let Ok(contract) = crate::contracts::tool_contract(tool) else {
        return std::collections::BTreeSet::new();
    };
    let schema = super::super::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let at = |name: &str| [holder.to_owned(), name.to_owned()];
    let holds_ends = |name: &str| {
        schemas_at(schema, defs, &at(name)).iter().any(|range| {
            let ends = super::super::property_order(range, defs);
            TIME_ENDS.iter().all(|(_, end)| ends.contains(end))
        })
    };
    schemas_at(schema, defs, &[holder.to_owned()])
        .iter()
        .flat_map(|holder| super::super::property_order(holder, defs))
        .filter(|name| switches::takes(tool, row, &at(name)) && holds_ends(name))
        .collect()
}

/// What `holder` (`filters`) holds for `sent`, one end of a time range under
/// another tool's `word` for it (`since`): in the one range the row's
/// operation takes there, or in one of the several it names.
fn time_end(
    tool: crate::id::ToolId,
    row: &Value,
    (word, sent): (&str, &Value),
    holder: &str,
) -> Option<String> {
    let (_, end) = TIME_ENDS
        .iter()
        .find(|(known, _)| super::repair::same_name(known, word))?;
    let bound = serde_json::json!({ *end: sent });
    let ranges = time_ranges(tool, row, holder);
    match ranges.iter().copied().collect::<Vec<_>>().as_slice() {
        [] => None,
        [range] => Some(serde_json::json!({ *range: bound }).to_string()),
        several => Some(format!(
            "{{\"<range>\":{bound}}} with <range> one of {}",
            several.join(", ")
        )),
    }
}

/// The one time range the row's operation takes where the row sent another
/// operation's (`createdAt` of a commit, which takes `committedAt`).
fn own_range(
    tool: Option<crate::id::ToolId>,
    issue: &ValidationIssue,
    request: &Value,
) -> Option<&'static str> {
    let [_, _, holder, _] = issue.path.as_slice() else {
        return None;
    };
    let sent = request.pointer(&crate::json_pointer::of(&issue.path))?;
    TIME_ENDS
        .iter()
        .any(|(_, end)| sent.get(end).is_some())
        .then_some(())?;
    let ranges = time_ranges(tool?, issue_row(issue, request)?, holder);
    (ranges.len() == 1).then(|| ranges.first().copied())?
}

/// The one line an unknown field is refused with: where it goes (the form
/// that declares it, beside `queries`, inside the rows, inside the row field
/// that holds it, beside the row object it was sent in), else the declared
/// field to use ([`FOREIGN_WORDS`], the nearest spelling, a name sharing its
/// words), else the allowed fields. In a row without its selector, the
/// fields of every form are the allowed ones.
fn unknown_field_message(
    tool_name: &str,
    issue: &ValidationIssue,
    Row {
        unselected,
        operation,
        request,
    }: Row<'_>,
) -> String {
    // A field of the request itself (`queries` beside `cursor`) is said of
    // the request, never of a row.
    let query = match issue.path.as_slice() {
        [_] => "the request".to_owned(),
        path => query_label(path),
    };
    let field = issue.path.last().map(String::as_str).unwrap_or("unknown");
    let tool = crate::id::ToolId::from_name(tool_name);
    if let Some(alone) = misplaced_request_field(tool_name, issue) {
        return if alone {
            format!(
                "'{field}' is a whole request, not a query field: send {{\"{field}\":\"…\"}} alone, as the reply's next gives it, without queries."
            )
        } else {
            format!("'{field}' is a request field: put it beside queries, not in {query}.")
        };
    }
    // Beside the field a request holds alone (`cursor`), a request field (an
    // empty `queries` too) is no form's: a resumed call is that field and
    // nothing else.
    if let [_] = issue.path.as_slice()
        && let Some(alone) = whole_request_field(tool_name).filter(|alone| alone != field)
        && (request.get(&alone).is_some()
            || issue
                .schema
                .as_ref()
                .and_then(|schema| schema["sentFields"].as_array())
                .is_some_and(|sent| sent.iter().any(|sent| *sent == *alone)))
        && sibling_requirement(issue).is_none()
    {
        return format!(
            "'{field}' is not allowed beside {alone} in the request. {}",
            alone_rule(&alone, &[field])
        );
    }
    if let Some(requires) = sibling_requirement(issue) {
        // Beside the field a request holds alone (`cursor`): a resumed call
        // is that field and nothing else.
        if let [_] = issue.path.as_slice()
            && let Some(alone) = whole_request_field(tool_name).filter(|alone| alone != field)
        {
            return format!(
                "'{field}' is not allowed beside {alone}: send {{\"{alone}\":\"…\"}} alone, as the reply's next gives it; '{field}' requires {requires}, in a new request."
            );
        }
        let fit = issue
            .path
            .get(2..)
            .zip(tool.zip(issue_row(issue, request)))
            .map(|(path, (tool, row))| switches::fit(tool, row, path));
        let requires = match fit {
            Some(switches::Fit::Needs(needs)) => needs.said(Some(&requires)),
            Some(switches::Fit::Never { .. }) => {
                return format!(
                    "'{field}' is not allowed in this form of {query}: drop it; only {requires} takes it."
                );
            }
            _ => requires,
        };
        let or = match own_range(tool, issue, request) {
            Some(own) => format!("use '{own}'"),
            None => "drop it".to_owned(),
        };
        return format!(
            "'{field}' is not allowed in this form of {query}; it requires {requires}, or {or}.{}",
            other_form_hint(field)
        );
    }
    let row_fields = if issue.path.len() == 3 {
        authored_row_fields(tool_name)
    } else {
        Vec::new()
    };
    let known = if unselected && !row_fields.is_empty() {
        row_fields.iter().map(String::as_str).collect::<Vec<_>>()
    } else {
        issue
            .schema
            .as_ref()
            .and_then(|schema| schema["knownFields"].as_array())
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
    };
    // A field the object already carries is never the one meant instead.
    let sent = issue
        .schema
        .as_ref()
        .and_then(|schema| schema["sentFields"].as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let candidates = known
        .iter()
        .copied()
        .chain(row_fields.iter().map(String::as_str))
        .filter(|name| !sent.contains(name))
        .collect::<Vec<_>>();
    // A field of the query a `{tool, query}` value holds, sent beside its
    // tool: it goes inside that query.
    if let Some(message) = tool_query_field(issue, request, &known, field, &query) {
        return message;
    }
    // A field of the row sent inside one of the row's objects (`limit`
    // inside `filters`): it goes beside that object.
    if let [queries, index, holder, _, ..] = issue.path.as_slice()
        && queries == "queries"
        && authored_row_fields(tool_name)
            .iter()
            .any(|name| name == field)
        && operation_takes(tool_name, operation, field)
    {
        let place = [field.to_owned()];
        let requires = needed_at(tool, issue, request, &place);
        return format!(
            "'{field}' is a query field, not one of {query}: put it beside {holder} in queries[{index}]{requires}."
        );
    }
    // A field of the rows a caller authors, or of an object they hold, sent
    // beside `queries`: it goes in the rows.
    if let ([_], Some(tool)) = (issue.path.as_slice(), tool) {
        let declared = authored_row_fields(tool_name);
        let places: Vec<Vec<String>> = if declared.iter().any(|name| name == field) {
            vec![vec![field.to_owned()]]
        } else {
            owning_row_fields(tool_name, &declared, field)
                .into_iter()
                .map(|owner| vec![owner.to_owned(), field.to_owned()])
                .collect()
        };
        let nearest = places
            .iter()
            .filter_map(|place| row_field_message(tool, field, place, request))
            .min_by_key(|(distance, _)| *distance);
        if let Some((_, line)) = nearest {
            return line;
        }
        if !places.is_empty() {
            return format!(
                "'{field}' goes inside a query that takes it, and none sent does: drop it."
            );
        }
    }
    // The exact name of a field a row field declares (`rule.pattern`): the
    // name itself says where it goes, before another tool's word for a
    // field of this row.
    let (owners, elsewhere): (Vec<_>, Vec<_>) = owning_row_fields(tool_name, &row_fields, field)
        .into_iter()
        .partition(|owner| {
            let path = [(*owner).to_owned(), field.to_owned()];
            let row = issue_row(issue, request);
            tool.zip(row)
                .is_none_or(|(tool, row)| switches::takes(tool, row, &path))
        });
    // The exact name in an object another operation's rows hold.
    let other_operation = || {
        elsewhere.iter().find_map(|owner| {
            let place = [(*owner).to_owned(), field.to_owned()];
            let requires = needed_at(tool, issue, request, &place);
            let form = owner_form(tool_name, owner, field);
            (!requires.is_empty()).then(|| {
                format!(
                    "'{field}' is a field of {owner}, as {owner}:{form}, not of {query}{requires}."
                )
            })
        })
    };
    // Of this row's own objects, the ones it runs with the field in; else the
    // first it runs with once something else changes; else, where none takes
    // the value sent, the field meant is the other operation's.
    let mut running = Vec::new();
    let mut needing = None;
    for owner in &owners {
        let place = [(*owner).to_owned(), field.to_owned()];
        match fit_at(tool, issue, request, &place) {
            None | Some(switches::Fit::Runs) => running.push(*owner),
            Some(switches::Fit::Needs(needs)) => {
                needing.get_or_insert_with(|| (*owner, needs.said(None)));
            }
            Some(switches::Fit::Never { .. }) => {}
        }
    }
    let (named, requires) = match needing {
        _ if !running.is_empty() => (running, String::new()),
        Some((owner, needs)) => (vec![owner], format!("; it requires {needs}, or drop it")),
        None => {
            if !owners.is_empty()
                && let Some(message) = other_operation()
            {
                return message;
            }
            (owners, String::new())
        }
    };
    match named.as_slice() {
        [] => {}
        [owner] => {
            let form = owner_form(tool_name, owner, field);
            return format!(
                "'{field}' is a field of {owner}, not of {query}: send {owner}:{form}{requires}."
            );
        }
        [rest @ .., last] => {
            let form = owner_form(tool_name, last, field);
            return format!(
                "'{field}' is a field of {} or {last}, not of {query}: send it inside the one meant, as {last}:{form}.",
                rest.join(", ")
            );
        }
    }
    // Another tool's word for a field this row declares: the first that
    // takes the value as sent (a glob is no `nameRegex`), else the first
    // that is no shaped meaning (`pattern` is `include` only for a glob).
    let declared = foreign_word(field)
        .iter()
        .filter(|meant| candidates.contains(meant) && operation_takes(tool_name, operation, meant))
        .collect::<Vec<_>>();
    let sent_value = request.pointer(&crate::json_pointer::of(&issue.path));
    if let [_, _, holder, _] = issue.path.as_slice()
        && let Some((tool, row)) = tool.zip(issue_row(issue, request))
        && let Some(end) = sent_value.and_then(|sent| time_end(tool, row, (field, sent), holder))
    {
        return format!("Unknown field '{field}' in {query}; use {end}.");
    }
    let takes = |meant: &str| match sent_value {
        Some(value) => {
            fits(meant, value)
                && (!shaped(field, meant)
                    || value.as_str().is_some_and(|text| text.contains(['*', '?'])))
        }
        None => !shaped(field, meant),
    };
    if let Some(meant) = declared
        .iter()
        .find(|meant| takes(meant))
        .or_else(|| declared.iter().find(|meant| !shaped(field, meant)))
    {
        if let Some(end) = tool
            .zip(issue_row(issue, request))
            .zip(sent_value)
            .and_then(|((tool, row), sent)| time_end(tool, row, (field, sent), meant))
        {
            return format!("Unknown field '{field}' in {query}; use '{meant}': {end}.");
        }
        let mut place = issue.path.get(2..).unwrap_or_default().to_vec();
        place.pop();
        place.push((**meant).to_owned());
        let requires = needed_at(tool, issue, request, &place);
        let values =
            values_of(field, meant).map_or_else(String::new, |values| format!(" ({values})"));
        return format!("Unknown field '{field}' in {query}; use '{meant}'{values}{requires}.");
    }
    if let Some(message) = other_operation() {
        return message;
    }
    if let Some((owner, tool)) = elsewhere.first().zip(tool) {
        let taking = switches::taking(tool, &[(*owner).to_owned(), field.to_owned()]);
        return format!("'{field}' is a field of {owner} in {taking}, not of {query}: drop it.");
    }
    // The nearest spelling, else a declared field the sent name is part of
    // or holds (`context` of `contextLines`). A name the tool declares
    // elsewhere is spelled as it is meant.
    let declared = authored_row_fields(tool_name);
    let spelled = declared.iter().any(|name| name == field)
        || !owning_row_fields(tool_name, &declared, field).is_empty();
    let mut near = if spelled {
        Vec::new()
    } else {
        super::repair::nearest(field, candidates.iter().copied())
    };
    if near.is_empty() && !spelled {
        near = super::repair::sharing_words(
            field,
            candidates
                .iter()
                .copied()
                .filter(|name| operation_takes(tool_name, operation, name)),
        );
    }
    // Of several names as near, the ones that take the value sent.
    if let ([_, _, ..], Some((_, holder)), Some(sent)) = (
        near.as_slice(),
        issue.path.get(2..).and_then(<[String]>::split_last),
        sent_value,
    ) {
        let taking = near
            .iter()
            .copied()
            .filter(|name| takes_value(tool_name, &[holder, &[(*name).to_owned()]].concat(), sent))
            .collect::<Vec<_>>();
        if !taking.is_empty() {
            near = taking;
        }
    }
    match near.as_slice() {
        [] => {}
        [meant] => return format!("Unknown field '{field}' in {query}; use '{meant}'."),
        [rest @ .., last] => {
            let rest = rest
                .iter()
                .map(|name| format!("'{name}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return format!("Unknown field '{field}' in {query}; use {rest} or '{last}'.");
        }
    }
    if let [_, _, _] = issue.path.as_slice() {
        let owners = partner_tools_declaring(tool_name, field);
        if !owners.is_empty() {
            return format!(
                "Unknown field '{field}' in {query}: it belongs to {}, not {tool_name}. Allowed fields: {}.",
                owners.join(" or "),
                known.join(", ")
            );
        }
    }
    if let Some(forms) = forms_clause(
        tool_name,
        issue,
        &issue.path[..issue.path.len().saturating_sub(1)],
    ) {
        return format!("Unknown field '{field}' in {query}; {forms}.");
    }
    format!(
        "Unknown field '{field}' in {query}. Allowed fields: {}.",
        known.join(", ")
    )
}

/// The row `issue` is about (`queries.<n>.…`), when the request was sent.
fn issue_row<'a>(issue: &ValidationIssue, sent: &'a Value) -> Option<&'a Value> {
    let [queries, index, ..] = issue.path.as_slice() else {
        return None;
    };
    (queries == "queries")
        .then(|| sent["queries"].get(index.parse::<usize>().ok()?))
        .flatten()
        .filter(|row| row.is_object())
}

/// A field of the rows sent beside `queries`, at `place` within a row (its
/// own name, or in the object that holds it): it goes inside the rows that
/// take it, else inside the first with what else that row must change. Beside
/// the line, how far the place is from running: not at all, by a change, or
/// for its value. `None` when no change tried makes a row take it.
fn row_field_message(
    tool: crate::id::ToolId,
    field: &str,
    place: &[String],
    request: &Value,
) -> Option<(u8, String)> {
    let rows = request["queries"].as_array().map_or(&[][..], Vec::as_slice);
    let fits: Vec<(usize, switches::Fit)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let mut row = row.as_object()?.clone();
            let value = request[field].clone();
            match place {
                [owner, member] => {
                    let held = row
                        .entry(owner.clone())
                        .or_insert_with(|| serde_json::json!({}));
                    // Beside another kind of value the place is all there is
                    // to say.
                    held.as_object_mut()?.insert(member.clone(), value);
                }
                _ => {
                    row.insert(field.to_owned(), value);
                }
            }
            Some((index, switches::fit(tool, &Value::Object(row), place)))
        })
        .collect();
    let taking: Vec<String> = fits
        .iter()
        .filter(|(_, fit)| matches!(fit, switches::Fit::Runs))
        .map(|(index, _)| index.to_string())
        .collect();
    let goes = match place {
        [owner, _] => {
            let form = owner_form(tool.as_str(), owner, field);
            format!("is a field of {owner}: send {owner}:{form}")
        }
        _ => "goes".to_owned(),
    };
    if !taking.is_empty() && taking.len() < fits.len() {
        let line = format!(
            "'{field}' {goes} inside the queries that take it: queries[{}].",
            taking.join(",")
        );
        return Some((0, line));
    }
    let everywhere = || match place {
        [_, _] => format!("'{field}' {goes} inside each query."),
        _ => {
            format!("'{field}' goes inside each query: {{\"queries\":[{{…,\"{field}\":\"…\"}}]}}.")
        }
    };
    match fits.first().map(|(_, fit)| fit) {
        Some(switches::Fit::Needs(needs)) => {
            let needs = needs.said(None);
            let line =
                format!("'{field}' {goes} inside each query; it requires {needs}, or drop it.");
            Some((1, line))
        }
        Some(switches::Fit::Never { taken: false }) => None,
        Some(switches::Fit::Never { taken: true }) => Some((2, everywhere())),
        _ => Some((0, everywhere())),
    }
}

/// Whether the row `issue` is about runs with its unknown field at `place`
/// instead.
fn fit_at(
    tool: Option<crate::id::ToolId>,
    issue: &ValidationIssue,
    request: &Value,
    place: &[String],
) -> Option<switches::Fit> {
    let mut row = issue_row(issue, request)?.clone();
    let (field, holder) = issue.path.get(2..)?.split_last()?;
    let value = row
        .pointer_mut(&crate::json_pointer::of(holder))?
        .as_object_mut()?
        .shift_remove(field)?;
    if let [object, member] = place {
        if row.get(object).is_none() {
            row[object] = serde_json::json!({});
        }
        row[object].as_object_mut()?.insert(member.clone(), value);
    } else {
        if row
            .pointer(&crate::json_pointer::of(holder))
            .is_some_and(|holder| holder.as_object().is_some_and(serde_json::Map::is_empty))
        {
            row.as_object_mut()?.shift_remove(holder.first()?);
        }
        row[place.first()?] = value;
    }
    Some(switches::fit(tool?, &row, place))
}

/// What else that row must change there ([`fit_at`]), as a refusal adds it
/// to the place; empty when it runs so, or no change tried makes it run.
fn needed_at(
    tool: Option<crate::id::ToolId>,
    issue: &ValidationIssue,
    request: &Value,
    place: &[String],
) -> String {
    match fit_at(tool, issue, request, place) {
        Some(switches::Fit::Needs(needs)) => {
            format!("; it requires {}, or drop it", needs.said(None))
        }
        _ => String::new(),
    }
}

/// The forms a value at `at` chose none of (`[["tool","query"],["url"]]`,
/// set by the union check), named in one clause with an example value of the
/// field from core's examples: `it takes tool and query, or url, e.g. {…}`.
fn forms_clause(tool_name: &str, issue: &ValidationIssue, at: &[String]) -> Option<String> {
    let forms = issue.schema.as_ref()?.get("forms")?.as_array()?;
    let named = forms
        .iter()
        .map(|form| {
            form.as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" and ")
        })
        .collect::<Vec<_>>()
        .join(", or ");
    let examples = core_examples(tool_name);
    let example = field_example(&examples, at)
        .or_else(|| form_example(&examples, forms))
        .map(|example| format!(", e.g. {example}"))
        .unwrap_or_default();
    Some(format!("it takes {named}{example}"))
}

/// Core's request examples of `tool_name`, one per form of its rows.
pub(super) fn core_examples(tool_name: &str) -> Vec<Value> {
    crate::contracts::cli_presentation()
        .ok()
        .and_then(|presentation| {
            let entry = presentation["tools"]
                .as_array()?
                .iter()
                .find(|entry| entry["name"] == tool_name)?;
            let variants = entry["views"]["variants"]["variants"].as_array()?;
            Some(
                variants
                    .iter()
                    .filter_map(|variant| variant.get("example").cloned())
                    .collect(),
            )
        })
        .unwrap_or_default()
}

/// The value the first example holding row field `at[2]` gives at `at`
/// (`queries.N.<field>…`). Below the row field the path was valid up to
/// here, so a key the example lacks is a record's own key or a list index:
/// its first entry stands for it.
fn field_example(examples: &[Value], at: &[String]) -> Option<String> {
    let [queries, _, field, within @ ..] = at else {
        return None;
    };
    if queries != "queries" {
        return None;
    }
    examples.iter().find_map(|example| {
        let mut value = example.get(field)?;
        for key in within {
            value = value.get(key.as_str()).or_else(|| match value {
                Value::Object(entries) => entries.values().next(),
                Value::Array(items) => items.first(),
                _ => None,
            })?;
        }
        Some(value.to_string())
    })
}

/// An object in any example whose fields are exactly one of `forms`, for a
/// field no example sets (`assets.<key>.source` takes the forms `source`
/// shows).
fn form_example(examples: &[Value], forms: &[Value]) -> Option<String> {
    fn find<'a>(value: &'a Value, forms: &[Value]) -> Option<&'a Value> {
        match value {
            Value::Object(entries) => {
                let fits = forms.iter().filter_map(Value::as_array).any(|form| {
                    form.len() == entries.len()
                        && form
                            .iter()
                            .filter_map(Value::as_str)
                            .all(|field| entries.contains_key(field))
                });
                if fits {
                    return Some(value);
                }
                entries.values().find_map(|entry| find(entry, forms))
            }
            Value::Array(items) => items.iter().find_map(|item| find(item, forms)),
            _ => None,
        }
    }
    examples
        .iter()
        .find_map(|example| find(example, forms))
        .map(Value::to_string)
}

/// Every field a caller may author in `tool_name`'s rows, across its forms:
/// a misspelt field may be meant for another form than the one it matched.
fn authored_row_fields(tool_name: &str) -> Vec<String> {
    let Some(tool) = crate::id::ToolId::from_name(tool_name) else {
        return Vec::new();
    };
    // A tool that takes its query as one text: callers author that field.
    if let Some(field) = crate::contracts::text_query::field(tool) {
        return vec![field.to_owned()];
    }
    let Ok(contract) = crate::contracts::tool_contract(tool) else {
        return Vec::new();
    };
    let query = &contract["querySchema"];
    let private = crate::contracts::state_fields(tool);
    crate::contracts::schema_facts::property_names(query, &query["$defs"])
        .into_iter()
        .filter(|name| !private.contains(*name))
        .map(str::to_owned)
        .collect()
}

/// The tools `tool_name`'s description names whose rows declare `field`: the
/// tools it works with (graphBuild builds the graph graphQuery reads), where
/// a field of the other one is sent to it.
fn partner_tools_declaring(tool_name: &str, field: &str) -> Vec<&'static str> {
    let Some(description) = crate::contracts::cli_presentation()
        .ok()
        .and_then(|presentation| {
            presentation["tools"]
                .as_array()?
                .iter()
                .find(|entry| entry["name"] == tool_name)
        })
        .and_then(|entry| entry["mcp"]["description"].as_str())
    else {
        return Vec::new();
    };
    let bytes = description.as_bytes();
    let named = |name: &str| {
        description.match_indices(name).any(|(at, _)| {
            !at.checked_sub(1)
                .and_then(|before| bytes.get(before))
                .is_some_and(u8::is_ascii_alphanumeric)
                && !bytes
                    .get(at + name.len())
                    .is_some_and(u8::is_ascii_alphanumeric)
        })
    };
    crate::id::ToolId::ALL
        .iter()
        .map(|tool| tool.as_str())
        .filter(|name| *name != tool_name && named(name))
        .filter(|name| authored_row_fields(name).iter().any(|known| known == field))
        .collect()
}

/// The row fields (of any form) whose object value declares `field`, such as
/// structureSearch `rule` for `pattern`, or each of structureSearch's date ranges
/// for `from`: every one, so none is named as the only place it goes.
fn owning_row_fields<'a>(tool_name: &str, row_fields: &'a [String], field: &str) -> Vec<&'a str> {
    let Some(contract) = crate::id::ToolId::from_name(tool_name)
        .and_then(|tool| crate::contracts::tool_contract(tool).ok())
    else {
        return Vec::new();
    };
    let (query, defs) = (&contract["querySchema"], &contract["querySchema"]["$defs"]);
    let facts = &crate::contracts::schema_facts::property_schemas;
    row_fields
        .iter()
        .map(String::as_str)
        .filter(|name| {
            facts(query, defs, name).into_iter().any(|schema| {
                crate::contracts::schema_facts::property_names(element(schema, defs).0, defs)
                    .contains(field)
            })
        })
        .collect()
}

/// What to send instead of a field whose form is the wrong one, when the
/// call most likely meant a neighbouring form: `symbolFuzzy` searches the
/// workspace by name, and a symbol of one known file is `symbolName` with
/// `path`. Empty for any other field.
fn other_form_hint(field: &str) -> &'static str {
    match field {
        "symbolFuzzy" => {
            " To anchor a symbol of one file, send symbolName and path (and line) instead."
        }
        _ => "",
    }
}

/// The row field `owner`'s object as a misplaced `field`'s hint shows it:
/// `field` with every member the object requires whatever its form, in
/// declared order (`{"by":…,"order":…}` for a sort that requires `by`), so
/// the form the hint names is one the tool accepts; an array field's
/// element in a list (`[{"startLine":…}]`).
fn owner_form(tool_name: &str, owner: &str, field: &str) -> String {
    use crate::contracts::schema_facts::{always_required, property_order, property_schemas};
    let mut members: Vec<String> = Vec::new();
    let mut listed = false;
    if let Some(contract) = crate::id::ToolId::from_name(tool_name)
        .and_then(|tool| crate::contracts::tool_contract(tool).ok())
    {
        let (query, defs) = (&contract["querySchema"], &contract["querySchema"]["$defs"]);
        let schemas = property_schemas(query, defs, owner)
            .into_iter()
            .map(|schema| element(schema, defs))
            .collect::<Vec<_>>();
        listed = schemas.first().is_some_and(|(_, listed)| *listed);
        let schemas = schemas
            .into_iter()
            .map(|(schema, _)| schema)
            .collect::<Vec<_>>();
        if let Some((first, rest)) = schemas.split_first() {
            let others: Vec<Vec<&str>> = rest
                .iter()
                .map(|schema| always_required(schema, defs))
                .collect();
            let required: Vec<&str> = always_required(first, defs)
                .into_iter()
                .filter(|name| others.iter().all(|other| other.contains(name)))
                .collect();
            members = property_order(first, defs)
                .into_iter()
                .filter(|name| *name == field || required.contains(name))
                .map(str::to_owned)
                .collect();
        }
    }
    if !members.iter().any(|name| name == field) {
        members.push(field.to_owned());
    }
    let shown: Vec<String> = members
        .into_iter()
        .map(|name| format!("{}:…", Value::String(name)))
        .collect();
    let object = format!("{{{}}}", shown.join(","));
    if listed {
        format!("[{object}]")
    } else {
        object
    }
}

/// The object schema a field's values take: an array's element
/// (`ranges[]`), with `true`, else the schema itself.
fn element<'a>(schema: &'a Value, defs: &'a Value) -> (&'a Value, bool) {
    let schema = crate::contracts::schema_facts::resolve_ref(schema, defs);
    match schema.get("items").filter(|items| items.is_object()) {
        Some(items) => (
            crate::contracts::schema_facts::resolve_ref(items, defs),
            true,
        ),
        None => (schema, false),
    }
}

/// For an unknown `field` beside the tool of a `{tool, query}` value (a
/// clasify `source`), which the named tool's query declares: where it goes.
/// `known` are the fields the value's object declares, `query` its label.
fn tool_query_field(
    issue: &ValidationIssue,
    request: &Value,
    known: &[&str],
    field: &str,
    query: &str,
) -> Option<String> {
    let (tool_field, query_field) = super::tool_query_pair(known)?;
    let [queries, _, within @ .., _] = issue.path.as_slice() else {
        return None;
    };
    if queries != "queries" || within.is_empty() {
        return None;
    }
    let holder = request
        .pointer(&crate::json_pointer::of(
            &issue.path[..issue.path.len() - 1],
        ))?
        .as_object()?;
    let tool = holder.get(tool_field)?.as_str()?;
    let declares = crate::id::ToolId::from_name(tool)
        .is_some_and(|id| crate::contracts::query_declares(id, field));
    let at = within.join(".");
    declares.then(|| {
        format!(
            "'{field}' is a field of the {tool} query, not of {query}: send {at}.{query_field}.{field}, as {at}:{{\"{tool_field}\":\"{tool}\",\"{query_field}\":{{\"{field}\":…}}}}."
        )
    })
}

/// A request that mixes the form a field holds alone (`cursor`) with
/// another form's fields: a resumed call is that field and nothing else.
fn mixed_with_whole_request(tool_name: &str, issue: &ValidationIssue) -> Option<String> {
    if issue.rule_id != "schema.union-mixed" || !issue.path.is_empty() {
        return None;
    }
    let alone = whole_request_field(tool_name)?;
    let forms = issue.schema.as_ref()?["forms"].as_array()?;
    let fields = |form: &Value| {
        form.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let others = forms
        .iter()
        .map(fields)
        .find(|form| *form != [alone.as_str()])?;
    forms
        .iter()
        .any(|form| fields(form) == [alone.as_str()])
        .then(|| {
            let others = others.iter().map(String::as_str).collect::<Vec<_>>();
            alone_rule(&alone, &others)
        })
}

/// The rule of the field a request holds alone (`cursor`), against the
/// fields `others` of a new request.
fn alone_rule(alone: &str, others: &[&str]) -> String {
    let others = others
        .iter()
        .map(|field| format!("'{field}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "A {alone} call takes the {alone} alone: send {{\"{alone}\":\"…\"}} as the reply's next gives it, without {others}; a new request sends {others} without {alone}."
    )
}

/// The fields of a request form that select it: every property but the
/// call's brief ([`crate::contracts::BRIEF_FIELDS`]), which rides every form.
fn form_fields(properties: &serde_json::Map<String, Value>) -> impl Iterator<Item = &String> {
    properties
        .keys()
        .filter(|name| !crate::contracts::BRIEF_FIELDS.contains(&name.as_str()))
}

/// The field `tool_name`'s request envelope holds alone in one of its forms
/// (`cursor`, beside nothing but the call's brief), when exactly one form is
/// a single field.
fn whole_request_field(tool_name: &str) -> Option<String> {
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let input = &crate::contracts::tool_contract(tool).ok()?["inputSchema"];
    let mut alone = input["anyOf"].as_array()?.iter().filter_map(|form| {
        let form = crate::contracts::resolve_ref(form, &input["$defs"]);
        let properties = form["properties"].as_object()?;
        let mut names = form_fields(properties);
        match (names.next(), names.next()) {
            (Some(name), None) => Some(name.clone()),
            _ => None,
        }
    });
    let field = alone.next()?;
    alone.next().is_none().then_some(field)
}

/// For an unknown field directly in a query row (`queries.N.field`) that
/// `tool_name`'s request envelope declares: whether its envelope form holds
/// that field alone (`{cursor}`), or beside `queries` (`responseChars`).
fn misplaced_request_field(tool_name: &str, issue: &ValidationIssue) -> Option<bool> {
    let [queries, _, field] = issue.path.as_slice() else {
        return None;
    };
    if issue.rule_id != "schema.unknown-field" || queries != "queries" {
        return None;
    }
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let input = &crate::contracts::tool_contract(tool).ok()?["inputSchema"];
    input["anyOf"].as_array()?.iter().find_map(|form| {
        let form = crate::contracts::resolve_ref(form, &input["$defs"]);
        let properties = form["properties"].as_object()?;
        properties.contains_key(field.as_str()).then(|| {
            !crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
                && form_fields(properties).count() == 1
        })
    })
}

/// The error envelope every surface returns for a call that never reached a
/// tool: the error and, when there are more, its other repair details. The
/// caller knows the tool; `error` (not `results`) marks the envelope.
pub fn tool_error(error: &str, details: Vec<String>) -> Value {
    let mut value = serde_json::json!({ "error": error });
    if !details.is_empty() {
        value["details"] = serde_json::json!(details);
    }
    value
}

/// Repair details as one error: the first names the fix, the rest follow,
/// then the call's `reference` ([`call_reference`]).
fn issues_error(mut details: Vec<String>, reference: Vec<String>) -> Value {
    let first = if details.is_empty() {
        "Invalid input.".to_owned()
    } else {
        details.remove(0)
    };
    details.extend(reference);
    tool_error(&first, details)
}

/// Core-authored guidance for a required field the request gets wrong: the
/// field's contract `x-requiredMessage`, rendered after `Missing required
/// field: <name>` as MCP renders the core message, and after a value outside
/// the field's range (`Number is outside the allowed range`), where the
/// writer needs the same help finding the value.
fn required_guidance(issue: &ValidationIssue) -> Option<&str> {
    if !matches!(issue.rule_id.as_str(), "schema.required" | "schema.range") {
        return None;
    }
    issue.schema.as_ref()?.get("x-requiredMessage")?.as_str()
}
