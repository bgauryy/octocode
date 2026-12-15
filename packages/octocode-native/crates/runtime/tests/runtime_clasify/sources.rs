//! Captured sources: local ranges, multi-page captures, the read lead, oversized sources and GitHub refs.

use super::{Typed, clasify, content_row, judged_text, noul, part_line, provider, sent};
use crate::support::{Run as _, Workspace, clasify_runtime, github_api};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use octocode_test_support::json_fixture;
use serde_json::json;
use std::collections::BTreeMap;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn a_local_source_judges_exactly_its_ranges_and_leads_to_the_same_read() {
    let server = provider(1).await;
    let workspace = Workspace::new();
    let body = (1..=60)
        .map(|n| format!("line {n} {}\n", if n == 30 { "OUTSIDE" } else { "inside" }))
        .collect::<String>();
    workspace.write("docs/guide.md", &body);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![json!({"operation":"evaluate","source":{"tool":"localFetch","query":{"path":"docs/guide.md","ranges":[{"startLine":2,"endLine":4},{"startLine":40,"endLine":41}]}},
            "questions":{"inside":noul("Does the selection say inside?")}
        })],
    )
    .await;
    let text = &judged_text(&sent(&server).await[0]);
    for line in [2, 3, 4, 40, 41] {
        assert!(text.contains(&format!("line {line} inside")), "{text}");
    }
    for line in [1, 5, 30, 39, 42] {
        assert!(
            !text.contains(&format!("line {line} ")),
            "line {line} is outside: {text}"
        );
    }
    let result = &out["results"][0]["data"];
    assert_eq!(result["answers"]["inside"]["noul"], 0.9);
    let read = &result["next"]["read"];
    assert_eq!(read["tool"], "localFetch");
    crate::support::assert_cursor_only(&read["input"]);
    assert!(
        !out.to_string().contains("line 3 inside"),
        "no source body is returned"
    );
    runtime.close().await;
}

/// Disjoint ranges stay intersected through every content page the
/// capture follows; no line outside them reaches the provider.
#[tokio::test]
async fn a_multi_page_capture_keeps_disjoint_ranges_on_every_page() {
    let server = provider(1..).await;
    let workspace = Workspace::new();
    let body = (1..=1200)
        .map(|n| {
            let tag = if (401..600).contains(&n) || n > 1000 {
                "OUT"
            } else {
                "in"
            };
            format!("row {n:04} {tag} {}\n", "x".repeat(16))
        })
        .collect::<String>();
    workspace.write("data/rows.txt", &body);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![json!({"operation":"evaluate","source":{"tool":"localFetch","query":{"path":"data/rows.txt","ranges":[{"startLine":1,"endLine":400},{"startLine":600,"endLine":1000}]}},
            "questions":{"q":noul("Does every selected row say in?")}
        })],
    )
    .await;
    assert!(out["results"][0]["data"].get("answers").is_some(), "{out}");
    let text = sent(&server)
        .await
        .iter()
        .map(judged_text)
        .collect::<String>();
    assert!(!text.contains("OUT"), "an outside line was captured");
    for row in [1, 400, 600, 1000] {
        assert!(
            text.contains(&format!("row {row:04} in")),
            "row {row} missing"
        );
    }
    assert!(
        text.len() > 16 * 1024,
        "the selection spans more than one page"
    );
    runtime.close().await;
}

#[tokio::test]
async fn the_read_lead_returns_the_classified_capture() {
    let server = provider(1).await;
    let workspace = Workspace::new();
    workspace.write("src/a.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![json!({"operation":"evaluate","source":{"tool":"localFetch","query":{"path":"src/a.rs"}},
            "questions":{"b":noul("Does the file define b?")}
        })],
    )
    .await;
    let read = out["results"][0]["data"]["next"]["read"].clone();
    let replay = runtime
        .run(
            "read-lead".into(),
            read["tool"].as_str().unwrap().into(),
            read["input"].clone(),
        )
        .await
        .expect("lead runs");
    let content = replay.structured_content["results"][0]["data"]["content"]
        .as_str()
        .unwrap();
    // The mock's companion points at the first part: the read is its line.
    assert!(content.contains("fn a() {}"), "{content}");
    // A changed file no longer matches the captured snapshot.
    workspace.write("src/a.rs", "fn changed() {}\n");
    let stale = runtime
        .run(
            "stale-lead".into(),
            "localFetch".into(),
            read["input"].clone(),
        )
        .await
        .expect("typed row");
    assert_eq!(
        stale.structured_content["results"][0]["data"]["errorCode"], "staleSnapshot",
        "{}",
        stale.structured_content
    );
    runtime.close().await;
}

