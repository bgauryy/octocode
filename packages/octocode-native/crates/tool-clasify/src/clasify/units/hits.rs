//! The hits of a search row as units. A search tool lists a file's hits in
//! its `matches`, a match over several lines stating its last in `endLine`,
//! and may join the context windows of nearby hits into one entry that lists
//! them all in `matchedLines` (localSearch), or list one entry per shown line
//! with the hits named by their marks (ghSearchCode: a hit `N:`, its context
//! `N-`). A cut ghSearchCode row also states, in the row's `matchedLines`,
//! the hits it left out: their numbers only, never their text. Each listed
//! hit is one unit, judged as the in-tool
//! `classification` filter judges it: its target line, its own window, and
//! what the row already says around it (the innermost of its `declarations`
//! holding the line, other than the one the hit itself declares, and its key
//! path in the row's `matchKeys`). A hit the row states but does not list
//! has no text to judge: it is no unit, and [`units`] returns it for the
//! reply to disclose and read.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// What the query that listed a page says of its hits: the context lines
/// it asked around each, and its one `matchString` term, which a localSearch
/// span equal to it leaves out of its `value`.
#[derive(Clone, Copy)]
pub(super) struct Reach<'q> {
    before: u64,
    after: u64,
    term: Option<&'q str>,
}

impl<'q> Reach<'q> {
    pub(super) fn of(query: &'q Value) -> Self {
        let lines = |side: &str| query["contextLines"][side].as_u64().unwrap_or(0);
        let term = match &query["matchString"] {
            Value::String(term) => Some(term.as_str()),
            Value::Array(terms) if terms.len() == 1 => terms[0].as_str(),
            _ => None,
        };
        Self {
            before: lines("before"),
            after: lines("after"),
            term,
        }
    }

    /// Whether `line` is in the window the query asked around `first..=last`.
    fn holds(self, (first, last): (u64, u64), line: u64) -> bool {
        line.saturating_add(self.before) >= first && line <= last.saturating_add(self.after)
    }

    /// The first and last line of the window the query asked around `line`.
    pub(super) fn around(self, line: u64) -> (u64, u64) {
        (
            line.saturating_sub(self.before).max(1),
            line.saturating_add(self.after),
        )
    }
}

/// One hit: its first and last line, the listed lines of its window, and
/// the `declarations` indexes its entry says its hits declare.
struct Hit {
    line: u64,
    last: u64,
    window: Vec<(u64, String)>,
    declares: Vec<u64>,
}

/// The `declarations` indexes `entry` states as its `declaration`: one
/// index, or one per declaring hit.
fn declared(entry: &Value) -> Vec<u64> {
    match &entry["declaration"] {
        Value::Number(index) => index.as_u64().into_iter().collect(),
        indexes => line_numbers(indexes),
    }
}

/// A numbered window's record (`<line>:<text>`, or `<line>-<text>` for a
/// context line), read by the shared reader.
fn numbered(record: &str) -> Option<(u64, &str)> {
    octocode_runtime_base::response::numbered::numbered_row(record).map(|row| (row.line, row.text))
}

/// An entry's line and the source lines its `value` lists: a numbered
/// window (two or more numbered records in order, the entry's `line`
/// among them), else the value's own lines from the entry's `line` on. A
/// GitHub code hit may be one `"<line>:<text>"` string instead of
/// `{line, value}`; a localSearch span without `value` is the query's one
/// term (`term`). `None`: not a hit entry.
fn listed<'e>(entry: &'e Value, term: Option<&'e str>) -> Option<(u64, Vec<(u64, String)>)> {
    let (line, value) = match entry.as_str() {
        Some(record) => numbered(record)?,
        None => (
            entry["line"].as_u64()?,
            entry["value"].as_str().or_else(|| {
                // Only a span states its column; a row without one is no hit.
                entry.get("column").and(term)
            })?,
        ),
    };
    let records = value.split('\n').collect::<Vec<_>>();
    let window = records
        .iter()
        .copied()
        .map(numbered)
        .collect::<Option<Vec<_>>>()
        .filter(|window| {
            window.len() > 1
                && window.windows(2).all(|pair| pair[0].0 < pair[1].0)
                && window.iter().any(|(number, _)| *number == line)
        });
    let lines = match window {
        Some(window) => window
            .into_iter()
            .map(|(number, text)| (number, text.to_owned()))
            .collect(),
        None => (line..)
            .zip(records)
            .map(|(number, text)| (number, text.to_owned()))
            .collect(),
    };
    Some((line, lines))
}

