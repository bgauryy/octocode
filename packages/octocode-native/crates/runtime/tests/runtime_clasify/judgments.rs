//! State-row judgments: the provider exchange, models, and runtime answer reuse.

use super::{clasify, content_row, noul, provider, sent};
use crate::support::{Run as _, Workspace, clasify_runtime};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

#[tokio::test]
async fn a_content_row_sends_the_questions_unchanged_and_returns_provider_answers_and_its_price() {
    let server = provider(1).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let mut row = content_row();
    row["questions"] = json_fixture(
        r#"{
            "restart": {
                "type": "noul",
                "instructions": {"question": "Requires `action`?", "action": "restart"},
                "criteria": {"true": {"meaning": "yes"}, "false": ["no"]}
            },
            "route": {
                "type": "choice",
                "instructions": "Which procedure?",
                "criteria": {
                    "restart": "Restart.",
                    "hot": ["No restart."],
                    "unknown": null
                }
            },
            "support": {
                "type": "score",
                "instructions": "How direct?",
                "criteria": [{"meaning": "Unrelated."}, ["Mentions it."], "Steps."]
            }
        }"#,
    );
    let out = clasify(&runtime, vec![row.clone()]).await;
    let request = &sent(&server).await[0];
    assert_eq!(request["state"], row["content"]);
    assert_eq!(request["model"], "jev-latest", "the configured default");
    // The questions reach the provider exactly as asked: no brief, preset or
    // renaming. Correlation keys are internal.
    let mut asked = request["questions"]
        .as_object()
        .unwrap()
        .values()
        .cloned()
        .collect::<Vec<_>>();
    asked.sort_by_key(Value::to_string);
    let mut expected = row["questions"]
        .as_object()
        .unwrap()
        .values()
        .cloned()
        .collect::<Vec<_>>();
    expected.sort_by_key(Value::to_string);
    assert_eq!(asked, expected);

    let result = &out["results"][0]["data"];
    assert_eq!(out["results"][0]["index"], 0);
    assert_eq!(result["model"], "jev-1.13.0");
    assert_eq!(
        result["usage"],
        json_fixture(
            r#"{"inputTokens": 40, "outputTokens": 7, "calls": 1, "requestsPlanned": 1, "requestsCeiling": 1}"#
        )
    );
    assert_eq!(
        result["answers"]["restart"],
        json_fixture(r#"{"noul": 0.9}"#)
    );
    assert!(
        result["answers"]["route"].get("type").is_none(),
        "an answer names its type by its value key, not a type field"
    );
    assert_eq!(result["answers"]["route"]["choice"], "restart");
    assert_eq!(
        result["answers"]["route"]["probabilities"],
        json_fixture(r#"{"restart": 1.0, "hot": 0.0, "unknown": 0.0}"#)
    );
    assert_eq!(
        result["answers"]["support"]["score"], 1.5,
        "fractional, never rounded"
    );
    assert_eq!(
        result["answers"]["support"]["legend"],
        json_fixture(
            r#"{
                "0": {"meaning": "Unrelated."},
                "1": ["Mentions it."],
                "2": "Steps."
            }"#
        )
    );
    assert!(
        result.get("hints").is_none(),
        "a state row has no source to read"
    );
    assert!(result.get("replayed").is_none());
    runtime.close().await;
}