/// A text judged whole names the lines its companion choice pointed to, in
/// the same one request: the marked text is sent, `next.read` reads only
/// those lines, `readChars` counts them, and no sections call is offered to
/// locate the yes. Literal text names its lines too.
/// One range of a file, judged whole (a 36-line function): the summary names
/// the deciding lines in the file's own numbering, inside the range.
#[tokio::test]
async fn a_single_range_read_names_its_deciding_lines_in_the_files_numbering() {
    let server = provider(1).await;
    let workspace = Workspace::new();
    let body = (1..=200)
        .map(|n| format!("const line{n} = {n};\n"))
        .collect::<String>();
    workspace.write("src/index.ts", &body);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![json!({"operation":"evaluate","source":{"tool":"localFetch","query":{"path":"src/index.ts","ranges":[{"startLine":100,"endLine":135}]}},
            "questions":{"lazy":noul("Is a value computed lazily?")}
        })],
    )
    .await;
    let text = judged_text(&sent(&server).await[0]);
    let decided = &out["results"][0]["data"]["answers"]["lazy"]["lines"];
    let start = decided["startLine"].as_u64().expect("start line");
    let end = decided["endLine"].as_u64().expect("end line");
    assert!(
        (100..=135).contains(&start) && (start..=135).contains(&end),
        "{out}\n{text}"
    );
}

/// A source is judged in units packed into few requests, its answer naming
/// its deciding unit; literal content of the same text is judged whole in
/// one request with a companion choice of its parts, which lists the parts
/// alone (no label is invented beside them).
#[tokio::test]
async fn a_whole_window_answer_names_its_deciding_lines_in_the_same_request() {
    let server = provider(2..).await;
    let workspace = Workspace::new();
    let line = |n: usize| format!("test case_{n:04} ... ok\n");
    let lines = 3_000;
    let body: String = (1..=lines).map(line).collect();
    workspace.write("out.log", &body);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![
            json!({"operation":"evaluate","source":{"tool":"localFetch","query":{"path":"out.log"}},
                "questions":{"fail":noul("Does a test fail?")}}),
            json!({"operation":"evaluate","content":body,
                "questions":{"fail":noul("Does a test fail in this output?")}}),
        ],
    )
    .await;
    let requests = sent(&server).await;
    // The source: units, packed; its answer names its highest unit.
    let data = &out["results"][0]["data"];
    assert_eq!(data["answers"]["fail"]["noul"], 0.9, "{out}");
    let decided = &data["answers"]["fail"]["lines"];
    assert_eq!(decided["startLine"], 1, "{out}");
    let end = usize::try_from(decided["endLine"].as_u64().expect("end")).unwrap();
    assert!(end < lines, "a unit, not the file: {out}");
    let units = data["coverage"]["totalSections"].as_u64().expect("units");
    let calls = data["usage"]["calls"].as_u64().expect("calls");
    assert!(calls < units, "packed: {calls} requests for {units} units");
    assert_eq!(calls, requests.len() as u64 - 1, "{out}");
    // The literal: one request, the question and its companion over parts.
    let literal = &out["results"][1]["data"];
    assert!(
        literal["answers"]["fail"]["lines"]["startLine"].is_u64(),
        "{literal}"
    );
    assert!(literal["next"].get("read").is_none(), "{literal}");
    let whole = requests
        .iter()
        .find(|request| request["state"].is_string())
        .expect("the literal's request");
    let text = whole["state"].as_str().unwrap();
    let parts = text
        .lines()
        .filter(|line| line.starts_with("<lines "))
        .count();
    assert!(parts > 2, "{parts} parts of a text over two pages");
    let questions = whole["questions"].as_object().expect("questions");
    assert_eq!(questions.len(), 2, "the question and its companion");
    assert_eq!(questions["answer_1"]["type"], "choice");
    assert_eq!(
        questions["answer_1"]["criteria"].as_object().unwrap().len(),
        parts,
        "{parts} parts and nothing else"
    );
    assert!(
        text.starts_with("<lines 1-") && text.lines().nth(1) == Some(line(1).trim_end()),
        "{text:.80}"
    );
    // The source's read opens its yes units and runs as a public read.
    let read = data["next"]["read"].clone();
    let replay = runtime
        .run(
            "deciding-lines".into(),
            read["tool"].as_str().unwrap().into(),
            read["input"].clone(),
        )
        .await
        .expect("lead runs");
    let page = &replay.structured_content["results"][0]["data"];
    assert!(
        page["content"]
            .as_str()
            .is_some_and(|content| content.contains("case_0001 ")),
        "{page:.300}"
    );
    runtime.close().await;
}

