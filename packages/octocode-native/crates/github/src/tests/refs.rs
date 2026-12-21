//! Tag-ref listings read every page by their own page number, as many as
//! the request's deadline admits, whatever origin a forwarded `Link` names.
use super::*;
use octocode_test_support::json_fixture;

#[tokio::test]
async fn tag_names_follow_every_linked_page() {
    let server = MockServer::builder().start().await;
    let pages = 25;
    for page in 1..=pages {
        let mut response = ResponseTemplate::new(200)
            .set_body_json(serde_json::json!([{"ref": format!("refs/tags/v{page}")}]));
        if page < pages {
            let next = format!(
                "{}/api/v3/repos/o/r/git/matching-refs/tags?page={}",
                server.uri(),
                page + 1
            );
            response = response.insert_header("link", format!("<{next}>; rel=\"next\""));
        }
        let mock = Mock::given(method("GET")).and(path("/api/v3/repos/o/r/git/matching-refs/tags"));
        mock.and(query_param("page", page.to_string()))
            .and(query_param("per_page", "100"))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    let endpoint = mock_endpoint(&server);
    let names = anonymous_transport(&endpoint)
        .repository_tag_refs(
            "o",
            "r",
            "",
            &RequestContext::with_timeout(Duration::from_secs(10), 1 << 20),
        )
        .await
        .expect("every page")
        .into_iter()
        .map(|tag| tag.name)
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        (1..=pages)
            .map(|page| format!("v{page}"))
            .collect::<Vec<_>>()
    );
}

/// Behind a proxy that forwards GitHub's own `Link` (naming another host),
/// the tags still come whole, in order, each page asked exactly once.
#[tokio::test]
async fn tag_names_behind_a_proxy_read_each_page_once_in_order() {
    let server = MockServer::builder().start().await;
    let pages = 3;
    for page in 1..=pages {
        let mut response = ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"ref": format!("refs/tags/a{page}")},
            {"ref": format!("refs/tags/b{page}")}
        ]));
        if page < pages {
            let next = format!(
                "<https://api.github.com/repos/o/r/git/matching-refs/tags?page={}>; rel=\"next\"",
                page + 1
            );
            response = response.insert_header("link", next);
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/o/r/git/matching-refs/tags"))
            .and(query_param("page", page.to_string()))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    let endpoint = mock_endpoint(&server);
    let names = anonymous_transport(&endpoint)
        .repository_tag_refs(
            "o",
            "r",
            "",
            &RequestContext::with_timeout(Duration::from_secs(10), 1 << 20),
        )
        .await
        .expect("every page")
        .into_iter()
        .map(|tag| tag.name)
        .collect::<Vec<_>>();
    assert_eq!(names, ["a1", "b1", "a2", "b2", "a3", "b3"]);
    let seen = server.received_requests().await.expect("requests");
    assert_eq!(seen.len(), pages, "one request per page");
    for (index, request) in seen.iter().enumerate() {
        assert_eq!(
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "page")
                .map(|(_, v)| v.into_owned()),
            Some((index + 1).to_string()),
            "{}",
            request.url
        );
    }
}

/// A ref listing paged by its caller behind such a proxy: each page states
/// `has_more` from the forwarded link and is asked exactly once, by the
/// configured origin.
#[tokio::test]
async fn ref_pages_behind_a_proxy_state_more_and_are_asked_once() {
    let server = MockServer::builder().start().await;
    let pages = 3;
    for page in 1..=pages {
        let mut response = ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"name": format!("t{page}"), "commit": {"sha": format!("{page:040}")}}
        ]));
        if page < pages {
            let next = format!(
                "<https://api.github.com/repos/o/r/tags?page={}&per_page=1>; rel=\"next\"",
                page + 1
            );
            response = response.insert_header("link", next);
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/o/r/tags"))
            .and(query_param("page", page.to_string()))
            .and(query_param("per_page", "1"))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    let endpoint = mock_endpoint(&server);
    let transport = anonymous_transport(&endpoint);
    let context = RequestContext::with_timeout(Duration::from_secs(10), 1 << 20);
    let mut seen = Vec::new();
    for page in 1..=pages {
        let listed = transport
            .repository_refs("o", "r", RefKind::Tags, page, 1, &context)
            .await
            .expect("page");
        assert_eq!(listed.has_more, page < pages, "page {page}");
        seen.extend(listed.refs.into_iter().map(|row| row.name));
    }
    assert_eq!(seen, ["t1", "t2", "t3"]);
    assert_eq!(
        server.received_requests().await.expect("requests").len(),
        pages,
        "one request per page"
    );
}

