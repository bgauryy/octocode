//! Every body a read shows is the body as GitHub renders it to a reader: an
//! HTML comment (`<!-- … -->`, hidden when rendered) is left out of a pull
//! request's and an issue's body, comments, reviews and review comments,
//! and of the summary previews; a comment written as code (a code span, a
//! fenced block) is text a reader sees and stays. A collapsed `<details>`
//! block that only repeats the comment's visible text folds to one marker.
use super::*;
use octocode_test_support::json_fixture;

/// A pull-request template: hidden prompts, one spanning lines, around the
/// text the author wrote; a comment in a code span and one in a fenced
/// block are code, shown as written.
const TEMPLATE_BODY: &str = "## Summary\n<!-- Describe your change. hidden-prompt -->\nshown-summary: fixes the parser.\n\n## Checklist\n<!--\n  hidden-multiline: tick what applies\n-->\n- [x] shown-tests\n\nInline `<!-- code-span -->` stays.\n\n```html\n<!-- code-fence -->\n```\n";

/// A review bot's finding: a metadata comment before it and an attribution
/// comment after it, both hidden when rendered (CRLF line ends, as GitHub
/// stores many bodies).
const BOT_BODY: &str = "<!-- metadata:{\"confidence\":9} hidden-meta -->\r\nP2: shown-finding about the parser.\r\n\r\n<!-- bot:attribution hidden-attribution -->";

/// A comment inside a sentence; the words on each side stay.
const INLINE_BODY: &str = "shown-review text <!-- hidden-inline --> shown-continues";

/// The words a reader sees in `source` and the comments written as code:
/// every one of them must stay in what the read shows.
fn visible_tokens(source: &str) -> Vec<&str> {
    let mut tokens = source
        .split(|c: char| c.is_whitespace() || c == ':' || c == '`')
        .filter(|word| word.starts_with("shown-"))
        .collect::<Vec<_>>();
    tokens.extend(
        ["<!-- code-span -->", "<!-- code-fence -->"]
            .into_iter()
            .filter(|code| source.contains(code)),
    );
    tokens
}

/// `shown` is `source` as a reader sees it: no hidden comment text, every
/// visible word and code comment kept.
fn assert_shown(source: &str, shown: &Value, out: &Value) {
    let shown = shown.as_str().unwrap_or_else(|| panic!("a body: {out}"));
    assert!(!shown.contains("hidden-"), "{shown:?} in {out}");
    for token in visible_tokens(source) {
        assert!(shown.contains(token), "{token:?} kept: {shown:?} in {out}");
    }
}

async fn mount_discussed_pr(server: &MockServer) {
    mount_json(
        server,
        "/api/v3/repos/o/r/pulls/1",
        200,
        json!({"number":1,"title":"Fix","state":"open","user":{"login":"ada"},
            "head":{"sha":HEAD,"ref":"fix"},"base":{"sha":BASE,"ref":"main"},
            "body":TEMPLATE_BODY,"changed_files":0,"comments":1,"review_comments":1,
            "additions":1,"deletions":1,"created_at":"2024-01-01T00:00:00Z"}),
    )
    .await;
    mount_json(
        server,
        "/api/v3/repos/o/r/issues/1/comments",
        200,
        json!([{"id":1,"user":{"login":"cubic-dev-ai[bot]","type":"Bot"},"body":BOT_BODY,
            "created_at":"2024-01-01T00:00:00Z"}]),
    )
    .await;
    mount_json(
        server,
        "/api/v3/repos/o/r/pulls/1/reviews",
        200,
        json!([{"id":2,"user":{"login":"rev"},"state":"COMMENTED","body":INLINE_BODY,
            "submitted_at":"2024-01-01T00:00:00Z","commit_id":HEAD}]),
    )
    .await;
    mount_json(
        server,
        "/api/v3/repos/o/r/pulls/1/comments",
        200,
        json!([{"id":3,"user":{"login":"cubic-dev-ai[bot]","type":"Bot"},"body":BOT_BODY,
            "path":"src/a.rs","line":3,"side":"RIGHT","commit_id":HEAD,
            "created_at":"2024-01-01T00:00:00Z"}]),
    )
    .await;
}

#[tokio::test]
async fn every_pull_request_body_a_read_shows_leaves_html_comments_out() {
    let server = MockServer::builder().start().await;
    mount_discussed_pr(&server).await;
    let out = read(
        &server,
        json_fixture(
            r#"{"operation":"pullRequest","owner":"o","repo":"r","number":1,
                "sections":["body","comments","reviews","reviewComments"]}"#,
        ),
    )
    .await;
    let pr = &out["pullRequests"][0];
    assert_shown(TEMPLATE_BODY, &pr["body"], &out);
    assert_shown(BOT_BODY, &pr["comments"][0]["body"], &out);
    assert_shown(INLINE_BODY, &pr["reviews"][0]["body"], &out);
    assert_shown(BOT_BODY, &pr["reviewComments"][0]["body"], &out);
    // The text a reader sees is what every count and window measures.
    assert_eq!(
        pr["sectionPagination"]["body"]["total"],
        pr["body"].as_str().map_or(0, |body| body.chars().count()),
        "{out}"
    );

    let summary = read(
        &server,
        json_fixture(r#"{"operation":"pullRequest","owner":"o","repo":"r","number":1}"#),
    )
    .await;
    let preview = &summary["pullRequests"][0]["bodyPreview"];
    assert!(
        !preview.as_str().unwrap_or_default().contains("hidden-"),
        "{summary}"
    );
}