/// A judge that names the part holding the line with `FACT` by the marker
/// line next to it: the nearest one after the fact (`after`) or before it.
/// Any tag line (`<…>`, `</…>`, `<… continues>`) holding a companion's part
/// label is a marker. Every `noul` is a yes.
struct Locator {
    after: bool,
}

impl wiremock::Respond for Locator {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let body: serde_json::Value = serde_json::from_slice(&request.body).expect("body");
        let text = body["state"]["text"]
            .as_str()
            .or(body["state"].as_str())
            .expect("text");
        let rows: Vec<&str> = text.lines().collect();
        let fact = rows
            .iter()
            .position(|row| row.contains("FACT"))
            .expect("fact");
        let answers = body["questions"]
            .as_object()
            .expect("questions")
            .iter()
            .map(|(id, question)| {
                let answer = if question["type"] == "choice" {
                    let labels = question["criteria"].as_object().expect("labels");
                    let named = |row: &&str| {
                        let row = row.trim();
                        let inner = row.strip_prefix("</").or_else(|| row.strip_prefix('<'))?;
                        let inner = inner.strip_suffix('>')?;
                        let label = inner.strip_suffix(" continues").unwrap_or(inner);
                        (label != "unknown" && labels.contains_key(label)).then(|| label.to_owned())
                    };
                    let choice = if self.after {
                        rows[fact + 1..].iter().find_map(named)
                    } else {
                        rows[..fact].iter().rev().find_map(named)
                    };
                    let choice = choice.unwrap_or_else(|| "unknown".into());
                    let probabilities = labels
                        .keys()
                        .map(|label| (label.clone(), json!(if *label == choice { 1.0 } else { 0.0 })))
                        .collect::<serde_json::Map<_, _>>();
                    json!({"type":"choice","choice":choice,"confidence":1,"probabilities":probabilities})
                } else {
                    json_fixture(r#"{"type": "noul", "noul": 0.9}"#)
                };
                (id.clone(), answer)
            })
            .collect::<serde_json::Map<_, _>>();
        ResponseTemplate::new(200).set_body_json(
            json!({"model":"jev-1.13.0","answers":answers,"usage":{"input_tokens":40,"output_tokens":7}}),
        )
    }
}

/// A fact inside part N is attributed to part N, whichever side of the
/// fact the judge reads its part's marker from, at both edges of a part (its
/// last line, the next part's first line).
#[tokio::test]
async fn a_fact_at_a_part_edge_is_attributed_to_its_own_part() {
    let line = |n: usize, fact: usize| {
        format!(
            "test case_{n:04} ... {}\n",
            if n == fact { "FACT" } else { "okay" }
        )
    };
    let lines = 3_000;
    let body = |fact: usize| (1..=lines).map(|n| line(n, fact)).collect::<String>();
    let row = |content: String| {
        json!({"operation":"evaluate","content":content,
            "questions":{"fail":noul("Does a test fail?")}})
    };
    // The first part's last line: the lines a first-part choice names.
    let typed = provider(1).await;
    let workspace = Workspace::new();
    let first = clasify(
        &clasify_runtime(&workspace, &typed, &[]),
        vec![row(body(0))],
    )
    .await;
    let end = usize::try_from(
        first["results"][0]["data"]["answers"]["fail"]["lines"]["endLine"]
            .as_u64()
            .unwrap_or_else(|| panic!("{first}")),
    )
    .unwrap();
    assert!(end > 1 && end < lines, "{first}");
    for after in [true, false] {
        let server = MockServer::builder().start().await;
        Mock::given(method("POST"))
            .and(path("/v1/systemone"))
            .respond_with(Locator { after })
            .expect(2)
            .mount(&server)
            .await;
        let runtime = clasify_runtime(&workspace, &server, &[]);
        let facts = [end, end + 1];
        let out = clasify(
            &runtime,
            facts.iter().map(|&fact| row(body(fact))).collect(),
        )
        .await;
        for (index, fact) in facts.into_iter().enumerate() {
            let lines = &out["results"][index]["data"]["answers"]["fail"]["lines"];
            let (start, stop) = (lines["startLine"].as_u64(), lines["endLine"].as_u64());
            assert!(
                start.zip(stop).is_some_and(|(start, stop)| {
                    (start..=stop).contains(&u64::try_from(fact).unwrap())
                }),
                "judge reading the marker {}: fact at line {fact}, named {lines}: {out}",
                if after { "after" } else { "before" }
            );
        }
        runtime.close().await;
    }
}

