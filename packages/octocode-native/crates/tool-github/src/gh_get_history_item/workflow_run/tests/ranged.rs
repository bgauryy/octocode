//! Failed jobs and their logs as a reader needs them: failed jobs lead the
//! jobs page, a log is read from its end by byte range whatever its size,
//! its first window ends at the failure, and its lines are shown without
//! the ANSI escapes and timestamps GitHub stores; walking every window from
//! the reply's own `next` reads each shown char once.
use super::super::super::{HistoryItemRequest, execute};
use crate::gh_shared::test_support::{fixture_context, one_shot_provider};
use octocode_github::MAX_PER_PAGE;
use octocode_runtime_base::security::scan::Passthrough;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A job log as GitHub stores it and as a reader is shown it: every line
/// stamped with its time, some colored.
struct Log {
    raw: String,
    shown: String,
}

impl Log {
    fn of(lines: &[String]) -> Self {
        let (mut raw, mut shown) = (String::new(), String::new());
        for (n, line) in lines.iter().enumerate() {
            raw.push_str(&format!("2026-12-01T03:26:44.{n:07}Z {line}\n"));
            shown.push_str(&format!("{}\n", uncolored(line)));
        }
        Self { raw, shown }
    }
}

/// `line` less the color escapes [`colored`] puts in.
fn uncolored(line: &str) -> String {
    line.replace("\u{1b}[1m\u{1b}[91m", "")
        .replace("\u{1b}[0m", "")
}

fn colored(text: &str) -> String {
    format!("\u{1b}[1m\u{1b}[91m{text}\u{1b}[0m")
}

/// A log GitHub serves by byte range, as its signed download does: a
/// `Range` read answers 206 with the bytes asked for and the log's size.
struct Ranged {
    log: Vec<u8>,
    /// The size of every body served.
    served: Arc<Mutex<Vec<usize>>>,
}

impl wiremock::Respond for Ranged {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let total = self.log.len();
        let range = request
            .headers
            .get("range")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("bytes="))
            .and_then(|value| value.split_once('-'))
            .and_then(|(from, to)| Some((from.parse::<usize>().ok()?, to.parse::<usize>().ok()?)));
        let (from, to) = match range {
            Some((from, to)) if from < total => (from, to.min(total - 1)),
            Some(_) => return ResponseTemplate::new(416),
            None => {
                self.served.lock().unwrap().push(total);
                return ResponseTemplate::new(200).set_body_bytes(self.log.clone());
            }
        };
        self.served.lock().unwrap().push(to + 1 - from);
        ResponseTemplate::new(206)
            .insert_header("content-range", format!("bytes {from}-{to}/{total}"))
            .set_body_bytes(self.log[from..=to].to_vec())
    }
}

/// A run with `jobs` (GitHub's rows, in its order, paged 100 at a time)
/// whose job 12 failed with `log`; returns the sizes of the log bodies served.
async fn mount(server: &MockServer, jobs: &[Value], log: &str) -> Arc<Mutex<Vec<usize>>> {
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 5, "name": "ci", "status": "completed", "conclusion": "failure",
            "head_sha": "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f", "run_attempt": 1,
        })))
        .mount(server)
        .await;
    let pages = jobs.len().div_ceil(MAX_PER_PAGE).max(1);
    for page in 1..=pages {
        let rows = jobs
            .iter()
            .skip((page - 1) * MAX_PER_PAGE)
            .take(MAX_PER_PAGE)
            .cloned()
            .collect::<Vec<_>>();
        let mut answer = ResponseTemplate::new(200)
            .set_body_json(json!({"total_count": jobs.len(), "jobs": rows}));
        if page < pages {
            answer = answer.insert_header(
                "link",
                format!(
                    "<{uri}/api/v3/repos/o/r/actions/runs/5/jobs?page={}>; rel=\"next\"",
                    page + 1,
                    uri = server.uri()
                ),
            );
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/o/r/actions/runs/5/jobs"))
            .and(query_param("page", page.to_string()))
            .respond_with(answer)
            .mount(server)
            .await;
    }
    let served = Arc::new(Mutex::new(Vec::new()));
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/jobs/12/logs"))
        .respond_with(Ranged {
            log: log.as_bytes().to_vec(),
            served: Arc::clone(&served),
        })
        .mount(server)
        .await;
    served
}

fn job(id: u64, conclusion: &str) -> Value {
    json!({"id": id, "name": format!("job {id}"), "status": "completed",
           "conclusion": conclusion, "steps": []})
}

