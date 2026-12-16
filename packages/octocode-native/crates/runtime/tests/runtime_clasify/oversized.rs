//! A text `source` larger than the provider's windows is answered by one
//! `evaluate` row: it is judged in units packed into requests that fit the
//! windows, each question on every unit, and the row holds one answer per
//! question with the deciding unit's lines, the coverage, and a read of the
//! units judged yes. No request is larger than the window: a source is
//! never uploaded whole to be refused.

use super::{clasify, noul, part_line, question_text};
use crate::support::{Workspace, clasify_runtime};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The fact one line of the source states.
const PLANTED: &str = "The worker opens a socket to the ledger.";
/// The largest request body the stand-in provider's window takes.
const WINDOW_BYTES: usize = 100_000;
/// A `maxRequests` that holds every section of these sources: a source's
/// sections are judged only within the row's bound.
const SECTIONS: u64 = 200;

/// The input tokens a taken request of `bytes` reports: the stated window's
/// tokens over [`WINDOW_BYTES`], so the window holds exactly that many bytes.
fn tokens(bytes: usize) -> usize {
    (bytes * crate::support::WINDOW_TOKENS).div_ceil(WINDOW_BYTES)
}

/// Refuses a body over [`WINDOW_BYTES`] in any window; else answers each
/// question from the unit it names: yes and the second label where it holds
/// [`PLANTED`].
async fn windowed() -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(|request: &wiremock::Request| {
            if request.body.len() > WINDOW_BYTES {
                return ResponseTemplate::new(400)
                    .set_body_json(json_fixture(r#"{"detail": {"error_type": "max_tokens_exceeded"}}"#));
            }
            let body: Value = serde_json::from_slice(&request.body).expect("provider body");
            let answers = body["questions"]
                .as_object()
                .expect("questions")
                .iter()
                .map(|(id, question)| {
                    let hit = question_text(&body, question).contains(PLANTED);
                    let answer = if question["type"] == "choice" {
                        let labels: Vec<&String> =
                            question["criteria"].as_object().expect("labels").keys().collect();
                        let chosen = labels[usize::from(hit)];
                        let probabilities = labels
                            .iter()
                            .map(|label| ((*label).clone(), json!(if *label == chosen { 1.0 } else { 0.0 })))
                            .collect::<serde_json::Map<_, _>>();
                        json!({"type":"choice","choice":chosen,"confidence":1.0,"probabilities":probabilities})
                    } else {
                        json!({"type":"noul","noul":if hit { 0.96 } else { 0.03 }})
                    };
                    (id.clone(), answer)
                })
                .collect::<serde_json::Map<_, _>>();
            ResponseTemplate::new(200).set_body_json(json!({
                "model":"jev-test","answers":answers,
                "usage":{"input_tokens":tokens(request.body.len()),"output_tokens":5},
            }))
        })
        .mount(&server)
        .await;
    server
}

/// A source of `lines` plain lines with [`PLANTED`] at line `planted`.
fn source(lines: usize, planted: usize) -> String {
    (1..=lines)
        .map(|line| {
            if line == planted {
                format!("{PLANTED}\n")
            } else {
                format!("Entry {line}: the nightly job copied {line} records and exited cleanly.\n")
            }
        })
        .collect()
}

#[tokio::test]
async fn an_oversized_source_is_judged_in_units_and_answered_once_per_question() {
    let server = windowed().await;
    let workspace = Workspace::new();
    let (lines, planted) = (6_000, 4_321);
    let text = source(lines, planted);
    // Past both windows: no one request could hold it.
    assert!(text.len() > 262_000, "{}", text.len());
    workspace.write("big.txt", &text);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = json!({"operation":"evaluate","maxRequests":SECTIONS,"view":"summary",
    "source":{"tool":"localFetch","query":{"path":"big.txt"}},
    "questions":{
        "socket":noul("The text says the worker opens a socket."),
        "gpu":{"type":"choice","criteria":{"clean":"Only routine entries.","odd":"An entry that is not routine."}},
    }});
    let out = clasify(&runtime, vec![row]).await;
    let data = &out["results"][0]["data"];
    assert!(data.get("errorCode").is_none(), "{out}");

    // One answer per question, each naming its deciding section's lines.
    let socket = &data["answers"]["socket"];
    assert_eq!(socket["noul"], 0.96, "{out}");
    let (start, end) = (
        socket["lines"]["startLine"].as_u64().unwrap() as usize,
        socket["lines"]["endLine"].as_u64().unwrap() as usize,
    );
    assert!((start..=end).contains(&planted), "{out}");
    assert!(end - start < lines / 4, "a section, not the source: {out}");
    // Every part answered with full confidence, so the first in source
    // order decides, and the row's choice is that part's own answer, its
    // probability as the provider gave it, never a share of votes; the one
    // part that chose the second label states it under `sections`.
    let kind = &data["answers"]["gpu"];
    assert_eq!(kind["choice"], "clean", "{out}");
    assert_eq!(kind["probabilities"]["clean"], 1.0, "{out}");
    let odd: Vec<(u64, u64)> = data["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["answers"]["gpu"]["choice"] == "odd")
        .filter_map(|part| {
            let lines = &part["target"]["lines"];
            Some((lines["startLine"].as_u64()?, lines["endLine"].as_u64()?))
        })
        .collect();
    assert_eq!(odd.len(), 1, "{out}");
    assert!((odd[0].0..=odd[0].1).contains(&(planted as u64)), "{out}");

    // Coverage: every unit answered both questions.
    let sections = data["coverage"]["totalSections"].as_u64().unwrap();
    assert!(sections > 1, "{out}");
    // Every part states its own answers: a choice is never quiet, so all
    // of them are listed.
    assert_eq!(
        data["sections"].as_array().map(Vec::len),
        Some(sections as usize),
        "{out}"
    );
    assert_eq!(data["coverage"]["answered"], json!(sections * 2), "{out}");
    // Spend: the units ride packed, many to a request, every request within
    // the window; none was refused, so the source was never sent whole.
    let requests = server.received_requests().await.unwrap();
    assert_eq!(data["usage"]["calls"], json!(requests.len()), "{out}");
    assert!((requests.len() as u64) < sections, "packed: {out}");
    assert!(
        requests
            .iter()
            .all(|request| request.body.len() <= WINDOW_BYTES),
        "{out}"
    );
    assert!(data["usage"].get("refused").is_none(), "{out}");
    // The read holds the units judged yes, not the source.
    assert!(data["next"]["read"].is_object(), "{out}");
    crate::support::assert_cursor_only(&data["next"]["read"]["input"]);
    assert!(
        data.get("related").is_none(),
        "no optional fresh evaluation: {out}"
    );
    runtime.close().await;
}

/// Units fill the window: every request a source's units ride in fits the
/// window, the first call (before any answer taught what a token costs)
/// packs at one byte per token, and a second call, which knows the window,
/// needs no more requests. Every answer still names its deciding lines.
#[tokio::test]
async fn units_fill_the_window_the_provider_states() {
    let server = windowed().await;
    let workspace = Workspace::new();
    let (lines, planted) = (6_000, 4_321);
    let text = source(lines, planted);
    workspace.write("big.txt", &text);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = json!({"operation":"evaluate","maxRequests":SECTIONS,
        "source":{"tool":"localFetch","query":{"path":"big.txt"}},
        "questions":{"socket":noul("The text says the worker opens a socket.")}});
    let requests = || async { server.received_requests().await.unwrap() };

    let first = clasify(&runtime, vec![row.clone()]).await;
    let data = &first["results"][0]["data"];
    let sent_first = requests().await.len();
    assert_eq!(data["usage"]["calls"], json!(sent_first), "{first}");
    assert!(data["usage"].get("refused").is_none(), "{first}");

    let again = clasify(&runtime, vec![row]).await;
    let data = &again["results"][0]["data"];
    let sent = requests().await;
    let second = sent.len() - sent_first;
    eprintln!(
        "window fill: {} bytes; {sent_first} then {second} requests",
        text.len()
    );
    assert_eq!(data["usage"]["calls"], json!(second), "{again}");
    assert!(second <= sent_first, "{second} after {sent_first}: {again}");
    assert!(
        sent.iter()
            .all(|request| request.body.len() <= WINDOW_BYTES),
        "every request fits the window"
    );
    let socket = &data["answers"]["socket"];
    assert_eq!(socket["noul"], 0.96, "{again}");
    let (start, end) = (
        socket["lines"]["startLine"].as_u64().unwrap() as usize,
        socket["lines"]["endLine"].as_u64().unwrap() as usize,
    );
    assert!((start..=end).contains(&planted), "{again}");
    assert!(end - start < lines, "a unit, not the source: {again}");
    runtime.close().await;
}

/// A source no unit of which the window takes keeps the refusal as its error.
#[tokio::test]
async fn a_source_whose_units_are_refused_too_keeps_the_refusal() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json_fixture(
            r#"{"detail": {"error_type": "max_tokens_exceeded"}}"#,
        )))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    workspace.write("big.txt", source(6_000, 1));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = json!({"operation":"evaluate","maxRequests":SECTIONS,
        "source":{"tool":"localFetch","query":{"path":"big.txt"}},
        "questions":{"socket":noul("The text says the worker opens a socket.")}});
    let out = clasify(&runtime, vec![row]).await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["errorCode"], "classificationStateTooLarge", "{out}");
    assert!(data.get("answers").is_none(), "{out}");
    runtime.close().await;
}

