//! Row shaping of one page; the reads and broader searches it offers are
//! its [`follow_ups`].
use super::*;
use octocode_test_support::json_fixture;

mod bodies;
mod follow_ups;

/// A ranking exposes its deciding value; `fields` can also request it,
/// including a provider-stated zero, without inflating ordinary rows.
#[test]
fn reaction_rankings_and_picked_fields_keep_the_provider_count() {
    for (operation, collection) in [("issue", "issues"), ("pullRequest", "pullRequests")] {
        for (selection, keep) in [
            (
                json_fixture(r#"{"sort": {"by": "reactionCount", "order": "desc"}}"#),
                true,
            ),
            (json_fixture(r#"{"fields": ["reactionCount"]}"#), true),
            (json!({}), false),
        ] {
            for count in [Some(17), Some(0), None] {
                let mut query = json!({"operation":operation,"owner":"o","repo":"r"});
                query
                    .as_object_mut()
                    .expect("query object")
                    .extend(selection.as_object().expect("selection object").clone());
                let query = HistorySearch::new(serde_json::from_value(query).expect("query"))
                    .expect("search");
                let mut item = json_fixture(
                    r#"{
                        "number": 1,
                        "title": "ranked",
                        "state": "open",
                        "created_at": "2026-01-01T00:00:00Z"
                    }"#,
                );
                if let Some(count) = count {
                    item["reactions"] = json!({"total_count":count});
                }
                let page = octocode_github::HistoryPage {
                    total_count: 1,
                    incomplete_results: false,
                    items: vec![item],
                    warnings: Vec::new(),
                    listed: false,
                    has_more: false,
                    list_total: None,
                    end_cursor: None,
                };
                let paging = super::shape::Paging::new(&page, 1, 10);
                let value = super::shape::shape(&query, page, &paging, String::new());
                assert_eq!(
                    crate::gh_search_history::lines::parse::row(&value, collection, 0)
                        .get("reactionCount"),
                    count.filter(|_| keep).map(Value::from).as_ref(),
                    "{operation} {selection} {count:?}: {value}",
                );
            }
        }
    }
}

#[test]
fn pull_request_rows_normalize_merged_state_from_list_and_search_shapes() {
    let listed = map_pr(&json_fixture(
        r#"{
            "number": 1,
            "title": "listed",
            "state": "closed",
            "merged_at": "2026-09-20T10:00:00Z",
            "user": {"login": "dev"},
            "labels": [],
            "created_at": "2026-09-19T10:00:00Z",
            "comments": 2
        }"#,
    ));
    assert_eq!(listed["state"], "merged");
    assert_eq!(listed["mergedAt"], "2026-09-20T10:00:00Z");
    assert_eq!(listed["author"], "dev");
    assert_eq!(listed["commentsCount"], 2);

    let searched = map_pr(&json_fixture(
        r#"{
            "number": 2,
            "title": "searched",
            "state": "closed",
            "pull_request": {"merged_at": "2026-09-20T11:00:00Z"},
            "user": {"login": "dev"},
            "labels": [],
            "created_at": "2026-09-19T11:00:00Z",
            "comments": 0
        }"#,
    ));
    assert_eq!(searched["state"], "merged");
    assert_eq!(searched["mergedAt"], "2026-09-20T11:00:00Z");

    let closed = map_pr(&json_fixture(
        r#"{
            "number": 3,
            "title": "closed",
            "state": "closed",
            "merged_at": null,
            "user": {"login": "dev"},
            "labels": [],
            "created_at": "2026-09-19T12:00:00Z",
            "comments": 0
        }"#,
    ));
    assert_eq!(closed["state"], "closed");
    assert!(closed.get("mergedAt").is_none());
}

