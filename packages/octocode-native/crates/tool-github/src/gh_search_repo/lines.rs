//! Repository rows as one line each, in the spirit of the history lines:
//! `"<owner>/<repo>[ <field>=<value>...][: <description>]"`. The identifier
//! leads (`<repo>` alone when the page states the `owner` every row
//! shares); each further field of the row follows as one `<field>=<value>`
//! token, in the row's key order (a list joined by `,`); the description is
//! the text after the first `": "`, whatever it holds. A row holding a value
//! no single token spells (a language or homepage with a space) stays the
//! object: the line is a lossless spelling of the row.
use serde_json::Value;
use std::fmt::Write;

/// Whether `text` is one token's value: no whitespace, and not ending in
/// `:` (which would read as the description's separator).
fn token_value(text: &str) -> bool {
    !text.chars().any(char::is_whitespace) && !text.ends_with(':')
}

/// Append directly to the candidate line. On failure the caller falls
/// back to the intact object, without retaining the partial line.
fn push_value(line: &mut String, value: &Value) -> Option<()> {
    let start = line.len();
    match value {
        Value::String(text) => line.push_str(text),
        Value::Number(number) => write!(line, "{number}").ok()?,
        Value::Bool(flag) => line.push_str(if *flag { "true" } else { "false" }),
        Value::Array(items) => {
            for (at, item) in items.iter().enumerate() {
                if at != 0 {
                    line.push(',');
                }
                line.push_str(item.as_str().filter(|item| !item.contains(','))?);
            }
        }
        Value::Null | Value::Object(_) => return None,
    }
    token_value(line.get(start..)?).then_some(())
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
        // A literal "null" for a nullable token needs the typed object.
        // Description text always follows ": ", so it never collides.
        if matches!(key.as_str(), "language" | "license") {
            if value.is_null() {
                line.push_str("null");
                continue;
            }
            if value == "null" {
                return None;
            }
        }
        push_value(&mut line, value)?;
    }
    match fields.get("description") {
        None => {}
        Some(Value::Null) => line.push_str(" description=null"),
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
    let Some(owner) = rows
        .first()
        .and_then(|row| row.get("owner"))
        .and_then(Value::as_str)
    else {
        return;
    };
    if !rows
        .iter()
        .all(|row| row.get("owner").and_then(Value::as_str) == Some(owner))
    {
        return;
    }
    let owner = owner.to_owned();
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
/// booleans typed back, `topics` split), the same owner inheritance for object rows.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn rows(data: &Value) -> Vec<Value> {
    let page_owner = data.get("owner").and_then(Value::as_str);
    data["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| match row.as_str() {
            Some(line) => parse(line, page_owner),
            None => {
                let mut row = row.clone();
                if let Some(owner) = page_owner
                    && let Some(fields) = row.as_object_mut()
                {
                    fields.entry("owner").or_insert_with(|| Value::from(owner));
                }
                row
            }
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
            "description" | "language" | "license" if text == "null" => Value::Null,
            "topics" => Value::from(
                text.split(',')
                    .filter(|topic| !topic.is_empty())
                    .collect::<Vec<_>>(),
            ),
            "archived" | "fork" => text
                .parse::<bool>()
                .map_or_else(|_| Value::from(text), Value::from),
            "stars" | "forks" | "openIssuesCount" | "sizeKiB" => text
                .parse::<u64>()
                .map_or_else(|_| Value::from(text), Value::from),
            _ => Value::from(text),
        };
        row.insert(key.into(), value);
    }
    if let Some(description) = description {
        row.insert("description".into(), Value::from(description));
    }
    Value::Object(row)
}

#[test]
fn projected_line_round_trips_tokens_or_preserves_the_whole_object() {
    use serde_json::json;
    let mut row = json!({
        "owner":"owner","repo":"repo","stars":12,"archived":false,
        "topics":["one","two"],"description":"text: α"
    });
    let line = repository_line(row.clone(), None);
    assert_eq!(parse(line.as_str().expect("packed row"), None), row);
    for topics in [
        json!(["one,two"]),
        json!(["has space"]),
        json!(["end:"]),
        json!([true]),
    ] {
        row["topics"] = topics;
        assert_eq!(repository_line(row.clone(), None), row);
    }
}

#[test]
fn repository_lines_restore_text_and_shared_owner_in_mixed_rows() {
    use serde_json::json;
    let expected = vec![
        json!({"owner":"o","repo":"a","defaultBranch":"001","stars":1}),
        json!({"owner":"o","repo":"b","defaultBranch":"false","fork":false}),
        json!({"owner":"o","repo":"c","language":"Visual Basic"}),
        json!({"owner":"o","repo":"d","description":null,"license":null,"language":null}),
        json!({"owner":"o","repo":"e","language":"null","license":"null"}),
        json!({"owner":"o","repo":"f","defaultBranch":"null","description":"null"}),
    ];
    let mut page = json!({"repositories":expected});
    as_lines(&mut page);
    assert_eq!(
        page["repositories"][3],
        "d license=null language=null description=null"
    );
    assert!(page["repositories"][4].is_object());
    assert_eq!(rows(&page), expected);
}
