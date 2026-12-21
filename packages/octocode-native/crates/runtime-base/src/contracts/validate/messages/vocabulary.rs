use super::super::sample::schemas_at;
use super::super::{ValidationIssue, query_label, sibling_requirement, switches, tool_query_pair};
use super::{
    Row, alone_rule, misplaced_request_field, operation_takes, takes_value, whole_request_field,
};
use serde_json::Value;

/// Words other tools and command lines use for a declared field, which no
/// spelling distance finds, each with the declared fields it may mean, most
/// likely first. Data only: a pair applies to a tool whose row declares the
/// target (`unknown_field_message`), and nothing is read by it.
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
    ("path", &["include"]),
    ("paths", &["path", "include"]),
    ("file", &["path", "include"]),
    ("files", &["path", "include"]),
    ("filename", &["path", "include"]),
    ("name", &["nameRegex", "symbolFilter", "include"]),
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

/// The field that selects files by path globs.
const GLOBS: &str = "include";

/// Meanings a word has only for a value of that field's shape: `pattern` is
/// an include glob only when its value is a glob (holds `*` or `?`). Data
/// only.
const SHAPED_MEANINGS: &[(&str, &str)] = &[("pattern", GLOBS), ("name", GLOBS)];

/// The glob that selects the names the regular expression `pattern` does,
/// when it uses nothing a glob cannot say: plain characters, `.`, `.*` and
/// the anchors (`^sem.*\.rs$` is `sem*.rs`, `sem` is `*sem*`). `None` for any
/// other expression, and for one that names a path.
fn as_glob(pattern: &str) -> Option<String> {
    let (start, rest) = match pattern.strip_prefix('^') {
        Some(rest) => ("", rest),
        None => ("*", pattern),
    };
    let mut glob = start.to_owned();
    let mut open = true;
    let mut characters = rest.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '$' if characters.peek().is_none() => open = false,
            '.' if characters.peek() == Some(&'*') => {
                characters.next();
                glob.push('*');
            }
            '.' => glob.push('?'),
            '\\' => {
                let escaped = characters.next().filter(char::is_ascii_punctuation)?;
                if "*?[]{}!/\\".contains(escaped) {
                    return None;
                }
                glob.push(escaped);
            }
            plain if plain.is_alphanumeric() || "-_ ,=@~".contains(plain) => glob.push(plain),
            _ => return None,
        }
    }
    if open {
        glob.push('*');
    }
    while glob.contains("**") {
        glob = glob.replace("**", "*");
    }
    glob.chars()
        .any(|character| character != '*')
        .then_some(glob)
}

/// The globs that ask what `field` of `row`, a regular expression its form
/// does not take, does, as the include field of that form holds them:
/// `None` where the form takes none, the row already sends some, or no glob
/// says it.
pub(super) fn own_globs(
    tool_name: &str,
    row: &serde_json::Map<String, Value>,
    field: &str,
) -> Option<(&'static str, Value)> {
    let operation = row.get("operation").and_then(Value::as_str);
    let takes = REGEX_FIELDS.contains(&field)
        && !row.contains_key(GLOBS)
        && authored_row_fields(tool_name)
            .iter()
            .any(|name| name == GLOBS)
        && operation_takes(tool_name, operation, GLOBS);
    let glob = as_glob(row.get(field)?.as_str()?).filter(|_| takes)?;
    Some((GLOBS, serde_json::json!([glob])))
}

/// Words whose value is another one in the field they mean, with what that
/// field holds instead: a language is no file suffix. Data only.
const TRANSLATED_WORDS: &[(&str, &str, &str)] = &[
    ("lang", "extensions", "file suffixes: rs, not Rust"),
    ("language", "extensions", "file suffixes: rs, not Rust"),
];

/// Whether `sent` means the field `meant` with another value
/// (`TRANSLATED_WORDS`).
pub(super) fn translated(sent: &str, meant: &str) -> bool {
    values_of(sent, meant).is_some()
        // A date belongs under a range and an endpoint. Treating it as
        // the entire filter object can turn it into an author name.
        || meant == "filters" && TIME_ENDS.iter().any(|(word, _)| super::super::repair::same_name(word, sent))
}

/// What `meant` holds where `sent` is one of `TRANSLATED_WORDS` for it.
fn values_of(sent: &str, meant: &str) -> Option<&'static str> {
    TRANSLATED_WORDS
        .iter()
        .find(|(word, field, _)| *field == meant && super::super::repair::same_name(word, sent))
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

/// Whether `meant` is one of the word `sent`'s `SHAPED_MEANINGS`.
fn shaped(sent: &str, meant: &str) -> bool {
    SHAPED_MEANINGS
        .iter()
        .any(|(word, field)| *field == meant && super::super::repair::same_name(word, sent))
}

