//! Workflow run reads against a mock GitHub API: the run, its jobs and steps,
//! each failed job's log read on its own, walked tail-first to the start,
//! once.
use super::super::{HistoryItemRequest, execute};
use super::{log, window_start};
use crate::gh_shared::test_support::{fixture_context, one_shot_provider};
use crate::gh_shared::workflow_run::summary;
use octocode_runtime_base::security::scan::{ContentScan, Passthrough};
use serde_json::{Value, json};
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod ranged;

/// A log of `lines` numbered lines, the last one GitHub's error mark.
fn log_of(lines: usize) -> String {
    let mut log = (1..lines)
        .map(|n| format!("2026-12-01T03:26:44.{n:07}Z step output line {n}\n"))
        .collect::<String>();
    log.push_str("2026-12-01T03:26:44.9999999Z ##[error]Process completed with exit code 2.\n");
    log
}

/// [`log_of`] as a reader is shown it: each line without its timestamp.
fn shown_of(lines: usize) -> String {
    let mut log = (1..lines)
        .map(|n| format!("step output line {n}\n"))
        .collect::<String>();
    log.push_str("##[error]Process completed with exit code 2.\n");
    log
}

async fn mount_run(server: &MockServer, log: &str) {
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 5, "name": "ci", "path": ".github/workflows/ci.yml",
            "display_title": "fix parser", "event": "push", "status": "completed",
            "conclusion": "failure", "head_branch": "main",
            "head_sha": "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f", "run_number": 12,
            "run_attempt": 1, "actor": {"login": "ada"},
            "created_at": "2026-12-01T03:26:18Z", "updated_at": "2026-12-01T03:27:00Z",
            "pull_requests": [
                {"number": 9, "url": "https://api.github.com/repos/o/r/pulls/9"},
                {"number": 7, "url": "https://api.github.com/repos/fork/r/pulls/7"}
            ]
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs/5/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 2,
            "jobs": [
                {"id": 11, "name": "lint", "status": "completed", "conclusion": "success",
                 "started_at": "2026-12-01T03:26:20Z", "completed_at": "2026-12-01T03:26:40Z",
                 "steps": [{"number": 1, "name": "Set up job", "status": "completed",
                            "conclusion": "success", "started_at": "2026-12-01T03:26:20Z",
                            "completed_at": "2026-12-01T03:26:22Z"}]},
                {"id": 12, "name": "test", "status": "completed", "conclusion": "failure",
                 "started_at": "2026-12-01T03:26:21Z", "completed_at": "2026-12-01T03:26:46Z",
                 "steps": [{"number": 6, "name": "Use Cross", "status": "completed",
                            "conclusion": "failure", "started_at": "2026-12-01T03:26:44Z",
                            "completed_at": "2026-12-01T03:26:44Z"}]}
            ]
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/jobs/12/logs"))
        .respond_with(ResponseTemplate::new(200).set_body_string(log))
        .mount(server)
        .await;
}

async fn read(
    server: &MockServer,
    row: Value,
    page_chars: Option<usize>,
    scan: &(impl ContentScan + Sync),
) -> Value {
    let provider = one_shot_provider(server);
    let context = fixture_context(Duration::from_secs(10), 4 << 20);
    let mut request = HistoryItemRequest::from_row(row).expect("valid row");
    request.auto_page_chars = page_chars;
    execute(&provider, &request, &context, scan)
        .await
        .expect("run read")
        .data
}

fn run_row() -> Value {
    json!({"operation": "workflowRun", "owner": "o", "repo": "r", "runId": 5})
}

/// A window always ends where it is asked to and starts at a line when one
/// starts inside it; one line longer than the window is cut inside it.
#[test]
fn a_window_starts_at_a_line_inside_its_budget() {
    let log = "aaaa\nbbbb\ncccc\n";
    // [5, 15): "bbbb\ncccc\n" fits 10 chars and starts at a line.
    assert_eq!(window_start(log, 0, 15, 10), 5);
    // 7 chars back from the end is inside "bbbb": the next line starts it.
    assert_eq!(window_start(log, 0, 15, 7), 10);
    // The whole log fits.
    assert_eq!(window_start(log, 0, 15, 100), 0);
    // A line longer than the window: cut inside it.
    assert_eq!(window_start("x".repeat(30).as_str(), 0, 30, 8), 22);
    // A window never starts before its floor.
    assert_eq!(window_start(log, 5, 15, 100), 5);
    assert_eq!(window_start(log, 5, 15, 7), 10);
}