async fn read(server: &MockServer, row: Value, page_chars: usize, body_limit: usize) -> Value {
    let provider = one_shot_provider(server);
    let context = fixture_context(Duration::from_secs(10), body_limit);
    let mut request = HistoryItemRequest::from_row(row).expect("valid row");
    request.auto_page_chars = Some(page_chars);
    execute(&provider, &request, &context, &Passthrough)
        .await
        .expect("run read")
        .data
}

fn job_row(offset: Option<u64>) -> Value {
    let mut row =
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "runId": 5, "jobId": 12});
    if let Some(offset) = offset {
        row["offset"] = json!(offset);
    }
    row
}

/// Each window of a job read and the next one, from the job read itself
/// through every top-level walk (`next.nextPage`): a job read continues by
/// its own walk, never a section key.
async fn walk(server: &MockServer, page_chars: usize, body_limit: usize) -> Vec<Value> {
    let mut pages = vec![read(server, job_row(None), page_chars, body_limit).await];
    loop {
        let last = pages.last().expect("a page");
        assert!(last["next"].get("log").is_none(), "{}", last["next"]);
        let Some(call) = last["next"].get("nextPage") else {
            break;
        };
        assert!(pages.len() < 2_000, "the walk ends");
        assert_eq!(call["tool"], "ghGetHistoryItem");
        let row = call["input"]["queries"][0].clone();
        assert_eq!(row["jobId"], 12);
        pages.push(read(server, row, page_chars, body_limit).await);
    }
    pages
}

/// The shown log the windows of `pages` rebuild, each char once: windows in
/// the order of the offsets their pages state, with no gap and no overlap.
fn rebuilt(pages: &[Value]) -> String {
    let mut windows = pages
        .iter()
        .map(|page| {
            let at = &page["sectionPagination"]["log"];
            assert_eq!(at["unit"], "chars");
            (
                at["offset"].as_u64().expect("offset"),
                at["length"].as_u64().unwrap_or(0),
                page["log"].as_str().expect("log").to_owned(),
            )
        })
        .collect::<Vec<_>>();
    windows.sort_by_key(|(offset, ..)| *offset);
    let mut at = 0;
    let mut text = String::new();
    for (offset, length, window) in windows {
        assert_eq!(offset, at, "windows meet with no gap or overlap");
        assert_eq!(window.chars().count() as u64, length);
        at += length;
        text.push_str(&window);
    }
    text
}

/// Failed jobs lead the page, wherever GitHub lists them: a run whose only
/// failure is its 150th job shows it first, with the read of its log, and
/// the count stays every job's.
#[tokio::test]
async fn failed_jobs_lead_the_jobs_page_across_provider_pages() {
    let server = MockServer::start().await;
    let mut jobs = (100..249).map(|id| job(id, "success")).collect::<Vec<_>>();
    jobs.push(job(12, "failure"));
    let log = Log::of(&[
        "boom".to_owned(),
        "##[error]Process completed with exit code 1.".to_owned(),
    ]);
    mount(&server, &jobs, &log.raw).await;
    let data = read(
        &server,
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "runId": 5}),
        8_000,
        4 << 20,
    )
    .await;
    assert_eq!(data["jobCount"], 150);
    let listed = data["jobs"].as_array().expect("jobs");
    assert_eq!(listed[0]["jobId"], 12, "{}", listed[0]);
    let job = listed[0]["next"]["log"]["input"]["queries"][0].clone();
    assert_eq!(job["jobId"], 12, "{}", listed[0]);
    assert_eq!(read(&server, job, 8_000, 4 << 20).await["log"], log.shown);
    assert_eq!(listed[1]["jobId"], 100, "the rest keep GitHub's order");
    assert!(listed[1..].iter().all(|job| job["conclusion"] == "success"));
}

