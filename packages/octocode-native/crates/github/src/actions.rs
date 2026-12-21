//! GitHub Actions and security-alert reads: a repository's workflow runs, one
//! run, its jobs and a job's log; its code-scanning and Dependabot alerts.
//! Rows stay GitHub's JSON: the tool that lists them shapes them.
use super::{GitHubTransport, ProviderError, ProviderErrorKind, RequestContext, RequestSpec};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

#[cfg(test)]
mod tests;

/// What a workflow-run listing asks GitHub for: the endpoint's own filters.
#[derive(Clone, Debug, Default)]
pub struct WorkflowRunRequest {
    pub owner: String,
    pub repo: String,
    /// A workflow file name (`ci.yml`) or id: the runs of that workflow.
    pub workflow: Option<String>,
    pub branch: Option<String>,
    pub event: Option<String>,
    /// A status or a conclusion (`failure`, `in_progress`, ...).
    pub status: Option<String>,
    pub head_sha: Option<String>,
    /// GitHub's `created` range (`>=2026-01-01T00:00:00Z`, `a..b`).
    pub created: Option<String>,
    pub page: usize,
    pub per_page: usize,
}

/// One page of a run, job or alert listing: GitHub's rows in its order.
#[derive(Clone, Debug, Default)]
pub struct ActionsPage {
    pub items: Vec<Value>,
    /// The listing's whole size as GitHub states it (`total_count`); `None`
    /// for an alert listing, which states none.
    pub total_count: Option<usize>,
    /// GitHub links a next page.
    pub has_more: bool,
    /// The next page's position as GitHub's `Link` names it: a page number
    /// or an `after` cursor.
    pub next: Option<NextPage>,
}

/// A byte range of a job's log ([`GitHubTransport::job_log_range`]).
#[derive(Clone, Debug, Default)]
pub struct LogRange {
    /// Where the served bytes start in the log (0 when the server ignored
    /// the range and served the whole log).
    pub start: usize,
    pub bytes: bytes::Bytes,
    /// The log's size: the `Content-Range` total, else the bytes served.
    pub total: usize,
}

/// The first byte and the whole size a `Content-Range` (`bytes 0-99/1234`)
/// states; the size is `None` when the server does not know it (`*`).
fn content_range(value: &str) -> Option<(usize, Option<usize>)> {
    let (span, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let start = span.split_once('-')?.0.trim().parse().ok()?;
    Some((start, total.trim().parse().ok()))
}

/// Where GitHub's `Link` header says the next page starts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NextPage {
    Page(usize),
    After(String),
}

impl NextPage {
    fn of(url: &Url) -> Option<Self> {
        let mut page = None;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "after" if !value.is_empty() => return Some(Self::After(value.into_owned())),
                "page" => page = value.parse().ok().map(Self::Page),
                _ => {}
            }
        }
        page
    }
}

/// Which security-alert listing a read names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AlertKind {
    CodeScanning,
    Dependabot,
}

impl AlertKind {
    /// The REST route segment under `/repos/{owner}/{repo}`.
    fn route(self) -> &'static str {
        match self {
            Self::CodeScanning => "code-scanning",
            Self::Dependabot => "dependabot",
        }
    }
    /// How a message names the listing.
    pub fn label(self) -> &'static str {
        match self {
            Self::CodeScanning => "code-scanning alerts",
            Self::Dependabot => "Dependabot alerts",
        }
    }
}

/// What an alert listing asks GitHub for.
#[derive(Clone, Debug)]
pub struct AlertRequest {
    pub owner: String,
    pub repo: String,
    pub kind: AlertKind,
    pub state: Option<String>,
    pub severity: Option<String>,
    pub per_page: usize,
    /// The page to read: a number, or the `after` cursor a previous page's
    /// `Link` named; `None`: the first. Dependabot pages by cursor alone
    /// (GitHub refuses its `page` parameter).
    pub at: Option<NextPage>,
}

fn decode<T: for<'de> Deserialize<'de>>(body: &[u8], what: &str) -> Result<T, ProviderError> {
    serde_json::from_slice(body).map_err(|_| {
        ProviderError::new(
            ProviderErrorKind::Decode,
            format!("invalid GitHub {what} response"),
        )
    })
}