/// A run read names the run as a listing row does, each job with its steps,
/// the failed job first; it reads no log (a log can take seconds and
/// megabytes): each failed job carries the job read of its log, whose first
/// window ends at GitHub's error mark. A passing job offers no log read.
#[tokio::test]
async fn a_run_read_reads_no_log_and_leads_each_failed_job_to_its_log() {
    let server = MockServer::start().await;
    let log = log_of(5);
    mount_run(&server, &log).await;
    let data = read(&server, run_row(), None, &Passthrough).await;
    assert_eq!(data["runId"], 5);
    assert_eq!(data["conclusion"], "failure");
    assert_eq!(
        data["headCommitSha"],
        "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f"
    );
    assert_eq!(
        data["pullRequests"],
        json!([9]),
        "a fork's pull request is not this repository's"
    );
    assert_eq!(data["jobCount"], 2);
    let jobs = data["jobs"].as_array().expect("jobs");
    assert_eq!(jobs[0]["steps"], json!(["6 failure 0s Use Cross"]));
    assert_eq!(jobs[1]["steps"], json!(["1 success 2s Set up job"]));
    for job in jobs {
        assert!(job.get("log").is_none(), "{job}");
    }
    assert!(jobs[1].get("next").is_none(), "{}", jobs[1]);
    assert!(
        data.get("warnings").is_none(),
        "no log, no log note: {data}"
    );
    let requests = server.received_requests().await.expect("recorded");
    assert!(
        !requests
            .iter()
            .any(|request| request.url.path().ends_with("/logs")),
        "a run read reads no log"
    );
    let call = &jobs[0]["next"]["log"];
    assert_eq!(call["tool"], "ghGetHistoryItem", "{data}");
    let row = call["input"]["queries"][0].clone();
    assert_eq!(
        row,
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "runId": 5, "jobId": 12})
    );
    let page = read(&server, row, None, &Passthrough).await;
    assert_eq!(page["log"], shown_of(5), "the whole log fits one window");
    assert!(page.get("next").is_none(), "nothing before it: {page}");
}

/// A log longer than its window is walked tail-first: the run read's
/// `next.log` reads the job's window at its failure, each job read's own
/// walk the one before that, and the windows rebuild the shown log exactly
/// once.
#[tokio::test]
async fn a_long_log_walks_from_its_tail_to_its_start_once() {
    let server = MockServer::start().await;
    let log = log_of(400);
    let shown = shown_of(400);
    mount_run(&server, &log).await;
    let run = read(&server, run_row(), Some(2_000), &Passthrough).await;
    let job = run["jobs"][0]["next"]["log"]["input"]["queries"][0].clone();
    let first = read(&server, job, Some(2_000), &Passthrough).await;
    let tail = first["log"].as_str().expect("tail");
    assert!(shown.ends_with(tail), "the first window is the tail");
    assert!(tail.contains("##[error]"), "{tail}");
    assert!(tail.len() < log.len());
    let mut windows = vec![tail.to_owned()];
    let mut next = first["next"]["nextPage"].clone();
    let mut hops = 0;
    while next.is_object() {
        hops += 1;
        assert!(hops < 1_000, "the walk ends");
        assert_eq!(next["tool"], "ghGetHistoryItem");
        let row = next["input"]["queries"][0].clone();
        assert_eq!(row["jobId"], 12);
        let page = read(&server, row, Some(2_000), &Passthrough).await;
        let text = page["log"].as_str().expect("window").to_owned();
        assert!(!text.is_empty());
        assert_eq!(page["sectionPagination"]["log"]["unit"], "chars");
        windows.push(text);
        next = page["next"]["nextPage"].clone();
    }
    assert!(hops > 1, "a long log spans several windows");
    windows.reverse();
    assert_eq!(windows.concat(), shown, "every char once, in order");
    // Every window starts at a line.
    for window in &windows {
        assert!(window.starts_with("step output line "), "{window:?}");
    }
}

/// Log text is provider text: redacted before a window is cut from it.
#[tokio::test]
async fn a_log_is_redacted_before_it_is_windowed() {
    struct Marked;
    impl ContentScan for Marked {
        fn sanitize(
            &self,
            text: &str,
            _: &std::path::Path,
        ) -> Result<(String, Vec<String>), (octocode_contract_types::ErrorCode, String)> {
            Ok((
                text.replace("ghp_SECRET0123", "[REDACTED-GITHUB-TOKEN]"),
                Vec::new(),
            ))
        }
    }
    let server = MockServer::start().await;
    let log = format!(
        "2026-12-01T03:26:43.0000000Z token=ghp_SECRET0123\n{}",
        log_of(3)
    );
    mount_run(&server, &log).await;
    let mut job = run_row();
    job["jobId"] = json!(12);
    let data = read(&server, job, None, &Marked).await;
    let text = data["log"].as_str().expect("log");
    assert!(!text.contains("ghp_SECRET0123"), "{text}");
    assert!(text.contains("[REDACTED-GITHUB-TOKEN]"), "{text}");
}