#[tokio::test]
async fn every_issue_body_a_read_shows_leaves_html_comments_out() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/issues/7",
        200,
        json!({"number":7,"title":"Crash","state":"open","user":{"login":"bob"},
            "body":TEMPLATE_BODY,"comments":2,"created_at":"2024-01-01T00:00:00Z",
            "updated_at":"2024-01-02T00:00:00Z"}),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/issues/7/comments",
        200,
        json!([
            {"id":1,"user":{"login":"amy"},"body":INLINE_BODY,"created_at":"2024-01-01T00:00:00Z"},
            {"id":2,"user":{"login":"bot","type":"Bot"},"body":BOT_BODY,"created_at":"2024-01-01T00:00:00Z"}
        ]),
    )
    .await;
    let out = read(
        &server,
        json_fixture(
            r#"{"operation":"issue","owner":"o","repo":"r","number":7,
                "sections":["body","comments"]}"#,
        ),
    )
    .await;
    let issue = &out["issues"][0];
    assert_shown(TEMPLATE_BODY, &issue["body"], &out);
    assert_shown(INLINE_BODY, &issue["comments"][0]["body"], &out);
    assert_shown(BOT_BODY, &issue["comments"][1]["body"], &out);
}

/// A finding whose collapsed agent prompt repeats it word for word.
fn prompt_comment(id: u64, prompt: &str) -> Value {
    json!({"id":id,"user":{"login":"cubic-dev-ai[bot]","type":"Bot"},
        "body":format!("P2: shown-finding: the cache key ignores the locale.\n\n<details>\n<summary>Prompt for AI agents</summary>\n\n```text\n{prompt}\n```\n\n</details>\n\nshown-footer"),
        "path":"src/a.rs","line":3,"side":"RIGHT","commit_id":HEAD,
        "created_at":"2024-01-01T00:00:00Z"})
}

#[tokio::test]
async fn a_prompt_block_that_only_repeats_the_comment_folds_and_one_that_adds_stays() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/pulls/1",
        200,
        json!({"number":1,"title":"Fix","state":"open","user":{"login":"ada"},
            "head":{"sha":HEAD,"ref":"fix"},"base":{"sha":BASE,"ref":"main"},
            "changed_files":0,"review_comments":2,"created_at":"2024-01-01T00:00:00Z"}),
    )
    .await;
    let adds = "Fix it at src/a.rs, line 3: the cache key ignores the locale.";
    mount_json(
        &server,
        "/api/v3/repos/o/r/pulls/1/comments",
        200,
        json!([
            prompt_comment(1, "the cache key\n  ignores the locale."),
            prompt_comment(2, adds)
        ]),
    )
    .await;
    let out = read(
        &server,
        json_fixture(
            r#"{"operation":"pullRequest","owner":"o","repo":"r","number":1,
                "sections":["reviewComments"]}"#,
        ),
    )
    .await;
    assert!(!out.to_string().contains("HTML comments"), "{out}");
    let comments = &out["pullRequests"][0]["reviewComments"];
    let folded = comments[0]["body"].as_str().expect("body");
    assert!(!folded.contains("```"), "the repeat is folded: {out}");
    assert!(folded.contains("Prompt for AI agents"), "{out}");
    assert!(folded.contains("folded"), "the fold is stated: {out}");
    assert!(
        folded.contains("shown-finding") && folded.contains("shown-footer"),
        "{out}"
    );
    let whole = comments[1]["body"].as_str().expect("body");
    assert!(
        whole.contains(adds),
        "a block that adds text stays whole: {out}"
    );
    assert!(!whole.contains("folded"), "{out}");
}

/// A read that shows whole bodies says once that it left comments out: what
/// they held (a bot's metadata, a template's prompts) is otherwise taken for
/// absent. A preview is no whole body, and a read that dropped nothing says
/// nothing.
#[tokio::test]
async fn a_read_that_left_html_comments_out_says_so_once() {
    use octocode_runtime_base::contracts::envelope::NOTICES;
    let server = MockServer::builder().start().await;
    mount_discussed_pr(&server).await;
    let notes = async |sections: Value| {
        let mut row = json!({"operation": "pullRequest", "owner": "o", "repo": "r", "number": 1});
        if sections.is_array() {
            row["sections"] = sections;
        }
        let out = read(&server, row).await;
        assert!(!out.to_string().contains("_omittedHtmlComments"), "{out}");
        out[NOTICES]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|note| note.to_string().contains("HTML comments"))
            .count()
    };
    for (sections, said) in [
        (json!(["body"]), 1),
        (json!(["body", "comments", "reviews", "reviewComments"]), 1),
        (json!(["comments"]), 1),
        (json!(["reviewComments"]), 1),
        (json!(["reviews"]), 1),
        (Value::Null, 0),
    ] {
        assert_eq!(notes(sections.clone()).await, said, "{sections}");
    }
    let server = MockServer::builder().start().await;
    mount_no_closer(&server).await;
    for (number, body, said) in [
        (1, TEMPLATE_BODY, 1),
        (2, "Inline `<!-- code -->` stays.", 0),
    ] {
        mount_json(
            &server,
            &format!("/api/v3/repos/o/r/issues/{number}"),
            200,
            json!({"number": number, "title": "t", "state": "open", "body": body,
                "user": {"login": "ada"}, "labels": [], "comments": 0,
                "created_at": "2024-01-01T00:00:00Z", "updated_at": "2024-01-01T00:00:00Z"}),
        )
        .await;
        let row = json!({"operation": "issue", "owner": "o", "repo": "r", "number": number,
            "sections": ["body"]});
        let out = read(&server, row).await;
        let noted = out[NOTICES].to_string().matches("HTML comments").count();
        assert_eq!(noted, said, "{out}");
    }
}