/// A log past the body limit is never refused: it is read from its end by
/// byte range, no body served exceeds the limit, its first window shows the
/// failure, and the reply states how many bytes before the readable tail
/// stay unread.
#[tokio::test]
async fn a_log_past_the_body_limit_is_read_from_its_tail_by_range() {
    let server = MockServer::start().await;
    let mut lines = (0..20_000)
        .map(|n| format!("test case {n} ok"))
        .collect::<Vec<_>>();
    lines.push("thread 'main' panicked at src/lib.rs:7:5".to_owned());
    lines.push(colored("error: test failed"));
    lines.push("##[error]Process completed with exit code 101.".to_owned());
    let log = Log::of(&lines);
    let limit = 64 * 1024;
    assert!(log.raw.len() > 4 * limit, "the log is past the limit");
    let served = mount(&server, &[job(12, "failure")], &log.raw).await;
    let data = read(&server, job_row(None), 8_000, limit).await;
    let window = data["log"].as_str().expect("a window");
    assert!(
        window.ends_with("error: test failed\n##[error]Process completed with exit code 101.\n"),
        "{window}"
    );
    assert!(window.contains("panicked at src/lib.rs:7:5"), "{window}");
    assert!(
        served.lock().unwrap().iter().all(|size| *size <= limit),
        "{served:?}"
    );
    assert_eq!(data["isPartial"], true);
    let warnings = data["warnings"].to_string();
    assert!(warnings.contains(&log.raw.len().to_string()), "{warnings}");
    // The readable part is the log's last `limit` bytes from their first
    // whole line: it starts after the newline at or after the cut, and the
    // walk reads every shown char from it once.
    let cut = log.raw.len() - limit;
    let unread = cut + log.raw[cut..].find('\n').expect("a line break") + 1;
    let whole_lines = log.raw[..unread].matches('\n').count();
    let expected = log
        .shown
        .split_inclusive('\n')
        .skip(whole_lines)
        .collect::<String>();
    assert!(
        warnings.contains(&format!("first {unread} bytes")),
        "{warnings}"
    );
    let pages = walk(&server, 8_000, limit).await;
    assert!(pages.len() > 2, "the readable tail spans several windows");
    assert_eq!(rebuilt(&pages), expected);
}

/// The first window ends at the failure's last `##[error]` line, not at the
/// cleanup that follows it; the walk reads back to the start, then the
/// cleanup, every shown char once.
#[tokio::test]
async fn the_first_window_ends_at_the_failure_and_the_walk_reads_each_char_once() {
    let server = MockServer::start().await;
    let mut lines = (0..400)
        .map(|n| format!("compiling crate {n}"))
        .collect::<Vec<_>>();
    lines.push("assertion failed: left == right".to_owned());
    lines.push("##[error]Process completed with exit code 1.".to_owned());
    lines.push("Post job cleanup.".to_owned());
    lines.extend((0..300).map(|n| format!("[command]/usr/bin/git config --unset key{n}")));
    let log = Log::of(&lines);
    mount(&server, &[job(12, "failure")], &log.raw).await;
    let run = read(
        &server,
        json!({"operation": "workflowRun", "owner": "o", "repo": "r", "runId": 5}),
        2_000,
        4 << 20,
    )
    .await;
    let job = run["jobs"][0]["next"]["log"]["input"]["queries"][0].clone();
    let first = read(&server, job, 2_000, 4 << 20).await;
    let tail = first["log"].as_str().expect("tail");
    assert!(
        tail.ends_with("##[error]Process completed with exit code 1.\n"),
        "{tail}"
    );
    assert!(tail.contains("assertion failed"), "{tail}");
    let pages = walk(&server, 2_000, 4 << 20).await;
    assert!(pages.len() > 3, "the log spans several windows");
    assert_eq!(
        pages[0]["log"]
            .as_str()
            .map(|log| log.ends_with("exit code 1.\n")),
        Some(true),
        "a job read starts at the failure too"
    );
    assert_eq!(rebuilt(&pages), log.shown);
}

/// GitHub's line timestamps and ANSI color escapes are left out of every
/// window, and the row says so once.
#[tokio::test]
async fn log_lines_leave_out_ansi_escapes_and_timestamps() {
    let server = MockServer::start().await;
    let log = Log::of(&[
        colored("warning: unused import"),
        "##[error]Process completed with exit code 2.".to_owned(),
    ]);
    mount(&server, &[job(12, "failure")], &log.raw).await;
    let data = read(&server, job_row(None), 8_000, 4 << 20).await;
    let text = data["log"].as_str().expect("log");
    assert_eq!(
        text,
        "warning: unused import\n##[error]Process completed with exit code 2.\n"
    );
    let warnings = data["warnings"].as_array().expect("warnings");
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning.as_str().is_some_and(|w| w.contains("ANSI")))
            .count(),
        1,
        "{warnings:?}"
    );
}

/// A megabyte line with no line break is served in windows cut inside it,
/// each bounded by the page, and the walk reads every char once.
#[tokio::test]
async fn a_megabyte_line_walks_in_bounded_windows_once() {
    let server = MockServer::start().await;
    let line = "0123456789".repeat(100_000);
    let log = Log::of(&[line]);
    mount(&server, &[job(12, "failure")], &log.raw).await;
    let pages = walk(&server, 100_000, 4 << 20).await;
    assert!(pages.len() > 10, "{}", pages.len());
    assert!(
        pages
            .iter()
            .all(|page| page["log"].as_str().is_some_and(|log| log.len() <= 100_000)),
        "every window stays within its page"
    );
    assert_eq!(rebuilt(&pages), log.shown);
}

