//! Many small things judged one by one in a single row: the rows of a tool's
//! page (`source: {tool, query}` over a search, listing or history tool), or
//! the items of a `content` array (`each`). Each unit is asked every
//! question and answered about itself alone; the row holds the answers keyed
//! by the unit's identity, never the unit's text, and one usage over every
//! request the units took. The units share requests as the in-tool
//! `classification` filter's candidates do
//! ([`crate::selection::judge::UnitCall`]): the hits of one
//! file are one request, a question per hit naming its line; any other unit
//! is its own request, as it always was.
//!
//! A tool's page is run through the path a direct call takes
//! ([`source_capture::read_rows`]): its contract, the input gate, its
//! executor, its own paging and output sanitization. One page of the tool is
//! one page here: `coverage.totalUnits` counts it, and `next.nextPage` is the
//! same row over the tool's next page.
//!
//! What a unit is, for any tool: each element of a top-level evidence array
//! is a row; a row that lists child rows ([`CHILD_ROWS`]) is their context
//! and each child is the unit (a file's hits, a pull request's comments, a
//! directory's entries); a row without them is the unit itself (a commit, a
//! repository, a package). A search row's unit is each hit, however the tool
//! joined their windows ([`hits`]).
use super::{Row, RowOutcome, reply};
use crate::judgment::{
    ClassificationError, Evaluator, RequestCap,
    shared::{Evaluations, Identity},
};
use crate::row_units::entry_name;
use crate::selection::judge::{UnitAnswers, UnitCall};
use crate::source_capture::{self, SourceReader};
use octocode_contract_types::{ClasifyChannel, ErrorCode};
use octocode_providers::classification::gate::GateLease;
use octocode_runtime_base::execution::ExecutionContext;
use octocode_runtime_base::id::ToolId;
use serde_json::{Map, Value, json};

mod hits;
mod reads;

/// The fields of a row that list its child rows: hits and symbols of a
/// file, lines of a remote file, entries of a directory, changed files and
/// discussion entries of a pull request, issue or commit.
const CHILD_ROWS: [&str; 7] = [
    "matches",
    "symbols",
    "lines",
    "files",
    "comments",
    "reviews",
    "reviewComments",
];

/// The fields that name a row, most specific first.
const NAMES: [&str; 7] = [
    "number",
    "id",
    "path",
    "commitSha",
    "packageName",
    "symbolName",
    "name",
];

/// Below this P(yes) a `noul` answer is a no, as a quiet section's is.
const QUIET_BELOW: f64 = super::combined::NO;

/// One unit: its key in the row, what the judge sees of it (`None`:
/// withheld, nothing is sent), and whether that names a `target` every
/// question is about (a search hit).
struct Unit {
    key: String,
    state: Option<Value>,
    scoped: bool,
}

/// The text of each unit one page of `data` makes (a unit with none states
/// `null`), in the order the walk judges them: what a preview shows.
#[cfg(test)]
fn page_unit_states(data: &Value, query: &Value) -> Vec<Value> {
    page_units(data, query)
        .into_iter()
        .map(|unit| unit.state.unwrap_or(Value::Null))
        .collect()
}

/// The tool whose rows `source` names, when it is not one text: every tool
/// the row contract admits besides the two file readers.
pub(super) fn rows_tool(source: &Value) -> Option<ToolId> {
    ToolId::from_name(source["tool"].as_str()?)
        .filter(|tool| !matches!(tool, ToolId::LocalFetch | ToolId::GhGetFileContent))
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// What names `row`: its first naming field (an `owner/repo` pair when it
/// has no other, its owner the page's `owner` when a one-owner page states
/// it once), with its `line` when it has one.
fn name(row: &Value, owner: Option<&str>) -> Option<String> {
    if let Some(entry) = row.as_str() {
        return Some(entry_name(entry).to_owned());
    }
    let named = NAMES
        .iter()
        .find_map(|field| scalar(&row[*field]))
        .or_else(|| {
            Some(format!(
                "{}/{}",
                row["owner"].as_str().or(owner)?,
                row["repo"].as_str()?
            ))
        });
    match (named, scalar(&row["line"])) {
        (Some(named), Some(line)) => Some(format!("{named}:{line}")),
        (named, line) => named.or(line),
    }
}

/// The line number a text line starts with (a numbered row's `12:…` or
/// `12-…`, a patch line's `12\t…`, `12 …`, `12|…`), if any.
fn gutter(line: &str) -> Option<String> {
    let end = line
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(line.len());
    let (digits, rest) = line.split_at_checked(end)?;
    (!digits.is_empty() && rest.starts_with(['\t', ':', '-', ' ', '|'])).then(|| digits.to_owned())
}

/// The path a unit names, which decides whether the judge may see it.
fn path_of<'a>(parent: Option<&'a Value>, unit: &'a Value, key: &'a str) -> Option<&'a str> {
    unit["path"]
        .as_str()
        .or_else(|| parent.and_then(|parent| parent["path"].as_str()))
        .or_else(|| {
            // A directory entry: its key is its path.
            parent
                .filter(|parent| parent.get("dir").is_some())
                .map(|_| key)
        })
}

/// The sealed reader page still carries guidance and scope disclosures.
/// These are never evidence, even on a page with no results. Keep the
/// selection identical for preview, pricing and evaluation.
const SOURCE_MESSAGES: [&str; 4] = [
    "warnings",
    octocode_runtime_base::contracts::envelope::NOTICES,
    "timedNotices",
    "hints",
];

/// Unit coverage counts the page alone. Disclose limits of the underlying
/// search separately, retaining the reader's recovery on an empty page.
fn source_warnings(output: &mut Value, tool: &str, data: &Value, page_rows: usize) {
    let mut warnings = Vec::new();
    let reasons = data["partialReasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if data["terminalLimit"] == true || data["isPartial"] == true || !reasons.is_empty() {
        let scope = if data["terminalLimit"] == true {
            "reached a terminal limit"
        } else {
            "is partial"
        };
        let why = if reasons.is_empty() {
            String::new()
        } else {
            format!(" ({reasons})")
        };
        warnings.push(format!(
            "{tool} source {scope}{why}{}.",
            unlisted_files(data)
        ));
    }
    for field in SOURCE_MESSAGES {
        if field == "hints" && page_rows > 0 {
            continue;
        }
        for message in data[field].as_array().into_iter().flatten() {
            if let Some(text) = message.as_str().or_else(|| message["text"].as_str()) {
                warnings.push(format!("{tool} source: {text}"));
            }
        }
    }
    octocode_runtime_base::response::paging::push_warnings(output, warnings);
}

/// What a provider's file limit leaves unread, as the page states it
/// (`providerLimit`): the changed files past the provider's list, which no
/// page of the source reaches, so none is judged; empty when the page states
/// no such count.
fn unlisted_files(data: &Value) -> String {
    let limit = &data["providerLimit"];
    match (
        limit["listed"].as_u64(),
        limit["changedFilesCount"].as_u64(),
    ) {
        (Some(listed), Some(count)) if count > listed => format!(
            ": GitHub lists {listed} of the item's {count} changed files, so the {} past its list are neither read nor judged, and no next reaches them (include and fileStatus filter the listed files only)",
            count - listed
        ),
        _ => String::new(),
    }
}

