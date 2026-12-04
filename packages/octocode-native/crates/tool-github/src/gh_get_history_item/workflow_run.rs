//! A workflow run read (`operation: "workflowRun"`): the run's summary, one
//! page of its jobs (latest attempt), failed jobs first, with their steps,
//! and each failed job's log window at its failure; with `jobId`, one job's
//! log, a window at a time.
//!
//! A log is read by byte range from its end and shown without its line
//! timestamps and ANSI escapes ([`log`]). Its first window ends at the
//! failure; a job read's own walk (`next.nextPage`) reads the windows before
//! it, then those after it, so walking every window reads each shown char
//! once. On a run read, a failed job's `next.log` is that job's read.
use super::source::Source;
use super::text::paginate_text;
use super::window::log_window;
use super::{HistoryItemRequest, validation};
use crate::gh_shared::workflow_run::summary;
use octocode_contract_types::{GhGetHistoryItemQuery, GhGetHistoryItemQueryWorkflowRun};
use octocode_github::{ProviderError, RequestContext};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::{Continuation, ToolData};
use serde_json::{Map, Value, json};

mod log;
#[cfg(test)]
mod tests;

/// Job conclusions whose log a run read shows: the job did not succeed by
/// its own steps.
const FAILED: [&str; 2] = ["failure", "timed_out"];

/// A run read: the summary and its jobs page, or one job's log window.
pub(super) async fn workflow_run(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Result<ToolData, ProviderError> {
    let GhGetHistoryItemQuery::WorkflowRun(q) = &query.query else {
        return Err(validation("operation workflowRun reads a workflow run"));
    };
    let (owner, repo) = (q.owner.as_str(), q.repo.as_str());
    let budget = log_window(query.auto_page_chars);
    // A job's log names its job: the run's summary is the run read's, not
    // restated on every window of the log.
    if let Some(job) = q.job_id {
        let job = job.get();
        let log = log::read(source, (owner, repo), job, context).await?;
        let offset = q.offset.map(octocode_engine::num::saturating_usize);
        let mut data = json!({"runId": q.run_id.get(), "jobId": job});
        if let Some(offset) = place_window(&mut data, &log.shown, offset, budget) {
            octocode_runtime_base::response::collection::insert_row_walk(
                &mut data,
                ToolId::GhGetHistoryItem,
                Continuation::continued(ToolId::GhGetHistoryItem, log_read(q, job, offset)),
            );
        }
        disclose(&mut data, &[(job, &log)], context);
        return Ok(ToolData::from(data));
    }
    let run = source
        .workflow_run(owner, repo, q.run_id.get(), context)
        .await?;
    let mut data = summary(&run, owner, repo);
    jobs(source, query, q, &mut data, budget, context).await?;
    Ok(ToolData::from(data))
}

/// The job read that shows `job`'s log window ending at `offset`.
fn log_read(q: &GhGetHistoryItemQueryWorkflowRun, job: u64, offset: usize) -> Value {
    json!({
        "operation": "workflowRun",
        "owner": q.owner.as_str(),
        "repo": q.repo.as_str(),
        "runId": q.run_id.get(),
        "jobId": job,
        "offset": offset,
    })
}

/// What the logs a row shows leave out, stated once: the view's rule, and
/// each log whose head is past the body limit, which makes the row partial.
fn disclose(data: &mut Value, logs: &[(u64, &log::LogText)], context: &RequestContext) {
    if logs.is_empty() {
        return;
    }
    let limit = context.budget.max_body_bytes;
    let unread = logs
        .iter()
        .filter_map(|(job, log)| log.unread_warning(*job, limit))
        .collect::<Vec<_>>();
    octocode_runtime_base::response::paging::push_warnings(data, [log::VIEW_NOTE.to_owned()]);
    if !unread.is_empty() {
        octocode_runtime_base::response::paging::mark_partial(
            data,
            octocode_runtime_base::response::paging::PartialReason::FileTooLarge,
            &unread,
        );
    }
}

/// Whether `job` did not succeed by its own steps: it failed or timed out,
/// or it was cancelled after a step failed.
fn failing(job: &Value) -> bool {
    let conclusion = job.get("conclusion").and_then(Value::as_str);
    conclusion.is_some_and(|conclusion| FAILED.contains(&conclusion))
        || (conclusion == Some("cancelled")
            && job
                .get("steps")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|step| step.get("conclusion").and_then(Value::as_str) == Some("failure")))
}

