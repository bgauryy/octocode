//! A hit unit's read opens what the unit was judged on, and a search row's
//! hits are all accounted for: each listed hit is a unit judged with its
//! text, each hit stated without its text is disclosed and read.
use super::*;
use octocode_runtime_base::response::numbered::{Mark, numbered_row};

/// A psf/requests ghSearchCode page at one commit with `contextLines` 3:
/// most rows are cut (`hitLinesNotListed`), each listing some hits with
/// their context and stating the rest in `matchedLines`.
fn cut_page() -> (Value, Value) {
    let saved: Value = serde_json::from_str(include_str!(
        "../../../../../../../../test-utils/fixtures/clasify/scout/clasify-reads/gh-search-code-cut-rows.json"
    ))
    .expect("fixture");
    (saved["query"].clone(), saved["data"].clone())
}

/// Each file row's listed hit lines (`N:` rows) and their text.
fn listed_hits(row: &Value) -> Vec<(u64, String)> {
    row["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| numbered_row(entry.as_str()?))
        .filter(|row| row.mark == Mark::Selected)
        .map(|row| (row.line, row.text.to_owned()))
        .collect()
}

/// The lines of `row` it lists (hits and context).
fn listed_lines(row: &Value) -> Vec<u64> {
    row["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| numbered_row(entry.as_str()?))
        .map(|row| row.line)
        .collect()
}

/// The hit lines `row` states in its `matchedLines`.
fn stated_lines(row: &Value) -> Vec<u64> {
    row["matchedLines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .collect()
}

fn rows_of(data: &Value) -> &Vec<Value> {
    data["files"].as_array().expect("files")
}

/// Each `(path, ranges)` the calls of `output` read, from `next.*` and
/// `related` alike.
fn read_ranges(output: &Value) -> Vec<(String, u64, u64)> {
    let next = output["next"].as_object().into_iter().flatten();
    let related = output["related"].as_array().into_iter().flatten();
    next.map(|(_, call)| call)
        .chain(related)
        .flat_map(|call| {
            call["input"]["queries"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .flat_map(|row| {
            let path = row["path"].as_str().unwrap_or_default().to_owned();
            row["ranges"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(move |range| {
                    (
                        path.clone(),
                        range["startLine"].as_u64().expect("start"),
                        range["endLine"].as_u64().expect("end"),
                    )
                })
        })
        .collect()
}

fn opened(ranges: &[(String, u64, u64)], path: &str, line: u64) -> bool {
    ranges
        .iter()
        .any(|(at, start, end)| at == path && (*start..=*end).contains(&line))
}

/// Every hit a cut row lists is a unit, keyed `path:line` and judged with
/// the text the row lists for it; a hit the row states only by number is
/// no unit (no text of it was read).
#[test]
fn every_listed_hit_of_a_cut_row_is_a_unit_judged_with_its_text() {
    let (query, data) = cut_page();
    let units = units_of(&data, &query);
    let cut = rows_of(&data)
        .iter()
        .filter(|row| row.get("matchedLines").is_some())
        .count();
    assert!(cut > 0, "the page has cut rows");
    let mut listed = 0;
    for row in rows_of(&data) {
        let path = row["path"].as_str().expect("path");
        for (line, text) in listed_hits(row) {
            listed += 1;
            let key = format!("{path}:{line}");
            let unit = units
                .iter()
                .find(|unit| unit.key == key)
                .unwrap_or_else(|| panic!("listed hit {key} is a unit"));
            let state = unit.state.as_ref().expect("judged");
            assert_eq!(state["target"]["text"], json!(text), "{key}");
        }
        let shown = listed_lines(row);
        for line in stated_lines(row) {
            if !shown.contains(&line) {
                let key = format!("{path}:{line}");
                assert!(
                    units.iter().all(|unit| unit.key != key),
                    "{key} has no listed text and is no unit"
                );
            }
        }
    }
    assert_eq!(units.len(), listed, "one unit per listed hit");
}

/// Each hit a row states without its text is disclosed: the warning counts
/// them all, and a required read opens every one at the page's commit.
#[test]
fn every_hit_stated_without_its_text_is_disclosed_and_read() {
    let (query, data) = cut_page();
    let Page { unlisted, .. } = page(&data, &query);
    let stated = rows_of(&data)
        .iter()
        .flat_map(|row| {
            let path = row["path"].as_str().expect("path").to_owned();
            let shown = listed_lines(row);
            stated_lines(row)
                .into_iter()
                .filter(move |line| !shown.contains(line))
                .map(move |line| (path.clone(), line))
        })
        .collect::<Vec<_>>();
    assert!(!stated.is_empty());
    let mut output = json!({});
    disclose_unlisted(&mut output, ToolId::GhSearchCode, &query, &data, &unlisted);
    let warnings = output["warnings"].to_string();
    assert!(
        warnings.contains(&format!("{} hit line(s)", stated.len())),
        "{warnings}"
    );
    assert!(warnings.contains("not judged"), "{warnings}");
    let ranges = read_ranges(&output);
    for (path, line) in &stated {
        assert!(opened(&ranges, path, *line), "{path}:{line} is read");
    }
    for call in output["related"].as_array().expect("related reads") {
        assert_eq!(call["tool"], "ghGetFileContent");
        assert_eq!(call["required"], true, "{call}");
        let row = &call["input"]["queries"][0];
        assert_eq!(row["ref"], data["commitSha"], "{call}");
        assert!(
            row["ranges"].as_array().expect("ranges").len()
                <= octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS
        );
    }
    // A page whose rows list every hit discloses nothing.
    let mut whole = data.clone();
    for row in whole["files"].as_array_mut().expect("files") {
        row.as_object_mut().expect("row").remove("matchedLines");
    }
    let Page { unlisted, .. } = page(&whole, &query);
    let mut output = json!({});
    disclose_unlisted(&mut output, ToolId::GhSearchCode, &query, &whole, &unlisted);
    assert_eq!(output, json!({}));
}

/// The rows' saved answers: every unit yes, so each gets a read.
fn all_yes(units: &[Unit]) -> UnitAnswers {
    UnitAnswers {
        answers: units
            .iter()
            .map(|_| Some(vec![Ok(json!({"type": "noul", "noul": 0.9}))]))
            .collect(),
        model: None,
        spends: Vec::new(),
        refused: 0,
    }
}

fn noul_row(tool: &str, query: &Value) -> super::super::super::Row {
    super::super::super::rows::parse_rows(
        &[json!({
            "operation": "evaluate",
            "source": {"tool": tool, "query": query},
            "questions": {"q": {"type": "noul", "instructions": "Is it?"}}
        })],
        None,
    )
    .remove(0)
}

/// Every line a yes unit was judged on (its target, the window of context
/// the source listed around it, and the declaration it sits in) is in a
/// line its read opens, whatever context the source asked.
fn assert_reads_open_what_was_judged(
    tool: ToolId,
    query: &Value,
    data: &Value,
) -> Vec<(String, u64, u64)> {
    let units = units_of(data, query);
    let judged = units
        .iter()
        .filter_map(|unit| unit.state.clone())
        .collect::<Vec<_>>();
    assert!(!judged.is_empty());
    let answers = all_yes(&units);
    let row = noul_row(tool.as_str(), query);
    let mut outcome = shape(&row, units, answers);
    outcome
        .reads
        .attach(&mut outcome.output, tool, query, data, true);
    let ranges = read_ranges(&outcome.output);
    for state in judged {
        let path = state["path"].as_str().expect("path");
        let target = &state["target"];
        let lines = state["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry[0].as_u64())
            .chain(target["line"].as_u64())
            .chain(target["lastLine"].as_u64())
            .chain(target["enclosing"]["line"].as_u64());
        for line in lines {
            assert!(
                opened(&ranges, path, line),
                "{path}:{line} was judged on and is read: {ranges:?}"
            );
        }
    }
    ranges
}

/// A localSearch hit judged with six lines either side, inside a function:
/// the read opens all of them and the function's first line.
#[test]
fn a_local_hits_read_opens_its_whole_judged_window() {
    let (hit, reach) = (114_u64, 6_u64);
    let window = (hit - reach..=hit + reach)
        .map(|line| {
            let mark = if line == hit { "" } else { "-" };
            format!("{line}{mark}\tline {line}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let data = json!({"files": [{
        "path": "src/install.ts",
        "declarations": [{"symbolName": "install", "kind": "function", "line": 90, "endLine": 140}],
        "matches": [{"line": hit, "value": fixture_rows(&window)}]
    }]});
    let query = json!({"path": ".", "matchString": ["catch"],
        "contextLines": {"before": reach, "after": reach}});
    let ranges = assert_reads_open_what_was_judged(ToolId::LocalSearch, &query, &data);
    // Nothing beyond it: the window and the declaration's first line.
    let read = ranges
        .iter()
        .map(|(_, start, end)| end - start + 1)
        .sum::<u64>();
    assert_eq!(read, 2 * reach + 1 + 1, "{ranges:?}");
}

/// The same for the hits of a GitHub code page with three lines of context.
#[test]
fn a_github_hits_read_opens_its_whole_judged_window() {
    let (query, data) = cut_page();
    assert_reads_open_what_was_judged(ToolId::GhSearchCode, &query, &data);
}