/// A commit with several parents is a merge: its row says so, and an
/// ordinary one carries no flag.
#[test]
fn merge_commits_are_marked() {
    let commit = |parents: serde_json::Value| {
        map_commit_list(
            &json!({"sha":"abc","commit":{"message":"x","author":{"name":"Dev"}},
            "parents": parents}),
        )
    };
    assert_eq!(
        commit(json_fixture(r#"[{"sha": "a"}, {"sha": "b"}]"#))["merge"],
        true
    );
    assert!(
        commit(json_fixture(r#"[{"sha": "a"}]"#))
            .get("merge")
            .is_none()
    );
    assert!(commit(json!([])).get("merge").is_none());
}

/// Row diet: a commit author is its login, else the email the author
/// filter takes back (the name only without either); list rows drop the
/// message body, issue rows drop updatedAt and empty labels, PR rows drop
/// empty labels and zero comment counts.
#[test]
fn history_rows_carry_no_emails_or_empty_fields() {
    let raw = json_fixture(
        r#"{
            "sha": "abc",
            "commit": {
                "message": "Fix (#1)\n\nlong body",
                "author": {
                    "name": "Dev",
                    "email": "dev@example.com",
                    "date": "2026-01-01T00:00:00Z"
                },
                "committer": {"name": "GitHub", "email": "noreply@github.com"}
            },
            "author": {"login": "dev"},
            "committer": {"login": "web-flow"}
        }"#,
    );
    let row = map_commit_list(&raw);
    assert_eq!(row["author"], "dev", "{row}");
    octocode_runtime_base::test_support::checks::assert_absent(&row, "@");
    assert!(row.get("messageBody").is_none(), "{row}");
    assert!(row.get("committer").is_none(), "{row}");
    let unlinked = json_fixture(
        r#"{
            "sha": "abc",
            "commit": {
                "message": "x",
                "author": {"name": "Jun Yang", "email": "jy@e.f"},
                "committer": {"name": "Jun Yang", "email": "jy@e.f"}
            }
        }"#,
    );
    let row = map_commit_list(&unlinked);
    assert_eq!(row["author"], "jy@e.f", "the email filters.author takes");
    assert!(row.get("committer").is_none(), "the same person: {row}");
    let emailless =
        json_fixture(r#"{"sha": "abc", "commit": {"message": "x", "author": {"name": "Dev"}}}"#);
    assert_eq!(map_commit_list(&emailless)["author"], "Dev");
    let other = json_fixture(
        r#"{
            "sha": "abc",
            "commit": {
                "message": "x",
                "author": {"name": "A"},
                "committer": {"name": "B"}
            },
            "author": {"login": "a"},
            "committer": {"login": "b"}
        }"#,
    );
    assert_eq!(map_commit_list(&other)["committer"], "b");
    let issue = map_issue(&json_fixture(
        r#"{
                "number": 1,
                "title": "t",
                "state": "open",
                "user": {"login": "u"},
                "labels": [],
                "created_at": "c",
                "updated_at": "u"
            }"#,
    ));
    // No labels is no field; `updatedAt` is the page's to keep or drop.
    assert!(issue.get("labels").is_none(), "{issue}");
    let by_update = map_issue(&json_fixture(
        r#"{
                "number": 1,
                "updated_at": "u",
                "labels": [{"name": "bug"}]
            }"#,
    ));
    assert_eq!(by_update["updatedAt"], "u");
    assert_eq!(by_update["labels"], json_fixture(r#"["bug"]"#));
    let pr = map_pr(&json_fixture(
        r#"{
            "number": 1,
            "title": "t",
            "state": "open",
            "user": {"login": "u"},
            "labels": [],
            "created_at": "c",
            "comments": 0
        }"#,
    ));
    // No labels is no field; a count GitHub states, 0 included, is a value.
    assert!(pr.get("labels").is_none(), "{pr}");
    assert_eq!(pr["commentsCount"], 0, "{pr}");
}

#[test]
fn empty_history_rows_are_marked_empty() {
    for key in ["pullRequests", "issues", "commits"] {
        let mut value = json!({ key: [] });
        mark_empty(&mut value, false);
        assert_eq!(value["status"], "empty", "{key}");
    }
    let mut more = json_fixture(r#"{"commits": []}"#);
    mark_empty(&mut more, true);
    assert!(more.get("status").is_none());
    let mut rows = json_fixture(r#"{"issues": [{"number": 1}]}"#);
    mark_empty(&mut rows, false);
    assert!(rows.get("status").is_none());
}

/// Every row date is UTC `Z`: commit search reports the committer's own
/// offset, the REST listings already use `Z`.
#[test]
fn row_dates_are_utc() {
    let commit = json_fixture(
        r#"{
            "sha": "abc",
            "commit": {
                "message": "Fix",
                "author": {"name": "Dev", "date": "2024-03-01T01:30:00.000+02:00"}
            }
        }"#,
    );
    assert_eq!(
        crate::gh_shared::commit::row(&commit)["committedAt"],
        "2024-02-29T23:30:00Z"
    );
    assert_eq!(
        map_commit_list(&commit)["committedAt"],
        "2024-02-29T23:30:00Z"
    );
    let pr = map_pr(&json_fixture(
        r#"{
            "number": 1,
            "state": "closed",
            "user": {"login": "u"},
            "created_at": "2024-01-01T10:00:00-01:00",
            "merged_at": "2024-01-02T00:00:00+00:30"
        }"#,
    ));
    assert_eq!(pr["createdAt"], "2024-01-01T11:00:00Z", "{pr}");
    assert_eq!(pr["mergedAt"], "2024-01-01T23:30:00Z", "{pr}");
    let issue = map_issue(&json_fixture(
        r#"{
                "number": 1,
                "created_at": "2024-01-01T10:00:00Z",
                "updated_at": "2024-01-01T10:00:00+01:00"
            }"#,
    ));
    assert_eq!(issue["createdAt"], "2024-01-01T10:00:00Z", "{issue}");
    assert_eq!(issue["updatedAt"], "2024-01-01T09:00:00Z", "{issue}");
}