fn line_numbers(value: &Value) -> Vec<u64> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .collect()
}

/// The hits of `row` it lists, in page order, and the lines of the hits it
/// states in its `matchedLines` without listing them; `None` when its
/// `matches` are not hit entries (each with a numeric `line` and a text
/// `value`, a span whose value is the query's one term, or one
/// `"<line>:<text>"` string).
fn hits(row: &Value, reach: Reach<'_>) -> Option<(Vec<Hit>, Vec<u64>)> {
    let entries = row["matches"]
        .as_array()
        .filter(|entries| !entries.is_empty())?;
    let listed = entries
        .iter()
        .map(|entry| {
            let (line, lines) = listed(entry, reach.term)?;
            Some((entry, line, lines))
        })
        .collect::<Option<Vec<_>>>()?;
    let shown = listed
        .iter()
        .flat_map(|(_, _, lines)| lines.iter().map(|(line, _)| *line))
        .collect::<BTreeSet<_>>();
    // A stated hit the row lists is named among its lines; one it does
    // not list (a cut row's) has no text here.
    let (stated, unlisted): (Vec<u64>, Vec<u64>) = line_numbers(&row["matchedLines"])
        .into_iter()
        .partition(|line| shown.contains(line));
    let named = marked_hits(entries)
        .into_iter()
        .chain(stated)
        .collect::<BTreeSet<_>>();
    Some((listed_hits(listed, named, entries, reach), unlisted))
}

/// One listed entry: the entry, its line, and the source lines it lists.
type Listed<'e> = (&'e Value, u64, Vec<(u64, String)>);

/// The listed hits: those `named` (by their marks or the row's
/// `matchedLines`) when entries are one per shown line, else each entry
/// (each hit of an entry that joins several windows).
fn listed_hits(
    listed: Vec<Listed<'_>>,
    named: BTreeSet<u64>,
    entries: &[Value],
    reach: Reach<'_>,
) -> Vec<Hit> {
    if !named.is_empty()
        && entries
            .iter()
            .all(|entry| entry.get("matchedLines").is_none())
    {
        // One entry per shown line; the row names which are hits.
        let lines = listed
            .into_iter()
            .flat_map(|(_, _, lines)| lines)
            .collect::<BTreeMap<_, _>>();
        return named
            .into_iter()
            .map(|line| Hit {
                line,
                last: line,
                window: within(&lines, reach, (line, line)),
                declares: Vec::new(),
            })
            .collect();
    }
    let mut hits = Vec::new();
    for (entry, line, lines) in listed {
        let matched = line_numbers(&entry["matchedLines"]);
        if !matched.is_empty() {
            // Windows joined into one entry: each hit keeps its own.
            let lines = lines.into_iter().collect::<BTreeMap<_, _>>();
            hits.extend(matched.into_iter().map(|hit| Hit {
                line: hit,
                last: hit,
                window: within(&lines, reach, (hit, hit)),
                declares: declared(entry),
            }));
            continue;
        }
        let last = entry["endLine"].as_u64().unwrap_or(line).max(line);
        hits.push(Hit {
            line,
            last,
            window: lines,
            declares: declared(entry),
        });
    }
    hits
}