/// Discloses the hits a source page states without listing them
/// ([`Unlisted`]): none is a unit, since no text of theirs was read, so the
/// reply counts them, says why, and offers a required read of each that
/// opens it where the source read it (a GitHub file at its commit), else
/// names its lines.
fn disclose_unlisted(
    output: &mut Value,
    tool: ToolId,
    query: &Value,
    data: &Value,
    unlisted: &Unlisted,
) {
    if unlisted.files.is_empty() {
        return;
    }
    let hits = unlisted
        .files
        .iter()
        .map(|(_, lines, _)| lines.len())
        .sum::<usize>();
    let read = reads::reads(output, tool, query, data, &unlisted.reads, false, "read");
    let files = unlisted
        .files
        .iter()
        .map(|(path, lines, withheld)| match (withheld, read) {
            (true, _) => format!("a withheld file: {}", lines.len()),
            (false, true) => format!("{path}: {}", lines.len()),
            (false, false) => format!(
                "{path}: lines {}",
                lines
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        })
        .collect::<Vec<_>>()
        .join("; ");
    let recovery = if read {
        "the related reads open each, then judge those lines"
    } else {
        "read those lines, then judge them"
    };
    octocode_runtime_base::response::paging::push_warnings(
        output,
        [format!(
            "{name} source states {hits} hit line(s) in {count} file(s) by number only (matchedLines), without their text ({files}): they are not units and were not judged; {recovery}.",
            name = tool.as_str(),
            count = unlisted.files.len(),
        )],
    );
}

/// The units of one page of a tool's `data`, in page order ([`page`]).
fn page_units(data: &Value, query: &Value) -> Vec<Unit> {
    page(data, query).units
}

/// What one source page holds to judge: its units, and the hits its rows
/// state without listing them, which have no text to judge.
struct Page {
    units: Vec<Unit>,
    unlisted: Unlisted,
}

/// The hits a page's search rows state by line number only (a cut
/// ghSearchCode row's `matchedLines`): each file's path, those lines and
/// whether the file is withheld, and a read of each hit a judge could have
/// read (the window the source query asked around it).
#[derive(Default)]
struct Unlisted {
    files: Vec<(String, Vec<u64>, bool)>,
    reads: Vec<reads::Span>,
}

/// The units of one page of a tool's `data`, in page order, and the hits
/// it states unlisted; `query` is the tool's query that listed them, a
/// localSearch source as the command it was written as, read as the query
/// the command states.
fn page(data: &Value, query: &Value) -> Page {
    let query =
        octocode_runtime_base::contracts::text_query::read_query(ToolId::LocalSearch, query);
    let reach = hits::Reach::of(&query);
    let mut units = Vec::new();
    let mut unlisted = Unlisted::default();
    // A one-owner page states its owner once, beside its rows.
    let owner = data["owner"].as_str();
    let child_unit = |key: String, parent: Option<&Value>, kind: Option<&str>, unit: &Value| {
        let withheld = path_of(parent, unit, &key)
            .is_some_and(octocode_runtime_base::policy::discovery::is_sensitive_repository_file);
        let state =
            (!withheld).then(
                || match (parent.and_then(|parent| name(parent, owner)), kind) {
                    (Some(of), Some(kind)) => json!({"of": of, kind: unit}),
                    _ => unit.clone(),
                },
            );
        Unit {
            key,
            state,
            scoped: false,
        }
    };
    let Some(fields) = data.as_object() else {
        return Page { units, unlisted };
    };
    for (collection, rows) in fields {
        if matches!(collection.as_str(), "related" | "partialReasons")
            || SOURCE_MESSAGES.contains(&collection.as_str())
        {
            continue;
        }
        let Some(rows) = rows.as_array() else {
            continue;
        };
        for (at, row) in rows.iter().enumerate() {
            // A row a tool spells as one line leads with its identifier
            // (`<repo> stars=5: …`): the line is the unit, named by it.
            if let Some(line) = row.as_str() {
                let key = line
                    .split_whitespace()
                    .next()
                    .map(|lead| lead.trim_end_matches(':'))
                    .filter(|lead| !lead.is_empty())
                    .map_or_else(
                        || format!("{collection}/{at}"),
                        |lead| match owner {
                            Some(owner) if !lead.contains('/') => format!("{owner}/{lead}"),
                            _ => lead.to_owned(),
                        },
                    );
                units.push(child_unit(key, None, None, row));
                continue;
            }
            if !row.is_object() {
                continue;
            }
            let own = name(row, owner);
            let mut children = 0;
            for kind in CHILD_ROWS {
                if kind == "matches"
                    && let Some(found) = own.as_deref().and_then(|own| hits::units(row, own, reach))
                {
                    let path = row["path"].as_str().unwrap_or_default();
                    let withheld =
                        octocode_runtime_base::policy::discovery::is_sensitive_repository_file(
                            path,
                        );
                    if !found.unlisted.is_empty() {
                        if !withheld {
                            unlisted.reads.extend(found.unlisted.iter().map(|&line| {
                                reads::Span::hit(path, (line, line), Some(reach.around(line)))
                            }));
                        }
                        unlisted
                            .files
                            .push((path.to_owned(), found.unlisted, withheld));
                    }
                    children += found.units.len();
                    units.extend(found.units.into_iter().map(|(key, state)| Unit {
                        key,
                        state: (!withheld).then_some(state),
                        scoped: true,
                    }));
                    continue;
                }
                for (child_at, child) in row[kind].as_array().into_iter().flatten().enumerate() {
                    children += 1;
                    // A string child is a name only in a directory listing;
                    // a text line is named by its line-number gutter.
                    let named = match child.as_str() {
                        Some(line) if row.get("dir").is_none() => gutter(line),
                        _ => name(child, owner),
                    };
                    let key = match (row["dir"].as_str(), &own, named) {
                        (Some(dir), _, Some(entry)) => format!("{dir}/{entry}"),
                        (None, Some(own), Some(child)) => format!("{own}:{child}"),
                        (None, None, Some(child)) => child,
                        (_, Some(own), None) => format!("{own}:{kind}/{child_at}"),
                        (_, None, None) => format!("{collection}/{at}/{kind}/{child_at}"),
                    };
                    units.push(child_unit(key, Some(row), Some(kind), child));
                }
            }
            if children == 0 {
                let key = own.unwrap_or_else(|| format!("{collection}/{at}"));
                units.push(child_unit(key, None, None, row));
            }
        }
    }
    Page { units, unlisted }
}

/// Each item of a `content` array as one unit, keyed by its index.
fn item_units(items: &[Value]) -> Vec<Unit> {
    items
        .iter()
        .enumerate()
        .map(|(at, item)| Unit {
            key: at.to_string(),
            state: (!blank(item)).then(|| item.clone()),
            scoped: false,
        })
        .collect()
}

fn blank(item: &Value) -> bool {
    match item {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// Two units of one page may share a name (two hits on one line): the later
/// one takes the first free `<key>#<n>`.
fn distinct(units: &mut [Unit]) {
    let mut seen = std::collections::HashSet::new();
    for unit in units {
        if seen.insert(unit.key.clone()) {
            continue;
        }
        let free = (2..)
            .map(|ordinal| format!("{}#{ordinal}", unit.key))
            .find(|key| !seen.contains(key))
            .unwrap_or_default();
        seen.insert(free.clone());
        unit.key = free;
    }
}

/// A cell's answer: the cell itself when it is one (no `status`), else the
/// answer an `answered` wrapper holds; `None` for any other status.
pub(super) fn answer_of(cell: &Value) -> Option<&Value> {
    match cell.get("status") {
        None => Some(cell),
        Some(status) if status == "answered" => cell.get("answer"),
        Some(_) => None,
    }
}

/// Whether a unit's `cells` hold back from a summary: every one answered
/// with a `noul` below [`QUIET_BELOW`].
pub(super) fn is_quiet(cells: &Value) -> bool {
    cells.as_object().is_some_and(|cells| {
        !cells.is_empty()
            && cells.values().all(|cell| {
                answer_of(cell)
                    .and_then(|answer| answer["noul"].as_f64())
                    .is_some_and(|noul| noul < QUIET_BELOW)
            })
    })
}

fn top_noul(cells: &Value) -> f64 {
    cells
        .as_object()
        .into_iter()
        .flat_map(|cells| cells.values())
        .filter_map(|cell| answer_of(cell)?["noul"].as_f64())
        .fold(-1.0, f64::max)
}

/// A line key under `files`: `<line>` or `<line>#<n>`.
fn line_key(key: &str) -> bool {
    let (line, twin) = key
        .split_once('#')
        .map_or((key, None), |(line, n)| (line, Some(n)));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    digits(line) && twin.is_none_or(digits)
}

/// Every unit key of a units row, in the order it lists them: its files'
/// hits (`path:line`), then its other units.
#[cfg(test)]
fn unit_keys(output: &Value) -> Vec<String> {
    let files = output["files"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(path, lines)| {
            lines
                .as_object()
                .into_iter()
                .flatten()
                .map(move |(line, _)| format!("{path}:{line}"))
        });
    let units = output["units"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key.clone());
    files.chain(units).collect()
}

/// An `evaluate` row whose `source` is tool `tool`'s page of rows.
pub(super) fn judge_source(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    tool: ToolId,
    source: &Value,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
    can_resume: bool,
) -> RowOutcome {
    let name = tool.as_str();
    if !dispatcher.availability().is_available(name) {
        return RowOutcome::Units(Err(ClassificationError::new(
            ErrorCode::ClassificationContextUnavailable,
            format!("{name} is not available in this runtime, so its rows cannot be read."),
            "Enable the tool, or supply the rows as content with each.",
        )));
    }
    let query = &source["query"];
    // The caller's row is the tool's public one: its private progress rides
    // only an issued cursor, beside it, as `sourceProgress`.
    if let Some(field) = private_field(tool, query) {
        return RowOutcome::Units(Err(ClassificationError::new(
            ErrorCode::InvalidClassificationContext,
            format!(
                "source.query.{field} is {name}'s private progress, which only an issued cursor carries; nothing was read."
            ),
            "Send the tool's public query; the reply's next pages its rows.",
        )));
    }
    let progress = row.source_progress.as_ref();
    // A history item is read on only while the row may judge what it holds,
    // priced as the judge below prices it.
    let learned = std::cell::RefCell::new(None);
    let admits = |data: &Value| {
        admits_page(
            evaluator,
            row,
            row.budget(),
            data,
            query,
            &learned,
            dispatcher,
            context,
            gate,
        )
    };
    let data = match source_capture::read_rows(tool, query, progress, &admits, dispatcher, context)
    {
        Ok((data, _)) => data,
        Err(error) => return RowOutcome::Units(Err(error)),
    };
    let Page { units, unlisted } = page(&data, query);
    let page_rows = units.len();
    // The row names one source; the tool's rows are its expansion.
    let mut judged = match judge(
        evaluator,
        evaluations,
        row,
        units,
        1,
        learned.into_inner(),
        dispatcher,
        context,
        gate,
    ) {
        Ok(judged) => judged,
        Err(mut over) => {
            if tool == ToolId::GhGetHistoryItem && has_next_page(&data) {
                price_confirm_walk(
                    &mut over, evaluator, row, tool, query, progress, dispatcher, context, gate,
                );
            }
            return RowOutcome::OverBudget(over);
        }
    };
    source_warnings(&mut judged.output, name, &data, page_rows);
    judged
        .reads
        .attach(&mut judged.output, tool, query, &data, can_resume);
    disclose_unlisted(&mut judged.output, tool, query, &data, &unlisted);
    if tool == ToolId::GhSearchRepo {
        repository_reads(&mut judged.output, &data, query);
    }
    repository(&mut judged.output, tool, query, &data);
    judged.offer_retry(row, can_resume);
    let spend = walk_spend(&judged, row.walk_requests);
    let walking =
        data["next"]["nextPage"]["input"]["queries"][0].is_object() && row.retry_units.is_none();
    // A walk states its cumulative requests on every page.
    if walking || row.walk_requests > 0 || row.max_requests.is_some() {
        judged.walk_spend = Some(spend);
    }
    walk_on(
        &mut judged.output,
        row,
        tool,
        &data,
        page_rows,
        spend,
        can_resume,
    );
    RowOutcome::Units(Ok(judged))
}

/// The way past `tool`'s page `data`: the tool's own next page, as the same
/// row over it. While the row's `maxRequests` leaves a request it is the
/// reply's walk; once the pages so far sent all of it, going on takes a
/// higher bound, which only the caller may accept, so the same call is
/// offered as a billed confirmation and never as the reply's `next`. A retry
/// re-asks units of a page whose next page its first call offered.
fn walk_on(
    output: &mut Value,
    row: &Row,
    tool: ToolId,
    data: &Value,
    page_rows: usize,
    spend: WalkSpend,
    can_resume: bool,
) {
    let name = tool.as_str();
    let next = &data["next"]["nextPage"];
    let next_query = next["input"]["queries"][0]
        .as_object()
        .filter(|_| row.retry_units.is_none());
    let raised = raised_bound(row.max_requests, spend);
    let bound = raised.or(row.max_requests);
    match next_query {
        Some(query) => match next_page(row, tool, query, spend.total, bound, can_resume) {
            Some(NextPage::Call(call)) => {
                // The next page is judged like this one: it bills, and the
                // reply's continuation is otherwise read as a free page.
                let note = match (row.max_requests, raised) {
                    (Some(max), Some(raised)) => {
                        spent_walk_note(name, max, spend, raised, data, can_resume)
                    }
                    (Some(max), None) => {
                        walk_budget_note(name, max, spend, page_rows, data, can_resume)
                    }
                    (None, _) => billed_next_note(name, spend.page, page_rows, data, can_resume),
                };
                octocode_runtime_base::response::paging::push_warnings(output, [note]);
                if raised.is_some() {
                    octocode_runtime_base::response::result::attach_calls(
                        output,
                        json!({"confirm": call.build()}),
                    );
                } else if can_resume {
                    octocode_runtime_base::response::collection::insert_walk(
                        &mut output["next"],
                        ToolId::Clasify,
                        None,
                        call,
                    );
                } else {
                    // Without saved work the next page is a fresh call, and
                    // still the rest of what was asked: the row needs it.
                    octocode_runtime_base::response::result::attach_related(
                        output,
                        call.required().build(),
                    );
                }
            }
            Some(NextPage::Unsaved) => {
                octocode_runtime_base::response::paging::push_warnings(
                    output,
                    [format!(
                        "{name} has more rows than this page; its next page is not offered: where it resumes is private progress only a saved cursor carries, and this command exits after one call and keeps no saved work. Run the call where saved work is kept (storage.mode persistent, or one running MCP server)."
                    )],
                );
            }
            None => {}
        },
        None if row.retry_units.is_none()
            && (next.is_object() || data["pagination"]["hasMore"] == true) =>
        {
            octocode_runtime_base::response::paging::push_warnings(
                output,
                [format!(
                    "{name} has more rows than this page: page it with its own query fields and pass that query as source.query."
                )],
            );
        }
        None => {}
    }
}

/// Capture the sender's spend before shared-call attribution moves it between
/// sibling rows. The response and the continuation use this same total.
fn walk_spend(judged: &UnitsOutcome, before: u64) -> WalkSpend {
    let page = judged
        .spends
        .iter()
        .fold(0_u64, |sum, spend| sum.saturating_add(spend.calls));
    WalkSpend {
        page,
        total: before.saturating_add(page),
    }
}

/// The reply's `next` that judges and bills the next page. A split row shows
/// its warnings on its first part, whose own next only shows the rest of
/// this page.
pub(super) const WALK_NEXT: &str = "The next that walks on (on a row split into parts, the last part's; an earlier part's next is free)";

/// What running the reply's `next` costs, on a page of `tool`'s rows that
/// has a next page: the next page is judged too, so it bills as this one
/// did. States this page's own count as the measure and how many rows
/// remain when the tool's page states an exact total, its offset and its
/// length; otherwise only that more rows remain, never a guess. `resumes`
/// says which call carries the page: the reply's `next`, or `related`.
fn billed_next_note(tool: &str, calls: u64, rows: usize, data: &Value, resumes: bool) -> String {
    let remain = rows_remaining(tool, data);
    let requests = if calls == 1 { "request" } else { "requests" };
    // Where the next page's call rides: the reply's continuation, or, with
    // no saved work, the row's related call.
    let call = if resumes {
        WALK_NEXT
    } else {
        "The related[] call"
    };
    format!(
        "{call} judges {tool}'s next page and bills again: this page took {calls} judge {requests} for {rows} rows; {remain}. Stop when the answer is decided, or narrow source.query."
    )
}

/// The bound a walk goes on under once its pages sent all its `maxRequests`
/// (`max`) allows: as many requests more as this page sent, the measure of
/// what a page of this source takes. A page that needs more still sends
/// nothing and states its own price. `None` while requests are left.
fn raised_bound(max: Option<u64>, spend: WalkSpend) -> Option<u64> {
    max.filter(|max| spend.total >= *max)
        .map(|_| spend.total.saturating_add(spend.page.max(1)))
}

/// What a page says when it spent the last request `maxRequests` (`max`)
/// left its walk: what the walk sent, what stays unjudged, and the most the
/// call that raises the bound to `raised` can bill.
fn spent_walk_note(
    tool: &str,
    max: u64,
    spend: WalkSpend,
    raised: u64,
    data: &Value,
    resumes: bool,
) -> String {
    let counted = |calls| octocode_engine::text::counted(calls, "request", "requests");
    let call = if resumes {
        "next.confirm"
    } else {
        "The related call"
    };
    format!(
        "maxRequests ({max}) bounds the whole walk, and its pages so far sent {}, all it allows; {}, not judged. {call} judges {tool}'s next page with maxRequests raised to {raised}: it bills at most {} more.",
        counted(spend.total),
        rows_remaining(tool, data),
        counted(raised.saturating_sub(spend.total)),
    )
}

/// What running the reply's `next` does on a walk `maxRequests` (`max`)
/// bounds whole, while it leaves some: the next page judges on and bills
/// again, within what this and the earlier pages left.
fn walk_budget_note(
    tool: &str,
    max: u64,
    spend: WalkSpend,
    rows: usize,
    data: &Value,
    resumes: bool,
) -> String {
    let sent = octocode_engine::text::counted(spend.total, "request", "requests");
    let left = max.saturating_sub(spend.total);
    format!(
        "{} maxRequests ({max}) bounds the whole walk: its pages so far sent {sent}, so the next page may send the {left} left, and one that needs more is refused with its price and a next.confirm.",
        billed_next_note(tool, spend.page, rows, data, resumes)
    )
}

/// What remains of `tool`'s rows past its page `data`: how many when the
/// page states an exact total, its offset and its length; otherwise only
/// that more remain, never a guess.
pub(super) fn rows_remaining(tool: &str, data: &Value) -> String {
    let page = &data["pagination"];
    let exact = page["countScope"].is_null() || page["countScope"] == "complete";
    let remaining = match (
        page["total"].as_u64(),
        page["offset"].as_u64(),
        page["length"].as_u64(),
    ) {
        (Some(total), Some(offset), Some(length)) if exact => total.checked_sub(offset + length),
        _ => None,
    };
    match remaining {
        Some(left) => format!("{left} of {tool}'s rows remain"),
        None => format!("more of {tool}'s rows remain"),
    }
}

/// Whether `tool`'s page `data` has rows past it: a next page, or a
/// pagination that says more remain.
pub(super) fn has_next_page(data: &Value) -> bool {
    data["next"]["nextPage"].is_object() || data["pagination"]["hasMore"] == true
}

/// The row of `data` that lists the file at `path`.
fn page_row<'a>(data: &'a Value, path: &str) -> Option<&'a Value> {
    data.as_object()?
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .find(|row| row["path"] == path)
}

/// Verify a surfaced repository judgment against the named repository's metadata.
fn repository_reads(output: &mut Value, data: &Value, query: &Value) {
    use octocode_runtime_base::response::result::{Continuation, attach_related, wire_query};
    let shared_owner = data["owner"].as_str().or(query["owner"].as_str());
    for row in data["repositories"].as_array().into_iter().flatten() {
        let (Some(owner), Some(repo), Some(key)) = (
            row["owner"].as_str().or(shared_owner),
            row["repo"].as_str(),
            name(row, shared_owner),
        ) else {
            continue;
        };
        if output["units"].get(&key).is_none_or(is_quiet) {
            continue;
        }
        let mut read = json!({"operation":"get", "owner":owner, "repo":repo});
        if let Some(fields) = query
            .get("fields")
            .filter(|fields| fields.as_array().is_some_and(|list| !list.is_empty()))
        {
            read["fields"] = fields.clone();
        } else if let Some(fields) = row.as_object() {
            // A sorted discovery row can show fields the exact view omits by default.
            let evidence: Vec<_> = fields
                .keys()
                .filter(|key| !matches!(key.as_str(), "owner" | "repo"))
                .filter_map(|key| {
                    key.parse::<octocode_contract_types::GhSearchRepoFieldsItem>()
                        .ok()
                })
                .collect();
            if !evidence.is_empty() {
                read["fields"] = json!(evidence);
            }
        }
        if let Some(read) = wire_query::<octocode_contract_types::GhSearchRepoQuery>(read) {
            attach_related(output, Continuation::related_query(read).required().build());
        }
    }
}

/// A GitHub page of one repository states it once, with the commit its rows
/// were read at when they share one: `owner/repo@commitSha:path:line` cites
/// any unit of it.
fn repository(output: &mut Value, tool: ToolId, query: &Value, data: &Value) {
    if !tool.as_str().starts_with("gh") {
        return;
    }
    let (Some(owner), Some(repo)) = (query["owner"].as_str(), query["repo"].as_str()) else {
        return;
    };
    output["owner"] = json!(owner);
    output["repo"] = json!(repo);
    let shas = data
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.values())
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|row| row["commitSha"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let sha = data["commitSha"].as_str().or(match shas.len() {
        1 => shas.first().copied(),
        _ => None,
    });
    if let Some(sha) = sha {
        output["commitSha"] = json!(sha);
    }
}

/// The first of `tool`'s private progress fields (its x-cursor fields) in
/// `query`, a row the caller wrote.
fn private_field(tool: ToolId, query: &Value) -> Option<&str> {
    let private = octocode_runtime_base::contracts::state_fields(tool);
    query
        .as_object()?
        .keys()
        .find(|field| private.contains(*field))
        .map(String::as_str)
}

/// How the row continues over the tool's next page.
enum NextPage {
    Call(octocode_runtime_base::response::result::Continuation),
    /// The next page needs private progress, which only a saved cursor
    /// carries, and this runtime keeps no saved work.
    Unsaved,
}

/// The same row over the tool's next page `query`: its public fields as
/// `source.query`, and the tool's private progress (its x-cursor fields,
/// a walk's position and what it listed) beside them as `sourceProgress`,
/// which only the issued cursor carries, so the row a cursor restores passes
/// the gate as the runtime wrote it however long the walk grew. A fresh
/// related call carries no private progress: without saved work, a page that
/// needs it is [`NextPage::Unsaved`]. `max_requests` bounds the whole walk,
/// so the next page spends what the `walked` requests leave of it. `None`
/// when the call breaks the contract.
fn next_page(
    row: &Row,
    tool: ToolId,
    query: &Map<String, Value>,
    walked: u64,
    max_requests: Option<u64>,
    can_resume: bool,
) -> Option<NextPage> {
    let private = octocode_runtime_base::contracts::state_fields(tool);
    let (progress, public): (Map<String, Value>, Map<String, Value>) = query
        .iter()
        .map(|(field, value)| (field.clone(), value.clone()))
        .partition(|(field, _)| private.contains(field));
    if !can_resume && !progress.is_empty() {
        return Some(NextPage::Unsaved);
    }
    let mut call = json!({
        "operation":"evaluate",
        "source":{"tool":tool.as_str(),"query":public},
    });
    // Keep predicates as predicates so a summary of the next page keeps
    // their scores and derives the same question keys.
    for field in ["questions", "predicates"] {
        if let Some(value) = row.query.get(field) {
            call[field] = value.clone();
        }
    }
    if !progress.is_empty() {
        call["sourceProgress"] = Value::Object(progress);
    }
    super::rows::carry_background(row, &mut call);
    if let Some(model) = &row.model {
        call["model"] = json!(model);
    }
    if let Some(long_context) = row.long_context {
        call["longContext"] = json!(long_context);
    }
    if row.per_hit {
        call[super::rows::EACH] = json!(true);
    }
    if let Some(max) = max_requests {
        call["maxRequests"] = json!(max);
    }
    call["walkRequests"] = json!(walked);
    // The source as a caller writes it: a text-query tool's next query as
    // its command, its progress beside it in `sourceProgress`.
    let mut written = json!({"queries": [call]});
    octocode_runtime_base::contracts::text_query::write_calls(ToolId::Clasify, &mut written, false)
        .ok()?;
    let mut call = written["queries"][0].take();
    // A command makes spellings that match alike one (`-F` before a term
    // without regex syntax), and the tool binds its snapshot to the search
    // it named: when the written command reads another one, the caller's own
    // source, which named this search, carries it on.
    let own = &row.query["source"]["query"];
    if !reads_as(tool, &call["source"]["query"], &public) && reads_as(tool, own, &public) {
        call["source"]["query"] = own.clone();
    }
    octocode_runtime_base::contracts::validate_built_query(ToolId::Clasify.as_str(), call.clone())
        .ok()?;
    let continuation = if can_resume {
        octocode_runtime_base::response::result::Continuation::continued(ToolId::Clasify, call)
    } else {
        octocode_runtime_base::response::result::Continuation::related(ToolId::Clasify, call)
    };
    Some(NextPage::Call(continuation))
}

/// Whether `written` (a source query as a caller writes it) reads as tool
/// `tool`'s row `public`: the same fields once the contract decodes it, a
/// field stated at its default being its omission.
fn reads_as(tool: ToolId, written: &Value, public: &Map<String, Value>) -> bool {
    let canonical = |row: Value| {
        let mut row =
            octocode_runtime_base::contracts::validate_built_query(tool.as_str(), row).ok()?;
        octocode_runtime_base::response::result::canonical_row(tool, &mut row);
        Some(row)
    };
    let named = canonical(Value::Object(public.clone()));
    named.is_some() && canonical(written.clone()) == named
}

/// An `evaluate` row whose `content` array is judged item by item.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's units: its runtime, its content and where its retry goes"
)]
pub(super) fn judge_items(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    content: &Value,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
    can_resume: bool,
) -> RowOutcome {
    let Some(items) = content.as_array().filter(|items| !items.is_empty()) else {
        return RowOutcome::Units(Err(ClassificationError::new(
            ErrorCode::InvalidClassificationContext,
            "each judges each item of a content array; content is not a non-empty array.",
            "Pass the items as a content array, or drop each to judge content whole.",
        )));
    };
    let units = item_units(items);
    // Each item is one the row names.
    match judge(
        evaluator,
        evaluations,
        row,
        units,
        u64::try_from(items.len()).unwrap_or(u64::MAX),
        None,
        dispatcher,
        context,
        gate,
    ) {
        Ok(mut judged) => {
            judged.offer_retry(row, can_resume);
            RowOutcome::Units(Ok(judged))
        }
        Err(over) => RowOutcome::OverBudget(over),
    }
}