/// An empty search offers one runnable batch: the same search once without
/// each narrowing filter (qualifiers, the date window, then keywords;
/// A commit row whose headline ends in `(#N)` names the PR; only the
/// trailing suffix counts (a revert names the reverting PR).
#[test]
fn a_squash_headline_names_its_pull_request_once() {
    let commit =
        |message: &str| json!({"sha":"abc","commit":{"message":message,"author":{"name":"Dev"}}});
    for (message, number) in [
        ("x (#123)", Some(123)),
        ("Revert \"y (#1)\" (#2)\n\nbody", Some(2)),
        ("(#12) prefix", None),
        ("fix (#abc)", None),
    ] {
        for row in [
            crate::gh_shared::commit::row(&commit(message)),
            map_commit_list(&commit(message)),
        ] {
            // The headline states the number; the row adds no copy of it.
            assert!(row.get("prNumber").is_none(), "{row}");
            let headline = row["messageHeadline"].as_str().unwrap_or_default();
            assert_eq!(
                crate::gh_shared::commit::headline_pull_request(headline),
                number,
                "{message}: {row}"
            );
        }
    }
}

/// Issue rows carry the discussion size like PR rows, 0 included: only a
/// count GitHub does not state is absent.
#[test]
fn issue_rows_carry_the_stated_comment_count() {
    let issue = |comments: u64| {
        map_issue(&json!({"number":1,"title":"t","state":"open","comments":comments}))
    };
    assert_eq!(issue(105)["commentsCount"], 105);
    assert_eq!(issue(0)["commentsCount"], 0);
    let unstated = map_issue(&json_fixture(
        r#"{"number": 1, "title": "t", "state": "open"}"#,
    ));
    assert!(unstated.get("commentsCount").is_none(), "{unstated}");
}

/// A row drops what its query already says, the filtered `state`, and keeps
/// its `createdAt` beside `mergedAt`: the date a creation-ordered list (the
/// default) is sorted by.
#[test]
fn rows_drop_the_filtered_state_and_keep_a_merged_rows_created_at() {
    let merged = || {
        map_pr(&json_fixture(
            r#"{
                "number": 1,
                "title": "t",
                "state": "closed",
                "merged_at": "2026-09-20T10:00:00Z",
                "user": {"login": "dev"},
                "created_at": "2026-09-19T10:00:00Z"
            }"#,
        ))
    };
    let mut row = merged();
    super::rows::drop_implied(&mut row, Some("merged"), &[]);
    assert!(row.get("state").is_none(), "{row}");
    assert_eq!(row["createdAt"], "2026-09-19T10:00:00Z");
    assert_eq!(row["mergedAt"], "2026-09-20T10:00:00Z");
    // A key the caller picked is what they asked for: it stays.
    let mut row = merged();
    let picked = ["state", "createdAt"].map(String::from);
    super::rows::drop_implied(&mut row, Some("merged"), &picked);
    assert_eq!(row["state"], "merged");
    // `closed` also lists merged PRs: their state stays.
    let mut row = merged();
    super::rows::drop_implied(&mut row, Some("closed"), &[]);
    assert_eq!(row["state"], "merged");
    assert_eq!(row["createdAt"], "2026-09-19T10:00:00Z");
}