#[tokio::test]
async fn a_row_model_and_the_configured_model_reach_the_provider() {
    let server = provider(2).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(
        &workspace,
        &server,
        &[("OCTOCODE_CLASSIFICATION_MODEL", "jev-1.13.0".into())],
    );
    let mut pinned = content_row();
    pinned["model"] = json!("jev-1.14.0");
    clasify(&runtime, vec![content_row(), pinned]).await;
    let mut models = sent(&server)
        .await
        .iter()
        .map(|request| request["model"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    models.sort();
    assert_eq!(models, ["jev-1.13.0", "jev-1.14.0"]);
    runtime.close().await;
}

#[tokio::test]
async fn research_context_wraps_the_state_once_and_changes_the_cache_identity() {
    let server = provider(2).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    for context in ["  Current production behavior\n", "Historical behavior"] {
        let mut row = content_row();
        row["background"] = json!(context);
        clasify(&runtime, vec![row.clone()]).await;
        let requests = sent(&server).await;
        let request = requests.last().unwrap();
        assert_eq!(
            request["state"],
            json!({"context":context,"content":row["content"]})
        );
        for question in request["questions"].as_object().unwrap().values() {
            assert_eq!(question, &row["questions"]["restart"]);
        }
    }
    assert_eq!(sent(&server).await.len(), 2);
    runtime.close().await;
}

/// The goal is the call's, stated once beside `queries`: every row's judge
/// reads it before the row's own background, and the call's reasoning, a
/// belief about the answer, never leaves the machine.
#[tokio::test]
async fn the_calls_goal_reaches_every_rows_judge_and_its_reasoning_never_does() {
    let server = provider(2).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let mut background = content_row();
    background["background"] = json!("Historical behavior");
    let out = runtime
        .run(
            "clasify-goal".into(),
            "clasify".into(),
            json!({
                "mainGoal": "Which steps restart the service",
                "reasoning": "belief-the-config-restarts",
                "queries": [content_row(), background],
            }),
        )
        .await
        .expect("clasify result")
        .structured_content
        .into_value();
    assert!(out.get("warnings").is_none(), "{out}");
    let requests = sent(&server).await;
    let contexts = requests
        .iter()
        .map(|request| request["state"]["context"].as_str().expect("a context"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        contexts,
        std::collections::BTreeSet::from([
            "Goal: Which steps restart the service",
            "Goal: Which steps restart the service\nHistorical behavior",
        ]),
        "{requests:#?}"
    );
    for request in &requests {
        assert!(
            !request.to_string().contains("belief-the-config-restarts"),
            "{request}"
        );
    }
    runtime.close().await;
}

/// A credential in the call's brief is the caller's prose holding a secret:
/// the call is refused before any provider request, with the prose repair.
#[tokio::test]
async fn a_credential_in_the_calls_goal_is_refused_before_any_provider_request() {
    let server = provider(0).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    for field in ["mainGoal", "reasoning"] {
        let mut call = json!({"queries": [content_row()]});
        call[field] = json!("use ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8 to check");
        let refused = runtime
            .run("clasify-secret-goal".into(), "clasify".into(), call)
            .await
            .expect_err("a credential in the brief is refused");
        let shown = format!("{refused:?}");
        assert!(
            shown.contains("remove the credential from the text"),
            "{field}: {shown}"
        );
        assert!(!shown.contains("ghp_a1B2"), "{field}: {shown}");
    }
    assert!(sent(&server).await.is_empty());
    runtime.close().await;
}

/// An identical evaluation (same evidence, questions, prompt, model) is sent
/// once: a later call reuses the answer, says so and bills nothing. Another
/// question is another evaluation and reaches the provider.
#[tokio::test]
async fn an_identical_evaluation_is_reused_unbilled_and_disclosed() {
    let server = provider(2).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let first = clasify(&runtime, vec![content_row()]).await;
    let again = clasify(&runtime, vec![content_row()]).await;
    for out in [&first, &again] {
        assert!(out["results"][0]["data"].get("replayed").is_none(), "{out}");
    }
    assert_eq!(
        again["results"][0]["data"]["answers"],
        first["results"][0]["data"]["answers"]
    );
    let billed = &first["results"][0]["data"]["usage"];
    assert_eq!(
        (billed["calls"].as_u64(), billed["inputTokens"].as_u64()),
        (Some(1), Some(40)),
        "{first}"
    );
    assert!(first["results"][0]["data"].get("warnings").is_none());
    let reused = &again["results"][0]["data"];
    assert_eq!(reused["usage"]["calls"], 0, "{again}");
    assert_eq!(reused["usage"]["inputTokens"], 0, "{again}");
    assert_eq!(reused["usage"]["outputTokens"], 0, "{again}");
    assert!(reused["warnings"].to_string().contains("reused"), "{again}");
    // A different question is a different evaluation.
    let mut other = content_row();
    other["questions"] = json!({"restart":noul("Does `document.text` forbid a restart?")});
    let changed = clasify(&runtime, vec![other]).await;
    assert!(changed["results"][0]["data"].get("replayed").is_none());
    assert_eq!(sent(&server).await.len(), 2);
    runtime.close().await;
}

#[tokio::test]
async fn cache_off_keeps_twins_together_but_repeats_fresh_evaluations() {
    let server = provider(2).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[("OCTOCODE_CACHE", "false".into())]);
    for count in 1..=2 {
        let out = clasify(&runtime, vec![content_row(), content_row()]).await;
        assert_eq!(sent(&server).await.len(), count, "{out}");
        assert_eq!(out["results"][0]["data"]["usage"]["calls"], 1, "{out}");
        assert_eq!(out["results"][1]["data"]["usage"]["calls"], 0, "{out}");
    }
    runtime.close().await;
}

#[tokio::test]
async fn cache_clear_expires_finished_evaluations_of_a_live_server() {
    let server = provider(2).await;
    let workspace = Workspace::new();
    let settings = [("OCTOCODE_STORAGE_MODE", "persistent".into())];
    let runtime = clasify_runtime(&workspace, &server, &settings);
    clasify(&runtime, vec![content_row()]).await;
    let warm = clasify(&runtime, vec![content_row()]).await;
    assert_eq!(warm["results"][0]["data"]["usage"]["calls"], 0, "{warm}");

    workspace
        .runtime(&settings)
        .clear_caches()
        .await
        .expect("clear shared cache");
    let fresh = clasify(&runtime, vec![content_row()]).await;
    assert_eq!(fresh["results"][0]["data"]["usage"]["calls"], 1, "{fresh}");
    assert_eq!(sent(&server).await.len(), 2);
    runtime.close().await;
}

#[tokio::test]
async fn identical_rows_in_one_call_share_one_provider_request() {
    let server = provider(3).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let mut other_model = content_row();
    other_model["model"] = json!("jev-1.14.0");
    let mut other_context = content_row();
    other_context["background"] = json!("Historical behavior");
    let rows = vec![
        content_row(),
        other_model,
        content_row(),
        other_context,
        content_row(),
    ];
    let out = clasify(&runtime, rows).await;
    let results = out["results"].as_array().unwrap();
    assert_eq!(results.len(), 5, "{out}");
    // Twins give one verdict; the request's spend is counted once, on the
    // first of them in input order.
    let verdict = |row: &Value| {
        let mut data = row["data"].clone();
        data.as_object_mut().unwrap().remove("usage");
        data
    };
    for twin in [2, 4] {
        assert_eq!(verdict(&results[0]), verdict(&results[twin]), "{out}");
        assert!(results[twin].get("status").is_none(), "{out}");
    }
    let total = |field: &str| {
        [0, 2, 4]
            .iter()
            .map(|&row| results[row]["data"]["usage"][field].as_u64().unwrap())
            .sum::<u64>()
    };
    assert_eq!(
        (total("inputTokens"), total("outputTokens"), total("calls")),
        (40, 7, 1),
        "{out}"
    );
    assert_eq!(results[0]["data"]["usage"]["calls"], 1, "{out}");
    assert!(
        results
            .iter()
            .all(|row| row["data"].get("replayed").is_none()),
        "{out}"
    );
    // Rows differing in model or context are different evaluations; the
    // three identical rows share one request.
    assert_eq!(sent(&server).await.len(), 3, "{out}");
    runtime.close().await;
}

#[tokio::test]
async fn judgments_are_saved_in_no_storage_mode_so_every_runtime_asks_again() {
    let server = provider(4).await;
    let workspace = Workspace::new();
    let env = |mode: &str| [("OCTOCODE_STORAGE_MODE", mode.to_owned())];
    for mode in ["persistent", "persistent", "memory", "memory"] {
        let runtime = clasify_runtime(&workspace, &server, &env(mode));
        let out = clasify(&runtime, vec![content_row()]).await;
        assert!(
            out["results"][0]["data"].get("replayed").is_none(),
            "{mode}: {out}"
        );
        runtime.close().await;
    }
    assert_eq!(sent(&server).await.len(), 4);
}

#[tokio::test]
async fn egress_preview_discloses_literal_input_and_can_be_mixed_with_a_live_row() {
    let server = provider(1).await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let mut preview = content_row();
    preview["preview"] = json!(true);
    preview["maxRequests"] = json!(2);
    preview["reasoning"] = json!("user-only-reasoning");
    let out = clasify(&runtime, vec![preview.clone(), content_row()]).await;
    let data = &out["results"][0]["data"]["preview"];
    assert_eq!(data["selection"]["content"], preview["content"], "{out}");
    // The row costs one request at most; a looser `maxRequests` does not raise it.
    assert_eq!(data["requestsCeiling"], 1, "{out}");
    assert!(!data.to_string().contains("user-only-reasoning"));
    assert_eq!(sent(&server).await.len(), 1);
    assert!(out["results"][1]["data"]["answers"].is_object(), "{out}");
    runtime.close().await;
}

#[tokio::test]
async fn egress_preview_shows_only_selected_and_screened_local_lines() {
    let server = provider(0).await;
    let workspace = Workspace::new();
    let secret = "ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
    workspace.write(
        "guide.txt",
        format!("excluded line\nselected line {secret}\n"),
    );
    workspace.write(".env", "VALUE=private-marker");
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = |path: &str| json!({"operation":"evaluate","preview":true,"view":"details","source":{"tool":"localFetch","query":{"path":path,"ranges":[{"startLine":2,"endLine":2}]}},"questions":{"selected":noul("Which line?")}});
    let out = clasify(&runtime, vec![row("guide.txt"), row(".env")]).await;
    let capture = &out["results"][0]["data"]["preview"]["selection"]["captured"];
    assert!(capture.to_string().contains("selected line"), "{out}");
    for hidden in ["excluded line", "private-marker", secret] {
        assert!(!out.to_string().contains(hidden));
    }
    assert!(out["results"][1]["data"]["preview"].is_null(), "{out}");
    assert!(server.received_requests().await.unwrap().is_empty());
    runtime.close().await;
}

/// A local tool's rows are local text too: the preview runs the search
/// offline and shows the screened hits it would send, and sends nothing.
#[tokio::test]
async fn egress_preview_shows_the_rows_a_local_search_source_would_send() {
    let server = provider(0).await;
    let workspace = Workspace::new();
    let secret = "ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
    workspace.write("a.txt", format!("throw new Missing {secret}\nother line\n"));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = json!({"operation":"evaluate","preview":true,"view":"summary",
        "source":{"tool":"localSearch","query":{"rgCommand":"rg -i 'throw new'"}},
        "predicates":["reports a missing key"]});
    let mut details = row.clone();
    details["view"] = json!("details");
    let out = clasify(&runtime, vec![details, row]).await;
    let compact = &out["results"][1]["data"]["preview"]["selection"];
    assert_eq!(compact["hitsWithoutContext"], 1, "{out}");
    assert_eq!(compact["units"], 1, "{out}");
    assert!(!compact.to_string().contains("throw new Missing"), "{out}");
    let capture = &out["results"][0]["data"]["preview"]["selection"]["captured"];
    assert!(capture.to_string().contains("throw new Missing"), "{out}");
    for hidden in ["other line", secret] {
        assert!(!out.to_string().contains(hidden), "{out}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
    runtime.close().await;
}

#[tokio::test]
async fn egress_preview_of_nested_sources_and_images_only_names_their_destinations() {
    let server = provider(0).await;
    let sources = wiremock::MockServer::start().await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &crate::support::github_api(&sources));
    let mut image = content_row();
    image["preview"] = json!(true);
    image["assets"] = json!({"frame":{"source":{"tool":"ghGetFileContent","query":{"owner":"octo","repo":"example","path":"private.png"}}}});
    // A live row refuses an asset no question names, and so does preview.
    image["questions"]["shown"] = noul("Does frame show the restart step?");
    let registry = json!({"operation":"evaluate","preview":true,"each":true,
      "source":{"tool":"artifactSearch","query":{"operation":"resolve","ecosystem":"npm","packageName":"@internal/example","registryUrl":sources.uri()}},
      "questions":{"read":noul("Is this the selected release?")}});
    let out = clasify(
        &runtime,
        vec![
            image,
            registry,
            json!({"operation":"models","preview":true}),
        ],
    )
    .await;
    for (i, source) in ["github", "npm"].iter().enumerate() {
        let preview = &out["results"][i]["data"]["preview"];
        assert!(
            preview["destinations"]
                .as_array()
                .unwrap_or_else(|| panic!("{out}"))
                .iter()
                .any(|d| d["origin"] == sources.uri() && d["provider"] == *source),
            "{out}"
        );
        assert!(preview["selection"].get("captured").is_none());
    }
    assert_eq!(
        out["results"][2]["data"]["preview"]["destinations"][0]["origin"],
        server.uri(),
        "{out}"
    );
    assert!(server.received_requests().await.unwrap().is_empty());
    assert!(sources.received_requests().await.unwrap().is_empty());
    runtime.close().await;
}

/// Local `resources` (including globs) and `collapse: true` previews expand,
/// screen, and price offline without sending any provider request.
#[tokio::test]
async fn egress_preview_prices_and_screens_local_resources_globs_and_collapsed_kinds() {
    let server = provider(0).await;
    let workspace = Workspace::new();
    let secret = "ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
    workspace.write("docs/a.md", format!("alpha {secret}\n"));
    workspace.write("docs/b.md", "beta\n");
    workspace.write(".env", "PRIVATE_KEY=do-not-leak\n");
    workspace.write(
        "logs/app.log",
        format!("ERROR timeout on shard 1 {secret}\nERROR timeout on shard 2\nINFO booted\n"),
    );
    let runtime = clasify_runtime(&workspace, &server, &[]);

    let resources_row = json!({
        "operation": "evaluate",
        "view": "details",
        "preview": true,
        "resources": {
            "docs": {"tool": "localFetch", "query": {"path": "docs/*.md"}},
            "denied": {"tool": "localFetch", "query": {"path": ".env"}}
        },
        "questions": {"useful": noul("Is this note useful?")}
    });
    let collapse_row = json!({
        "operation": "evaluate",
        "view": "summary",
        "preview": true,
        "collapse": true,
        "source": {"tool": "localFetch", "query": {"path": "logs/app.log"}},
        "questions": {"failing": noul("Does this line report an error?")}
    });

    let mut compact = resources_row.clone();
    compact["view"] = json!("summary");
    let mut sent_row = resources_row.clone();
    sent_row["preview"] = json!(false);
    let out = clasify(&runtime, vec![resources_row, collapse_row, compact]).await;
    let selection = &out["results"][2]["data"]["preview"]["selection"];
    assert_eq!(selection["scope"].as_object().unwrap().len(), 2);
    assert!(selection.get("captured").is_none());
    assert!(!selection.to_string().contains("alpha"));

    let res_preview = &out["results"][0]["data"]["preview"];
    let planned = res_preview["requestsPlanned"].as_u64().unwrap_or_default();
    assert!(
        planned <= res_preview["requestsCeiling"].as_u64().unwrap_or_default(),
        "{out:#}"
    );
    assert!(
        res_preview["inputTokensAtMost"].as_u64().unwrap_or(0) > 0,
        "{out:#}"
    );
    assert!(
        res_preview["selection"]["captured"]["docs/docs/a.md"].is_object()
            || res_preview["selection"]["captured"]["docs/a.md"].is_object(),
        "{out:#}"
    );
    assert!(
        res_preview["selection"]["captured"].get("denied").is_none(),
        "{out:#}"
    );

    let col_preview = &out["results"][1]["data"]["preview"];
    assert!(col_preview["selection"].get("captured").is_none());
    assert!(
        col_preview["selection"]["units"].as_u64().unwrap_or(0) >= 2,
        "{out:#}"
    );
    assert!(
        col_preview["requestsPlanned"].as_u64().unwrap_or(0) >= 1,
        "{out:#}"
    );
    assert!(
        col_preview["inputTokensAtMost"].as_u64().unwrap_or(0) > 0,
        "{out:#}"
    );

    for hidden in [secret, "do-not-leak"] {
        assert!(!out.to_string().contains(hidden), "{out}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
    runtime.close().await;

    // The preview priced the plan the run sends: the two files' units in
    // shared requests, stated once.
    let judge = provider(planned).await;
    let runtime = clasify_runtime(&workspace, &judge, &[]);
    let run = clasify(&runtime, vec![sent_row]).await;
    let calls: u64 = run["results"][0]["data"]["resources"]
        .as_object()
        .unwrap_or_else(|| panic!("{run:#}"))
        .values()
        .filter_map(|resource| resource["usage"]["calls"].as_u64())
        .sum();
    assert_eq!(calls, planned, "{run:#}");
    assert_eq!(sent(&judge).await.len() as u64, planned, "{run:#}");
    runtime.close().await;
}

#[tokio::test]
async fn scout_preview_keeps_scope_and_budget_without_reading_the_file_into_the_agent() {
    let server = provider(0).await;
    let workspace = Workspace::new();
    workspace.write("scout.txt", "evidence-marker\n".repeat(100));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = json!({"operation":"evaluate","preview":true,"view":"summary","maxRequests":1,
        "source":{"tool":"localFetch","query":{"path":"scout.txt"}},
        "background":"delivery means dispatch","predicates":["Retries a delivery."]});
    let mut details = row.clone();
    details["view"] = json!("details");
    let out = clasify(&runtime, vec![row, details]).await;
    let summary = &out["results"][0]["data"]["preview"];
    let full = &out["results"][1]["data"]["preview"];
    for field in [
        "destinations",
        "requestsPlanned",
        "requestsCeiling",
        "inputTokensAtMost",
    ] {
        assert!(summary.get(field).is_some());
        assert_eq!(summary[field], full[field]);
    }
    for field in ["source", "background", "predicates", "model"] {
        assert_eq!(summary["selection"][field], full["selection"][field]);
    }
    assert!(!summary.to_string().contains("evidence-marker"), "{out}");
    assert_eq!(summary["selection"]["scope"]["lines"], 100);
    assert!(
        full["selection"]["captured"]
            .to_string()
            .contains("evidence-marker")
    );
    assert!(sent(&server).await.is_empty());
    runtime.close().await;
}
