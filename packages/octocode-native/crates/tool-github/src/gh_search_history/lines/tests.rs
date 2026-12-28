//! Lines spell their object rows losslessly: every fact the object states is
//! a token, and an object a line cannot spell stays the object.
use super::*;
use serde_json::json;

/// The tokens of a line before its title, and the title.
fn split(line: &Value) -> (Vec<String>, String) {
    let line = line.as_str().unwrap_or_else(|| panic!("a line: {line}"));
    let (head, title) = line.split_once(": ").expect("title separator");
    (
        head.split(' ').map(str::to_owned).collect(),
        title.to_owned(),
    )
}

#[test]
fn a_pull_request_line_states_every_fact_of_its_object() {
    let row = json!({"number": 8869, "title": "rt: abort: on panic", "state": "merged",
        "mergedAt": "2026-12-03T15:05:38Z", "author": "alice",
        "createdAt": "2026-12-01T10:00:00Z", "baseRef": "tokio-1.51.x",
        "updatedAt": "2026-12-04T00:00:00Z", "commentsCount": 0, "totalCommentsCount": 3,
        "reactionCount": 2});
    let (head, title) = split(&pull_request(row));
    assert_eq!(
        title, "rt: abort: on panic",
        "the title keeps its own colons"
    );
    assert_eq!(
        head,
        [
            "8869",
            "2026-12-01T10:00:00Z",
            "alice",
            "merged@2026-12-03T15:05:38Z",
            "base=tokio-1.51.x",
            "updated@2026-12-04T00:00:00Z",
            "comments=0",
            "totalComments=3",
            "reactions=2"
        ]
    );
}

#[test]
fn a_row_of_another_repository_names_it_in_its_id() {
    let row = json!({"number": 7, "owner": "o", "repo": "r", "title": "t", "state": "open",
        "author": "ada", "createdAt": "2026-01-01T00:00:00Z"});
    let (head, _) = split(&issue(row));
    assert_eq!(head[0], "o/r#7");
    assert_eq!(head[3], "open");
}

/// Labels, a body or a picked key the line has no token for, and an author
/// that is no single token, keep the object.
#[test]
fn a_row_a_line_cannot_spell_stays_the_object() {
    let base = json!({"number": 1, "title": "t", "state": "open", "author": "ada",
        "createdAt": "2026-01-01T00:00:00Z"});
    for (key, value) in [
        ("labels", json!(["bug"])),
        ("body", json!("text")),
        ("author", json!("Ada Lovelace")),
        ("author", json!("ada:")),
    ] {
        let mut row = base.clone();
        row[key] = value;
        assert_eq!(pull_request(row.clone()), row, "{key}");
        assert_eq!(issue(row.clone()), row, "{key}");
    }
    // A row without its date (a `fields` pick left it out) keeps the line,
    // the slot `-`; a value that is itself `-` would read as that slot, so
    // that row stays the object.
    let mut without_date = base.clone();
    without_date
        .as_object_mut()
        .expect("row")
        .remove("createdAt");
    let line = issue(without_date);
    assert!(
        line.as_str()
            .is_some_and(|line| line.split(' ').nth(1) == Some("-")),
        "{line}"
    );
    let mut dashed = base.clone();
    dashed["author"] = json!("-");
    assert_eq!(issue(dashed.clone()), dashed);
}

#[test]
fn a_commit_line_names_a_merge_a_committer_and_each_changed_file() {
    let row = json!({"commitSha": "abc", "committedAt": "2026-01-01T00:00:00Z",
        "author": "dev@example.com", "messageHeadline": "fix: it", "merge": true,
        "committer": "bot", "files": ["+2", "-1=src/a.rs"]});
    let (head, title) = split(&commit(row));
    assert_eq!(
        head,
        [
            "abc",
            "2026-01-01T00:00:00Z",
            "dev@example.com",
            "merge",
            "committer=bot",
            "+2",
            "-1=src/a.rs"
        ]
    );
    assert_eq!(title, "fix: it");
    let spaced = json!({"commitSha": "abc", "committedAt": "2026-01-01T00:00:00Z",
        "author": "dev", "messageHeadline": "x", "files": ["+1=src/a b.rs"]});
    assert_eq!(
        commit(spaced.clone()),
        spaced,
        "a path with a space keeps the object"
    );
}

#[test]
fn a_run_line_states_its_outcome_and_names_its_workflow_once_per_page() {
    let run = |id: u64, path: &str, name: &str| {
        json!({"runId": id, "workflow": path, "name": name, "title": "ci: x",
            "event": "push", "status": "completed", "conclusion": "failure",
            "headRef": "main", "headCommitSha": "3e85c6c1", "runNumber": 9, "attempt": 2,
            "author": "ada", "createdAt": "2026-12-01T00:00:00Z",
            "updatedAt": "2026-12-01T00:10:00Z", "pullRequests": [4, 5]})
    };
    let runs = [run(1, "ci.yml", "CI"), run(2, "lint.yml", "Lint and test")];
    let names = workflow_names(&runs);
    assert_eq!(names.len(), 2);
    assert_eq!(names["lint.yml"], "Lint and test");
    let line = workflow_run(runs[1].clone(), &names, true);
    let (head, title) = split(&line);
    assert_eq!(
        head,
        [
            "2",
            "2026-12-01T00:00:00Z",
            "ada",
            "failure",
            "event=push",
            "ref=main",
            "sha=3e85c6c1",
            "runNumber=9",
            "attempt=2",
            "updated@2026-12-01T00:10:00Z",
            "pr=4,5",
            "workflow=lint.yml"
        ]
    );
    assert_eq!(title, "ci: x");
    let page = json!({"workflows": names, "workflowRuns": [line]});
    assert_eq!(parse::line_row(&page, "workflowRuns", 0), runs[1]);
    let one = workflow_run(runs[0].clone(), &names, false);
    assert!(!one.as_str().expect("line").contains("workflow="), "{one}");
    // A run whose name differs from its workflow's stated name keeps it.
    let renamed = run(3, "ci.yml", "Old CI");
    assert_eq!(workflow_run(renamed.clone(), &names, false), renamed);
    // In progress: the status is the outcome.
    let mut running = run(4, "ci.yml", "CI");
    running["status"] = json!("in_progress");
    running.as_object_mut().expect("row").remove("conclusion");
    let (head, _) = split(&workflow_run(running, &names, false));
    assert_eq!(head[3], "in_progress");
}

/// A megabyte headline is evidence the line keeps whole, with its SHA and
/// date in front: the response pager, not the row, splits what one page
/// cannot hold.
#[test]
fn a_megabyte_headline_stays_whole_behind_its_sha() {
    let headline = "x: ".repeat(350_000);
    let row = json!({"commitSha": "a".repeat(40), "committedAt": "2026-01-01T00:00:00Z",
        "author": "dev", "messageHeadline": headline});
    let line = commit(row);
    let (head, title) = split(&line);
    assert_eq!(head[0], "a".repeat(40));
    assert_eq!(title, headline);
}

#[test]
fn numeric_base_ref_round_trips_as_text_beside_counts() {
    let row = json!({"number": 3, "baseRef": "001", "commentsCount": 1, "title": "a: base=2"});
    let page = json!({"pullRequests": [pull_request(row.clone())]});
    assert_eq!(parse::line_row(&page, "pullRequests", 0), row);
}