/// An `evaluate` row whose text source is judged one line per kind
/// ([`super::kinds`]): each kind is a unit named by the line it first
/// appears on. The kinds are the source the row named, so a row without
/// `maxRequests` judges them all.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's units: its runtime, its source and where its retry goes"
)]
pub(super) fn judge_kinds(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    text: &str,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
    can_resume: bool,
) -> RowOutcome {
    let units = super::kinds::kinds(text)
        .into_iter()
        .map(|kind| Unit {
            key: kind.line.to_string(),
            state: Some(kind.state),
            scoped: false,
        })
        .collect::<Vec<_>>();
    if units.is_empty() {
        return RowOutcome::Units(Err(empty_kinds_error()));
    }
    let named = u64::try_from(units.len()).unwrap_or(u64::MAX);
    match judge(
        evaluator,
        evaluations,
        row,
        units,
        named,
        None,
        dispatcher,
        context,
        gate,
    ) {
        Ok(mut judged) => {
            judged.offer_retry(row, can_resume);
            RowOutcome::Units(Ok(judged))
        }
        Err(over) => RowOutcome::OverBudget(over),
    }
}

/// Ask every question of every unit, in as few provider requests as keep
/// each answer about its unit, and shape the row: the units' answers
/// (highest `noul` first) and the coverage. The spend is stated by
/// [`UnitsOutcome::finish`] once the call has settled which asker of a
/// shared request carries it. The requests are priced before any is sent
/// ([`Evaluator::plan_units`]) and admitted against the `named` units the
/// row names ([`super::admission::admit`]): a first round past its bound
/// sends nothing, and every send is counted against the row's cap.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's units: its runtime, what it names and its gate"
)]
fn judge(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    mut units: Vec<Unit>,
    named: u64,
    learned: Option<UnitSpend>,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
) -> Result<UnitsOutcome, Box<reply::OverBudget>> {
    distinct(&mut units);
    // A retry asks again only the units it names.
    let mut gone = 0;
    if let Some(keys) = &row.retry_units {
        let wanted = keys
            .iter()
            .map(String::as_str)
            .collect::<std::collections::HashSet<_>>();
        units.retain(|unit| wanted.contains(unit.key.as_str()));
        gone = wanted.len().saturating_sub(units.len());
    }
    let sent = sent_units(&units, row);
    let mut call = unit_call(row, &sent);
    let mut plan = evaluator.plan_units(&call);
    // The source's read may already have learned the prompt for this row.
    let learned = learned
        .or_else(|| learn_prompt_first(evaluator, row, &plan, named, dispatcher, context, gate));
    if learned.is_some() {
        plan = evaluator.plan_units(&call);
    }
    let allowed = evaluator.retry_room();
    let planned = admission_plan(
        evaluator,
        row,
        &plan,
        sent.iter().flatten().count(),
        // What learning the prompt cost counts against the same allowance.
        learned.as_ref().map_or(0, |spend| spend.input_tokens),
    );
    let admitted = match super::admission::admit(row.budget(), planned, named, allowed) {
        Ok(admitted) => admitted,
        Err(mut over) => {
            over.learned = learned.as_ref().map_or(0, |spend| spend.calls);
            return Err(over);
        }
    };
    let mut price = admitted.price;
    // The learning request is part of what the row planned and may send.
    if let Some(spend) = &learned {
        price.planned = price.planned.saturating_add(spend.calls);
        price.ceiling = price
            .ceiling
            .map(|ceiling| ceiling.saturating_add(spend.calls));
    }
    // Every units row is bounded: its plan states each request it can send.
    let cap = admitted
        .cap
        .unwrap_or_else(|| RequestCap::implicit(plan.requests_at_most, allowed));
    call.cap = Some(&cap);
    let judged =
        dispatcher
            .handle()
            .block_on(evaluator.judge_units(&call, evaluations, gate, context));
    // The units a transient failure (or the call's end) left unanswered, and
    // the price of asking only them again.
    let unanswered = judged
        .answers
        .iter()
        .enumerate()
        .filter(|(_, answers)| {
            answers
                .as_ref()
                .is_some_and(|answers| answers.iter().any(left_unanswered))
        })
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    // At most [`RETRY_KEYS`] keys per retry, so its own cursor passes the
    // input gate: each part is its own retry, priced alone.
    let retries = unanswered
        .chunks(RETRY_KEYS)
        .map(|part| {
            let again = sent
                .iter()
                .enumerate()
                .map(|(at, unit)| {
                    let unit = unit.as_ref().filter(|_| part.contains(&at))?;
                    Some(crate::selection::judge::Unit {
                        state: unit.state,
                        alone: unit.alone.clone(),
                    })
                })
                .collect::<Vec<_>>();
            let plan = evaluator.plan_units(&UnitCall {
                units: &again,
                cap: None,
                ..call
            });
            // Asked again under the row's own cap: a retry's first round is
            // within it, so it is admitted at the ceiling it states.
            let retried = super::admission::Plan {
                first: u64::try_from(plan.requests).unwrap_or(u64::MAX),
                at_most: plan.requests_at_most,
                bounded: true,
                units: part.len(),
                tokens: plan.input_tokens_at_most,
                window: Some(evaluator.request_window(row.long_context == Some(true))),
                basis: Some(evaluator.plan_basis(row.model.as_deref(), row.long_context)),
            };
            let ceiling =
                match super::admission::admit(row.budget(), retried, retried.first, allowed) {
                    Ok(admitted) => admitted.price.ceiling,
                    Err(over) => over.price.ceiling,
                };
            Retry {
                keys: part.iter().map(|&at| units[at].key.clone()).collect(),
                ceiling: ceiling.unwrap_or(plan.requests_at_most),
            }
        })
        .collect::<Vec<_>>();
    let mut outcome = shape(row, units, judged);
    outcome.price = price;
    outcome.retries = retries;
    if let Some(spend) = learned {
        outcome.spends.push(spend);
        octocode_runtime_base::response::paging::push_warnings(
            &mut outcome.output,
            [super::reply::LEARNED_PROMPT.to_owned()],
        );
    }
    if gone > 0 {
        octocode_runtime_base::response::paging::push_warnings(
            &mut outcome.output,
            [format!(
                "{} the retry named {} no longer on the source's page; {} not judged.",
                octocode_engine::text::counted(
                    u64::try_from(gone).unwrap_or(u64::MAX),
                    "unit",
                    "units"
                ),
                if gone == 1 { "is" } else { "are" },
                if gone == 1 { "it was" } else { "they were" },
            )],
        );
    }
    Ok(outcome)
}

