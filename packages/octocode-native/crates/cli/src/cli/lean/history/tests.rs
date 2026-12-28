use super::project;
use serde_json::json;

#[test]
fn common_target_is_a_fact_and_never_inferred_from_a_title() {
    let mut page = json!({"pullRequests":[
      "1 - - merged@2026-04-01 base=fix/λ: literal base=alt\n9 - - base=hack",
      "2 - - merged@2026-04-02 base=fix/λ: base=fix/λ: more",
      "3 - - merged@2026-04-03 base=fix/λ comments=1: - -"
    ]});
    let bytes = page.to_string().len();
    project(page.as_object_mut().expect("page"));
    assert_eq!(
        page,
        json!({"baseRef":"fix/λ","pullRequests":[
            "1 merged@2026-04-01: literal base=alt\n9 - - base=hack",
            "2 merged@2026-04-02: base=fix/λ: more",
            "3 merged@2026-04-03 comments=1: - -"
        ]})
    );
    assert!(page.to_string().len() < bytes);
}

#[test]
fn missing_mixed_and_ambiguous_bases_keep_the_facts() {
    for other in [
        json!("3 open author: text base=fix/one"),
        json!("3 open author base=fix/two"),
        json!("3 open author base=fix/one base=fix/two"),
        json!("3 open base=fix/one: not a fact"),
        json!({"number":3,"baseRef":"fix/one"}),
    ] {
        let mut page = json!({"pullRequests":[
            "1 open author base=fix/one",
            "2 open author base=fix/one",
            other
        ]});
        let expected = page.clone();
        project(page.as_object_mut().expect("page"));
        assert_eq!(page, expected);
    }
}

#[test]
fn explicit_page_fact_and_single_issue_retain_their_shapes() {
    let mut page = json!({"baseRef":"declared","pullRequests":["1 - - base=read","2 - - base=read"],"issues":["1 - -: title"]});
    project(page.as_object_mut().expect("page"));
    assert_eq!(
        page,
        json!({"baseRef":"declared","pullRequests":["1 base=read","2 base=read"],"issues":["1 - -: title"]})
    );
}

#[test]
fn issue_titles_keep_their_id_and_every_title_byte() {
    let mut page = json!({"issues":["1 - -: literal - -: title","2 - -: "]});
    project(page.as_object_mut().expect("page"));
    assert_eq!(page, json!({"issueTitles":["1: literal - -: title","2: "]}));
}

#[test]
fn workflow_headers_reuse_unique_names_and_unanimous_events() {
    let mut page = json!({
        "workflows":{".github/workflows/ci.yml":"ci",".github/workflows/release.yml":"release"},
        "workflowRuns":[
            "1 t a failure event=pull_request ref=one workflow=.github/workflows/ci.yml: workflow=.github/workflows/release.yml: event=push",
            "2 t b success event=pull_request ref=two workflow=.github/workflows/release.yml: λ\nworkflowName=ci"
        ]
    });
    let mut batch = page.clone();
    let original_size = page.to_string().len();
    project(page.as_object_mut().expect("page"));
    assert_eq!(page["event"], "pull_request");
    assert_eq!(
        page["workflowRuns"],
        json!([
            "1 t a failure ref=one workflowName=ci: workflow=.github/workflows/release.yml: event=push",
            "2 t b success ref=two workflowName=release: λ\nworkflowName=ci"
        ])
    );
    assert!(page.to_string().len() < original_size);
    super::title_lists(batch.as_object_mut().expect("page"));
    assert_eq!(page, batch);
}

#[test]
fn workflow_events_need_every_run_and_an_unoccupied_key() {
    for other in [
        json!("2 t b success: event=pull_request"),
        json!("2 t b success event=push"),
        json!("2 t b success event=pull_request event=push"),
        json!("2 t b success ref=two event=pull_request"),
        json!("2 t b event=pull_request"),
        json!({"event":"pull_request"}),
    ] {
        let mut page = json!({"workflowRuns":["1 t a failure event=pull_request",other]});
        let expected = page.clone();
        project(page.as_object_mut().expect("page"));
        assert_eq!(page, expected);
    }
    let mut page = json!({"event":"push","workflowRuns":["1 t a failure event=push","2 t b failure event=push"]});
    let expected = page.clone();
    project(page.as_object_mut().expect("page"));
    assert_eq!(page, expected);
}

#[test]
fn workflow_names_must_be_short_unique_tokens_from_the_page() {
    for names in [
        json!({".github/workflows/ci.yml":"ci","other":"ci"}),
        json!({".github/workflows/ci.yml":"ci test"}),
        json!({".github/workflows/ci.yml":"ci:"}),
        json!({".github/workflows/ci.yml":"a-very-long-workflow-name"}),
        json!({"other":"ci"}),
    ] {
        let mut page = json!({"workflows":names,"workflowRuns":["1 t a failure workflow=.github/workflows/ci.yml: ci"]});
        let expected = page.clone();
        project(page.as_object_mut().expect("page"));
        assert_eq!(page, expected);
    }
}
