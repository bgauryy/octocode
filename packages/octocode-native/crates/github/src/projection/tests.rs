use super::*;

fn request() -> PullListRequest {
    PullListRequest {
        owner: "o".into(),
        repo: "r".into(),
        state: None,
        head: None,
        base: None,
        sort: None,
        order: None,
        page: 1,
        per_page: 1,
    }
}

#[test]
fn list_constraints_preserve_order_and_closed_includes_merged() {
    let mut r = request();
    let default = connection_variables(&r, None).unwrap();
    assert!(default["states"].is_null());
    assert_eq!(
        default["order"],
        json!({"field":"CREATED_AT","direction":"DESC"})
    );
    r.state = Some("closed".into());
    r.sort = Some("updated".into());
    r.order = Some("asc".into());
    let vars = connection_variables(&r, Some("cursor")).unwrap();
    assert_eq!(vars["states"], json!(["CLOSED", "MERGED"]));
    assert_eq!(
        vars["order"],
        json!({"field":"UPDATED_AT","direction":"ASC"})
    );
    assert_eq!(vars["after"], "cursor");
    r.state = Some("open".into());
    assert_eq!(
        connection_variables(&r, None).unwrap()["states"],
        json!(["OPEN"])
    );
    r.head = Some("fork:branch".into());
    assert!(connection_variables(&r, None).is_none());
    r.head = None;
    r.sort = Some("comments".into());
    assert!(connection_variables(&r, None).is_none());
}

#[test]
fn require_complete_progress_and_matching_identity() {
    let r = request();
    let first = json!({"nameWithOwner":"O/R","pullRequests":{"totalCount":2,"pageInfo":{"hasNextPage":true,"endCursor":"next"},"nodes":[{"number":9,"title":"Fix","body":""}]}});
    let read = |repo| pull_page(repo, &r, PullProjection::default(), None);
    let result = read(first.clone()).unwrap();
    assert_eq!(result.list_total, Some(2));
    assert_eq!(result.end_cursor.as_deref(), Some("next"));
    assert!(pull_page(first.clone(), &r, PullProjection::default(), Some("next")).is_none());
    for path in [
        "/nameWithOwner",
        "/pullRequests/nodes/0",
        "/pullRequests/nodes/0/body",
        "/pullRequests/pageInfo/endCursor",
        "/pullRequests/totalCount",
    ] {
        let mut bad = first.clone();
        bad.pointer_mut(path).unwrap().take();
        assert!(read(bad).is_none(), "{path}");
    }
    let empty = json!({"nameWithOwner":"o/r","pullRequests":{"totalCount":0,"pageInfo":{"hasNextPage":false},"nodes":[]}});
    assert_eq!(read(empty).unwrap().list_total, Some(0));
}

#[test]
fn preserve_bots_merged_dates_deleted_authors_and_bases() {
    let mut item = json!({"state":"MERGED","created_at":"date","updated_at":"date","merged_at":"date","user":{"login":"ci","__typename":"Bot"},"baseRefName":"release"});
    normalize_pull(&mut item, PullProjection::SUMMARY, Some("main")).unwrap();
    assert_eq!(item["user"]["login"], "ci[bot]");
    assert_eq!(item["base"]["ref"], "release");
    assert_eq!(item["state"], "closed");
    assert_eq!(item["merged_at"], "date");
    let mut deleted = json!({"state":"OPEN","created_at":"date","updated_at":"date","merged_at":null,"user":null,"baseRefName":"main"});
    normalize_pull(&mut deleted, PullProjection::SUMMARY, Some("main")).unwrap();
    assert_eq!(deleted["base"]["ref"], "main");
    assert_eq!(deleted["base"]["repo"]["default_branch"], "main");
    assert!(deleted["user"].is_null());
}

#[test]
fn summary_keeps_visibility_and_does_not_guess_missing_facts() {
    let mut repo = json!({"full_name":"o/r","name":"r","html_url":"url","visibility":"INTERNAL","archived":false,"fork":true,"description":null,"stargazers_count":0,"defaultBranchRef":{"name":"main"},"primaryLanguage":null,"license":null,"pushed_at":null});
    let item = repository_row(repo.clone(), &[]).unwrap();
    assert_eq!(item.visibility, "internal");
    assert_eq!(item.fork, Some(true));
    assert_eq!(item.default_branch, "main");
    repo["visibility"] = Value::Null;
    assert!(repository_row(repo, &[]).is_none());
}