/// Whether `row` may judge `data`, a page of rows read for `query`, as one
/// source: its units priced and admitted as [`judge`] prices and admits
/// them, so a walk that reads on only while this holds judges what it read.
/// An unset row past the one request it names spends one learning the
/// prompt first, as [`judge`] would ([`learn_prompt_first`]), once: that
/// spend is kept in `learned` for the row to state. A retry asks again only
/// the units it names, so it reads as far as its first call did.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's page: its runtime, the learning it may send and its gate"
)]
fn admits_page(
    evaluator: &Evaluator,
    row: &Row,
    budget: Option<u64>,
    data: &Value,
    query: &Value,
    learned: &std::cell::RefCell<Option<UnitSpend>>,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
) -> Result<(), String> {
    if row.retry_units.is_some() {
        return Ok(());
    }
    let mut units = page(data, query).units;
    distinct(&mut units);
    let sent = sent_units(&units, row);
    let call = unit_call(row, &sent);
    let mut plan = evaluator.plan_units(&call);
    if budget.is_none()
        && learned.borrow().is_none()
        && let Some(spend) = learn_prompt_first(evaluator, row, &plan, 1, dispatcher, context, gate)
    {
        *learned.borrow_mut() = Some(spend);
        plan = evaluator.plan_units(&call);
    }
    let extra = learned
        .borrow()
        .as_ref()
        .map_or(0, |spend| spend.input_tokens);
    let planned = admission_plan(evaluator, row, &plan, sent.iter().flatten().count(), extra);
    super::admission::admit(budget, planned, 1, evaluator.retry_room())
        .map(drop)
        .map_err(|over| reply::bound(row, over.limit))
}