/// No source is uploaded whole to be refused: a source past the window is
/// judged in units that fit it from the first call, a larger one too, and a
/// small one in units of its own; no request is refused.
#[tokio::test]
async fn a_source_past_the_window_is_never_uploaded_whole() {
    let server = windowed().await;
    let workspace = Workspace::new();
    workspace.write("big.txt", source(6_000, 4_321));
    workspace.write("bigger.txt", source(7_000, 10));
    workspace.write("small.txt", source(600, 300));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = |file: &str| {
        json!({"operation":"evaluate","maxRequests":SECTIONS,
            "source":{"tool":"localFetch","query":{"path":file}},
            "questions":{"socket":noul("The text says the worker opens a socket.")}})
    };
    let requests = || async { server.received_requests().await.unwrap().len() as u64 };
    for file in ["big.txt", "bigger.txt", "small.txt"] {
        let before = requests().await;
        let out = clasify(&runtime, vec![row(file)]).await;
        let data = &out["results"][0]["data"];
        assert_eq!(data["answers"]["socket"]["noul"], 0.96, "{file}: {out}");
        assert!(
            data["coverage"]["totalSections"].as_u64().unwrap() > 1,
            "{file}: {out}"
        );
        assert_eq!(
            data["usage"]["calls"],
            json!(requests().await - before),
            "{file}: {out}"
        );
        assert!(data["usage"].get("refused").is_none(), "{file}: {out}");
        let largest = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .skip(before as usize)
            .map(|request| request.body.len())
            .max()
            .unwrap();
        assert!(
            largest <= WINDOW_BYTES,
            "{file}: no whole upload ({largest})"
        );
    }
    runtime.close().await;
}

