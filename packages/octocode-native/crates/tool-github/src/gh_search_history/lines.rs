//! History rows as one line each: `"<id> <date> <author>[ <fact>...]: <title>"`.
//! A row's identity, date and author lead; each further fact is one token
//! (`merged@<date>`, `base=<ref>`, `+2=<path>`); the text after the first
//! `": "` is the title, whatever it holds. A `fields` pick keeps the line: a
//! head slot it leaves out is `-`, a fact it leaves out has no token, and a
//! title it leaves out ends the line without `": "`. A row holding a key its
//! line has no token for (labels, a body), or a value that is no single
//! token, stays the object: the line is a lossless spelling of the object.
use serde_json::{Map, Value};

/// Whether `text` reads as one token of a line: not empty, no whitespace,
/// and not ending in `:` (which would read as the title's separator).
fn token(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_whitespace) && !text.ends_with(':')
}

/// A head slot's text: its value, or `-` for one the row does not state (a
/// `fields` pick left it out).
fn slot<'a>(row: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    match row.get(key) {
        None => Some(UNSTATED),
        Some(value) => value.as_str().filter(|text| *text != UNSTATED),
    }
}

/// The head slot of a value the row does not state.
const UNSTATED: &str = "-";

/// The line `"<head...>[ <fact>...][: <title>]"` (no `": "` without a
/// title), or `None` when a head or fact is not one token ([`token`]).
fn join(head: &[&str], facts: &[String], title: Option<&str>) -> Option<String> {
    if !head
        .iter()
        .copied()
        .chain(facts.iter().map(String::as_str))
        .all(token)
    {
        return None;
    }
    let mut line = head.join(" ");
    for fact in facts {
        line.push(' ');
        line.push_str(fact);
    }
    if let Some(title) = title {
        line.push_str(": ");
        line.push_str(title);
    }
    Some(line)
}

/// A row's text under `key`, when it is a string.
fn text<'a>(row: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str)
}

/// A row's whole number under `key` as text.
fn count(row: &Map<String, Value>, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_u64).map(|n| n.to_string())
}

/// Whether every key of `row` is one of `known`.
fn only(row: &Map<String, Value>, known: &[&str]) -> bool {
    row.keys().all(|key| known.contains(&key.as_str()))
}

/// The id a pull request or issue line leads with: its `number`, or
/// `<owner>/<repo>#<number>` when the row names its repository (a page of
/// several repositories; one repository is stated once, on the page).
fn item_id(row: &Map<String, Value>) -> Option<String> {
    let number = row.get("number")?.as_u64()?;
    Some(match (text(row, "owner"), text(row, "repo")) {
        (Some(owner), Some(repo)) => format!("{owner}/{repo}#{number}"),
        (None, None) => number.to_string(),
        _ => return None,
    })
}

/// A pull request row (`number`, `createdAt`, `author`, `title`) as
/// `"<number> <createdAt> <author>[ <fact>...]: <title>"`; facts in order:
/// `open`|`closed`|`merged@<mergedAt>`, `base=<baseRef>`,
/// `updated@<updatedAt>`, `comments=<n>`, `totalComments=<n>`,
/// `reactions=<n>`.
pub(super) fn pull_request(row: Value) -> Value {
    const KNOWN: &[&str] = &[
        "number",
        "owner",
        "repo",
        "title",
        "state",
        "mergedAt",
        "author",
        "createdAt",
        "updatedAt",
        "baseRef",
        "commentsCount",
        "totalCommentsCount",
        "reactionCount",
    ];
    item_line(row, KNOWN, |fields, facts| {
        match text(fields, "mergedAt") {
            Some(merged) => facts.push(format!("merged@{merged}")),
            None => facts.extend(text(fields, "state").map(str::to_owned)),
        }
        facts.extend(text(fields, "baseRef").map(|base| format!("base={base}")));
    })
}

/// An issue row as `"<number> <createdAt> <author>[ <fact>...]: <title>"`;
/// facts in order: `open`|`closed`, `updated@<updatedAt>`, `comments=<n>`,
/// `reactions=<n>`.
pub(super) fn issue(row: Value) -> Value {
    const KNOWN: &[&str] = &[
        "number",
        "owner",
        "repo",
        "title",
        "state",
        "author",
        "createdAt",
        "updatedAt",
        "commentsCount",
        "reactionCount",
    ];
    item_line(row, KNOWN, |fields, facts| {
        facts.extend(text(fields, "state").map(str::to_owned));
    })
}

/// A pull request or issue line: the `lead` facts, then the dates and
/// counts both share.
fn item_line(
    row: Value,
    known: &[&str],
    lead: impl Fn(&Map<String, Value>, &mut Vec<String>),
) -> Value {
    let line = (|| {
        let fields = row.as_object().filter(|fields| only(fields, known))?;
        let id = item_id(fields)?;
        let mut facts = Vec::new();
        lead(fields, &mut facts);
        facts.extend(text(fields, "updatedAt").map(|at| format!("updated@{at}")));
        for (key, name) in [
            ("commentsCount", "comments"),
            ("totalCommentsCount", "totalComments"),
            ("reactionCount", "reactions"),
        ] {
            facts.extend(count(fields, key).map(|n| format!("{name}={n}")));
        }
        let title = match fields.get("title") {
            None => None,
            Some(title) => Some(title.as_str()?),
        };
        join(
            &[&id, slot(fields, "createdAt")?, slot(fields, "author")?],
            &facts,
            title,
        )
    })();
    line.map_or(row, Value::from)
}