#[test]
fn fields_keep_the_row_id_then_the_picked_keys_in_request_order() {
    let row = json_fixture(r#"{"number": 1, "title": "t", "state": "open", "author": "a"}"#);
    let keys = ["title", "state", "missing"].map(String::from);
    let picked = pick_fields(row.clone(), &["number"], &keys);
    assert_eq!(
        picked,
        json_fixture(r#"{"number": 1, "title": "t", "state": "open"}"#)
    );
    assert_eq!(
        picked
            .as_object()
            .map(|row| row.keys().cloned().collect::<Vec<_>>()),
        Some(vec![
            "number".to_owned(),
            "title".to_owned(),
            "state".to_owned()
        ])
    );
    // No pick keeps the row whole.
    assert_eq!(
        pick_fields(row, &["number"], &[]),
        json_fixture(r#"{"number": 1, "title": "t", "state": "open", "author": "a"}"#)
    );
}

/// Saved history rows carry the repository required to read their item.
#[test]
fn cross_repository_rows_name_owner_and_repo() {
    let item = json_fixture(
        r#"{
            "number": 3,
            "repository_url": "https://api.github.com/repos/acme/widget"
        }"#,
    );
    for ((owner, repo), expected) in [
        (
            (None, None),
            json_fixture(r#"{"owner": "acme", "repo": "widget"}"#),
        ),
        (
            (Some("Acme"), None),
            json_fixture(r#"{"owner": "acme", "repo": "widget"}"#),
        ),
        (
            (Some("other"), None),
            json_fixture(r#"{"owner": "acme", "repo": "widget"}"#),
        ),
        (
            (Some("acme"), Some("widget")),
            json_fixture(r#"{"owner": "acme", "repo": "widget"}"#),
        ),
    ] {
        let mut row = json!({});
        rows::name_repository(&mut row, &item, owner, repo);
        assert_eq!(row, expected, "{owner:?}/{repo:?}");
    }
    let mut listed = json_fixture(r#"{"commitSha": "abc"}"#);
    rows::name_repository(&mut listed, &json!({}), Some("acme"), Some("widget"));
    assert_eq!(
        listed,
        json_fixture(r#"{"commitSha": "abc", "owner": "acme", "repo": "widget"}"#)
    );
}

/// `effectiveQuery` restates the request in GitHub's search syntax. It
/// explains an answer the rows do not (nothing matched, or GitHub cut the
/// search short); beside a whole page of rows it is left out.
#[test]
fn the_search_terms_are_said_only_where_the_rows_do_not_explain_the_answer() {
    let query: GhSearchHistoryQuery = serde_json::from_value(json_fixture(
        r#"{
            "operation": "pullRequest",
            "owner": "o",
            "repo": "r",
            "keywords": ["fix"]
        }"#,
    ))
    .expect("query");
    let query = search(&query).expect("search");
    let shaped = |items: Vec<Value>, incomplete: bool| {
        let page = octocode_github::HistoryPage {
            total_count: items.len(),
            incomplete_results: incomplete,
            items,
            warnings: Vec::new(),
            listed: false,
            has_more: false,
            list_total: None,
            end_cursor: None,
        };
        let paging = super::shape::Paging::new(&page, 1, 10);
        super::shape::shape(&query, page, &paging, "fix is:pr repo:o/r".to_owned())
    };
    let row = || {
        json_fixture(
            r#"{
                "number": 1,
                "title": "t",
                "state": "open",
                "user": {"login": "a"},
                "created_at": "2026-01-01T00:00:00Z"
            }"#,
        )
    };
    let hit = shaped(vec![row()], false);
    assert_eq!(
        crate::gh_search_history::lines::parse::row(&hit, "pullRequests", 0)["number"],
        1,
        "{hit}"
    );
    assert!(hit.get("effectiveQuery").is_none(), "{hit}");
    let empty = shaped(Vec::new(), false);
    assert_eq!(empty["effectiveQuery"], "fix is:pr repo:o/r", "{empty}");
    let cut = shaped(vec![row()], true);
    assert_eq!(cut["effectiveQuery"], "fix is:pr repo:o/r", "{cut}");
}

/// A `labels` pick states every label of a row, the ones the `labels` filter
/// requires included: a row without them reads as an unlabelled one.
#[test]
fn picked_labels_include_the_ones_the_filter_requires() {
    for (operation, rows) in [("issue", "issues"), ("pullRequest", "pullRequests")] {
        let page = shaped_page(
            json!({
                "operation": operation, "owner": "o", "repo": "r",
                "filters": {"labels": ["bug"]}, "fields": ["number", "labels"]
            }),
            vec![
                json!({"number": 1, "labels": [{"name": "bug"}, {"name": "area: cli"}]}),
                json!({"number": 2, "labels": [{"name": "Bug"}]}),
            ],
        );
        let labels = |index| {
            crate::gh_search_history::lines::parse::row(&page, rows, index)["labels"].clone()
        };
        assert_eq!(labels(0), json!(["bug", "area: cli"]), "{page}");
        assert_eq!(labels(1), json!(["Bug"]), "{page}");
    }
}

/// One shaped page of `items` for the query `row`, its provider total being
/// the items listed (a search, not a REST list).
fn shaped_page(row: Value, items: Vec<Value>) -> Value {
    let query = HistorySearch::new(serde_json::from_value(row).expect("query")).expect("search");
    let page = octocode_github::HistoryPage {
        total_count: items.len(),
        incomplete_results: false,
        items,
        warnings: Vec::new(),
        listed: false,
        has_more: false,
        list_total: None,
        end_cursor: None,
    };
    let paging = super::shape::Paging::new(&page, 1, 10);
    super::shape::shape(&query, page, &paging, String::new())
}

/// A keyword search's commit rows state what a listing's rows state: a
/// committer other than the author when `fields` picks it, and the merge
/// mark. GitHub's commit search items carry both the committer and parents.
#[test]
fn keyword_commit_rows_carry_the_committer_and_the_merge_mark() {
    let item = json_fixture(
        r#"{
            "sha": "abc",
            "commit": {
                "message": "Fix netrc",
                "author": {"name": "A", "date": "2026-01-01T00:00:00Z"},
                "committer": {"name": "B", "date": "2026-01-02T00:00:00Z"}
            },
            "author": {"login": "a"},
            "committer": {"login": "b"},
            "parents": [{"sha": "p1"}, {"sha": "p2"}]
        }"#,
    );
    let search = json!({"operation":"commit","owner":"o","repo":"r","keywords":["netrc"]});
    let mut picked = search.clone();
    picked["fields"] = json!(["commitSha", "committer", "author"]);
    let value = shaped_page(picked, vec![item.clone()]);
    assert_eq!(
        crate::gh_search_history::lines::parse::row(&value, "commits", 0)["committer"],
        "b",
        "{value}"
    );
    assert_eq!(
        crate::gh_search_history::lines::parse::row(&value, "commits", 0)["author"],
        "a",
        "{value}"
    );
    let value = shaped_page(search, vec![item]);
    let row = crate::gh_search_history::lines::parse::row(&value, "commits", 0);
    assert_eq!(row["merge"], true, "{value}");
    assert!(row.get("committer").is_none(), "{value}");
}

/// `updatedAt` is offered by `fields` on pull requests and issues: a pick
/// returns it whatever the sort. A default row states it only when the page
/// is sorted by it.
#[test]
fn a_picked_updated_at_is_returned_and_a_default_row_keeps_it_only_when_sorted_by_it() {
    let item = json_fixture(
        r#"{
            "number": 1,
            "title": "t",
            "state": "open",
            "user": {"login": "u"},
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-02-01T00:00:00Z"
        }"#,
    );
    for (operation, collection) in [("pullRequest", "pullRequests"), ("issue", "issues")] {
        let updated = |selection: Value| {
            let mut row = json!({"operation":operation,"owner":"o","repo":"r"});
            row.as_object_mut()
                .expect("row")
                .extend(selection.as_object().expect("selection").clone());
            let value = shaped_page(row, vec![item.clone()]);
            crate::gh_search_history::lines::parse::row(&value, collection, 0)
                .get("updatedAt")
                .cloned()
        };
        assert_eq!(
            updated(json!({"fields": ["title", "updatedAt"]})),
            Some(json!("2026-02-01T00:00:00Z")),
            "{operation}: a pick returns it"
        );
        assert_eq!(
            updated(json!({"sort": {"by": "updatedAt", "order": "desc"}})),
            Some(json!("2026-02-01T00:00:00Z")),
            "{operation}: the sort value stays"
        );
        assert_eq!(updated(json!({})), None, "{operation}: a default row");
        assert_eq!(
            updated(json!({"fields": ["title"]})),
            None,
            "{operation}: a pick without it"
        );
    }
}

/// The last page of a REST list states the list's exact size: the pages of
/// `limit` rows before it and its own rows. A middle page knows no size.
#[test]
fn the_last_page_of_a_list_states_its_exact_total() {
    let query = search(&parse(
        r#"{"operation":"commit","owner":"o","repo":"r","path":"src"}"#,
    ))
    .expect("query");
    let page = |items: usize, has_more: bool| octocode_github::HistoryPage {
        total_count: 0,
        incomplete_results: false,
        items: (0..items)
            .map(|n| json!({"sha": format!("{n:040}"), "commit": {"message": "m"}}))
            .collect(),
        warnings: Vec::new(),
        listed: true,
        has_more,
        list_total: None,
        end_cursor: None,
    };
    let last = page(2, false);
    let paging = super::shape::Paging::new(&last, 3, 5);
    let value = super::shape::shape(&query, last, &paging, String::new());
    assert_eq!(value["pagination"]["total"], 12, "{value}");
    assert_eq!(value["pagination"]["offset"], 10, "{value}");
    let middle = page(5, true);
    let paging = super::shape::Paging::new(&middle, 2, 5);
    let value = super::shape::shape(&query, middle, &paging, String::new());
    assert!(value["pagination"].get("total").is_none(), "{value}");
}

#[test]
fn a_projected_page_keeps_its_position_and_scans_the_body_before_picking_titles() {
    let query = search(&parse(
        r#"{"operation":"pullRequest","owner":"o","repo":"r","fields":["title"],"limit":1}"#,
    ))
    .unwrap();
    let mut page = octocode_github::HistoryPage {
        listed: true,
        has_more: true,
        list_total: Some(2),
        end_cursor: Some("provider-position".into()),
        items: vec![
            json!({"number":8,"title":"rotate c7Tvo+hBKqFYY+kv5ZJr3J1TWDtk","body":"key = \"c7Tvo+hBKqFYY+kv5ZJr3J1TWDtk\""}),
        ],
        ..Default::default()
    };
    rows::sanitize_items(&mut page.items, &ContextOnly).unwrap();
    let paging = super::shape::Paging::new(&page, 1, 1);
    let out = super::shape::shape(&query, page, &paging, String::new());
    let next = &out["calls"]["nextPage"]["input"]["queries"][0];
    assert_eq!(next["page"], 2, "{out}");
    assert_eq!(next["after"], "provider-position");
    assert_eq!(next["fields"], json!(["title"]));
    assert!(!out.to_string().contains("c7Tvo+hB"));
    assert!(!out.to_string().contains("key ="));
}

#[test]
fn matching_display_names_do_not_hide_a_distinct_picked_committer() {
    let query =
        json!({"operation":"commit","owner":"o","repo":"r","fields":["author","committer"]});
    let mut item = json!({
        "sha":"abc",
        "author":{"login":"a"}, "committer":{"login":"b"},
        "commit":{
            "message":"test",
            "author":{"name":"Dev","email":"a@example.test"},
            "committer":{"name":"Dev","email":"b@example.test"}
        }
    });
    for (author, committer) in [("a", "b"), ("a@example.test", "b@example.test")] {
        let value = shaped_page(query.clone(), vec![item.clone()]);
        let row = crate::gh_search_history::lines::parse::row(&value, "commits", 0);
        assert_eq!(row["author"], author, "{value}");
        assert_eq!(row["committer"], committer, "{value}");
        item["author"] = Value::Null;
        item["committer"] = Value::Null;
    }
}

#[test]
fn commit_identity_uses_the_best_available_filter_value() {
    let mut item = json!({
        "sha":"abc", "commit":{"message":"test","author":{"name":"Dev"},"committer":{"name":"Dev"}}
    });
    assert!(map_commit_list(&item).get("committer").is_none());
    item["author"] = json!({"login":"a"});
    item["committer"] = json!({"login":"b"});
    item["commit"]["author"]["email"] = json!("shared@example.test");
    item["commit"]["committer"]["email"] = json!("shared@example.test");
    assert_eq!(map_commit_list(&item)["committer"], "b");
}