/// The call's time ends while units are being judged: the row still answers
/// from the units that finished and counts the rest in its coverage.
#[tokio::test]
async fn a_deadline_mid_units_answers_from_the_judged_ones_and_counts_the_rest() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(|request: &wiremock::Request| {
            if request.body.len() > WINDOW_BYTES {
                return ResponseTemplate::new(400).set_body_json(json_fixture(
                    r#"{"detail": {"error_type": "max_tokens_exceeded"}}"#,
                ));
            }
            let body: Value = serde_json::from_slice(&request.body).expect("provider body");
            let answers = body["questions"]
                .as_object()
                .expect("questions")
                .iter()
                .map(|(id, question)| {
                    let noul = if question_text(&body, question).contains(PLANTED) {
                        0.96
                    } else {
                        0.03
                    };
                    (id.clone(), json!({"type":"noul","noul":noul}))
                })
                .collect::<serde_json::Map<_, _>>();
            let reply = ResponseTemplate::new(200).set_body_json(json!({
                "model":"jev-test","answers":answers,
                "usage":{"input_tokens":tokens(request.body.len()),"output_tokens":5},
            }));
            // The requests holding lines past 3000 answer after the call's time.
            let judged = super::judged_text(&body);
            if judged.contains("Entry 5000:") || judged.contains("Entry 3500:") {
                reply.set_delay(std::time::Duration::from_secs(20))
            } else {
                reply
            }
        })
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    workspace.write("big.txt", source(6_000, 120));
    let limits = octocode_runtime_base::execution::RuntimeLimits {
        classification_timeout: Some(std::time::Duration::from_secs(3)),
        ..crate::support::PROVIDER_LIMITS
    };
    let runtime = workspace.runtime_with(&crate::support::provider_env(&server, &[]), limits);
    let row = json!({"operation":"evaluate","maxRequests":SECTIONS,
        "source":{"tool":"localFetch","query":{"path":"big.txt"}},
        "questions":{"socket":noul("The text says the worker opens a socket.")}});
    let out = clasify(&runtime, vec![row]).await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["answers"]["socket"]["noul"], 0.96, "{out}");
    let coverage = &data["coverage"];
    let total = coverage["totalSections"].as_u64().unwrap();
    let answered = coverage["answered"].as_u64().unwrap();
    let rest =
        coverage["unassessed"].as_u64().unwrap_or(0) + coverage["error"].as_u64().unwrap_or(0);
    assert!(answered > 0 && rest > 0, "{out}");
    assert_eq!(answered + rest, total, "{out}");
    // The deciding source remains readable; unassessed coverage above is not
    // turned into an absence claim or hidden by optional fresh-work advice.
    assert_eq!(data["next"]["read"]["tool"], "localFetch", "{out}");
    crate::support::assert_cursor_only(&data["next"]["read"]["input"]);
    runtime.close().await;
}

