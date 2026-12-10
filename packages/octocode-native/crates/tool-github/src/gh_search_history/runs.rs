//! Actions run listing (`operation: "workflowRun"`): a repository's workflow
//! runs, newest first, one REST page at a time, each row in the keys a run
//! read (ghGetHistoryItem `workflowRun`) states.
use crate::gh_shared::{GhFailure, SearchCompleteness, SearchWindow, apply_partial, ranges};
use octocode_contract_types::GhSearchHistoryQueryWorkflowRun;
use octocode_github::{
    GitHubTransport, ProviderError, ProviderErrorKind, RequestContext, WorkflowRunRequest,
};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::Continuation;
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::{Value, json};

#[cfg(test)]
pub(super) mod tests;

/// One page of runs: the rows, where the page sits, and the call that reads
/// the next one.
pub(super) async fn run(
    transport: &GitHubTransport,
    q: &GhSearchHistoryQueryWorkflowRun,
    context: &RequestContext,
    security: &impl ContentScan,
) -> Result<Value, GhFailure> {
    let (owner, repo) = (q.owner.as_str(), q.repo.as_str());
    let page = octocode_engine::num::saturating_usize(q.page.get());
    let per = octocode_engine::num::saturating_usize(q.limit.get());
    let request = request(q, page, per);
    // GitHub serves a filtered listing's first 1,000 runs, as it does a
    // search's (its documented cap for actor, branch, created, event,
    // head_sha and status).
    let windowed = filtered(&request);
    if windowed && let Err(error) = SearchWindow::PageStart.reject(page, per) {
        return Err(failure(error, q));
    }
    let listed = transport
        .workflow_runs(&request, context)
        .await
        .map_err(|error| failure(error, q))?;
    let mut rows = listed
        .items
        .iter()
        .map(|run| crate::gh_shared::workflow_run::summary(run, owner, repo))
        .collect::<Vec<_>>();
    super::rows::sanitize_items(&mut rows, security)
        .map_err(|error| crate::gh_shared::history::history_tool_failure(error, false))?;
    let matched = listed.total_count.unwrap_or(rows.len());
    let (reachable, pages) = if windowed {
        let reach = SearchWindow::PageStart.reach(matched, per);
        (reach.total, reach.pages)
    } else {
        (matched, matched.div_ceil(per.max(1)))
    };
    let more = listed.has_more && page < pages;
    let shown = rows.len();
    // A value the request's filter fixes is the same on every run: the
    // request states it.
    for row in &mut rows {
        drop_filtered(row, &request);
    }
    // Each run names its workflow's name: stated once per workflow, and a
    // page of one workflow names it on no run.
    let workflows = super::lines::workflow_names(&rows);
    let several = workflows.len() > 1;
    let rows = rows
        .into_iter()
        .map(|row| super::lines::workflow_run(row, &workflows, several))
        .collect::<Vec<_>>();
    let mut data = json!({
        "workflowRuns": rows,
        "owner": owner,
        "repo": repo,
        "pagination": octocode_runtime_base::response::pages::PageFacts::open(
            octocode_runtime_base::response::pages::PageFacts::start_of(page, per),
            shown,
            more,
        )
        .with_total(reachable)
        .to_value(),
    });
    if !workflows.is_empty() {
        data["workflows"] = Value::Object(workflows);
    }
    if more {
        let mut next = serde_json::to_value(q).unwrap_or_default();
        next["page"] = json!(page + 1);
        octocode_runtime_base::response::collection::insert_walk(
            &mut data["calls"],
            ToolId::GhSearchHistory,
            None,
            Continuation::continued(ToolId::GhSearchHistory, next),
        );
    }
    apply_partial(
        &mut data,
        q,
        &SearchCompleteness {
            tool: ToolId::GhSearchHistory,
            matched,
            reachable,
            incomplete: false,
            page,
            has_more: more,
            subject: "workflow run",
        },
    );
    if shown == 0 && !more {
        data["status"] = json!("empty");
    }
    octocode_runtime_base::response::result::finish_calls(&mut data);
    Ok(data)
}

/// The REST request a run listing sends: each filter under GitHub's name.
fn request(q: &GhSearchHistoryQueryWorkflowRun, page: usize, per: usize) -> WorkflowRunRequest {
    let filters = q.filters.as_ref();
    WorkflowRunRequest {
        owner: q.owner.to_string(),
        repo: q.repo.to_string(),
        workflow: q.workflow.as_ref().map(ToString::to_string),
        branch: filters
            .and_then(|f| f.head_ref.as_ref())
            .map(ToString::to_string),
        event: filters
            .and_then(|f| f.event.as_ref())
            .map(ToString::to_string),
        status: filters
            .and_then(|f| f.status.as_ref())
            .map(ToString::to_string),
        head_sha: filters
            .and_then(|f| f.head_commit_sha.as_ref())
            .map(ToString::to_string),
        created: filters
            .and_then(|f| f.created_at.as_ref())
            .and_then(ranges::date),
        page,
        per_page: per,
    }
}

/// Leaves out of a run row the values the listing's filters fix: its event,
/// branch and head commit (a `status` filter fixes no row value: it matches
/// a status or a conclusion).
fn drop_filtered(row: &mut Value, request: &WorkflowRunRequest) {
    let Some(fields) = row.as_object_mut() else {
        return;
    };
    for (key, fixed) in [
        ("event", &request.event),
        ("headRef", &request.branch),
        ("headCommitSha", &request.head_sha),
    ] {
        if let Some(fixed) = fixed
            && fields
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(|value| value.eq_ignore_ascii_case(fixed))
        {
            fields.shift_remove(key);
        }
    }
}

/// Whether GitHub's filtered-listing window applies: any filter set.
fn filtered(request: &WorkflowRunRequest) -> bool {
    [
        &request.branch,
        &request.event,
        &request.status,
        &request.head_sha,
        &request.created,
    ]
    .iter()
    .any(|value| value.is_some())
}

/// The listing's failure, naming what the request named: a missing workflow
/// or repository is a 404 GitHub does not tell apart.
fn failure(error: ProviderError, q: &GhSearchHistoryQueryWorkflowRun) -> GhFailure {
    let (owner, repo) = (q.owner.as_str(), q.repo.as_str());
    let mut failure = crate::gh_shared::history::history_tool_failure(error, false);
    if failure.error.kind == ProviderErrorKind::NotFound {
        failure.message = match &q.workflow {
            Some(workflow) => format!(
                "Workflow \"{workflow}\" not found in {owner}/{repo} (a file name under .github/workflows, or a workflow id), or the repository is missing or private to this token."
            ),
            None => format!(
                "Repository {owner}/{repo} not found, or private and not accessible to this token."
            ),
        };
        failure.error.message = failure.message.clone().into_boxed_str();
    }
    failure
}