/// A run's listing row and read share one shape: attempt 1 is not stated,
/// the triggering actor is the author.
#[test]
fn a_run_summary_states_what_differs_from_the_default() {
    let row = summary(
        &json!({"id": 1, "run_attempt": 1, "actor": {"login": "a"},
                "triggering_actor": {"login": "b"}, "pull_requests": []}),
        "o",
        "r",
    );
    assert_eq!(row, json!({"runId": 1, "author": "b"}));
    let retried = summary(&json!({"id": 1, "run_attempt": 2}), "o", "r");
    assert_eq!(retried["attempt"], 2);
}

async fn mount_job(server: &MockServer, job: u64, status: u16, answer: Value) {
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/o/r/actions/jobs/{job}")))
        .respond_with(ResponseTemplate::new(status).set_body_json(answer))
        .mount(server)
        .await;
}

/// GitHub names a job's run with the job, so a log is stated under the run
/// that ran it: the caller's run id is confirmed, or corrected and said so,
/// and only a job that could not be read leaves it unverified.
#[tokio::test]
async fn a_job_log_is_stated_under_the_run_of_its_job() {
    let owned = json!({"id": 12, "run_id": 5});
    for (asked, status, answer, stated, says) in [
        (5, 200, owned.clone(), 5, None),
        (99, 200, owned, 5, Some("99")),
        (99, 500, json!({"message": "boom"}), 99, Some("unverified")),
    ] {
        let server = MockServer::start().await;
        mount_run(&server, &log_of(5)).await;
        mount_job(&server, 12, status, answer).await;
        let mut job = run_row();
        job["runId"] = json!(asked);
        job["jobId"] = json!(12);
        let data = read(&server, job, None, &Passthrough).await;
        assert_eq!(data["log"], shown_of(5));
        assert_eq!(data["runId"], stated, "{asked} {status}: {data}");
        let warnings = data["warnings"].to_string();
        match says {
            Some(says) => assert!(warnings.contains(says), "{asked} {status}: {warnings}"),
            None => assert!(!warnings.contains("runId"), "{warnings}"),
        }
    }
}

/// GitHub deletes a job's log after its retention period and then answers
/// 410: the ids are right, so the failure says the log expired, is not one
/// the caller can correct, and asks for no check of them.
#[tokio::test]
async fn an_expired_log_is_not_a_wrong_job_id() {
    use octocode_runtime_base::id::{error_class, error_codes::ErrorClass};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/jobs/13/logs"))
        .respond_with(ResponseTemplate::new(410).set_body_json(json!({"message": "Server Error"})))
        .mount(&server)
        .await;
    mount_job(&server, 13, 200, json!({"id": 13, "run_id": 5})).await;
    let mut row = run_row();
    row["jobId"] = json!(13);
    let failure = super::super::run(
        &one_shot_provider(&server),
        &HistoryItemRequest::from_row(&row).expect("valid row"),
        &row,
        &fixture_context(Duration::from_secs(10), 4 << 20),
        &Passthrough,
    )
    .await
    .expect_err("expired");
    assert!(
        failure.message.contains("13") && failure.message.contains("expired"),
        "{}",
        failure.message
    );
    assert!(
        !failure.message.contains("Server Error"),
        "{}",
        failure.message
    );
    assert_eq!(
        error_class(&failure.error.code().to_string()),
        ErrorClass::Unservable
    );
}

/// The longest GitHub keeps a log depends on who can read the repository and
/// where it runs; a log is past it a day after the limit, never before, and
/// a job whose end is not stated is never called expired.
#[test]
fn a_log_expires_only_past_the_longest_retention() {
    const DAY: i64 = 86_400;
    let ended = "2026-01-01T00:00:00Z";
    let start = octocode_runtime_base::civil_date::parse_rfc3339(ended)
        .expect("date")
        .0;
    let expired = |private: Option<bool>, cloud: bool, days: i64| {
        let run = json!({"repository": {"private": private}});
        log::Retention::of(&run, cloud, start + days * DAY).expired(&json!({"completed_at": ended}))
    };
    let longest = |private, cloud| (0..1_000).find(|days| expired(private, cloud, *days));
    assert_eq!(longest(Some(false), true), Some(92));
    for (private, cloud) in [(Some(true), true), (None, true), (Some(false), false)] {
        assert_eq!(longest(private, cloud), Some(402), "{private:?} {cloud}");
    }
    let run = json!({"repository": {"private": false}});
    assert!(!log::Retention::of(&run, true, i64::MAX).expired(&json!({"completed_at": null})));
}

