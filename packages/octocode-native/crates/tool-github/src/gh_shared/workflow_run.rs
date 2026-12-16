//! A workflow run as ghSearchHistory lists it and ghGetHistoryItem reads it:
//! one row shape, under the same keys, built from GitHub's run JSON.
use serde_json::{Map, Value, json};

/// The run's summary row: what a run listing row states, under the same keys.
pub fn summary(run: &Value, owner: &str, repo: &str) -> Value {
    let text = |key: &str| run.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut row = Map::new();
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value.filter(|value| !value.is_null()) {
            row.insert(key.to_owned(), value);
        }
    };
    put("runId", run.get("id").cloned());
    put("workflow", text("path").map(Value::from));
    put("name", text("name").map(Value::from));
    put("title", text("display_title").map(Value::from));
    put("event", text("event").map(Value::from));
    put("status", text("status").map(Value::from));
    put("conclusion", text("conclusion").map(Value::from));
    put("headRef", text("head_branch").map(Value::from));
    put("headCommitSha", text("head_sha").map(Value::from));
    put("runNumber", run.get("run_number").cloned());
    put(
        "attempt",
        run.get("run_attempt")
            .filter(|attempt| attempt.as_u64() != Some(1))
            .cloned(),
    );
    put(
        "author",
        run.pointer("/triggering_actor/login")
            .or_else(|| run.pointer("/actor/login"))
            .cloned(),
    );
    put("createdAt", text("created_at").map(Value::from));
    put("updatedAt", text("updated_at").map(Value::from));
    let pulls = own_pull_requests(run, owner, repo);
    if !pulls.is_empty() {
        row.insert("pullRequests".into(), json!(pulls));
    }
    Value::Object(row)
}

/// The run's pull requests in `owner/repo`: GitHub also lists forks' pull
/// requests whose head branch shares the run's name.
fn own_pull_requests(run: &Value, owner: &str, repo: &str) -> Vec<u64> {
    let route = format!("/repos/{owner}/{repo}/pulls/").to_ascii_lowercase();
    run.get("pull_requests")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|pull| {
            pull.get("url")
                .and_then(Value::as_str)
                .is_some_and(|url| url.to_ascii_lowercase().contains(&route))
        })
        .filter_map(|pull| pull.get("number").and_then(Value::as_u64))
        .collect()
}