impl GitHubTransport {
    /// One page of a repository's workflow runs, newest first: every
    /// workflow's, or the runs of `workflow`.
    pub async fn workflow_runs(
        &self,
        request: &WorkflowRunRequest,
        context: &RequestContext,
    ) -> Result<ActionsPage, ProviderError> {
        #[derive(Deserialize)]
        struct Runs {
            total_count: usize,
            workflow_runs: Vec<Value>,
        }
        let (owner, repo) = (request.owner.as_str(), request.repo.as_str());
        let mut url = match &request.workflow {
            Some(workflow) => self.endpoint().rest(&[
                "repos",
                owner,
                repo,
                "actions",
                "workflows",
                workflow,
                "runs",
            ])?,
            None => self
                .endpoint()
                .rest(&["repos", owner, repo, "actions", "runs"])?,
        };
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in [
                ("branch", &request.branch),
                ("event", &request.event),
                ("status", &request.status),
                ("head_sha", &request.head_sha),
                ("created", &request.created),
            ] {
                if let Some(value) = value {
                    pairs.append_pair(key, value);
                }
            }
            pairs
                .append_pair("per_page", &request.per_page.to_string())
                .append_pair("page", &request.page.to_string());
        }
        let response = self.execute(RequestSpec::get(url), context).await?;
        let runs: Runs = decode(&response.body, "workflow run list")?;
        Ok(ActionsPage {
            has_more: response.next.is_some(),
            next: response.next.as_ref().and_then(NextPage::of),
            total_count: Some(runs.total_count),
            items: runs.workflow_runs,
        })
    }

    /// One workflow run.
    pub async fn workflow_run(
        &self,
        owner: &str,
        repo: &str,
        run_id: u64,
        context: &RequestContext,
    ) -> Result<Value, ProviderError> {
        let id = run_id.to_string();
        let url = self
            .endpoint()
            .rest(&["repos", owner, repo, "actions", "runs", &id])?;
        let response = self.execute(RequestSpec::get(url), context).await?;
        decode(&response.body, "workflow run")
    }

    /// One job, which names its run (`run_id`).
    pub async fn workflow_job(
        &self,
        owner: &str,
        repo: &str,
        job_id: u64,
        context: &RequestContext,
    ) -> Result<Value, ProviderError> {
        let id = job_id.to_string();
        let url = self
            .endpoint()
            .rest(&["repos", owner, repo, "actions", "jobs", &id])?;
        let response = self.execute(RequestSpec::get(url), context).await?;
        decode(&response.body, "workflow job")
    }

    /// One page of a run's jobs, of its latest attempt.
    pub async fn workflow_jobs(
        &self,
        (owner, repo): (&str, &str),
        run_id: u64,
        page: usize,
        per_page: usize,
        context: &RequestContext,
    ) -> Result<ActionsPage, ProviderError> {
        #[derive(Deserialize)]
        struct Jobs {
            total_count: usize,
            jobs: Vec<Value>,
        }
        let id = run_id.to_string();
        let mut url = self
            .endpoint()
            .rest(&["repos", owner, repo, "actions", "runs", &id, "jobs"])?;
        url.query_pairs_mut()
            .append_pair("filter", "latest")
            .append_pair("per_page", &per_page.to_string())
            .append_pair("page", &page.to_string());
        let response = self.execute(RequestSpec::get(url), context).await?;
        let jobs: Jobs = decode(&response.body, "workflow job list")?;
        Ok(ActionsPage {
            has_more: response.next.is_some(),
            next: response.next.as_ref().and_then(NextPage::of),
            total_count: Some(jobs.total_count),
            items: jobs.jobs,
        })
    }

    /// The bytes of one job's log in `range`, by an HTTP range read. GitHub
    /// answers the API route with a redirect to a signed download URL on
    /// another host, which is followed without the token
    /// ([`RequestSpec::download`]). A server that ignores the range serves
    /// the whole log; an empty log answers `416` to any range, read as an
    /// empty log.
    pub async fn job_log_range(
        &self,
        owner: &str,
        repo: &str,
        job_id: u64,
        range: std::ops::Range<usize>,
        context: &RequestContext,
    ) -> Result<LogRange, ProviderError> {
        let id = job_id.to_string();
        let url = self
            .endpoint()
            .rest(&["repos", owner, repo, "actions", "jobs", &id, "logs"])?;
        let mut spec = RequestSpec::download(url);
        let asked = format!("bytes={}-{}", range.start, range.end.saturating_sub(1))
            .parse()
            .map_err(|_| {
                ProviderError::new(
                    ProviderErrorKind::Validation,
                    "a log byte range is not a header value",
                )
            })?;
        spec.headers.insert("range", asked);
        let page = match self.execute(spec, context).await {
            Ok(page) => page,
            Err(error) if error.status == Some(416) => return Ok(LogRange::default()),
            Err(error) => return Err(error),
        };
        let ranged = (page.status == 206)
            .then(|| {
                page.headers
                    .get("content-range")
                    .and_then(|value| value.to_str().ok())
                    .and_then(content_range)
            })
            .flatten();
        Ok(match ranged {
            Some((start, total)) => LogRange {
                start,
                total: total.unwrap_or(start + page.body.len()),
                bytes: page.body,
            },
            None => LogRange {
                start: 0,
                total: page.body.len(),
                bytes: page.body,
            },
        })
    }

    /// One page of a repository's code-scanning or Dependabot alerts, as
    /// GitHub orders them (newest first).
    pub async fn security_alerts(
        &self,
        request: &AlertRequest,
        context: &RequestContext,
    ) -> Result<ActionsPage, ProviderError> {
        let mut url = self.endpoint().rest(&[
            "repos",
            &request.owner,
            &request.repo,
            request.kind.route(),
            "alerts",
        ])?;
        {
            let mut pairs = url.query_pairs_mut();
            for (key, value) in [("state", &request.state), ("severity", &request.severity)] {
                if let Some(value) = value {
                    pairs.append_pair(key, value);
                }
            }
            pairs.append_pair("per_page", &request.per_page.to_string());
            match &request.at {
                Some(NextPage::Page(page)) => {
                    pairs.append_pair("page", &page.to_string());
                }
                Some(NextPage::After(cursor)) => {
                    pairs.append_pair("after", cursor);
                }
                None => {}
            }
        }
        let response = self.execute(RequestSpec::get(url), context).await?;
        let items: Vec<Value> = decode(&response.body, request.kind.label())?;
        Ok(ActionsPage {
            has_more: response.next.is_some(),
            next: response.next.as_ref().and_then(NextPage::of),
            total_count: None,
            items,
        })
    }
}