/// When a multi-line PEM private key begins before the tail slice boundary
/// (`from > 0`) and its body + `END` marker land inside the readable tail,
/// lookbehind overlap redaction hides the straddling key lines without
/// shifting `unread_bytes` or window char offsets.
#[tokio::test]
async fn a_pem_private_key_straddling_the_tail_boundary_is_redacted() {
    let server = MockServer::start().await;
    let body_line_a = "MIIEpAIBAAKCAQEA0123456789abcdef0123456789abcdef0123456789abcdef";
    let body_line_b = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    // Short final base64 line (< 16 chars): `split_private_key_hidden` without
    // `BEGIN` cannot match it (`is_key_body_line` requires 16..=80 chars), so
    // only `lookbehind_prefix` + `redact_tail` seeing `BEGIN` closes and hides it.
    let short_tail_line = "Z29sZFNlY3I=";
    let mut lines = (0..200)
        .map(|n| format!("setup step line {n:04}"))
        .collect::<Vec<_>>();
    lines.push("-----BEGIN RSA PRIVATE KEY-----".to_owned());
    lines.push(body_line_a.to_owned());
    let straddle_line_index = lines.len();
    lines.push(body_line_b.to_owned());
    lines.push(short_tail_line.to_owned());
    lines.push("-----END RSA PRIVATE KEY-----".to_owned());
    for n in 0..80 {
        lines.push(format!("post-key diagnostic line {n:03}"));
    }
    lines.push("after key line".to_owned());
    lines.push("##[error]Process completed with exit code 1.".to_owned());
    let log = Log::of(&lines);

    // Choose `limit` so `cut = log.raw.len() - limit` lands inside the
    // `body_line_a` raw line (after `BEGIN`, before `body_line_b`), making the
    // tail's first whole line `body_line_b`.
    let tail_first_raw_offset: usize = log
        .raw
        .split_inclusive('\n')
        .take(straddle_line_index)
        .map(str::len)
        .sum();
    let prev_line_len = log
        .raw
        .split_inclusive('\n')
        .nth(straddle_line_index - 1)
        .expect("body_line_a")
        .len();
    assert!(prev_line_len > 10);
    let cut = tail_first_raw_offset - (prev_line_len / 2);
    let limit = log.raw.len() - cut;
    assert!(cut > 1_000, "from > 0 with ample prefix");

    let served = mount(&server, &[job(12, "failure")], &log.raw).await;
    let provider = one_shot_provider(&server);
    let context = fixture_context(Duration::new(10, 0), limit);
    let security = octocode_runtime_base::security::ContentSecurity::new();

    let mut pages = Vec::new();
    let mut next_row = Some(job_row(None));
    while let Some(row) = next_row {
        let mut request = HistoryItemRequest::from_row(row).expect("valid row");
        request.auto_page_chars = Some(120);
        let page = execute(&provider, &request, &context, &security)
            .await
            .expect("redacted tail read")
            .data;
        next_row = page["next"]
            .get("nextPage")
            .map(|call| call["input"]["queries"][0].clone());
        pages.push(page);
    }

    assert!(
        served.lock().unwrap().iter().all(|size| *size <= limit),
        "{served:?}"
    );
    let warnings = pages[0]["warnings"].to_string();
    assert!(
        warnings.contains(&format!("first {tail_first_raw_offset} bytes")),
        "unread_bytes stays pinned to the exact original tail boundary: {warnings}"
    );
    let delivered = rebuilt(&pages);
    assert!(
        !delivered.contains(&body_line_b[..16]),
        "straddling PEM key body leaked in tail: {delivered}"
    );
    assert!(
        !delivered.contains(short_tail_line),
        "short final PEM base64 line leaked in tail without lookbehind BEGIN: {delivered}"
    );
    assert!(
        delivered.starts_with(
            "[REDACTED-PRIVATEKEYFRAGMENT]\n[REDACTED-PRIVATEKEYFRAGMENT]\n-----END RSA PRIVATE KEY-----\n"
        ),
        "expected both straddling PEM body lines redacted and armor line preserved: {delivered}"
    );
    assert!(
        delivered.ends_with("after key line\n##[error]Process completed with exit code 1.\n"),
        "lines after the straddling key stay intact: {delivered}"
    );
}