/// Refuses a body over [`WINDOW_BYTES`]; else answers `a` as a noul and `b`
/// with a label its question does not offer, and reports the tokens of every
/// taken request through `spent`.
async fn half_invalid(spent: std::sync::Arc<std::sync::atomic::AtomicU64>) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(move |request: &wiremock::Request| {
            if request.body.len() > WINDOW_BYTES {
                return ResponseTemplate::new(400).set_body_json(json_fixture(
                    r#"{"detail": {"error_type": "max_tokens_exceeded"}}"#,
                ));
            }
            let body: Value = serde_json::from_slice(&request.body).expect("provider body");
            let answers = body["questions"]
                .as_object()
                .expect("questions")
                .iter()
                .map(|(id, question)| {
                    let answer = if question["type"] == "choice" {
                        json_fixture(
                            r#"{
                                "type": "choice",
                                "choice": "not-a-label",
                                "confidence": 1.0,
                                "probabilities": {"not-a-label": 1.0}
                            }"#,
                        )
                    } else {
                        json_fixture(r#"{"type": "noul", "noul": 0.2}"#)
                    };
                    (id.clone(), answer)
                })
                .collect::<serde_json::Map<_, _>>();
            let input = tokens(request.body.len()) as u64;
            spent.fetch_add(input, std::sync::atomic::Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({
                "model":"jev-test","answers":answers,
                "usage":{"input_tokens":input,"output_tokens":5},
            }))
        })
        .mount(&server)
        .await;
    server
}

fn two_kinds() -> Value {
    json!({
        "a":noul("The text says the worker opens a socket."),
        "b":{"type":"choice","criteria":{"clean":"Only routine entries.","odd":"An entry that is not routine."}},
    })
}