/// A tag ref keeps the object its ref names: the tagged object of a
/// lightweight tag, the tag object of an annotated one.
#[tokio::test]
async fn tag_refs_keep_the_object_each_ref_names() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/git/matching-refs/tags"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"[
                {
                    "ref": "refs/tags/rel/1.0",
                    "object": {"sha": "c0ffee", "type": "commit"}
                },
                {
                    "ref": "refs/tags/v1.0",
                    "object": {"sha": "7a9", "type": "tag"}
                },
                {"ref": "refs/tags/bare"}
            ]"#,
        )))
        .mount(&server)
        .await;
    let endpoint = mock_endpoint(&server);
    let tags = anonymous_transport(&endpoint)
        .repository_tag_refs(
            "o",
            "r",
            "",
            &RequestContext::with_timeout(Duration::from_secs(10), 1 << 20),
        )
        .await
        .expect("tag refs");
    assert_eq!(
        tags,
        [
            TagRef {
                name: "rel/1.0".into(),
                object: Some(TagObject::Tagged("c0ffee".into()))
            },
            TagRef {
                name: "v1.0".into(),
                object: Some(TagObject::Annotated("7a9".into()))
            },
            TagRef {
                name: "bare".into(),
                object: None
            },
        ]
    );
}

/// A prefix is GitHub's to answer: the listing asks for the refs under it
/// (one release line reads only its own refs, a path prefix keeps its `/`),
/// and returns only names that start with it.
#[tokio::test]
async fn a_tag_prefix_is_asked_of_github_and_bounds_the_names() {
    let server = MockServer::builder().start().await;
    for (route, names) in [
        (
            "/api/v3/repos/o/r/git/matching-refs/tags/v14.",
            &["v14.0.0", "v14.1.0"][..],
        ),
        (
            "/api/v3/repos/o/r/git/matching-refs/tags/release/",
            &["release/1"][..],
        ),
        (
            "/api/v3/repos/o/r/git/matching-refs/tags",
            &["v14.0.0", "v13.0.0", "../x"][..],
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                names
                    .iter()
                    .map(|name| serde_json::json!({"ref": format!("refs/tags/{name}"), "object": {"sha": "c0ffee", "type": "commit"}}))
                    .collect::<Vec<_>>(),
            ))
            .mount(&server)
            .await;
    }
    let transport = anonymous_transport(&mock_endpoint(&server));
    let context = RequestContext::with_timeout(Duration::from_secs(10), 1 << 20);
    for (prefix, route) in [
        ("v14.", "/api/v3/repos/o/r/git/matching-refs/tags/v14."),
        (
            "release/",
            "/api/v3/repos/o/r/git/matching-refs/tags/release/",
        ),
        // A route segment GitHub cannot carry lists every tag, still bounded.
        ("../", "/api/v3/repos/o/r/git/matching-refs/tags"),
    ] {
        let names = transport
            .repository_tag_refs("o", "r", prefix, &context)
            .await
            .expect("tag refs");
        assert!(!names.is_empty(), "{prefix}");
        assert!(
            names.iter().all(|tag| tag.name.starts_with(prefix)),
            "{prefix}: {names:?}"
        );
        let asked = server.received_requests().await.expect("requests");
        assert_eq!(
            asked
                .last()
                .map(|request| request.url.path().to_owned())
                .as_deref(),
            Some(route)
        );
    }
}

