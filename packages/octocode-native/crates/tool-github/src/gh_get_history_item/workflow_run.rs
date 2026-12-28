//! A workflow run read (`operation: "workflowRun"`): the run's summary and
//! one page of its jobs (latest attempt), failed jobs first, with their
//! steps; with `jobId`, one job's log, a window at a time.
//!
//! A run read reads no log: a log is a download of up to megabytes from
//! another host, and fetching every failed job's up front made a cold run
//! read take 36 s instead of 12.8 s (2026-12-04). Each failed job's
//! `next.log` is that job's read instead, sent only when the caller wants
//! the log. A log is read by byte range from its end and shown without its
//! line timestamps and ANSI escapes ([`log`]). Its first window ends at the
//! failure; a job read's own walk (`next.nextPage`) reads the windows before
//! it, then those after it, so walking every window reads each shown char
//! once.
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

/// Job conclusions whose log a run read offers: the job did not succeed by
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
        // The log says nothing of its run; the job's own read names it. A
        // call without a token is refused its log, so it asks for nothing
        // more.
        let (log, named) = tokio::join!(log::read(source, (owner, repo), job, context), async {
            context.resolved_credential()?;
            source.workflow_job(owner, repo, job, context).await.ok()
        });
        let log = log?;
        let of = log::RunOf::of(q.run_id.get(), job, named.as_ref());
        let offset = q.offset.map(octocode_engine::num::saturating_usize);
        let mut data = json!({"runId": of.run, "jobId": job});
        if let Some(offset) = place_window(&mut data, &log.shown, offset, budget) {
            octocode_runtime_base::response::collection::insert_row_walk(
                &mut data,
                ToolId::GhGetHistoryItem,
                Continuation::continued(
                    ToolId::GhGetHistoryItem,
                    log_read(q, (of.run, job), Some(offset)),
                ),
            );
        }
        octocode_runtime_base::response::paging::push_warnings(&mut data, of.note);
        disclose(&mut data, &[(job, &log)], context);
        return Ok(ToolData::from(data));
    }
    let run = source
        .workflow_run(owner, repo, q.run_id.get(), context)
        .await?;
    let mut data = summary(&run, owner, repo);
    let cloud = octocode_github::Deployment::of_host(source.endpoint().credential_host())
        == octocode_github::Deployment::Cloud;
    let kept = log::Retention::of(&run, cloud, octocode_runtime_base::civil_date::unix_secs());
    jobs(source, query, q, &mut data, kept, context).await?;
    Ok(ToolData::from(data))
}