/// One question every section answers and one every section's reply is
/// invalid for: the row keeps the answered one, the other is an error cell
/// with its sections' code, and the usage counts every request.
#[tokio::test]
async fn an_unanswered_question_is_an_error_cell_beside_the_answered_ones() {
    let spent = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let server = half_invalid(spent.clone()).await;
    let workspace = Workspace::new();
    workspace.write("big.txt", source(6_000, 4_321));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = |view: &str| {
        json!({"operation":"evaluate","maxRequests":SECTIONS,"view":view,
            "source":{"tool":"localFetch","query":{"path":"big.txt"}},
            "questions":two_kinds()})
    };
    let summary = clasify(&runtime, vec![row("summary")]).await;
    let data = &summary["results"][0]["data"];
    assert_eq!(data["answers"]["a"]["noul"], 0.2, "{summary}");
    assert_eq!(data["answers"]["b"]["status"], "error", "{summary}");
    assert_eq!(
        data["answers"]["b"]["error"]["errorCode"], "invalidClassificationResponse",
        "{summary}"
    );
    assert!(data.get("errorCode").is_none(), "{summary}");
    let requests = server.received_requests().await.unwrap().len() as u64;
    assert_eq!(data["usage"]["calls"], json!(requests), "{summary}");

    spent.store(0, std::sync::atomic::Ordering::SeqCst);
    let before = server.received_requests().await.unwrap().len() as u64;
    let details = clasify(&runtime, vec![row("details")]).await;
    let data = &details["results"][0]["data"];
    // The window refusals report no usage; every taken request did.
    assert_eq!(
        data["usage"]["inputTokens"],
        json!(spent.load(std::sync::atomic::Ordering::SeqCst)),
        "{details}"
    );
    let sent = server.received_requests().await.unwrap().len() as u64 - before;
    assert_eq!(data["usage"]["calls"], json!(sent), "{details}");
    runtime.close().await;
}

/// Every question failed for one reason that is not the window: the row
/// fails with that reason, not the refusal, and still counts the spend.
#[tokio::test]
async fn a_row_whose_every_question_failed_alike_reports_that_reason_and_the_spend() {
    let spent = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let server = half_invalid(spent.clone()).await;
    let workspace = Workspace::new();
    workspace.write("big.txt", source(6_000, 4_321));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![
            json!({"operation":"evaluate","maxRequests":SECTIONS,"view":"details",
            "source":{"tool":"localFetch","query":{"path":"big.txt"}},
            "questions":{"b":two_kinds()["b"].clone()}}),
        ],
    )
    .await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["errorCode"], "invalidClassificationResponse", "{out}");
    let requests = server.received_requests().await.unwrap().len() as u64;
    assert_eq!(data["usage"]["calls"], json!(requests), "{out}");
    assert_eq!(
        data["usage"]["inputTokens"],
        json!(spent.load(std::sync::atomic::Ordering::SeqCst)),
        "{out}"
    );
    runtime.close().await;
}

/// C1: a source over the window is the source the row named, part by part:
/// without `maxRequests` its parts are judged in the same call, and the row
/// states each part's lines and its own answer, so no second call learns
/// where. A summary leaves the quiet parts out and counts them.
#[tokio::test]
async fn an_oversized_source_is_judged_part_by_part_out_of_the_box() {
    let server = windowed().await;
    let workspace = Workspace::new();
    let (lines, planted) = (6_000, 4_321);
    workspace.write("big.txt", source(lines, planted));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = |view: &str| {
        json!({"operation":"evaluate","view":view,
        "source":{"tool":"localFetch","query":{"path":"big.txt"}},
        "questions":{"socket":noul("The text says the worker opens a socket.")}})
    };
    // The details row lists every part, quiet ones too.
    let whole = clasify(&runtime, vec![row("details")]).await;
    let whole = &whole["results"][0]["data"];
    assert_eq!(
        whole["sections"].as_array().map(Vec::len) as Option<usize>,
        whole["coverage"]["totalSections"]
            .as_u64()
            .map(|n| n as usize),
        "{whole}"
    );
    let out = clasify(&runtime, vec![row("summary")]).await;
    let data = &out["results"][0]["data"];
    assert!(data.get("errorCode").is_none(), "{out}");
    assert_eq!(data["answers"]["socket"]["noul"], 0.96, "{out}");
    let total = data["coverage"]["totalSections"].as_u64().unwrap();
    assert!(total > 1, "{out}");
    // The parts shown are the ones that answered yes or undecided; every
    // other part is counted, never dropped silently.
    let parts = data["sections"].as_array().expect("the parts");
    let quiet = data["coverage"]["quiet"].as_u64().unwrap_or(0);
    assert_eq!(parts.len() as u64 + quiet, total, "{out}");
    let holding = parts
        .iter()
        .map(part_line)
        .filter(|(start, end, _)| (*start..=*end).contains(&(planted as u64)))
        .collect::<Vec<_>>();
    assert_eq!(holding.len(), 1, "one part holds the planted line: {out}");
    assert_eq!(
        holding[0].2,
        BTreeMap::from([("socket".to_owned(), 0.96)]),
        "{out}"
    );
    // The parts ride packed: fewer requests than parts, every one counted.
    let requests = server.received_requests().await.unwrap().len() as u64;
    let calls = |data: &Value| data["usage"]["calls"].as_u64().expect("calls");
    assert_eq!(calls(whole) + calls(data), requests, "{out}");
    assert!(calls(data) < total, "{out}");
    runtime.close().await;
}

