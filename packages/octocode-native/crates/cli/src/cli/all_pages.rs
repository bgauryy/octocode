//! `--all-pages`: run the call, then send each reply's top-level `next` to
//! its tool until a reply has none, and print one reply whose `results` are
//! the pages' rows joined once ([`join::Joiner`]): rows of one `index` in
//! order, `rowPart` pieces as one row (from the piece a cursor opened it at,
//! the pieces before named as not read), each page's `shared.data` applied
//! to its own rows and stated nowhere else, and every page's envelope
//! `warnings` each once. Row `next.*` calls stay in their rows. A row
//! failure does not strand its siblings. A failed envelope ends the walk
//! with the rows read so far and the envelope's error and `next`.
mod join;

use super::OutputMode;
use super::interrupt::Answered;
use super::output::Printed;
use super::start_failed;
use super::tool_call::{answer, in_process_runtime};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::exit::ExitClass;
use serde_json::{Map, Value};
use std::collections::HashSet;

/// Walk every page of one call (using the workspace's warm server for read-only
/// tools when available, otherwise lazily starting an in-process runtime) and
/// print the joined reply.
pub(super) async fn run(tool: &str, input: Value, mode: OutputMode) -> u8 {
    let mut loaded = None;
    #[cfg(unix)]
    let remote = ToolId::from_name(tool)
        .is_some_and(super::serve::runs_on_server)
        .then(|| super::serve::Remote::resolve_cli(&mut loaded, mode.json))
        .flatten();
    let mut in_process: Option<octocode_native::runtime::ToolRuntime> = None;
    let code = walk(
        #[cfg(unix)]
        remote.as_ref(),
        &mut loaded,
        &mut in_process,
        tool,
        input,
        mode,
    )
    .await;
    if let Some(runtime) = in_process {
        runtime.close().await;
    }
    code
}

async fn walk(
    #[cfg(unix)] remote: Option<&super::serve::Remote>,
    loaded: &mut Option<octocode_runtime_base::config::ConfigInput>,
    in_process: &mut Option<octocode_native::runtime::ToolRuntime>,
    tool: &str,
    input: Value,
    mode: OutputMode,
) -> u8 {
    // The request the rows answer: as sent, or for a walk that starts at a
    // cursor, the request it continued (each row's own query at its index),
    // so the joined rows print in its line format as one page of it does.
    let mut query = input.clone();
    let mut pages: Vec<Value> = Vec::new();
    let mut seen = HashSet::new();
    let mut call_input = input;
    let mut first_page = true;
    loop {
        if !seen.insert(call_input.to_string()) {
            return refused(
                tool,
                &pages,
                &query,
                mode,
                "a continuation repeated; the evidence is incomplete",
            );
        }
        let warn_now = first_page && !mode.json;
        first_page = false;
        #[cfg(unix)]
        let warm_answer = if let Some(remote) = remote {
            remote
                .call_cli(tool, &call_input, true.into(), warn_now)
                .await
        } else {
            let _ = warn_now;
            None
        };
        #[cfg(not(unix))]
        let warm_answer: Option<Answered> = {
            let _ = warn_now;
            None
        };
        let answered = match warm_answer {
            Some(answered) => answered,
            None => {
                if in_process.is_none() {
                    match in_process_runtime(loaded.take()) {
                        Ok(runtime) => *in_process = Some(runtime),
                        Err(error) => return start_failed(&error, mode),
                    }
                }
                let Some(runtime) = in_process.as_ref() else {
                    return 5;
                };
                answer(runtime, tool, call_input.clone(), true.into()).await
            }
        };
        let printed = match answered {
            Answered::Printed(printed) => *printed,
            Answered::Exit(code) => return code,
        };
        let Ok(page) = serde_json::from_str::<Value>(&printed.body) else {
            return printed.print();
        };
        if pages.is_empty()
            && let Some(continued) = &printed.continued
        {
            query.clone_from(continued);
        }
        // A nonzero exit can belong to just one row of a batch. The
        // top-level cursor still owns the unread results of the others.
        if page.get("results").and_then(Value::as_array).is_none() {
            // The first page prints as it came; a later one ends the walk with
            // the rows joined so far beside its error and its `next`.
            if pages.is_empty() {
                return printed.print();
            }
            pages.push(page);
            return print_joined(tool, &pages, &query, printed.exit, mode);
        }
        pages.push(page);
        let Some(next) = pages
            .last()
            .and_then(|p| p.get("next"))
            .filter(|next| !next.is_null())
        else {
            break;
        };
        let Some(next_input) = display_input(tool, next) else {
            return refused(
                tool,
                &pages,
                &query,
                mode,
                "expected a cursor for the same tool",
            );
        };
        call_input = next_input.clone();
    }
    print_joined(tool, &pages, &query, 0, mode)
}