/// A GraphQL responder for `object(oid:$tN)` reads: each asked tag object's
/// answer from `targets` (`None`: GitHub names no object).
/// Branches take a prefix the way tags do: one `matching-refs/heads/<prefix>`
/// read per page (a glob's literal start reads only the branches that can
/// match, not every branch page), each branch with the commit it names.
#[tokio::test]
async fn a_branch_prefix_is_asked_of_github_and_bounds_the_names() {
    let server = MockServer::builder().start().await;
    for (route, names) in [
        (
            "/api/v3/repos/o/r/git/matching-refs/heads/release/",
            &["release/4.x", "release/5.x"][..],
        ),
        (
            "/api/v3/repos/o/r/git/matching-refs/heads",
            &["main", "release/4.x", "../x"][..],
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                names
                    .iter()
                    .map(|name| serde_json::json!({"ref": format!("refs/heads/{name}"), "object": {"sha": "c0ffee", "type": "commit"}}))
                    .collect::<Vec<_>>(),
            ))
            .mount(&server)
            .await;
    }
    let transport = anonymous_transport(&mock_endpoint(&server));
    let context = RequestContext::with_timeout(Duration::from_secs(10), 1 << 20);
    for (prefix, route) in [
        (
            "release/",
            "/api/v3/repos/o/r/git/matching-refs/heads/release/",
        ),
        ("", "/api/v3/repos/o/r/git/matching-refs/heads"),
        // A route segment GitHub cannot carry lists every branch, still bounded.
        ("../", "/api/v3/repos/o/r/git/matching-refs/heads"),
    ] {
        let before = server.received_requests().await.expect("requests").len();
        let branches = transport
            .branch_refs("o", "r", prefix, &context)
            .await
            .expect("branch refs");
        assert!(
            branches
                .iter()
                .all(|named| named.name.starts_with(prefix) && named.sha == "c0ffee"),
            "{prefix}: {branches:?}"
        );
        let asked = server.received_requests().await.expect("requests");
        let paths = asked[before..]
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(paths, [route], "{prefix}");
    }
}

fn tag_targets_answer(
    targets: Vec<(String, Option<serde_json::Value>)>,
) -> impl Fn(&wiremock::Request) -> ResponseTemplate {
    move |request: &wiremock::Request| {
        let body: serde_json::Value = serde_json::from_slice(&request.body).expect("graphql body");
        let mut repository = serde_json::Map::new();
        for (key, value) in body["variables"].as_object().expect("variables") {
            if !key
                .strip_prefix('t')
                .is_some_and(|at| at.parse::<usize>().is_ok())
            {
                continue;
            }
            let answer = targets
                .iter()
                .find(|(object, _)| value == object)
                .and_then(|(_, answer)| answer.clone())
                .unwrap_or(serde_json::Value::Null);
            repository.insert(key.clone(), answer);
        }
        ResponseTemplate::new(200)
            .set_body_json(serde_json::json!({"data": {"repository": repository}}))
    }
}

fn tagged(kind: &str, oid: &str) -> Option<serde_json::Value> {
    Some(serde_json::json!({"target": {"__typename": kind, "oid": oid}}))
}

/// A page of tags costs one GraphQL read per step of tag nesting, never one
/// read per tag: a lightweight tag names its commit as listed, every
/// annotated tag's target is read together, and a tag of a tag is followed
/// to its commit. Results stay in the tags' order.
#[tokio::test]
async fn annotated_tags_read_their_commits_together() {
    let server = MockServer::builder().start().await;
    let (commit, outer, inner, annotated) = (
        "c".repeat(40),
        "a".repeat(40),
        "b".repeat(40),
        "d".repeat(40),
    );
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(tag_targets_answer(vec![
            (outer.clone(), tagged("Tag", &inner)),
            (inner.clone(), tagged("Commit", &commit)),
            (annotated.clone(), tagged("Commit", &"e".repeat(40))),
        ]))
        .mount(&server)
        .await;
    let transport = anonymous_transport(&mock_endpoint(&server));
    let context = with_token("t", Duration::from_secs(10), 1 << 20);
    let tags = [
        TagRef {
            name: "light".into(),
            object: Some(TagObject::Tagged("f".repeat(40))),
        },
        TagRef {
            name: "nested".into(),
            object: Some(TagObject::Annotated(outer.clone())),
        },
        TagRef {
            name: "annotated".into(),
            object: Some(TagObject::Annotated(annotated.clone())),
        },
    ];
    let commits = transport
        .tag_commits("o", "r", &tags, &context)
        .await
        .expect("commits");
    assert_eq!(
        commits,
        [Some("f".repeat(40)), Some(commit), Some("e".repeat(40))]
    );
    let asked = server.received_requests().await.expect("requests");
    assert!(
        asked
            .iter()
            .all(|request| request.url.path() == "/api/graphql"),
        "{asked:?}"
    );
    assert_eq!(asked.len(), 2, "one read per nesting step");
}

