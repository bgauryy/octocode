//! A workflow run read (`operation: "workflowRun"`): the run's summary, one
//! page of its jobs (latest attempt) with their steps, and each failed job's
//! log tail; with `jobId`, one job's log, a window at a time.
//!
//! Logs page tail-first: the first window ends at the log's end (where a
//! failure is reported), and `next.log` reads the window before it. A
//! window starts at a line when one fits it; every window is cut from the
//! redacted text, so walking every window rebuilds the log once.
use super::source::Source;
use super::text::paginate_text;
use super::window::log_window;
use super::{HistoryItemRequest, SCAN_PATH, validation};
use crate::gh_shared::workflow_run::summary;
use octocode_contract_types::{GhGetHistoryItemQuery, GhGetHistoryItemQueryWorkflowRun};
use octocode_github::{ProviderError, RequestContext};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::{Continuation, ToolData};
use serde_json::{Map, Value, json};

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
        let log = read_log(source, q, job.get(), context).await?;
        let end = q
            .offset
            .map_or(log.chars().count(), octocode_engine::num::saturating_usize);
        let mut data = json!({"runId": q.run_id.get(), "jobId": job.get()});
        place_window(&mut data, q, job.get(), &log, end, budget);
        return Ok(ToolData::from(data));
    }
    let run = source
        .workflow_run(owner, repo, q.run_id.get(), context)
        .await?;
    let mut data = summary(&run, owner, repo);
    jobs(source, query, q, &mut data, budget, context).await?;
    Ok(ToolData::from(data))
}

/// One page of the run's jobs, each with its steps; each failed job with
/// its log's last window and the walk to the rest.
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
        .min(octocode_github::MAX_PER_PAGE);
    let listed = source
        .workflow_jobs(
            (q.owner.as_str(), q.repo.as_str()),
            q.run_id.get(),
            page,
            per,
            context,
        )
        .await?;
    let failing = |job: &Value| {
        job.get("conclusion")
            .and_then(Value::as_str)
            .is_some_and(|conclusion| FAILED.contains(&conclusion))
    };
    // The failed jobs share the row's log window evenly; their logs are
    // read together.
    let share = budget
        / listed
            .items
            .iter()
            .filter(|job| failing(job))
            .count()
            .max(1);
    let logs = futures_util::future::join_all(listed.items.iter().map(|job| async move {
        match job.get("id").and_then(Value::as_u64) {
            Some(id) if failing(job) => Some((id, read_log(source, q, id, context).await)),
            _ => None,
        }
    }))
    .await;
    let mut rows = Vec::with_capacity(listed.items.len());
    let mut warnings = Vec::new();
    for (job, log) in listed.items.iter().zip(logs) {
        let mut row = job_row(job);
        match log {
            Some((id, Ok(log))) => {
                let end = log.chars().count();
                place_window(&mut row, q, id, &log, end, share);
            }
            Some((id, Err(error))) => warnings.push(format!(
                "The log of failed job {id} could not be read: {}.",
                octocode_runtime_base::security::quoted(&error.message)
            )),
            None => {}
        }
        rows.push(row);
    }
    let total = listed.total_count.unwrap_or(rows.len());
    data["jobCount"] = json!(total);
    data["jobs"] = Value::Array(rows);
    if !warnings.is_empty() {
        data["warnings"] = json!(warnings);
    }
    if listed.has_more || page > 1 {
        data["pagination"] = octocode_runtime_base::response::pages::PageFacts::open(
            octocode_runtime_base::response::pages::PageFacts::start_of(page, per),
            listed.items.len(),
            listed.has_more,
        )
        .with_total(total)
        .to_value();
    }
    if listed.has_more {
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

/// A job's whole log text, redacted as provider text before any window is
/// cut from it.
async fn read_log(
    source: &Source<'_>,
    q: &GhGetHistoryItemQueryWorkflowRun,
    job: u64,
    context: &RequestContext,
) -> Result<String, ProviderError> {
    let bytes = source
        .job_log(q.owner.as_str(), q.repo.as_str(), job, context)
        .await?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    source.redact(&mut text, SCAN_PATH)?;
    Ok(text)
}

/// The window of `log` that ends at char `end`, at most `budget` chars,
/// starting at a line when a line start falls inside it; on `row` as `log`
/// with its `sectionPagination.log`, and, when text before it remains, the
/// `next.log` call that reads the window before it.
fn place_window(
    row: &mut Value,
    q: &GhGetHistoryItemQueryWorkflowRun,
    job: u64,
    log: &str,
    end: usize,
    budget: usize,
) {
    let total = log.chars().count();
    let end = end.min(total);
    let start = window_start(log, end, budget.max(1));
    let (text, page) = paginate_text(log, Some(start), Some(end - start));
    row["log"] = json!(text);
    row["sectionPagination"]["log"] = page;
    if start > 0 {
        let call = Continuation::continued(
            ToolId::GhGetHistoryItem,
            json!({
                "operation": "workflowRun",
                "owner": q.owner.as_str(),
                "repo": q.repo.as_str(),
                "runId": q.run_id.get(),
                "jobId": job,
                "offset": start,
            }),
        );
        octocode_runtime_base::response::collection::relocate_walk(
            row,
            ToolId::GhGetHistoryItem,
            "log",
            call.build(),
        );
    }
}

/// Where the window ending at char `end` starts: the first line start at or
/// after `end - budget`, or `end - budget` itself when no line starts in
/// that span (one line longer than the window).
pub(super) fn window_start(log: &str, end: usize, budget: usize) -> usize {
    let earliest = end.saturating_sub(budget);
    if earliest == 0 {
        return 0;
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