#[test]
fn equal_titles_need_distinct_pull_identities() {
    let mut r = request();
    r.per_page = 2;
    let mut repo = json!({"nameWithOwner":"o/r","pullRequests":{"totalCount":2,"pageInfo":{"hasNextPage":false},"nodes":[{"number":9,"title":"Fix","body":""},{"number":8,"title":"Fix","body":""}]}});
    let read = |repo| pull_page(repo, &r, PullProjection::default(), None);
    let page = read(repo.clone()).unwrap();
    assert_eq!(page.items[0]["number"], 9);
    assert_eq!(page.items[1]["number"], 8);
    repo["pullRequests"]["nodes"][1]["number"] = json!(9);
    assert!(read(repo).is_none());
}

#[test]
fn sparse_projection_keeps_scanner_context_and_checks_selected_facts() {
    let selected = PullProjection {
        author: true,
        ..Default::default()
    };
    let doc = selected.document();
    assert!(doc.contains("nodes{number title body user:author{login __typename}}"));
    assert!(!doc.contains("defaultBranchRef"));
    let mut repo = json!({"nameWithOwner":"o/r","pullRequests":{"totalCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{"number":9,"title":"Fix","body":"scan me","user":{"login":"ci","__typename":"Bot"}}]}});
    let page = pull_page(repo.clone(), &request(), selected, None).unwrap();
    assert_eq!(page.items[0]["user"]["login"], "ci[bot]");
    assert_eq!(page.items[0]["body"], "scan me");
    repo["pullRequests"]["nodes"][0]
        .as_object_mut()
        .unwrap()
        .remove("user");
    assert!(pull_page(repo, &request(), selected, None).is_none());
}

#[test]
fn a_short_cursor_page_cannot_hide_remaining_rows() {
    let mut r = request();
    r.page = 2;
    let mut repo = json!({"nameWithOwner":"o/r","pullRequests":{"totalCount":3,"pageInfo":{"hasNextPage":false},"nodes":[{"number":8,"title":"Fix","body":""}]}});
    let read = |repo| pull_page(repo, &r, PullProjection::default(), Some("next"));
    assert!(read(repo.clone()).is_none());
    repo["pullRequests"]["totalCount"] = json!(2);
    assert_eq!(read(repo).unwrap().items[0]["number"], 8);
}

#[test]
fn a_branch_and_license_read_requires_its_two_facts_and_visibility() {
    let fields = ["license".to_owned(), "defaultBranch".to_owned()];
    let query = repository_document(&fields);
    assert!(query.contains("license:licenseInfo"));
    assert!(!query.contains("description"));
    assert!(!query.contains("primaryLanguage"));
    let repo = json!({"full_name":"o/r","name":"r","html_url":"url","visibility":"PRIVATE","defaultBranchRef":{"name":"main"},"license":{"spdx_id":"MIT"}});
    let item = repository_row(repo.clone(), &fields).unwrap();
    assert_eq!(item.visibility, "private");
    assert_eq!(
        item.license
            .unwrap()
            .0
            .unwrap()
            .spdx_id
            .unwrap()
            .0
            .as_deref(),
        Some("MIT")
    );
    assert!(repository_row(repo.clone(), &[]).is_none());
    for key in ["license", "visibility", "defaultBranchRef"] {
        let mut missing = repo.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(repository_row(missing, &fields).is_none());
    }
}

#[test]
fn sparse_repository_graphql_preserves_nulls_and_leaves_unrequested_facts_out() {
    let repo = json!({"full_name":"o/r","name":"r","html_url":"h","visibility":"PUBLIC",
        "defaultBranchRef":{"name":"main"},"primaryLanguage":null,"description":null,"license":null});
    let fields = [
        "language".to_owned(),
        "description".to_owned(),
        "license".to_owned(),
    ];
    let row = serde_json::to_value(repository_row(repo.clone(), &fields).unwrap()).unwrap();
    for key in ["description", "language", "license"] {
        assert_eq!(row.get(key), Some(&Value::Null));
    }
    for key in [
        "stargazers_count",
        "forks_count",
        "topics",
        "archived",
        "fork",
    ] {
        assert!(row.get(key).is_none(), "{key}");
    }
    let mut missing = repo;
    missing.as_object_mut().unwrap().remove("description");
    assert!(repository_row(missing, &fields).is_none());
}