/// Only a same-tool display cursor may advance an automatic walk.
/// Branches that start another request require a separate caller decision.
fn display_input<'a>(tool: &str, next: &'a Value) -> Option<&'a Value> {
    let input = next.get("input")?;
    (next.get("tool")?.as_str()? == tool
        && input.as_object()?.len() == 1
        && !input.get("cursor")?.as_str()?.is_empty())
    .then_some(input)
}

/// The pages of one walk as one reply: the first page's envelope without
/// its `next`, `expiresAt` and `replayed`, and every page's rows joined.
/// A later page that failed keeps its error fields and `next` in the reply.
pub(super) fn join_pages(tool: &str, pages: &[Value]) -> Result<Value, String> {
    let id = ToolId::from_name(tool).ok_or_else(|| format!("unknown tool {tool}"))?;
    let mut joiner = join::Joiner::new(id);
    let mut failure: Option<&Value> = None;
    for (at, page) in pages.iter().enumerate() {
        let Some(rows) = page.get("results").and_then(Value::as_array) else {
            failure = Some(page);
            break;
        };
        let shared = page.pointer("/shared/data");
        for row in rows {
            let row = match (shared, row.get("data")) {
                (Some(shared), Some(data)) => {
                    let mut row = row.clone();
                    row["data"] = join::with_shared(shared, Some(data.clone()));
                    row
                }
                _ => row.clone(),
            };
            // The walk's first page may open a split row at any piece.
            joiner.add(row, at == 0)?;
        }
    }
    let opened_inside = joiner.opened_inside().to_vec();
    let first = pages
        .first()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut reply: Map<String, Value> = first
        .into_iter()
        .filter(|(key, _)| !matches!(key.as_str(), "results" | "next" | "expiresAt" | "replayed"))
        .collect();
    // Each page's `shared.data` is in that page's rows already.
    if let Some(Value::Object(shared)) = reply.get_mut("shared") {
        shared.remove("data");
        if shared.is_empty() {
            reply.remove("shared");
        }
    }
    let rows = if failure.is_some() {
        joiner.rows()
    } else {
        joiner.finish()?
    };
    reply.insert("results".to_owned(), Value::Array(rows));
    reply.insert("pages".to_owned(), Value::from(pages.len()));
    // Every page's own envelope warnings, each once: a warning a later
    // page's rows share stands on that page's envelope alone. Then, a row the
    // walk opened inside says the pieces before were not read.
    let mut warnings: Vec<Value> = Vec::new();
    for warning in pages
        .iter()
        .filter_map(|page| page.get("warnings")?.as_array())
        .flatten()
        .cloned()
        .chain(opened_inside.into_iter().map(Value::from))
    {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }
    if !warnings.is_empty() {
        reply.insert("warnings".to_owned(), Value::Array(warnings));
    }
    if let Some(failed) = failure.and_then(Value::as_object) {
        for (key, value) in failed {
            if !matches!(key.as_str(), "results" | "warnings") {
                reply.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(Value::Object(reply))
}

fn print_joined(tool: &str, pages: &[Value], query: &Value, exit: u8, mode: OutputMode) -> u8 {
    match join_pages(tool, pages) {
        Ok(reply) => {
            let exit = match reply["results"].as_array() {
                Some(rows) if exit == 0 && rows.is_empty() => 1,
                Some(rows) if exit == 0 => super::exit_code(ExitClass::from_rows(rows)),
                _ => exit,
            };
            Printed::reply(tool, &reply, exit, mode.json, query, None, || {
                reply.to_string()
            })
            .print()
        }
        Err(message) => refused(tool, pages, query, mode, &message),
    }
}

/// A walk that cannot rebuild its evidence: the rows read so far and why.
fn refused(tool: &str, pages: &[Value], query: &Value, mode: OutputMode, why: &str) -> u8 {
    let mut reply = Map::new();
    reply.insert(
        "error".to_owned(),
        Value::from(format!("--all-pages stopped: {why}")),
    );
    reply.insert("errorCode".to_owned(), Value::from("allPagesIncomplete"));
    reply.insert("pages".to_owned(), Value::from(pages.len()));
    if let Some(next) = pages.last().and_then(|page| page.get("next")) {
        reply.insert("next".to_owned(), next.clone());
    }
    let reply = Value::Object(reply);
    Printed::reply(tool, &reply, 1, mode.json, query, None, || {
        reply.to_string()
    })
    .print()
}

#[cfg(test)]
mod tests;