/// The declared fields `sent` may mean as another tool's word
/// (`FOREIGN_WORDS`), in any case or separator style.
fn foreign_word(sent: &str) -> &'static [&'static str] {
    FOREIGN_WORDS
        .iter()
        .find(|(word, _)| super::super::repair::same_name(word, sent))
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
    let schema = crate::contracts::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let at = |name: &str| [holder.to_owned(), name.to_owned()];
    let holds_ends = |name: &str| {
        schemas_at(schema, defs, &at(name)).iter().any(|range| {
            let ends = crate::contracts::property_order(range, defs);
            TIME_ENDS.iter().all(|(_, end)| ends.contains(end))
        })
    };
    schemas_at(schema, defs, &[holder.to_owned()])
        .iter()
        .flat_map(|holder| crate::contracts::property_order(holder, defs))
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
        .find(|(known, _)| super::super::repair::same_name(known, word))?;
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
/// field to use (`FOREIGN_WORDS`, the nearest spelling, a name sharing its
/// words), else the allowed fields. In a row without its selector, the
/// fields of every form are the allowed ones.
pub(super) fn unknown_field_message(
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
        return alone_rule(&alone, &[field]);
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
        let globs = issue_row(issue, request)
            .and_then(Value::as_object)
            .and_then(|row| own_globs(tool_name, row, field));
        let or = match (own_range(tool, issue, request), globs) {
            (Some(own), _) => format!("use '{own}'"),
            (None, Some((own, globs))) => format!("use {own}:{globs}"),
            (None, None) => "drop it".to_owned(),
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
    // A foreign word or a near spelling can belong to a different
    // form. Check the rename as written, before any normalization.
    let admits = |name: &str| {
        let ([_, _, holder @ .., _], Some(row), Some(sent)) =
            (issue.path.as_slice(), issue_row(issue, request), sent_value)
        else {
            return true;
        };
        let at = crate::json_pointer::of(holder);
        let Some(candidate) = super::renamed_at(row, &at, field, (name, sent.clone())) else {
            return false;
        };
        let request = serde_json::json!({"queries": [candidate]});
        !super::check(tool_name, &request).is_err_and(|error| {
            error.issues.iter().any(|fault| {
                fault.rule_id == "schema.unknown-field"
                    && fault.path.last().is_some_and(|key| key == name)
            })
        })
    };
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
        if !requires.is_empty() || admits(meant) {
            return format!("Unknown field '{field}' in {query}; use '{meant}'{values}{requires}.");
        }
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
        super::super::repair::nearest(field, candidates.iter().copied())
    };
    if near.is_empty() && !spelled {
        near = super::super::repair::sharing_words(
            field,
            candidates
                .iter()
                .copied()
                .filter(|name| operation_takes(tool_name, operation, name)),
        );
    }
    near.retain(|name| admits(name));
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
    if let [_, _, key] = issue.path.as_slice() {
        let owners = partner_tools_accepting(tool_name, key, sent_value);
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

/// What else that row must change there (`fit_at`), as a refusal adds it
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
pub(super) fn forms_clause(
    tool_name: &str,
    issue: &ValidationIssue,
    at: &[String],
) -> Option<String> {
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
pub(in crate::contracts::validate) fn core_examples(tool_name: &str) -> Vec<Value> {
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
pub(super) fn authored_row_fields(tool_name: &str) -> Vec<String> {
    let Some(tool) = crate::id::ToolId::from_name(tool_name) else {
        return Vec::new();
    };
    if let Some(fields) = crate::contracts::text_query::authored(tool) {
        return fields;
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

/// When the request is available, check the value too. Shared names such
/// as `view` can have disjoint values across tools.
fn partner_tools_accepting(
    tool_name: &str,
    field: &str,
    value: Option<&Value>,
) -> Vec<&'static str> {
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
    let place = [field.to_owned()];
    crate::id::ToolId::ALL
        .iter()
        .map(|tool| tool.as_str())
        .filter(|name| *name != tool_name && named(name))
        .filter(|name| authored_row_fields(name).iter().any(|known| known == field))
        .filter(|name| value.is_none_or(|sent| takes_value(name, &place, sent)))
        .collect()
}

/// The row fields (of any form) whose object value declares `field`, such as
/// structureSearch `rule` for `pattern`, or each of structureSearch's date ranges
/// for `from`: every one, so none is named as the only place it goes.
pub(super) fn owning_row_fields<'a>(
    tool_name: &str,
    row_fields: &'a [String],
    field: &str,
) -> Vec<&'a str> {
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
    let (tool_field, query_field) = tool_query_pair(known)?;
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