/// The job read that shows `job`'s log window ending at `offset`; without
/// one, the first window, which ends at the failure.
fn log_read(
    q: &GhGetHistoryItemQueryWorkflowRun,
    (run, job): (u64, u64),
    offset: Option<usize>,
) -> Value {
    let mut read = json!({
        "operation": "workflowRun",
        "owner": q.owner.as_str(),
        "repo": q.repo.as_str(),
        "runId": run,
        "jobId": job,
    });
    if let Some(offset) = offset {
        read["offset"] = json!(offset);
    }
    read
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

/// One page of a run's jobs, failed ones first.
struct JobPage {
    rows: Vec<Value>,
    total: usize,
    more: bool,
    /// A failed job of the page whose log is expired ([`log::Retention`]).
    expired: bool,
}

/// Failures are stable in provider order. Later failures can only push a
/// passing job farther back, so retain just the passing prefix that could
/// still reach this page. Never allocate from a caller-supplied offset.
async fn job_page(
    source: &Source<'_>,
    q: &GhGetHistoryItemQueryWorkflowRun,
    context: &RequestContext,
    (first, per): (usize, usize),
    kept: log::Retention,
) -> Result<JobPage, ProviderError> {
    let end = first.saturating_add(per);
    // GitHub serves a log to a token only: without one its read could only be
    // refused. The reply's anonymous notice says logs need a token.
    let logs = context.resolved_credential().is_some().then_some(q);
    let mut expired = false;
    let (mut rows, mut rest) = (Vec::new(), Vec::new());
    let (mut seen, mut failures) = (0usize, 0usize);
    let (mut total, mut page) = (None, 1);
    loop {
        let batch = source
            .workflow_jobs(
                (q.owner.as_str(), q.repo.as_str()),
                q.run_id.get(),
                page,
                octocode_github::MAX_PER_PAGE,
                context,
            )
            .await?;
        total = total.or(batch.total_count);
        let more = batch.has_more && !batch.items.is_empty();
        seen = seen.saturating_add(batch.items.len());
        for job in batch.items {
            if failures >= end {
                break;
            }
            if failing(&job) {
                if failures >= first {
                    let gone = logs.is_some() && kept.expired(&job);
                    expired |= gone;
                    rows.push(job_row(job, logs.filter(|_| !gone)));
                }
                failures += 1;
                // One new failure can displace only the last passing job.
                if rest.len() > end - failures {
                    rest.pop();
                }
            } else if rest.len() < end - failures {
                rest.push(job);
            }
        }
        if !more {
            break;
        }
        // Stop only when failures fill the requested window and the count agrees
        // with GitHub's next link. Otherwise finish the walk for the total.
        if failures == end
            && let Some(count) = total.filter(|count| *count > seen)
        {
            return Ok(JobPage {
                rows,
                total: count,
                more: true,
                expired,
            });
        }
        page += 1;
    }
    rows.extend(
        rest.into_iter()
            .skip(first.saturating_sub(failures))
            .map(|job| job_row(job, None)),
    );
    Ok(JobPage {
        rows,
        total: total.unwrap_or(seen).max(seen),
        more: seen > end,
        expired,
    })
}

/// One page of the run's jobs, failed ones first, each with its steps; with a
/// token, each failed job with the read of its log (`next.log`), sent only
/// when asked; a log GitHub no longer keeps is stated instead of offered.
async fn jobs(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    q: &GhGetHistoryItemQueryWorkflowRun,
    data: &mut Value,
    kept: log::Retention,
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
    let first = page.saturating_sub(1).saturating_mul(per);
    let JobPage {
        rows,
        total,
        more: has_more,
        expired,
    } = job_page(source, q, context, (first, per), kept).await?;
    let shown = rows.len();
    data["jobCount"] = json!(total);
    data["jobs"] = Value::Array(rows);
    if expired {
        octocode_runtime_base::response::paging::push_warnings(data, [kept.note()]);
    }
    if has_more || page > 1 {
        data["pagination"] = octocode_runtime_base::response::pages::PageFacts::open(
            octocode_runtime_base::response::pages::PageFacts::start_of(page, per),
            shown,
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
fn job_row(mut job: Value, failed: Option<&GhGetHistoryItemQueryWorkflowRun>) -> Value {
    fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
        value.get(key).and_then(Value::as_str)
    }
    let mut row = Map::new();
    let id = job.get("id").and_then(Value::as_u64);
    if let Some(id) = id {
        row.insert("jobId".into(), json!(id));
    }
    for (key, from) in [
        ("name", "name"),
        ("status", "status"),
        ("conclusion", "conclusion"),
        ("startedAt", "started_at"),
        ("completedAt", "completed_at"),
    ] {
        if let Some(value) = job.get_mut(from).filter(|value| value.is_string()) {
            row.insert(key.into(), value.take());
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
            let seconds = seconds_between(text(step, "started_at"), text(step, "completed_at"))
                .map(|seconds| format!(" {seconds}s"))
                .unwrap_or_default();
            Value::String(format!(
                "{} {outcome}{seconds} {}",
                step.get("number").and_then(Value::as_u64).unwrap_or(0),
                text(step, "name").unwrap_or_default()
            ))
        })
        .collect::<Vec<_>>();
    if !steps.is_empty() {
        row.insert("steps".into(), Value::Array(steps));
    }
    let mut row = Value::Object(row);
    if let (Some(q), Some(id)) = (failed, id) {
        octocode_runtime_base::response::collection::relocate_walk(
            &mut row,
            ToolId::GhGetHistoryItem,
            "log",
            Continuation::continued(
                ToolId::GhGetHistoryItem,
                log_read(q, (q.run_id.get(), id), None),
            )
            .build(),
        );
    }
    row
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