/// The hit lines a listing of one numbered string per shown line states by
/// its marks: its selected rows, when some of its rows are context rows;
/// none otherwise (every entry is then a hit of its own).
fn marked_hits(entries: &[Value]) -> Vec<u64> {
    use octocode_runtime_base::response::numbered::{Mark, numbered_row};
    let rows = entries
        .iter()
        .filter_map(|entry| numbered_row(entry.as_str()?))
        .collect::<Vec<_>>();
    if !rows.iter().any(|row| row.mark == Mark::Context) {
        return Vec::new();
    }
    rows.iter()
        .filter(|row| row.mark == Mark::Selected)
        .map(|row| row.line)
        .collect()
}

fn within(lines: &BTreeMap<u64, String>, reach: Reach<'_>, span: (u64, u64)) -> Vec<(u64, String)> {
    lines
        .iter()
        .filter(|(line, _)| reach.holds(span, **line))
        .map(|(line, text)| (*line, text.clone()))
        .collect()
}

/// The innermost of `row`'s declarations holding `hit`'s line, other than
/// the one the hit declares (listed for the hit to point at: its name line
/// is the hit's, and it is not around its own name). A declaration may
/// be its object or its line-first outline string
/// (`"<line>:<indent><kind> <name> (end N, …)"`), read back as the object.
fn enclosing(row: &Value, hit: &Hit) -> Option<Value> {
    let line = hit.line;
    row["declarations"]
        .as_array()?
        .iter()
        .zip(0_u64..)
        .filter_map(|(declared, index)| {
            let declared = match declared.as_str() {
                Some(text) => octocode_runtime_base::response::symbol_outline::outline_row(text)?.1,
                None => declared.clone(),
            };
            let first = declared["line"].as_u64()?;
            let last = declared["endLine"].as_u64().unwrap_or(first);
            let own = first == line && hit.declares.contains(&index);
            (first <= line && line <= last && !own).then(|| (last - first, declared))
        })
        .min_by_key(|(span, _)| *span)
        .map(|(_, declared)| declared)
}

/// What the judge reads of one hit of the file row `row` at `path`: the
/// target (its line or lines and their text, the declaration around it, its
/// key path) and, when the window shows more than the target, the window.
fn state(row: &Value, path: &str, hit: &Hit) -> Value {
    let span = hit.line..=hit.last;
    let text = hit
        .window
        .iter()
        .filter(|(line, _)| span.contains(line))
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>();
    let mut target = json!({"line": hit.line});
    if hit.last > hit.line {
        target["lastLine"] = json!(hit.last);
    }
    if !text.is_empty() {
        target["text"] = json!(text.join("\n"));
    }
    if let Some(declared) = enclosing(row, hit) {
        target["enclosing"] = declared;
    }
    if let Some(key) = row["matchKeys"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|key| key["line"].as_u64() == Some(hit.line))
        .and_then(|key| key["keyPath"].as_str())
    {
        target["key"] = json!(key);
    }
    let mut state = json!({"path": path, "target": target});
    if hit.window.iter().any(|(line, _)| !span.contains(line)) {
        state["lines"] = hit
            .window
            .iter()
            .map(|(line, text)| json!([line, text]))
            .collect();
    }
    state
}

/// The hits of one search row: each listed hit as a unit (its key
/// `<own>:<line>` and what the judge reads of it), and the lines of the
/// hits the row states without listing them, which no judge can read.
pub(super) struct RowHits {
    pub(super) units: Vec<(String, Value)>,
    pub(super) unlisted: Vec<u64>,
}

/// The hits of the search row `row` named `own`. `None` when `row` names no
/// path or lists no hit entries.
pub(super) fn units(row: &Value, own: &str, reach: Reach<'_>) -> Option<RowHits> {
    let path = row["path"].as_str()?;
    let (hits, unlisted) = hits(row, reach)?;
    Some(RowHits {
        units: hits
            .iter()
            .map(|hit| (format!("{own}:{}", hit.line), state(row, path, hit)))
            .collect(),
        unlisted,
    })
}