/// An identical row recaptures its local source on every call, so an
/// edit that keeps the size and restores the modification time is judged on
/// its new bytes. An unchanged source is the identical evaluation: its
/// answer is reused (disclosed, nothing sent); no call replays a saved judgment.
#[tokio::test]
async fn an_identical_row_rejudges_a_local_source_after_an_edit() {
    let server = provider(2).await;
    let workspace = Workspace::new();
    let original = "Restart the service after rotation.\n";
    let edited = "Never restart; keys reload live now\n";
    assert_eq!(original.len(), edited.len());
    workspace.write("ops/runbook.md", original);
    let file = workspace.workspace.join("ops/runbook.md");
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = || {
        json!({"operation":"evaluate","source":{"tool":"localFetch","query":{"path":"ops/runbook.md"}},
            "questions":{"restart":noul("Does rotation require a restart?")}
        })
    };
    let first = clasify(&runtime, vec![row()]).await;
    let unchanged = clasify(&runtime, vec![row()]).await;
    assert!(
        first["results"][0]["data"].get("replayed").is_none(),
        "{first}"
    );
    assert!(
        unchanged["results"][0]["data"].get("replayed").is_none(),
        "{unchanged}"
    );
    workspace.write("ops/runbook.md", edited);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let after_edit = clasify(&runtime, vec![row()]).await;
    assert!(
        after_edit["results"][0]["data"].get("replayed").is_none(),
        "{after_edit}"
    );
    let states = sent(&server).await;
    assert_eq!(states.len(), 2, "the unchanged source was not sent again");
    assert_eq!(judged_text(&states[0]), original);
    assert_eq!(judged_text(&states[1]), edited);
    assert!(
        unchanged["results"][0]["data"]["warnings"]
            .to_string()
            .contains("reused"),
        "{unchanged}"
    );
    assert_eq!(unchanged["results"][0]["data"]["usage"]["calls"], 0);
    runtime.close().await;
}

/// A provider that refuses any state over `limit` body bytes in its default
/// window, and any at all over `long_limit`, as `max_tokens_exceeded`. Its
/// windows are the stated token windows, so a taken request reports the
/// tokens its bytes cost at that rate.
pub(super) async fn window_provider(limit: usize, long_limit: usize) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(move |request: &wiremock::Request| {
            let long = request
                .headers
                .get("typesafe-danger-zone-long-context")
                .is_some();
            let (bytes, tokens) = if long {
                (long_limit, crate::support::LONG_WINDOW_TOKENS)
            } else {
                (limit, crate::support::WINDOW_TOKENS)
            };
            if request.body.len() > bytes {
                return ResponseTemplate::new(400).set_body_json(json_fixture(
                    r#"{"detail": {"error_type": "max_tokens_exceeded"}}"#,
                ));
            }
            let mut reply = Typed::reply(request);
            reply["usage"]["input_tokens"] = json!((request.body.len() * tokens).div_ceil(bytes));
            ResponseTemplate::new(200).set_body_json(reply)
        })
        .mount(&server)
        .await;
    server
}

