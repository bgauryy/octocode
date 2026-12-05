//! Repository rows as one line each, in the spirit of the history lines:
//! `"<owner>/<repo>[ <field>=<value>...][: <description>]"`. The identifier
//! leads (`<repo>` alone when the page states the `owner` every row
//! shares); each further field of the row follows as one `<field>=<value>`
//! token, in the row's key order (a list joined by `,`); the description is
//! the text after the first `": "`, whatever it holds. A row holding a value
//! no single token spells (a language or homepage with a space) stays the
//! object: the line is a lossless spelling of the row.
use serde_json::Value;

/// Whether `text` is one token's value: no whitespace, and not ending in
/// `:` (which would read as the description's separator).
fn token_value(text: &str) -> bool {
    !text.chars().any(char::is_whitespace) && !text.ends_with(':')
}

/// One field's value as its token's text, when one token spells it.
fn value_text(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Array(items) => {
            let items = items
                .iter()
                .map(|item| item.as_str().filter(|item| !item.contains(',')))
                .collect::<Option<Vec<_>>>()?;
            items.join(",")
        }
        Value::Null | Value::Object(_) => return None,
    };
    token_value(&text).then_some(text)
}

/// `row` as its line, or the row itself when a line cannot spell it whole.
/// `page_owner` is the owner the page states once: a row of that owner
/// names its repository alone.
pub(super) fn repository_line(row: Value, page_owner: Option<&str>) -> Value {
    line(&row, page_owner).map_or(row, Value::String)
}

fn line(row: &Value, page_owner: Option<&str>) -> Option<String> {
    let fields = row.as_object()?;
    let repo = fields.get("repo")?.as_str()?;
    let id = match (fields.get("owner").and_then(Value::as_str), page_owner) {
        (None, Some(_)) => repo.to_owned(),
        (Some(owner), _) => format!("{owner}/{repo}"),
        (None, None) => return None,
    };
    if id.is_empty() || !token_value(&id) {
        return None;
    }
    let mut line = id;
    for (key, value) in fields {
        if matches!(key.as_str(), "owner" | "repo" | "description") {
            continue;
        }
        line.push(' ');
        line.push_str(key);
        line.push('=');
        line.push_str(&value_text(value)?);
    }
    match fields.get("description") {
        None => {}
        Some(Value::String(description)) => {
            line.push_str(": ");
            line.push_str(description);
        }
        Some(_) => return None,
    }
    Some(line)
}

/// Each row of `value["repositories"]` as its line: rows of one owner
/// (every row naming it) state it once on the page first.
pub(super) fn as_lines(value: &mut Value) {
    one_owner_once(value);
    let owner = value
        .get("owner")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(rows) = value["repositories"].as_array_mut() {
        for row in rows.iter_mut() {
            *row = repository_line(std::mem::take(row), owner.as_deref());
        }
    }
}

/// A page whose rows all name one owner states it once, on the page; each
/// row then names its repository alone.
fn one_owner_once(value: &mut Value) {
    let Some(rows) = value["repositories"].as_array() else {
        return;
    };
    let owner_of = |row: &Value| row.get("owner").and_then(Value::as_str).map(str::to_owned);
    let Some(Some(owner)) = rows.first().map(owner_of) else {
        return;
    };
    if !rows
        .iter()
        .all(|row| owner_of(row).as_deref() == Some(&owner))
    {
        return;
    }
    for row in value["repositories"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        row.shift_remove("owner");
    }
    value["owner"] = Value::String(owner);
}

/// The row a line states (`page_owner` naming a row without one), for tests
/// that read a page's rows: a line's tokens back as fields (numbers and
/// booleans typed back, `topics` split), an object row as it is.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn rows(data: &Value) -> Vec<Value> {
    let page_owner = data.get("owner").and_then(Value::as_str);
    data["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| match row.as_str() {
            Some(line) => parse(line, page_owner),
            None => row.clone(),
        })
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
fn parse(line: &str, page_owner: Option<&str>) -> Value {
    let (head, description) = match line.split_once(": ") {
        Some((head, description)) => (head, Some(description)),
        None => (line, None),
    };
    let mut words = head.split(' ');
    let id = words.next().unwrap_or_default();
    let mut row = serde_json::Map::new();
    match id.split_once('/') {
        Some((owner, repo)) => {
            row.insert("owner".into(), Value::from(owner));
            row.insert("repo".into(), Value::from(repo));
        }
        None => {
            if let Some(owner) = page_owner {
                row.insert("owner".into(), Value::from(owner));
            }
            row.insert("repo".into(), Value::from(id));
        }
    }
    for word in words {
        let Some((key, text)) = word.split_once('=') else {
            continue;
        };
        let value = match key {
            "topics" => Value::from(
                text.split(',')
                    .filter(|topic| !topic.is_empty())
                    .collect::<Vec<_>>(),
            ),
            _ => match text {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => text
                    .parse::<u64>()
                    .map_or_else(|_| Value::from(text), Value::from),
            },
        };
        row.insert(key.into(), value);
    }
    if let Some(description) = description {
        row.insert("description".into(), Value::from(description));
    }
    Value::Object(row)
}