/// A run whose failed job ended longer ago than GitHub keeps a log offers no
/// read of it and says why; a log that may still be there is offered.
#[tokio::test]
async fn a_log_past_its_retention_is_not_offered() {
    let (old, new) = ("2001-01-01T00:00:00Z", "2999-01-01T00:00:00Z");
    for (completed, offered) in [(old, false), (new, true)] {
        let server = MockServer::start().await;
        for (route, answer) in [
            (
                "runs/5",
                json!({"id": 5, "status": "completed", "conclusion": "failure",
                    "repository": {"private": false}}),
            ),
            (
                "runs/5/jobs",
                json!({"total_count": 1, "jobs": [{"id": 12, "name": "test",
                    "status": "completed", "conclusion": "failure", "completed_at": completed}]}),
            ),
        ] {
            Mock::given(method("GET"))
                .and(path(format!("/api/v3/repos/o/r/actions/{route}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(answer))
                .mount(&server)
                .await;
        }
        let data = read(&server, run_row(), None, &Passthrough).await;
        assert_eq!(
            data["jobs"][0]["next"]["log"].is_object(),
            offered,
            "{data}"
        );
        assert_eq!(
            data["warnings"].to_string().contains("expired"),
            !offered,
            "{data}"
        );
    }
}

#[tokio::test]
async fn a_missing_log_does_not_report_the_run_as_missing() {
    let server = MockServer::start().await;
    mount_run(&server, &log_of(5)).await;
    for path_name in ["jobs/11/logs", "runs/99"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/o/r/actions/{path_name}")))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message":"Not Found"})))
            .mount(&server)
            .await;
    }
    let provider = one_shot_provider(&server);
    let context = fixture_context(Duration::from_secs(10), 4 << 20);
    let mut job = run_row();
    job["jobId"] = json!(11);
    let mut run = run_row();
    run["runId"] = json!(99);
    for (row, expected) in [
        (job, "Log for job 11 unavailable in o/r"),
        (run, "Workflow run 99 not found in o/r"),
    ] {
        let request = HistoryItemRequest::from_row(row).expect("valid row");
        let error = execute(&provider, &request, &context, &Passthrough)
            .await
            .expect_err("missing");
        assert!(error.message.starts_with(expected), "{error:?}");
    }
}

/// Earlier successes cannot be placed until every failure has been seen.
/// A full page of failures, though, is final as soon as it fills.
#[tokio::test]
async fn failed_job_prefix_skips_tail_but_later_pages_keep_global_order() {
    assert_job_walk(4, 1).await;
    // A next link contradicting the first total requires a full walk.
    assert_job_walk(1, 2).await;
}

async fn assert_job_walk(reported_total: usize, first_page_requests: usize) {
    use wiremock::matchers::query_param;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 5})))
        .mount(&server)
        .await;
    let jobs = "/api/v3/repos/o/r/actions/runs/5/jobs";
    Mock::given(method("GET"))
        .and(path(jobs))
        .and(query_param("page", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "link",
                    format!("<{}{jobs}?page=2>; rel=\"next\"", server.uri()),
                )
                .set_body_json(json!({
                    "total_count": reported_total,
                    "jobs":[{"id":1,"conclusion":"success"},{"id":2,"conclusion":"failure"}]
                })),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(jobs))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":4,
            "jobs":[{"id":3,"conclusion":"success"},{"id":4,"conclusion":"cancelled","steps":[{"conclusion":"failure"}]}]
        })))
        .mount(&server)
        .await;
    let mut row = run_row();
    row["pageSize"] = json!(1);
    for (i, id) in [2, 4, 1, 3].into_iter().enumerate() {
        let data = read(&server, row, None, &Passthrough).await;
        assert_eq!(data["jobCount"], 4);
        assert_eq!(data["jobs"][0]["jobId"], id);
        assert_eq!(data["jobs"][0]["next"]["log"].is_object(), i < 2);
        if i == 0 {
            let requests = server.received_requests().await.expect("recorded");
            assert_eq!(
                requests.iter().filter(|r| r.url.path() == jobs).count(),
                first_page_requests
            );
        }
        row = data["next"]["nextPage"]["input"]["queries"][0].clone();
    }
    assert!(row.is_null());
}