/// A source past the provider's windows is judged in units and answered
/// once per question; a missing sibling fails alone and another keeps its
/// answer.
#[tokio::test]
async fn an_oversized_source_is_answered_from_its_sections_beside_its_siblings() {
    let server = window_provider(100_000, 100_000).await;
    let workspace = Workspace::new();
    workspace.write(
        "big.txt",
        "x".repeat(80) + &"\nfiller line of text".repeat(14_000),
    );
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![
            json!({"operation":"evaluate","maxRequests":100,"source":{"tool":"localFetch","query":{"path":"big.txt"}},
                "questions":{"q":noul("Is it big?")}}),
            json!({"operation":"evaluate","source":{"tool":"localFetch","query":{"path":"missing.txt","ranges":[{"startLine":1,"endLine":2}]}},
                "questions":{"q":noul("Is it there?")}}),
            content_row(),
        ],
    )
    .await;
    let rows = out["results"].as_array().unwrap();
    let big = &rows[0]["data"];
    assert!(big.get("errorCode").is_none(), "{out}");
    assert_eq!(big["answers"]["q"]["noul"], 0.9, "{out}");
    assert!(big["answers"]["q"]["lines"]["startLine"].is_u64(), "{out}");
    let sections = big["coverage"]["totalSections"].as_u64().unwrap();
    assert!(sections > 1, "{out}");
    assert_eq!(big["coverage"]["answered"], json!(sections), "{out}");
    // Its units ride packed, every request within the window: none is
    // refused, and the row counts each one.
    let calls = big["usage"]["calls"].as_u64().expect("calls");
    assert!(calls < sections, "{out}");
    assert!(big["usage"].get("refused").is_none(), "{out}");
    assert_eq!(big["next"]["read"]["tool"], "localFetch", "{out}");
    crate::support::assert_cursor_only(&big["next"]["read"]["input"]);
    assert!(big.get("related").is_none(), "{out}");
    assert_eq!(rows[1]["data"]["errorCode"], "notFound", "{out}");
    assert_eq!(
        rows[2]["data"]["answers"]["restart"]["noul"], 0.9,
        "a sibling keeps its answer"
    );
    assert_eq!(sent(&server).await.len() as u64, calls + 1);
    runtime.close().await;
}

#[tokio::test]
async fn a_github_source_reads_its_requested_ref_and_pins_the_lead_to_that_commit() {
    let provider = provider(2).await;
    let github = MockServer::builder().start().await;
    let shas = [
        (
            "v1",
            "1111111111111111111111111111111111111111",
            "old body\n",
        ),
        (
            "v2",
            "2222222222222222222222222222222222222222",
            "new body\n",
        ),
    ];
    for (reference, sha, body) in shas {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/commits/{reference}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"sha": sha})))
            .mount(&github)
            .await;
        octocode_test_support::mock_http::list_in_trees(&github, "a", "b", "src/lib.rs").await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/contents/src%2Flib.rs"))
            .and(query_param("ref", sha))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "type":"file","encoding":"base64","content":STANDARD.encode(body),
                "size":body.len(),"sha":format!("{:0>40}", reference),"path":"src/lib.rs"
            })))
            .mount(&github)
            .await;
    }
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &provider, &github_api(&github));
    let row = |reference: &str| {
        json!({"operation":"evaluate","source":{"tool":"ghGetFileContent","query":{
            "owner":"a","repo":"b","path":"src/lib.rs","ref":reference}},
            "questions":{"q":noul("Does the file say body?")}})
    };
    let out = clasify(&runtime, vec![row("v1"), row("v2")]).await;
    let states = sent(&provider)
        .await
        .into_iter()
        .map(|request| request["state"].to_string())
        .collect::<Vec<_>>();
    assert!(
        states.iter().any(|state| state.contains("old body")),
        "{states:?}"
    );
    assert!(
        states.iter().any(|state| state.contains("new body")),
        "{states:?}"
    );
    for (index, (_, _, text)) in shas.iter().enumerate() {
        let lead = &out["results"][index]["data"]["next"]["read"];
        assert_eq!(lead["tool"], "ghGetFileContent");
        crate::support::assert_cursor_only(&lead["input"]);
        let read = runtime
            .run(
                format!("inspect-{index}"),
                "ghGetFileContent".into(),
                lead["input"].clone(),
            )
            .await
            .expect("pinned source read");
        assert!(
            read.structured_content["results"][0]["data"]["content"]
                .as_str()
                .unwrap()
                .contains(text)
        );
    }
    runtime.close().await;
}