/// Tag objects cannot change: a GraphQL answer naming every tag object it
/// was asked is kept, so the same tags listed again send nothing (the
/// ghStructure refs repeat). An answer that names no object for one is not
/// kept: that object may be pushed later.
#[tokio::test]
async fn tag_targets_named_whole_are_kept_and_a_missing_object_is_asked_again() {
    for (missing, expected) in [(false, 1), (true, 2)] {
        let server = MockServer::builder().start().await;
        let (annotated, gone) = ("d".repeat(40), "9".repeat(40));
        // Several objects: the read must name them in one order every time.
        let others = ["a", "b", "c", "f"].map(|digit| digit.repeat(40));
        let mut targets = vec![(annotated.clone(), tagged("Commit", &"e".repeat(40)))];
        targets.extend(
            others
                .iter()
                .map(|other| (other.clone(), tagged("Commit", &"1".repeat(40)))),
        );
        if missing {
            targets.push((gone.clone(), None));
        }
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(tag_targets_answer(targets))
            .mount(&server)
            .await;
        // The REST read of an object GraphQL did not name: GitHub has none.
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404).set_body_string("{\"message\":\"Not Found\"}"))
            .mount(&server)
            .await;
        let mut transport = anonymous_transport(&mock_endpoint(&server));
        transport.set_saved_answers(Some(std::sync::Arc::new(
            super::saved_answers::Memory::default(),
        )));
        let mut tags = vec![TagRef {
            name: "annotated".into(),
            object: Some(TagObject::Annotated(annotated.clone())),
        }];
        tags.extend(others.iter().map(|other| TagRef {
            name: format!("t{other}"),
            object: Some(TagObject::Annotated(other.clone())),
        }));
        if missing {
            tags.push(TagRef {
                name: "gone".into(),
                object: Some(TagObject::Annotated(gone.clone())),
            });
        }
        for _ in 0..2 {
            let context = with_token("t", Duration::from_secs(10), 1 << 20);
            let commits = transport
                .tag_commits("o", "r", &tags, &context)
                .await
                .expect("commits");
            assert_eq!(commits[0], Some("e".repeat(40)));
        }
        let posts = server
            .received_requests()
            .await
            .expect("requests")
            .iter()
            .filter(|request| request.url.path() == "/api/graphql")
            .count();
        assert_eq!(posts, expected, "missing object: {missing}");
    }
}

/// Without GraphQL (an anonymous request), and for any object a GraphQL
/// read leaves unanswered, each tag object is read by REST: the same
/// commits, the transport choice no part of the answer. An object GitHub no
/// longer has leaves its tag without a commit.
#[tokio::test]
async fn tag_objects_graphql_cannot_answer_are_read_by_rest() {
    let server = MockServer::builder().start().await;
    let (answered, unanswered, gone) = ("a".repeat(40), "b".repeat(40), "9".repeat(40));
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(tag_targets_answer(vec![(
            answered.clone(),
            tagged("Commit", &"1".repeat(40)),
        )]))
        .mount(&server)
        .await;
    for (object, commit) in [(&answered, "1".repeat(40)), (&unanswered, "2".repeat(40))] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/o/r/git/tags/{object}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "object": {"sha": commit, "type": "commit"}
            })))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/o/r/git/tags/{gone}")))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json_fixture(r#"{"message": "Not Found"}"#)),
        )
        .mount(&server)
        .await;
    let transport = anonymous_transport(&mock_endpoint(&server));
    let tags = [answered.clone(), unanswered.clone(), gone].map(|object| TagRef {
        name: object.clone(),
        object: Some(TagObject::Annotated(object)),
    });
    let expected = [Some("1".repeat(40)), Some("2".repeat(40)), None];
    // (request, GraphQL reads, REST reads): every object by REST without
    // GraphQL; with it, one read for all, REST for the two it left.
    for (context, graphql, rest) in [
        (
            RequestContext::with_timeout(Duration::from_secs(10), 1 << 20),
            0,
            3,
        ),
        (with_token("t", Duration::from_secs(10), 1 << 20), 1, 2),
    ] {
        let before = server.received_requests().await.expect("requests").len();
        let commits = transport
            .tag_commits("o", "r", &tags, &context)
            .await
            .expect("commits");
        assert_eq!(commits, expected);
        let asked = server.received_requests().await.expect("requests");
        let asked = &asked[before..];
        let posts = asked
            .iter()
            .filter(|request| request.url.path() == "/api/graphql")
            .count();
        assert_eq!(posts, graphql, "{asked:?}");
        assert_eq!(
            asked.len() - posts,
            rest,
            "REST reads only what GraphQL left"
        );
    }
}