/// A history item is walked only as far as the row's budget covers, so
/// `next.confirm`, which raises `maxRequests` to a refusal's ceiling, walks
/// it further than the refused reply did and would judge hunks the refusal
/// never priced. The refusal therefore states the price of the walk its
/// confirm does: the item walked again under that ceiling, its units priced
/// and admitted as [`judge`] prices and admits them. A walk that passes the
/// ceiling it was given (a hunk read whole past it) is walked again under
/// its own larger one, until one holds; ceilings only grow and the item is
/// finite. Held to the ceiling stated, the confirm's walk stops no later,
/// so it judges those units or fewer, within that price. A walk that cannot
/// be read again leaves the price as it was.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's source: its runtime, its reader and its gate"
)]
fn price_confirm_walk(
    over: &mut reply::OverBudget,
    evaluator: &Evaluator,
    row: &Row,
    tool: ToolId,
    query: &Value,
    progress: Option<&Map<String, Value>>,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
) {
    let retries = evaluator.retry_room();
    while let Some(ceiling) = over.price.ceiling {
        let budget = Some(ceiling);
        let learned = std::cell::RefCell::new(None);
        let admits = |data: &Value| {
            admits_page(
                evaluator, row, budget, data, query, &learned, dispatcher, context, gate,
            )
        };
        let Ok((data, _)) =
            source_capture::read_rows(tool, query, progress, &admits, dispatcher, context)
        else {
            return;
        };
        let mut units = page(&data, query).units;
        distinct(&mut units);
        let sent = sent_units(&units, row);
        let call = unit_call(row, &sent);
        let plan = evaluator.plan_units(&call);
        let planned = admission_plan(evaluator, row, &plan, sent.iter().flatten().count(), 0);
        let (price, room) = match super::admission::admit(budget, planned, 1, retries) {
            Ok(admitted) => (admitted.price, admitted.price.room),
            Err(walked) if walked.price.ceiling > Some(ceiling) => (walked.price, walked.room),
            Err(_) => return,
        };
        let held = price.ceiling.is_some_and(|stated| stated <= ceiling);
        over.units = planned.units;
        over.price = price;
        over.room = room;
        over.basis = planned.basis;
        if held {
            return;
        }
    }
}