/// The default window serves whatever it can: only the provider's refusal
/// asks for the slower, less accurate long one, and `false` never does.
/// Literal content is judged whole, so it is what reaches a window's edge; a
/// source is cut into units that fit the default window.
#[tokio::test]
async fn an_omitted_long_context_asks_for_the_long_window_only_after_a_refusal() {
    let server = window_provider(30_000, 1_000_000).await;
    let workspace = Workspace::new();
    let mid = "x".repeat(80) + &"\nfiller line of text".repeat(3000);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let row = |content: &str, long_context: Option<bool>| {
        let mut row = json!({"operation":"evaluate","maxRequests":100,"content":content,
            "questions":{"q":noul("Is it big?")}});
        if let Some(long_context) = long_context {
            row["longContext"] = json!(long_context);
        }
        row
    };
    let long = |request: &wiremock::Request| {
        request
            .headers
            .get("typesafe-danger-zone-long-context")
            .is_some()
    };
    let posts = async |server: &MockServer| {
        let requests = server.received_requests().await.unwrap();
        (
            requests.len(),
            requests.iter().filter(|request| long(request)).count(),
        )
    };
    let out = clasify(&runtime, vec![row("short text\n", None)]).await;
    assert!(
        out["results"][0]["data"]["answers"]["q"].is_object(),
        "{out}"
    );
    assert_eq!(posts(&server).await, (1, 0), "the default window served it");
    let out = clasify(&runtime, vec![row(&mid, None)]).await;
    assert!(
        out["results"][0]["data"]["answers"]["q"].is_object(),
        "{out}"
    );
    assert_eq!(
        posts(&server).await,
        (3, 1),
        "refused, then the long window"
    );
    // The usage says which of its requests the default window refused.
    let usage = &out["results"][0]["data"]["usage"];
    assert_eq!(usage["calls"], 2, "{out}");
    assert_eq!(usage["refused"], 1, "{out}");
    // false never asks for the long window: the size its default window
    // refused is refused again without a request.
    let out = clasify(&runtime, vec![row(&mid, Some(false))]).await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["errorCode"], "classificationStateTooLarge", "{out}");
    assert_eq!(posts(&server).await, (3, 1), "false never asks for it");
    // A source of the same text is cut into units the default window takes.
    workspace.write("mid.txt", &mid);
    let source = json!({"operation":"evaluate","maxRequests":100,
        "source":{"tool":"localFetch","query":{"path":"mid.txt"}},
        "questions":{"q":noul("Is it big?")}});
    let out = clasify(&runtime, vec![source]).await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["answers"]["q"]["noul"], 0.9, "{out}");
    assert_eq!(
        posts(&server).await.1,
        1,
        "no long window for a source's units"
    );
    runtime.close().await;
}

/// Answers a `noul` about text holding `case_0001` with 0.33, unsettled, and
/// every other with 0.1, a no.
struct LowNoul;

impl wiremock::Respond for LowNoul {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let body: serde_json::Value = serde_json::from_slice(&request.body).expect("body");
        let mut reply = Typed::reply(request);
        for (id, answer) in reply["answers"]
            .as_object_mut()
            .expect("answers")
            .iter_mut()
        {
            if answer["type"] == "noul" {
                let text = super::question_text(&body, &body["questions"][id]);
                answer["noul"] = json!(if text.contains("case_0001 ") {
                    0.33
                } else {
                    0.1
                });
            }
        }
        ResponseTemplate::new(200).set_body_json(reply)
    }
}

/// With no yes, `next.read` opens the unsettled units (0.3 to 0.7), exactly
/// their lines, and the answer names the highest of them; the parts below
/// 0.3 stay unread.
#[tokio::test]
async fn a_low_answer_keeps_its_chosen_part_and_the_read_cites_it() {
    let line = |n: usize| format!("test case_{n:04} ... ok\n");
    let body: String = (1..=3_000).map(line).collect();
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(LowNoul)
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    workspace.write("out.log", &body);
    let runtime = clasify_runtime(&workspace, &server, &[]);
    let out = clasify(
        &runtime,
        vec![
            json!({"operation":"evaluate","view":"summary","source":{"tool":"localFetch","query":{"path":"out.log"}},
            "questions":{"fail":noul("Does a test fail?")}}),
        ],
    )
    .await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["answers"]["fail"]["noul"], 0.33, "{out}");
    let lines = &data["answers"]["fail"]["lines"];
    assert!(
        lines.is_null(),
        "a summary names no lines below a yes: {out}"
    );
    assert_eq!(data["next"]["read"]["tool"], "localFetch", "{out}");
    // The summary shows the unsettled unit alone; the rest are quiet.
    let shown = data["sections"].as_array().expect("the unsettled part");
    assert_eq!(shown.len(), 1, "{out}");
    let (start, end, nouls) = part_line(&shown[0]);
    assert_eq!(start, 1, "{out}");
    assert!(end < 3_000, "{out}");
    assert_eq!(nouls, BTreeMap::from([("fail".to_owned(), 0.33)]), "{out}");
    let read_chars = data["readChars"].as_u64().expect("readChars");
    let part_chars = (1..=end as usize)
        .map(|n| line(n).chars().count())
        .sum::<usize>();
    assert_eq!(read_chars as usize, part_chars, "{out}");
    runtime.close().await;
}