/// Every job of the run's latest attempt, failed ones first, each group in
/// GitHub's order, and GitHub's count of them.
async fn all_jobs(
    source: &Source<'_>,
    q: &GhGetHistoryItemQueryWorkflowRun,
    context: &RequestContext,
) -> Result<(Vec<Value>, usize), ProviderError> {
    let per = octocode_github::MAX_PER_PAGE;
    let (mut listed, mut total, mut page) = (Vec::new(), None, 1);
    loop {
        let batch = source
            .workflow_jobs(
                (q.owner.as_str(), q.repo.as_str()),
                q.run_id.get(),
                page,
                per,
                context,
            )
            .await?;
        total = total.or(batch.total_count);
        let more = batch.has_more && !batch.items.is_empty();
        listed.extend(batch.items);
        if !more {
            break;
        }
        page += 1;
    }
    let (mut failed, rest): (Vec<_>, Vec<_>) = listed.into_iter().partition(failing);
    failed.extend(rest);
    let total = total.unwrap_or(failed.len()).max(failed.len());
    Ok((failed, total))
}

/// One page of the run's jobs, failed ones first, each with its steps; each
/// failed job with its log's window at the failure and the read of the rest.
async fn jobs(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    q: &GhGetHistoryItemQueryWorkflowRun,
    data: &mut Value,
    budget: usize,
    context: &RequestContext,
) -> Result<(), ProviderError> {
    let page = q
        .page
        .map_or(1, |page| octocode_engine::num::saturating_usize(page.get()));
    let per = q
        .page_size
        .map_or(octocode_github::MAX_PER_PAGE, |size| {
            octocode_engine::num::saturating_usize(size.get())
        })
        .clamp(1, octocode_github::MAX_PER_PAGE);
    let (all, total) = all_jobs(source, q, context).await?;
    let first = page.saturating_sub(1).saturating_mul(per);
    let shown = all.iter().skip(first).take(per).collect::<Vec<_>>();
    let has_more = first.saturating_add(shown.len()) < all.len();
    // The failed jobs share the row's log window evenly; their logs are
    // read together.
    let share = budget / shown.iter().filter(|job| failing(job)).count().max(1);
    let logs = futures_util::future::join_all(shown.iter().map(|job| async move {
        match job.get("id").and_then(Value::as_u64) {
            Some(id) if failing(job) => Some((
                id,
                log::read(source, (q.owner.as_str(), q.repo.as_str()), id, context).await,
            )),
            _ => None,
        }
    }))
    .await;
    let mut rows = Vec::with_capacity(shown.len());
    let mut warnings = Vec::new();
    let mut read = Vec::new();
    for (job, log) in shown.iter().zip(logs) {
        let mut row = job_row(job);
        match log {
            Some((id, Ok(log))) => {
                if let Some(offset) = place_window(&mut row, &log.shown, None, share) {
                    octocode_runtime_base::response::collection::relocate_walk(
                        &mut row,
                        ToolId::GhGetHistoryItem,
                        "log",
                        Continuation::continued(ToolId::GhGetHistoryItem, log_read(q, id, offset))
                            .build(),
                    );
                }
                read.push((id, log));
            }
            Some((id, Err(error))) => warnings.push(format!(
                "The log of failed job {id} could not be read: {}.",
                octocode_runtime_base::security::quoted(&error.message)
            )),
            None => {}
        }
        rows.push(row);
    }
    data["jobCount"] = json!(total);
    data["jobs"] = Value::Array(rows);
    if !warnings.is_empty() {
        data["warnings"] = json!(warnings);
    }
    let logs = read.iter().map(|(id, log)| (*id, log)).collect::<Vec<_>>();
    disclose(data, &logs, context);
    if has_more || page > 1 {
        data["pagination"] = octocode_runtime_base::response::pages::PageFacts::open(
            octocode_runtime_base::response::pages::PageFacts::start_of(page, per),
            shown.len(),
            has_more,
        )
        .with_total(total)
        .to_value();
    }
    if has_more {
        let mut next = query.public.clone();
        octocode_runtime_base::response::result::remove_nulls(&mut next);
        next["page"] = json!(page + 1);
        next["pageSize"] = json!(per);
        octocode_runtime_base::response::collection::insert_row_walk(
            data,
            ToolId::GhGetHistoryItem,
            Continuation::continued(ToolId::GhGetHistoryItem, next),
        );
    }
    Ok(())
}