/// An unset row whose first round passes the requests it names only because
/// nothing bounds the provider's own prompt yet (each request is priced at its
/// whole window) spends one of those requests learning it: a request with no
/// evidence ([`Evaluator::learn_prompt`]). The row is then priced again; the
/// spend is the row's, failed or not.
fn learn_prompt_first(
    evaluator: &Evaluator,
    row: &Row,
    plan: &crate::selection::judge::Plan,
    named: u64,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
) -> Option<UnitSpend> {
    let long = row.long_context == Some(true);
    if row.budget().is_some()
        || named == 0
        || u64::try_from(plan.requests).unwrap_or(u64::MAX) <= named
        || evaluator.prices_prompt(row.model.as_deref(), long)
    {
        return None;
    }
    let budget = evaluator.budget(
        octocode_runtime_base::execution::cancel::deadline_of(context),
        context.cancellation.clone(),
    );
    let learned = dispatcher.handle().block_on(evaluator.learn_prompt(
        row.model.as_deref(),
        long,
        &budget,
        gate,
    ));
    Some(match learned {
        Ok(judged) => UnitSpend {
            identity: None,
            input_tokens: judged.input_tokens,
            output_tokens: judged.output_tokens,
            calls: judged.provider_calls,
            request_ids: judged.request_ids,
            reused_after: judged.reused_after,
        },
        Err(error) => UnitSpend {
            identity: None,
            input_tokens: 0,
            output_tokens: 0,
            calls: error.provider_calls,
            request_ids: error.request_id().map(str::to_owned).into_iter().collect(),
            reused_after: None,
        },
    })
}

/// Whether an answer is still to be had: a transient failure, the call's
/// end, or a spent cap left it unanswered, and asking again may answer it.
fn left_unanswered(answer: &Result<Value, ClassificationError>) -> bool {
    answer.as_ref().is_err_and(|error| {
        stopped(error)
            || error.code == ErrorCode::ClassificationOverBudget
            || octocode_runtime_base::id::error_codes::class(error.code)
                == octocode_runtime_base::id::error_codes::ErrorClass::Transient
    })
}

/// The unit keys one retry names at most: the input gate's bound on an
/// array (`retryUnits` states it too), so a retry's own cursor is admitted.
const RETRY_KEYS: usize = octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS;

/// What one of a units row's retries asks again ([`UnitsOutcome::offer_retry`]).
pub struct Retry {
    /// The keys of the units left unanswered, in page order.
    pub keys: Vec<String>,
    /// Additional requests allowed for these units, excluding prior pages.
    pub ceiling: u64,
}

/// What the provider is sent of `unit` when a request holds it alone, with
/// the row's task `context`; a unit with a target scopes every question to
/// it. `None`: withheld.
fn sent_state<'a>(unit: &'a Unit, context: Option<&str>) -> Option<std::borrow::Cow<'a, Value>> {
    let state = super::rows::contextual_state(unit.state.as_ref()?, context);
    Some(if unit.scoped {
        std::borrow::Cow::Owned(super::rows::scoped(state))
    } else {
        state
    })
}

/// What each unit sends of itself and alone (`None`: withheld, nothing is
/// sent).
fn sent_units<'a>(units: &'a [Unit], row: &Row) -> Vec<Option<crate::selection::judge::Unit<'a>>> {
    units
        .iter()
        .map(|unit| {
            Some(crate::selection::judge::Unit {
                state: unit.state.as_ref()?,
                alone: sent_state(unit, row.context.as_deref())?.into_owned(),
            })
        })
        .collect()
}

fn unit_call<'a>(
    row: &'a Row,
    sent: &'a [Option<crate::selection::judge::Unit<'a>>],
) -> UnitCall<'a> {
    UnitCall {
        units: sent,
        questions: &row.questions,
        context: row.context.as_deref(),
        model: row.model.as_deref(),
        long_context: row.long_context,
        cap: None,
        isolate: row.per_hit,
    }
}