#[tokio::test]
async fn low_graphql_quota_reads_tag_targets_by_rest() {
    let server = MockServer::builder().start().await;
    let tag_oid = "a".repeat(40);
    let commit = "1".repeat(40);
    let reset = (crate::tests::epoch_secs() + 3600).to_string();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-remaining", "1")
                .insert_header("x-ratelimit-reset", reset.as_str())
                .insert_header("x-ratelimit-resource", "graphql")
                .set_body_json(serde_json::json!({"data": {"viewer": {"login": "me"}}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/o/r/git/tags/{tag_oid}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "object": {"sha": commit, "type": "commit"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let transport = anonymous_transport(&mock_endpoint(&server));
    let context = with_token("t", Duration::from_secs(10), 1 << 20);
    transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context,
        )
        .await
        .expect("seed quota");
    let tags = [TagRef {
        name: "v1".into(),
        object: Some(TagObject::Annotated(tag_oid)),
    }];
    let commits = transport
        .tag_commits("o", "r", &tags, &context)
        .await
        .expect("commits");
    assert_eq!(commits, [Some(commit)]);
}

#[tokio::test]
async fn pinned_tag_targets_answer_unasked_when_graphql_quota_is_exhausted_or_low() {
    for remaining in ["0", "1"] {
        let server = MockServer::builder().start().await;
        let tag_oid = "a".repeat(40);
        let commit = "1".repeat(40);
        let reset = (crate::tests::epoch_secs() + 3600).to_string();
        let targets = vec![(tag_oid.clone(), tagged("Commit", &commit))];
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(move |request: &wiremock::Request| {
                tag_targets_answer(targets.clone())(request)
                    .insert_header("x-ratelimit-remaining", remaining)
                    .insert_header("x-ratelimit-reset", reset.as_str())
                    .insert_header("x-ratelimit-resource", "graphql")
            })
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let mut transport = anonymous_transport(&mock_endpoint(&server));
        transport.set_saved_answers(Some(std::sync::Arc::new(
            super::saved_answers::Memory::default(),
        )));
        let tags = [TagRef {
            name: "v1".into(),
            object: Some(TagObject::Annotated(tag_oid)),
        }];
        for _ in 0..2 {
            let context = with_token("t", Duration::from_secs(10), 1 << 20);
            let commits = transport
                .tag_commits("o", "r", &tags, &context)
                .await
                .expect("commits");
            assert_eq!(commits, [Some(commit.clone())], "remaining={remaining}");
        }
    }

    // With batch 0 already pinned, only batch 1 counts against quota (`remaining = 2 > 1`).
    let server = MockServer::builder().start().await;
    let commit = "1".repeat(40);
    let reset = (crate::tests::epoch_secs() + 3600).to_string();
    let targets = (0..=crate::MAX_PER_PAGE)
        .map(|idx| (format!("{idx:040x}"), tagged("Commit", &commit)))
        .collect::<Vec<_>>();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(move |request: &wiremock::Request| {
            tag_targets_answer(targets.clone())(request)
                .insert_header("x-ratelimit-remaining", "2")
                .insert_header("x-ratelimit-reset", reset.as_str())
                .insert_header("x-ratelimit-resource", "graphql")
        })
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let mut transport = anonymous_transport(&mock_endpoint(&server));
    transport.set_saved_answers(Some(std::sync::Arc::new(
        super::saved_answers::Memory::default(),
    )));
    let all_tags = (0..=crate::MAX_PER_PAGE)
        .map(|idx| TagRef {
            name: format!("v{idx}"),
            object: Some(TagObject::Annotated(format!("{idx:040x}"))),
        })
        .collect::<Vec<_>>();
    let context = with_token("t", Duration::from_secs(10), 1 << 20);
    // Pin batch 0 (`MAX_PER_PAGE` tags), seeding `remaining = 2`.
    transport
        .tag_commits("o", "r", &all_tags[..crate::MAX_PER_PAGE], &context)
        .await
        .expect("pin batch 0");
    // Now read all `MAX_PER_PAGE + 1` tags: batch 0 is pinned, batch 1 is covered (`2 > 1`).
    let commits = transport
        .tag_commits("o", "r", &all_tags, &context)
        .await
        .expect("read pinned + 1 live batch");
    assert_eq!(commits.len(), crate::MAX_PER_PAGE + 1);
    assert!(
        commits
            .iter()
            .all(|c| c.as_deref() == Some(commit.as_str()))
    );
}

#[tokio::test]
async fn shared_annotated_tag_object_and_converging_chains_peel_every_ref() {
    let server = MockServer::builder().start().await;
    let (commit_shared, commit_converged) = ("1".repeat(40), "2".repeat(40));
    let (shared_obj, signed_outer, listed_inner, branch_a, branch_b, unlisted_inner) = (
        "a".repeat(40),
        "b".repeat(40),
        "c".repeat(40),
        "d".repeat(40),
        "e".repeat(40),
        "f".repeat(40),
    );
    let (cycle_a, cycle_b) = ("8".repeat(40), "9".repeat(40));
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(tag_targets_answer(vec![
            (shared_obj.clone(), tagged("Commit", &commit_shared)),
            (signed_outer.clone(), tagged("Tag", &listed_inner)),
            (listed_inner.clone(), tagged("Commit", &commit_converged)),
            (branch_a.clone(), tagged("Tag", &unlisted_inner)),
            (branch_b.clone(), tagged("Tag", &unlisted_inner)),
            (unlisted_inner.clone(), tagged("Commit", &commit_converged)),
            (cycle_a.clone(), tagged("Tag", &cycle_b)),
            (cycle_b.clone(), tagged("Tag", &cycle_a)),
        ]))
        .mount(&server)
        .await;
    let mut transport = anonymous_transport(&mock_endpoint(&server));
    transport.set_saved_answers(Some(std::sync::Arc::new(
        super::saved_answers::Memory::default(),
    )));
    let tags = [
        TagRef {
            name: "v1".into(),
            object: Some(TagObject::Annotated(shared_obj.clone())),
        },
        TagRef {
            name: "v1-alias".into(),
            object: Some(TagObject::Annotated(shared_obj)),
        },
        TagRef {
            name: "v2-signed".into(),
            object: Some(TagObject::Annotated(signed_outer)),
        },
        TagRef {
            name: "v2".into(),
            object: Some(TagObject::Annotated(listed_inner)),
        },
        TagRef {
            name: "v2-mirror-a".into(),
            object: Some(TagObject::Annotated(branch_a)),
        },
        TagRef {
            name: "v2-mirror-b".into(),
            object: Some(TagObject::Annotated(branch_b)),
        },
        TagRef {
            name: "cyclic".into(),
            object: Some(TagObject::Annotated(cycle_a)),
        },
    ];
    for _ in 0..2 {
        let context = with_token("t", Duration::from_secs(10), 1 << 20);
        let commits = transport
            .tag_commits("o", "r", &tags, &context)
            .await
            .expect("commits");
        assert_eq!(
            commits,
            [
                Some(commit_shared.clone()),
                Some(commit_shared.clone()),
                Some(commit_converged.clone()),
                Some(commit_converged.clone()),
                Some(commit_converged.clone()),
                Some(commit_converged.clone()),
                None,
            ]
        );
    }
    let asked = server.received_requests().await.expect("requests");
    assert_eq!(
        asked.len(),
        2,
        "step 1 (roots), step 2 (unlisted_inner + cycle_b), and zero on the repeat: {asked:?}"
    );
}

#[tokio::test]
async fn graphql_rate_limit_and_cancellation_propagate_from_tag_targets_and_rest_fanout_is_bounded()
{
    // 1. Rate-limited GraphQL propagates without falling back to REST.
    let limited = MockServer::builder().start().await;
    let reset = (crate::tests::epoch_secs() + 3600).to_string();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", reset.as_str())
                .insert_header("x-ratelimit-resource", "graphql")
                .set_body_json(serde_json::json!({
                    "errors": [{"type": "RATE_LIMITED", "message": "API rate limit already exceeded"}]
                })),
        )
        .expect(1)
        .mount(&limited)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&limited)
        .await;
    let transport = anonymous_transport(&mock_endpoint(&limited));
    let tags = [TagRef {
        name: "v1".into(),
        object: Some(TagObject::Annotated("a".repeat(40))),
    }];
    let error = transport
        .tag_commits(
            "o",
            "r",
            &tags,
            &with_token("t", Duration::from_secs(5), 1 << 20),
        )
        .await
        .expect_err("rate limit must propagate");
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);

    // 2a. Cancelled GraphQL across >1 batch stops at batch 0 without REST fallback.
    let many_for_cancel = (0..=crate::MAX_PER_PAGE)
        .map(|idx| TagRef {
            name: format!("c{idx}"),
            object: Some(TagObject::Annotated(format!("{idx:040x}"))),
        })
        .collect::<Vec<_>>();
    let cancelled_server = MockServer::builder().start().await;
    let context = with_token("t", Duration::from_secs(5), 1 << 20);
    let cancel = context.budget.cancellation.clone();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(move |_: &wiremock::Request| {
            cancel.cancel();
            ResponseTemplate::new(503)
        })
        .expect(1)
        .mount(&cancelled_server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&cancelled_server)
        .await;
    let error = anonymous_transport(&mock_endpoint(&cancelled_server))
        .tag_commits("o", "r", &many_for_cancel, &context)
        .await
        .expect_err("cancellation must propagate");
    assert_eq!(error.kind, ProviderErrorKind::Cancelled, "{error:?}");

    // 2b. Per-request GraphQL stall Timeout (while context.check() stays Ok) propagates
    // immediately without sending batch 1 or falling back to REST.
    let timeout_server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(300)))
        .expect(1)
        .mount(&timeout_server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "object": {"sha": "1".repeat(40), "type": "commit"}
        })))
        .expect(0)
        .mount(&timeout_server)
        .await;
    let stall_transport = GitHubTransport::new(
        mock_endpoint(&timeout_server),
        RetryPolicy {
            max_attempts: 1,
            ..RetryPolicy::default()
        },
        GitHubBudget::relaxed(),
    )
    .expect("transport");
    let stall_context = RequestContext::new(
        RequestBudget::with_timeout(Duration::from_secs(5), 1 << 20)
            .with_stall(Duration::from_millis(80)),
        Some(ResolvedCredential::new("t", CredentialSource::Environment)),
    );
    let error = stall_transport
        .tag_commits("o", "r", &many_for_cancel, &stall_context)
        .await
        .expect_err("per-request timeout must propagate");
    assert_eq!(error.kind, ProviderErrorKind::Timeout, "{error:?}");
    assert!(
        stall_context.check().is_ok(),
        "caller deadline remained unspent"
    );

    // 3. REST fallback fan-out is bounded by read_concurrency (never unbounded join_all).
    let fanout = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&fanout)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
            "message": "Bad credentials"
        })))
        .mount(&fanout)
        .await;
    let config = ExecutorConfig {
        global_concurrency: 2,
        ..ExecutorConfig::relaxed()
    };
    let transport = GitHubTransport::new(
        mock_endpoint(&fanout),
        RetryPolicy {
            max_attempts: 1,
            ..RetryPolicy::default()
        },
        Arc::new(GitHubBudget::with_config(config)),
    )
    .expect("transport");
    let many_tags = (0..8)
        .map(|idx| TagRef {
            name: format!("v{idx}"),
            object: Some(TagObject::Annotated(format!("{idx:040x}"))),
        })
        .collect::<Vec<_>>();
    let error = transport
        .tag_commits(
            "o",
            "r",
            &many_tags,
            &with_token("t", Duration::from_secs(5), 1 << 20),
        )
        .await
        .expect_err("REST 401 must propagate");
    assert_eq!(error.kind, ProviderErrorKind::Authentication);
    let rest_sent = fanout
        .received_requests()
        .await
        .expect("requests")
        .into_iter()
        .filter(|request| request.url.path() != "/api/graphql")
        .count();
    assert!(
        rest_sent <= transport.read_concurrency(),
        "REST fan-out ({rest_sent}) must stay within read_concurrency ({})",
        transport.read_concurrency()
    );
}