/// A commit row as `"<commitSha> <committedAt> <author>[ <fact>...]:
/// <messageHeadline>"`; facts in order: `merge`, `committer=<who>`, then a
/// diff search's changed files, each `<±n>[=<path>]`.
pub(super) fn commit(row: Value) -> Value {
    const KNOWN: &[&str] = &[
        "commitSha",
        "committedAt",
        "author",
        "messageHeadline",
        "merge",
        "committer",
        "files",
    ];
    let line = (|| {
        let fields = row.as_object().filter(|fields| only(fields, KNOWN))?;
        let mut facts = Vec::new();
        match fields.get("merge") {
            Some(Value::Bool(true)) => facts.push("merge".to_owned()),
            None => {}
            Some(_) => return None,
        }
        if let Some(committer) = fields.get("committer") {
            facts.push(format!("committer={}", committer.as_str()?));
        }
        if let Some(files) = fields.get("files") {
            for file in files.as_array()? {
                facts.push(file.as_str()?.to_owned());
            }
        }
        let headline = match fields.get("messageHeadline") {
            None => None,
            Some(headline) => Some(headline.as_str()?),
        };
        join(
            &[
                text(fields, "commitSha")?,
                slot(fields, "committedAt")?,
                slot(fields, "author")?,
            ],
            &facts,
            headline,
        )
    })();
    line.map_or(row, Value::from)
}

/// A workflow run row as `"<runId> <createdAt> <author> <outcome>[
/// <fact>...]: <title>"`, the outcome its conclusion once completed, else
/// its status; facts in order: `event=`, `ref=`, `sha=`, `#<runNumber>`,
/// `attempt=`, `updated@`, `pr=<n>[,<n>]`, and `workflow=<path>` when
/// `name_workflow` (the page's runs span several workflows). A run's
/// `name` is its workflow's, stated once per page
/// ([`workflow_names`]); a run whose name differs from the one `names` states
/// for its workflow stays the object.
pub(super) fn workflow_run(row: Value, names: &Map<String, Value>, name_workflow: bool) -> Value {
    const KNOWN: &[&str] = &[
        "runId",
        "workflow",
        "name",
        "title",
        "event",
        "status",
        "conclusion",
        "headRef",
        "headCommitSha",
        "runNumber",
        "attempt",
        "author",
        "createdAt",
        "updatedAt",
        "pullRequests",
    ];
    let line = (|| {
        let fields = row.as_object().filter(|fields| only(fields, KNOWN))?;
        // The name rides the page's workflow map, keyed by the path.
        let workflow = text(fields, "workflow")?;
        if names.get(workflow).and_then(Value::as_str) != Some(text(fields, "name").unwrap_or("")) {
            return None;
        }
        let id = fields.get("runId")?.as_u64()?.to_string();
        let outcome = text(fields, "conclusion").or_else(|| text(fields, "status"))?;
        if fields.contains_key("conclusion") && text(fields, "status") != Some("completed") {
            // A conclusion beside an unfinished status: no one token says both.
            return None;
        }
        let mut facts = Vec::new();
        for (key, name) in [
            ("event", "event"),
            ("headRef", "ref"),
            ("headCommitSha", "sha"),
        ] {
            facts.extend(text(fields, key).map(|value| format!("{name}={value}")));
        }
        facts.extend(count(fields, "runNumber").map(|n| format!("#{n}")));
        facts.extend(count(fields, "attempt").map(|n| format!("attempt={n}")));
        facts.extend(text(fields, "updatedAt").map(|at| format!("updated@{at}")));
        if let Some(pulls) = fields.get("pullRequests") {
            let numbers = pulls
                .as_array()?
                .iter()
                .map(|number| number.as_u64().map(|n| n.to_string()))
                .collect::<Option<Vec<_>>>()?;
            facts.push(format!("pr={}", numbers.join(",")));
        }
        if name_workflow {
            facts.push(format!("workflow={workflow}"));
        }
        join(
            &[
                &id,
                text(fields, "createdAt")?,
                text(fields, "author")?,
                outcome,
            ],
            &facts,
            Some(text(fields, "title").unwrap_or("")),
        )
    })();
    line.map_or(row, Value::from)
}

/// Each workflow of `runs` by path, with its name (empty when GitHub
/// names none): the name every run of the workflow repeats, stated once.
pub(super) fn workflow_names(runs: &[Value]) -> Map<String, Value> {
    let mut names = Map::new();
    for run in runs {
        if let Some(path) = run.get("workflow").and_then(Value::as_str) {
            let name = run.get("name").and_then(Value::as_str).unwrap_or("");
            names
                .entry(path.to_owned())
                .or_insert_with(|| Value::from(name));
        }
    }
    names
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod parse;
#[cfg(test)]
mod tests;