/// The plan a units row is admitted by: its first round, its bound, and the
/// input tokens it costs at most, `extra_tokens` (a prompt learned first)
/// included.
fn admission_plan(
    evaluator: &Evaluator,
    row: &Row,
    plan: &crate::selection::judge::Plan,
    units: usize,
    extra_tokens: u64,
) -> super::admission::Plan {
    super::admission::Plan {
        first: u64::try_from(plan.requests).unwrap_or(u64::MAX),
        at_most: plan.requests_at_most,
        bounded: true,
        units,
        tokens: plan.input_tokens_at_most.saturating_add(extra_tokens),
        window: Some(evaluator.request_window(row.long_context == Some(true))),
        basis: Some(evaluator.plan_basis(row.model.as_deref(), row.long_context)),
    }
}

/// What a units row over the rows of one tool page would plan, priced as
/// the live row prices it but with no request sent, not even the one that
/// learns the prompt.
pub(super) fn preview_page(
    evaluator: &Evaluator,
    row: &Row,
    data: &Value,
    query: &Value,
    selection: &mut Map<String, Value>,
) -> reply::Price {
    let units = page_units(data, query);
    selection.insert("units".into(), json!(units.len()));
    let bare = units
        .iter()
        .filter(|unit| {
            unit.scoped
                && unit
                    .state
                    .as_ref()
                    .is_some_and(|state| state.get("lines").is_none())
        })
        .count();
    if bare > 0 {
        selection.insert("hitsWithoutContext".into(), json!(bare));
    }
    if row.details {
        let states = units
            .iter()
            .map(|unit| unit.state.as_ref())
            .collect::<Vec<_>>();
        selection.insert("captured".into(), json!(states));
    }
    price_units(evaluator, row, units)
}

/// [`preview_page`] for the items of a `content` array.
pub(super) fn preview_items_price(
    evaluator: &Evaluator,
    row: &Row,
    items: &[Value],
) -> reply::Price {
    price_units(evaluator, row, item_units(items))
}

/// Error when a `collapse` source contains no lines to judge.
pub(super) fn empty_kinds_error() -> ClassificationError {
    ClassificationError::new(
        ErrorCode::ClassificationContextEmpty,
        "The source holds no line to judge; nothing was sent.",
        "Check the path and the ranges.",
    )
}

/// [`preview_page`] for the collapsed line kinds of a whole file or text.
pub(super) fn preview_kinds_price(
    evaluator: &Evaluator,
    row: &Row,
    kinds: Vec<super::kinds::Kind>,
) -> reply::Price {
    let units = kinds
        .into_iter()
        .map(|kind| Unit {
            key: kind.line.to_string(),
            state: Some(kind.state),
            scoped: false,
        })
        .collect();
    price_units(evaluator, row, units)
}

fn price_units(evaluator: &Evaluator, row: &Row, mut units: Vec<Unit>) -> reply::Price {
    distinct(&mut units);
    let named = u64::try_from(units.len()).unwrap_or(u64::MAX);
    let sent = sent_units(&units, row);
    let plan = evaluator.plan_units(&unit_call(row, &sent));
    let planned = admission_plan(evaluator, row, &plan, sent.iter().flatten().count(), 0);
    match super::admission::admit(row.budget(), planned, named, evaluator.retry_room()) {
        Ok(admitted) => admitted.price,
        Err(over) => over.price,
    }
}

/// A stop of the call, not a failure of the unit: the same call judges it.
fn stopped(error: &ClassificationError) -> bool {
    matches!(error.code, ErrorCode::Timeout | ErrorCode::Cancelled)
}

/// What one provider request cost, and whose request it was. Identical
/// requests (here or in a sibling row) hold the same answers and tokens, so
/// the call settles which one carries the spend.
pub struct UnitSpend {
    pub identity: Option<Identity>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub calls: u64,
    pub request_ids: Vec<String>,
    /// How long ago the identical evaluation this request's answer was reused
    /// from was made; `None` for a request that went to the provider.
    pub reused_after: Option<std::time::Duration>,
}

/// A units row: its data (the spend is stated by [`UnitsOutcome::finish`]),
/// each request's spend, and how many the window refused before a split
/// answered their units.
pub struct UnitsOutcome {
    pub output: Value,
    pub spends: Vec<UnitSpend>,
    pub refused: u64,
    reads: reads::HitReads,
    /// What the row's requests were planned at.
    pub price: reply::Price,
    /// The units left unanswered, which `next.retry` (then `next.retry2`,
    /// …, [`RETRY_KEYS`] units each) asks again.
    pub retries: Vec<Retry>,
    walk_spend: Option<WalkSpend>,
}

#[derive(Clone, Copy)]
struct WalkSpend {
    page: u64,
    total: u64,
}

impl UnitsOutcome {
    /// Offers the units left unanswered again, priced: in a runtime that
    /// keeps saved work, `next.retry` is the same row over only those units
    /// (`retryUnits`, which only an issued call carries) with `maxRequests`
    /// covering prior pages plus their ceiling. With no saved state the
    /// related retry is the whole row. Both disclose the new bill alone.
    pub(super) fn offer_retry(&mut self, row: &Row, can_resume: bool) {
        let Some(query) = row.query.as_object().filter(|_| !self.retries.is_empty()) else {
            return;
        };
        let count = self
            .retries
            .iter()
            .map(|retry| retry.keys.len())
            .sum::<usize>();
        let units = octocode_engine::text::counted(
            u64::try_from(count).unwrap_or(u64::MAX),
            "unit",
            "units",
        );
        let valid = |call: &Value| {
            octocode_runtime_base::contracts::validate_built_query(
                ToolId::Clasify.as_str(),
                call.clone(),
            )
            .is_ok()
        };
        // Row::budget subtracts the walk carried by the cloned query.
        let maximum = |ceiling: u64| json!(row.walk_requests.saturating_add(ceiling));
        if !can_resume {
            let Some(ceiling) = self.price.ceiling else {
                return;
            };
            let mut query = query.clone();
            query.remove(super::rows::RETRY_UNITS);
            query.insert("maxRequests".into(), maximum(ceiling));
            let call = Value::Object(query);
            if !valid(&call) {
                return;
            }
            let call = octocode_runtime_base::response::result::Continuation::related(
                ToolId::Clasify,
                call,
            );
            // The retry is the rest of what was asked, and the sentence limits
            // trust in the answers given: a required call and a warning, which
            // an answered row keeps.
            octocode_runtime_base::response::result::attach_related(
                &mut self.output,
                call.required().build(),
            );
            let cost = octocode_engine::text::counted(ceiling, "request", "requests");
            octocode_runtime_base::response::paging::push_warnings(
                &mut self.output,
                [format!(
                    "{units} left unanswered. Without saved work the related retry asks every unit again (billed, at most {cost})."
                )],
            );
            return;
        }
        let mut calls = Map::new();
        let mut total = 0_u64;
        for retry in &self.retries {
            let mut query = query.clone();
            query.insert(super::rows::RETRY_UNITS.into(), json!(retry.keys));
            query.insert("maxRequests".into(), maximum(retry.ceiling));
            let call = Value::Object(query);
            if !valid(&call) {
                return;
            }
            let name = match calls.len() {
                0 => "retry".to_owned(),
                at => format!("retry{}", at + 1),
            };
            let call = octocode_runtime_base::response::result::Continuation::continued(
                ToolId::Clasify,
                call,
            );
            calls.insert(name, call.build());
            total = total.saturating_add(retry.ceiling);
        }
        let which = match calls.len() {
            1 => "next.retry asks only them again".to_owned(),
            parts => format!(
                "next.retry through next.retry{parts} ask only them again, up to {RETRY_KEYS} units each"
            ),
        };
        octocode_runtime_base::response::result::attach_calls(
            &mut self.output,
            Value::Object(calls),
        );
        let cost = octocode_engine::text::counted(total, "request", "requests");
        octocode_runtime_base::response::paging::push_warnings(
            &mut self.output,
            [format!(
                "{units} left unanswered. {which} (billed, at most {cost})."
            )],
        );
    }

