//! A row split into parts (`rowPart`) names what it is on every part: a
//! later part read alone (a cursor page) still says which run, job or
//! commit it continues, and the parts joined in order rebuild the row.
use super::{Session, data};
use crate::support::{Run as _, checks};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Every page of a walk from `start`, following each page's continuation,
/// as served. A cursor page (every part after the first) is checked against
/// the output contract; the first page of a fresh request leaves out what
/// its query names (`drop_echoes`).
async fn walk(server: &MockServer, start: Value) -> Vec<Value> {
    let session = Session::new(server);
    let mut pages = Vec::new();
    let mut input = json!({"queries": [start]});
    for _ in 0..100 {
        let outcome = session
            .runtime
            .run("walk".into(), "ghGetHistoryItem".into(), input.clone())
            .await
            .unwrap_or_else(|error| panic!("{input}: {error:?}"));
        if input.get("cursor").is_some() {
            checks::assert_output_contract("ghGetHistoryItem", &outcome.structured_content);
        }
        let page: Value =
            serde_json::from_str(&outcome.structured_content.to_string()).expect("JSON");
        let next = page.pointer("/next/input").cloned();
        pages.push(page);
        let Some(next) = next else {
            session.close().await;
            return pages;
        };
        input = next;
    }
    panic!("the walk did not end");
}

/// Whether part `n` (from 0) states `field` as `value`: the first page of a
/// fresh request may leave out a value its query names, an echo.
fn names(row: &Value, n: usize, field: &str, value: &Value, query: &Value) -> bool {
    row[field] == *value || (n == 0 && row.get(field).is_none() && query[field] == *value)
}

/// The `rowPart` of each page's one row, `(part, of)`.
fn parts(pages: &[Value]) -> Vec<(u64, u64)> {
    pages
        .iter()
        .filter_map(|page| {
            let part = page.pointer("/results/0/rowPart")?;
            Some((part["part"].as_u64()?, part["of"].as_u64()?))
        })
        .collect()
}

/// A workflow run of a matrix build: its jobs and their steps fill several
/// pages, one job alone more than a page, so the run's row and that job's
/// element split. Every part names the run (`runId`, `name`, `headRef`)
/// and each job element it holds (`jobId`, `name`).
#[tokio::test]
async fn every_part_of_a_split_run_names_the_run_and_each_job() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/actions/runs/7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 7, "name": "CI", "path": ".github/workflows/ci.yml",
            "display_title": "a change", "event": "push", "status": "completed",
            "conclusion": "success", "head_branch": "feature/split", "head_sha": "5".repeat(40),
            "run_number": 3, "run_attempt": 1, "actor": {"login": "a"},
            "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T01:00:00Z"
        })))
        .mount(&server)
        .await;
    let step = |n: usize| {
        json!({"number": n, "name": format!("run the matrix step {n:03} of this build in its own shell"),
               "status": "completed", "conclusion": "success"})
    };
    let jobs = (0..12usize)
        .map(|job| {
            let steps = if job == 0 { 400 } else { 30 };
            json!({"id": 100 + job, "name": format!("test (matrix {job:02})"), "status": "completed",
                   "conclusion": "success", "steps": (1..=steps).map(step).collect::<Vec<_>>()})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/actions/runs/7/jobs"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"total_count": jobs.len(), "jobs": jobs})),
        )
        .mount(&server)
        .await;
    let query = json!({"operation": "workflowRun", "owner": "a", "repo": "b", "runId": 7});
    let pages = walk(&server, query.clone()).await;
    let split = parts(&pages);
    assert!(
        split.len() >= 2 && split.len() == pages.len(),
        "the run splits into parts: {split:?}"
    );
    let mut steps_of = std::collections::BTreeMap::<u64, usize>::new();
    for (n, page) in pages.iter().enumerate() {
        let row = data(page);
        for (field, value) in [
            ("runId", json!(7)),
            ("name", json!("CI")),
            ("headRef", json!("feature/split")),
        ] {
            assert!(
                names(row, n, field, &value, &query),
                "part {} drops {field}: {row}",
                n + 1
            );
        }
        for job in row["jobs"].as_array().into_iter().flatten() {
            let id = job["jobId"]
                .as_u64()
                .expect("each job part names its jobId");
            assert_eq!(
                job["name"],
                json!(format!("test (matrix {:02})", id - 100)),
                "part {} drops job {id}'s name: {job}",
                n + 1
            );
            *steps_of.entry(id).or_default() += job["steps"].as_array().map_or(0, Vec::len);
        }
    }
    // The parts joined rebuild every job's steps once.
    assert_eq!(steps_of.len(), 12, "{steps_of:?}");
    for (id, steps) in steps_of {
        assert_eq!(steps, if id == 100 { 400 } else { 30 }, "job {id}");
    }
}

/// A commit read by a branch name whose message outgrows a page: every
/// part of its row names the branch it read (`ref`) beside `commitSha`.
#[tokio::test]
async fn every_part_of_a_split_commit_names_its_ref() {
    let server = MockServer::builder().start().await;
    let sha = "6".repeat(40);
    let message = (0..400)
        .map(|n| format!("line {n:03} of a long squash message that lists every change"))
        .collect::<Vec<_>>()
        .join("\n");
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/main"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "sha": sha,
            "commit": {"message": message, "author": {"name": "a", "date": "2026-01-01T00:00:00Z"}},
            "parents": [{"sha": "1".repeat(40)}],
            "files": []
        })))
        .mount(&server)
        .await;
    let query = json!({"operation": "commit", "owner": "a", "repo": "b", "ref": "main"});
    let pages = walk(&server, query.clone()).await;
    let split = parts(&pages);
    assert!(
        split.len() >= 2,
        "the commit splits into parts: {split:?} {pages:?}"
    );
    let mut joined = String::new();
    for (n, page) in pages.iter().enumerate() {
        let row = data(page);
        assert!(
            names(row, n, "ref", &json!("main"), &query),
            "part {} drops ref: {row}",
            n + 1
        );
        assert_eq!(row["commitSha"], json!(sha), "part {}: {row}", n + 1);
        joined.push_str(row["message"].as_str().unwrap_or_default());
    }
    assert_eq!(joined, message);
}