/// A `maxRequests` that does not hold the requests a source's units ride in
/// sends none of them: the row states their price and `next.confirm` runs
/// them within its ceiling.
#[tokio::test]
async fn an_oversized_sources_parts_wait_for_a_max_requests_that_holds_them() {
    let server = windowed().await;
    let workspace = Workspace::new();
    workspace.write("big.txt", source(6_000, 4_321));
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = json!({"operation":"evaluate","maxRequests":2,
        "source":{"tool":"localFetch","query":{"path":"big.txt"}},
        "questions":{"socket":noul("The text says the worker opens a socket.")}});
    let requests = || async { server.received_requests().await.unwrap().len() as u64 };

    let out = clasify(&runtime, vec![row]).await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["errorCode"], "classificationOverBudget", "{out}");
    assert_eq!(requests().await, 0, "nothing was sent: {out}");
    assert_eq!(data["usage"]["calls"], 0, "{out}");
    let ceiling = data["usage"]["requestsCeiling"]
        .as_u64()
        .expect("a ceiling");
    assert!(
        data["usage"]["requestsPlanned"].as_u64().expect("a plan") > 2,
        "{out}"
    );
    let confirm = &data["next"]["confirm"];
    assert_eq!(confirm["tool"], "clasify", "{out}");

    let confirmed = crate::support::Run::run(
        &runtime,
        "confirm".into(),
        "clasify".into(),
        confirm["input"].clone(),
    )
    .await
    .expect("the confirm runs")
    .structured_content
    .into_value();
    let data = &confirmed["results"][0]["data"];
    assert!(data.get("errorCode").is_none(), "{confirmed}");
    assert_eq!(data["answers"]["socket"]["noul"], 0.96, "{confirmed}");
    assert!(
        data["coverage"]["totalSections"].as_u64().unwrap() > 1,
        "{confirmed}"
    );
    let calls = data["usage"]["calls"].as_u64().expect("calls");
    assert!(calls <= ceiling, "{calls} past the confirmed {ceiling}");
    assert_eq!(requests().await, calls, "{confirmed}");
    runtime.close().await;
}

/// C3: literal content has no sections; once the window refused its size in
/// this process, content at least that large is refused without a request.
#[tokio::test]
async fn content_the_window_refused_is_not_sent_again() {
    let server = windowed().await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = json!({"operation":"evaluate","content":"entry ".repeat(WINDOW_BYTES / 4),
        "questions":{"socket":noul("The text says the worker opens a socket.")}});
    let requests = || async { server.received_requests().await.unwrap().len() };
    let first = clasify(&runtime, vec![row.clone()]).await;
    assert_eq!(
        first["results"][0]["data"]["errorCode"], "classificationStateTooLarge",
        "{first}"
    );
    let spent = requests().await;
    assert!(spent >= 1, "{first}");
    let again = clasify(&runtime, vec![row]).await;
    let data = &again["results"][0]["data"];
    assert_eq!(data["errorCode"], "classificationStateTooLarge", "{again}");
    assert!(data.get("usage").is_none(), "nothing was sent: {again}");
    assert_eq!(requests().await, spent);
    runtime.close().await;
}