    /// The row's data with its usage: the spend that stayed with its
    /// requests, summed once.
    pub(super) fn finish(self) -> Value {
        let mut output = self.output;
        let sum = |count: fn(&UnitSpend) -> u64| {
            self.spends
                .iter()
                .fold(0_u64, |sum, spend| sum.saturating_add(count(spend)))
        };
        let calls = sum(|spend| spend.calls);
        let mut request_ids = Vec::new();
        for id in self
            .spends
            .iter()
            .filter(|spend| spend.calls > 0)
            .flat_map(|spend| spend.request_ids.iter())
        {
            if !request_ids.contains(id) {
                request_ids.push(id.clone());
            }
        }
        output["usage"] = reply::evaluation_usage(
            sum(|spend| spend.input_tokens),
            sum(|spend| spend.output_tokens),
            calls,
            self.refused.min(calls),
            &request_ids,
        );
        let sent = self.walk_spend.map_or(calls, |spend| spend.page);
        reply::disclose_reuse(
            &mut output,
            self.spends.iter().filter_map(|spend| spend.reused_after),
        );
        reply::priced_with_sends(&mut output, Some(self.price), sent);
        if let Some(spend) = self.walk_spend {
            // A walk that sent nothing yet states no walk total.
            if spend.total > 0 {
                output["usage"]["walkCalls"] = json!(spend.total);
            }
            if spend.page != calls {
                let sent = octocode_engine::text::counted(spend.page, "request", "requests");
                let attributed = octocode_engine::text::counted(calls, "request", "requests");
                octocode_runtime_base::response::paging::push_warnings(
                    &mut output,
                    [format!(
                        "This source walk sent {sent} on this page. After sharing requests across the batch, usage.calls attributes {attributed} to this row."
                    )],
                );
            }
        }
        output
    }
}

/// One answer as a cell: an answered one is its answer, an unassessed one
/// (the call's time ended) and an error keep their status.
fn cell(answer: Result<Value, ClassificationError>) -> Value {
    match answer {
        Ok(mut answer) => {
            if let Some(fields) = answer.as_object_mut() {
                fields.remove("type");
                fields.remove("legend");
            }
            answer
        }
        Err(error) if stopped(&error) => {
            json!({"status":"unassessed","reason":error.message})
        }
        Err(error) => {
            json!({"status":"error","error":{"errorCode":error.code,"error":error.message}})
        }
    }
}

fn shape(row: &Row, units: Vec<Unit>, judged: UnitAnswers) -> UnitsOutcome {
    let total = units.len();
    let (mut answered, mut quiet, mut failed, mut unassessed, mut withheld) = (0, 0, 0, 0, 0);
    // Each shown unit's key, cells and, for a search hit or a hunk, its read.
    let mut shown = Vec::new();
    let mut reads = reads::HitReads::default();
    let any_noul = row
        .questions
        .iter()
        .any(|question| question["type"] == "noul");
    for (unit, answers) in units.into_iter().zip(judged.answers) {
        let Some(answers) = answers else {
            withheld += 1;
            continue;
        };
        let cells = row
            .keys
            .iter()
            .cloned()
            .zip(answers.into_iter().map(cell))
            .collect::<Map<_, _>>();
        let status = |status: &str| cells.values().any(|cell| cell["status"] == status);
        if status("error") {
            failed += 1;
        } else if status("unassessed") {
            unassessed += 1;
        } else {
            answered += 1;
        }
        let cells = Value::Object(cells);
        quiet += usize::from(is_quiet(&cells));
        let hit = unit
            .scoped
            .then(|| unit.state.as_ref().and_then(reads::hit_span))
            .flatten();
        let hunk = (!unit.scoped)
            .then(|| unit.state.as_ref().and_then(reads::hunk_of))
            .flatten();
        shown.push((unit.key, cells, hit, hunk));
    }
    // Highest yes first; units with no noul answer keep page order.
    shown.sort_by(|a, b| top_noul(&b.1).total_cmp(&top_noul(&a.1)));
    // A search hit sits under its file, by line; files list in the order of
    // their best hit.
    let mut files = Map::new();
    let mut others = Map::new();
    for (key, cells, hit, hunk) in shown {
        if let Some(hunk) = hunk {
            reads.record_hunk(hunk, &cells, any_noul);
        }
        let path = hit.as_ref().map(|span| span.path.as_str());
        let line = path.and_then(|path| {
            key.strip_prefix(path)?
                .strip_prefix(':')
                .filter(|line| line_key(line))
        });
        match (hit, line) {
            (Some(span), Some(line)) => {
                let lines = files.entry(span.path.clone()).or_insert_with(|| json!({}));
                reads.record(span, &cells, any_noul);
                lines[line] = cells;
            }
            _ => {
                others.insert(key, cells);
            }
        }
    }
    let mut coverage = json!({"totalUnits":total,"answered":answered});
    for (field, count) in [
        ("quiet", quiet),
        ("error", failed),
        ("unassessed", unassessed),
        ("withheld", withheld),
    ] {
        if count > 0 {
            coverage[field] = json!(count);
        }
    }
    let mut output = json!({});
    if !files.is_empty() {
        output["files"] = Value::Object(files);
    }
    if !others.is_empty() || output.get("files").is_none() {
        output["units"] = Value::Object(others);
    }
    output["coverage"] = coverage;
    output["usage"] = Value::Null;
    if let Some(model) = judged.model {
        output["model"] = json!(model);
    }
    let spends = judged
        .spends
        .into_iter()
        .map(|spend| UnitSpend {
            identity: spend.identity,
            input_tokens: spend.input_tokens,
            output_tokens: spend.output_tokens,
            calls: spend.calls,
            request_ids: spend.request_ids,
            reused_after: spend.reused_after,
        })
        .collect();
    UnitsOutcome {
        output,
        spends,
        refused: judged.refused,
        reads,
        price: reply::Price {
            planned: 0,
            ceiling: Some(0),
            room: 0,
            tokens: Some(0),
        },
        retries: Vec::new(),
        walk_spend: None,
    }
}

#[cfg(test)]
pub(in crate::clasify) mod tests;

/// Offers `next.details` on a tool-rows page whose summary left something
/// (beyond the answering `model`) out of `full`: the page as judged rides the cursor and is replayed
/// without a request, so reading the quiet scores' details again bills
/// nothing.
pub(super) fn offer_saved_details(row: &Row, data: &mut Value, full: Value) {
    // The answering `model` is all a replay would add to a page whose
    // answers are a bare value each (a `noul`): nothing to read again.
    let mut whole = full.clone();
    if let Some(fields) = whole.as_object_mut() {
        fields.shift_remove("model");
    }
    if !offers_saved_details(row, &full) || *data == whole {
        return;
    }
    let Some(mut query) = row.query.as_object().cloned() else {
        return;
    };
    let mut page = full;
    if let Some(next) = page.as_object_mut().and_then(|page| page.remove("next")) {
        // Its walk's own next page stays: the replay pages on as details.
        if let Some(walk) = next.as_object().filter(|next| !next.is_empty()) {
            let mut kept = walk.clone();
            kept.remove(ClasifyChannel::Details.key());
            if !kept.is_empty() {
                page["next"] = Value::Object(kept);
            }
        }
    }
    query.insert("view".into(), json!("details"));
    query.insert("savedPage".into(), page);
    let call = octocode_runtime_base::response::result::Continuation::continued(
        ToolId::Clasify,
        Value::Object(query),
    );
    octocode_runtime_base::response::result::insert_next(
        &mut data["next"],
        ClasifyChannel::Details,
        call,
    );
}

/// Whether a tool-rows page judged for `row` can ride a details cursor: a
/// source walk's first reading of a page that holds units and no error.
pub(super) fn offers_saved_details(row: &Row, full: &Value) -> bool {
    row.saved_page.is_none()
        && row.query.get("source").is_some()
        && (full.get("units").is_some() || full.get("files").is_some())
        && full.get("errorCode").is_none()
}

/// The page `savedPage` carries, replayed: the judged page as it was, its own
/// details offer dropped; it sends nothing, so its `usage.calls` is 0 (the
/// walk's total stays in `walkCalls`).
pub(super) fn saved_details(saved: &Value) -> Value {
    let mut page = saved.clone();
    if let Some(page) = page.as_object_mut() {
        page.shift_remove("hints");
        if let Some(Value::Object(usage)) = page.get_mut("usage") {
            usage.insert("calls".into(), json!(0));
        }
    }
    page
}