/// A job as its row states it: identity, outcome, timing, and its steps as
/// `"<number> <conclusion or status> <seconds>s <name>"`.
fn job_row(job: &Value) -> Value {
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut row = Map::new();
    if let Some(id) = job.get("id").and_then(Value::as_u64) {
        row.insert("jobId".into(), json!(id));
    }
    for (key, from) in [
        ("name", "name"),
        ("status", "status"),
        ("conclusion", "conclusion"),
        ("startedAt", "started_at"),
        ("completedAt", "completed_at"),
    ] {
        if let Some(value) = text(job, from) {
            row.insert(key.into(), json!(value));
        }
    }
    let steps = job
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|step| {
            let outcome = text(step, "conclusion")
                .or_else(|| text(step, "status"))
                .unwrap_or_default();
            let seconds = seconds_between(
                text(step, "started_at").as_deref(),
                text(step, "completed_at").as_deref(),
            )
            .map(|seconds| format!(" {seconds}s"))
            .unwrap_or_default();
            format!(
                "{} {outcome}{seconds} {}",
                step.get("number").and_then(Value::as_u64).unwrap_or(0),
                text(step, "name").unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    if !steps.is_empty() {
        row.insert("steps".into(), json!(steps));
    }
    Value::Object(row)
}

/// Whole seconds from `start` to `end` (RFC 3339), when both are known.
fn seconds_between(start: Option<&str>, end: Option<&str>) -> Option<i64> {
    let start = octocode_runtime_base::civil_date::parse_rfc3339(start?)?.0;
    let end = octocode_runtime_base::civil_date::parse_rfc3339(end?)?.0;
    (end >= start).then_some(end - start)
}

/// The window of `shown` a read at `offset` shows ([`log::Walk::window`]),
/// at most `budget` chars, on `row` as `log` with its
/// `sectionPagination.log`; returns the offset that reads the next window.
fn place_window(
    row: &mut Value,
    shown: &str,
    offset: Option<usize>,
    budget: usize,
) -> Option<usize> {
    let window = log::Walk::of(shown).window(shown, offset, budget);
    let (text, page) = if window.end > window.start {
        paginate_text(shown, Some(window.start), Some(window.end - window.start))
    } else {
        // An empty window (an empty log) shows nothing.
        let (_, mut page) = paginate_text(shown, Some(window.start), Some(1));
        page["length"] = json!(0);
        (String::new(), page)
    };
    row["log"] = json!(text);
    row["sectionPagination"]["log"] = page;
    window.next
}

/// Where the window ending at char `end` starts, never before `floor`: the
/// first line start at or after `end - budget`, or `end - budget` itself when
/// no line starts in that span (one line longer than the window).
pub(super) fn window_start(log: &str, floor: usize, end: usize, budget: usize) -> usize {
    let earliest = end.saturating_sub(budget).max(floor);
    if earliest == floor {
        return floor;
    }
    let mut line_start = None;
    for (at, character) in log.chars().enumerate().skip(earliest.saturating_sub(1)) {
        if at >= end {
            break;
        }
        if character == '\n' && at + 1 >= earliest && at + 1 < end {
            line_start = Some(at + 1);
            break;
        }
    }
    line_start.unwrap_or(earliest)
}
