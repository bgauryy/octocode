//! One tool call's requests: answers reused within the call, open documents
//! compared with their files once per call, and pull diagnostics that name
//! the previous report.

use super::document_sync::{client_with_fake_server_using, read_client_frame, send_server_frame};
use super::*;
use serde_json::json;
use tokio::sync::mpsc;

/// A fake server that reports every client frame's method on `seen` and
/// answers each request with `answer(request, nth request)`.
fn serve(
    mut reader: tokio::io::BufReader<tokio::io::DuplexStream>,
    mut writer: tokio::io::DuplexStream,
    answer: impl Fn(&Value, usize) -> Value + Send + 'static,
) -> (tokio::task::JoinHandle<()>, mpsc::UnboundedReceiver<Value>) {
    let (seen, frames) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let mut requests = 0;
        loop {
            let frame = read_client_frame(&mut reader).await;
            // Reported before the answer, so a caller that has its answer
            // sees every frame sent before its request.
            if seen.send(frame.clone()).is_err() {
                return;
            }
            if frame.get("id").is_some() {
                requests += 1;
                let result = answer(&frame, requests);
                send_server_frame(
                    &mut writer,
                    json!({"jsonrpc":"2.0","id":frame["id"],"result":result}),
                )
                .await;
            }
        }
    });
    (task, frames)
}

fn methods(frames: &mut mpsc::UnboundedReceiver<Value>) -> Vec<String> {
    std::iter::from_fn(|| frames.try_recv().ok())
        .filter_map(|frame| frame["method"].as_str().map(str::to_owned))
        .collect()
}

fn line_at(request: &Value, line: usize) -> Value {
    json!([{
        "uri": request["params"]["textDocument"]["uri"],
        "range": {"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}}
    }])
}

fn scope(call: Option<CallId>) -> ResponseScope {
    ResponseScope {
        generation: "anchor".to_owned(),
        call,
        ..Default::default()
    }
}

async fn definition_line(client: &NativeLspClient, path: &str, scope: ResponseScope) -> u32 {
    RESPONSE_SCOPE
        .scope(
            std::cell::RefCell::new(scope),
            client.get_locations(
                LocationRequest::Definition,
                path.to_owned(),
                0,
                0,
                &SnippetReadPolicy::default(),
                None,
            ),
        )
        .await
        .expect("definition")[0]
        .range
        .start
        .line
}

#[test]
fn one_call_asks_the_server_once_per_distinct_request() {
    paused(|clock| async move {
        let tmp = TmpDir::new();
        let path = tmp.0.join("a.ts").to_string_lossy().into_owned();
        std::fs::write(&path, "x\n".repeat(8)).expect("source");
        let (client, reader, writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let (server, mut frames) = serve(reader, writer, line_at);
        let call = Some(CallId::next());
        let selected = scope(call);
        let first = definition_line(&client, &path, selected.clone()).await;
        assert_eq!(
            definition_line(&client, &path, selected.clone()).await,
            first,
            "the same call reuses its own answer without scope-wide reuse"
        );
        assert_eq!(methods(&mut frames).len(), 1);
        let next_call = definition_line(&client, &path, scope(Some(CallId::next()))).await;
        assert_ne!(next_call, first, "another call asks again");
        let outside = definition_line(&client, &path, scope(None)).await;
        assert_ne!(outside, next_call, "no call: every request asks");
        server.abort();
    });
}

#[test]
fn open_documents_are_compared_with_their_files_once_per_call() {
    paused(|clock| async move {
        let tmp = TmpDir::new();
        let anchor = tmp.0.join("a.ts").to_string_lossy().into_owned();
        let other = tmp.0.join("b.ts").to_string_lossy().into_owned();
        std::fs::write(&anchor, "x\n").expect("anchor");
        std::fs::write(&other, "old\n").expect("other");
        let (client, reader, writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let (server, mut frames) = serve(reader, writer, line_at);
        client
            .open_document(other.clone(), "old\n")
            .await
            .expect("open");
        let call = Some(CallId::next());
        definition_line(&client, &anchor, scope(call)).await;
        std::fs::write(&other, "new text\n").expect("edit");
        definition_line(&client, &anchor, scope(call)).await;
        assert!(
            !methods(&mut frames).contains(&"textDocument/didChange".to_owned()),
            "files do not change under one call"
        );
        definition_line(&client, &anchor, scope(Some(CallId::next()))).await;
        assert_eq!(
            methods(&mut frames),
            ["textDocument/didChange", "textDocument/definition"],
            "the next call syncs the edit before it asks"
        );
        server.abort();
    });
}

fn rust_foreground(clock: &TestClock) -> NativeLspClient {
    let mut config = ts_config();
    config.command = "rust-analyzer".into();
    config.language_id = Some("rust".into());
    NativeLspClient::launched_with_pressure(
        config,
        LspClientOptions::default(),
        clock.lsp(),
        Launch::Asked,
        || true,
    )
}

#[test]
fn starved_rust_range_and_hover_count_as_one_idle_request() {
    paused(|clock| async move {
        let (client, mut reader, _writer) =
            client_with_fake_server_using(rust_foreground(&clock), 64 * 1024).await;
        let start = client.inner.rust_start.as_ref().unwrap();
        start.negotiated(&json!({"capabilities":{"semanticTokensProvider":{"range":true}}}));
        let file = TmpDir::new();
        let path = file.0.join("example.rs").to_string_lossy().into_owned();
        let error = client.get_hover(path.clone(), 2, 7).await.unwrap_err();
        assert_eq!(
            error.kind(),
            &octocode_engine::error::ErrorKind::IdleTimeout
        );
        assert_eq!(
            read_client_frame(&mut reader).await["method"],
            rust_start::RANGE
        );
        assert_eq!(
            read_client_frame(&mut reader).await["method"],
            "textDocument/hover"
        );
        assert!(client.is_alive_fast(), "only one user request went idle");
        let error = client.get_hover(path, 2, 7).await.unwrap_err();
        assert_eq!(
            error.kind(),
            &octocode_engine::error::ErrorKind::IdleTimeout
        );
        assert!(
            !client.is_alive_fast(),
            "two genuine idle requests retire the server"
        );
    });
}

#[test]
fn rust_hint_is_queued_before_a_competing_hover() {
    paused(|clock| async move {
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(rust_foreground(&clock), 64 * 1024).await;
        let start = client.inner.rust_start.as_ref().unwrap();
        start.negotiated(&json!({"capabilities":{"semanticTokensProvider":{"range":true}}}));
        let first =
            json!({"textDocument":{"uri":"file:///first.rs"},"position":{"line":1,"character":2}});
        // Deschedule the winner immediately after claiming its hint. The
        // next request can run to completion without the winner resuming.
        let connection = client.connection_handle().await.unwrap();
        let budget = crate::transport::WaitBudget::new(REQUEST_TIMEOUT_MS, clock.now());
        let hint = start
            .queue("textDocument/hover", &first, |params| {
                connection.try_hint(rust_start::RANGE, params, budget)
            })
            .unwrap();
        let tmp = TmpDir::new();
        let other = tmp.0.join("other.rs").to_string_lossy().into_owned();
        let server = async {
            let head = read_client_frame(&mut reader).await;
            assert_eq!(head["method"], rust_start::RANGE);
            assert_eq!(head["params"]["textDocument"], first["textDocument"]);
            let hover = read_client_frame(&mut reader).await;
            assert_eq!(hover["method"], "textDocument/hover");
            assert_eq!(hover["params"]["position"], json!({"line":3,"character":4}));
            send_server_frame(
                &mut writer,
                json!({"jsonrpc":"2.0","id":hover["id"],"result":"real"}),
            )
            .await;
            head
        };
        let competing = client.get_hover(other, 3, 4);
        let (head, answer) = tokio::join!(server, competing);
        assert_eq!(*answer.unwrap(), "real");
        drop(hint);
        let cancel = read_client_frame(&mut reader).await;
        assert_eq!(cancel["method"], "$/cancelRequest");
        assert_eq!(cancel["params"]["id"], head["id"]);
    });
}

#[test]
fn answered_rust_hint_is_consumed_without_cancelling_or_reusing_its_reply() {
    paused(|clock| async move {
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(rust_foreground(&clock), 64 * 1024).await;
        let start = client.inner.rust_start.as_ref().unwrap();
        start.negotiated(&json!({"capabilities":{"semanticTokensProvider":{"range":true}}}));
        let tmp = TmpDir::new();
        let path = tmp.0.join("other.rs").to_string_lossy().into_owned();
        let server = async {
            for method in [
                rust_start::RANGE,
                "textDocument/hover",
                "textDocument/hover",
            ] {
                let frame = read_client_frame(&mut reader).await;
                assert_eq!(frame["method"], method);
                send_server_frame(
                    &mut writer,
                    json!({"jsonrpc":"2.0","id":frame["id"],"result":method}),
                )
                .await;
            }
        };
        let hovers = async {
            for line in [0, 1] {
                let reply = client.get_hover(path.clone(), line, 0).await.unwrap();
                assert_eq!(*reply, "textDocument/hover");
            }
        };
        tokio::join!(server, hovers);
    });
}

#[test]
fn rust_range_is_optional_and_never_replaces_or_delays_the_answer() {
    paused(|clock| async move {
        let foreground = rust_foreground(&clock);
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(foreground, 64 * 1024).await;
        let start = client.inner.rust_start.as_ref().unwrap();
        let query = json!({"textDocument":{"uri":"file:///example.rs"}});
        start.negotiated(&json!({"capabilities":{"semanticTokensProvider":{"full":true}}}));
        assert!(
            start
                .queue("textDocument/diagnostic", &query, Some)
                .is_none()
        );
        let supports = json!({"capabilities":{"semanticTokensProvider":{"range":true}}});
        start.negotiated(&supports);
        assert!(
            start
                .queue("textDocument/documentSymbol", &query, Some)
                .is_none()
        );
        let server = tokio::spawn(async move {
            let hint = read_client_frame(&mut reader).await;
            assert_eq!(hint["method"], rust_start::RANGE);
            // Do not answer this optional request. The real one must already
            // be in flight and there must be no second hint.
            for _ in 0..2 {
                let mut real = read_client_frame(&mut reader).await;
                if real["method"] == "$/cancelRequest" {
                    real = read_client_frame(&mut reader).await;
                }
                assert_eq!(real["method"], "textDocument/hover");
                assert_eq!(
                    hint["params"]["textDocument"],
                    real["params"]["textDocument"]
                );
                for edge in ["start", "end"] {
                    assert_eq!(hint["params"]["range"][edge], real["params"]["position"]);
                }
                send_server_frame(
                    &mut writer,
                    json!({"jsonrpc":"2.0","id":real["id"],"result":{"contents":"server answer"}}),
                )
                .await;
            }
            (reader, writer)
        });
        let tmp = TmpDir::new();
        let file = tmp.0.join("main.rs").to_string_lossy().into_owned();
        let began = clock.now();
        for _ in 0..2 {
            let reply = client.get_hover(file.clone(), 2, 7).await.unwrap();
            assert_eq!(reply["contents"], "server answer");
        }
        assert_eq!(clock.now(), began);
        let _pipes = server.await.unwrap();
        start.negotiated(&supports);
        let diagnostic = start
            .queue("textDocument/diagnostic", &query, Some)
            .unwrap();
        assert_eq!(
            diagnostic["range"]["start"],
            json!({"line":0,"character":0})
        );
        assert!(
            start
                .queue("textDocument/diagnostic", &query, Some)
                .is_none()
        );
    });
}

#[test]
fn pull_diagnostics_name_the_previous_report_and_keep_it_when_unchanged() {
    paused(|clock| async move {
        let tmp = TmpDir::new();
        let path = tmp.0.join("a.ts").to_string_lossy().into_owned();
        std::fs::write(&path, "x\n").expect("source");
        let (client, reader, writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let (server, mut frames) = serve(reader, writer, |_, nth| match nth {
            1 => json!({"kind": "full", "resultId": "r1", "items": [{"message": "x"}]}),
            _ => json!({"kind": "unchanged", "resultId": format!("r{nth}")}),
        });
        client
            .open_document(path.clone(), "x\n")
            .await
            .expect("open");
        let first = client.get_diagnostics(path.clone()).await.expect("first");
        assert_eq!(first["items"], json!([{"message": "x"}]));
        let second = client.get_diagnostics(path.clone()).await.expect("second");
        assert_eq!(second["kind"], "full", "{second}");
        assert_eq!(
            second["items"], first["items"],
            "unchanged keeps the report"
        );
        assert_eq!(second["resultId"], "r2");
        client.get_diagnostics(path).await.expect("third");
        let previous: Vec<Value> = std::iter::from_fn(|| frames.try_recv().ok())
            .filter(|frame| frame["method"] == "textDocument/diagnostic")
            .map(|frame| frame["params"]["previousResultId"].clone())
            .collect();
        assert_eq!(previous, [Value::Null, json!("r1"), json!("r2")]);
        server.abort();
    });
}

/// A request the server answers `ContentModified` is asked again as soon
/// as the server is not working (it reports no open progress): no fixed
/// pause stands between the attempts.
#[test]
fn content_modified_is_asked_again_without_a_fixed_pause() {
    paused(|clock| async move {
        let tmp = TmpDir::new();
        let path = tmp.0.join("a.ts").to_string_lossy().into_owned();
        std::fs::write(&path, "x\n".repeat(8)).expect("source");
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let server = tokio::spawn(async move {
            let mut requests = 0;
            loop {
                let frame = read_client_frame(&mut reader).await;
                if frame.get("id").is_none() {
                    continue;
                }
                requests += 1;
                let reply = if requests == 1 {
                    json!({"jsonrpc":"2.0","id":frame["id"],"error":{"code":-32801,"message":"content modified"}})
                } else {
                    json!({"jsonrpc":"2.0","id":frame["id"],"result":line_at(&frame, 3)})
                };
                send_server_frame(&mut writer, reply).await;
            }
        });
        let started = client.inner.clock.now();
        let line = definition_line(&client, &path, scope(Some(CallId::next()))).await;
        assert_eq!(line, 3, "the second attempt's answer stands");
        assert_eq!(client.inner.clock.elapsed(started), Duration::ZERO);
        server.abort();
    });
}

/// A frame at least `OFF_REACTOR_FRAME_BYTES` long is parsed off the
/// connection's reader task but keeps its place in the order the server
/// wrote: a large progress `begin` and the small `end` written after it
/// leave no work open, and a response written after both is read after
/// them.
#[test]
fn a_large_frame_keeps_its_place_in_the_connection_order() {
    paused(|clock| async move {
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 1024 * 1024).await;
        let title = "x".repeat(crate::transport::OFF_REACTOR_FRAME_BYTES);
        let server = tokio::spawn(async move {
            let frame = read_client_frame(&mut reader).await;
            send_server_frame(
                &mut writer,
                json!({"jsonrpc":"2.0","method":"$/progress","params":{
                    "token":"large","value":{"kind":"begin","title":title}}}),
            )
            .await;
            send_server_frame(
                &mut writer,
                json!({"jsonrpc":"2.0","method":"$/progress","params":{
                    "token":"large","value":{"kind":"end"}}}),
            )
            .await;
            send_server_frame(
                &mut writer,
                json!({"jsonrpc":"2.0","id":frame["id"],"result":["answer"]}),
            )
            .await;
            (reader, writer)
        });
        let answer = client.workspace_symbol("q".into()).await.expect("answer");
        assert_eq!(*answer, json!(["answer"]));
        assert!(
            !client.inner.progress.has_active(),
            "the end written after the large begin closed it"
        );
        let _server = server.await.expect("server");
    });
}

/// A pull is an explicit request. When the server is still reporting
/// progress, a caller's remaining budget can outlast a background wait.
#[test]
fn a_busy_anchor_pull_keeps_working_past_the_background_cutoff() {
    check_busy_pull(25, 1, true);
}

#[test]
fn opening_diagnostics_keep_the_original_pull_during_progress() {
    check_busy_pull(12, 1, false);
}

#[test]
fn intermittent_diagnostic_progress_counts_across_the_entire_quiet_window() {
    // Progress arrives 60% into each window. Looking only at its final
    // quarter would cancel the pull before the second notification.
    check_busy_pull(4, 6, true);
}

fn check_busy_pull(steps: usize, interval: u32, bounded: bool) {
    paused(move |clock| async move {
        let dir = TmpDir::new();
        let file = dir.0.join("lib.rs").to_string_lossy().into_owned();
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let report = json!({"kind":"full","items":[{"severity":1,"message":"late error"}]});
        let base = 1_000;
        let step = Duration::from_millis(u64::from(base) / 10);
        let server = async {
            let pull = read_client_frame(&mut reader).await;
            assert_eq!(pull["method"], "textDocument/diagnostic");
            for _ in 0..steps {
                clock.sleep(step * interval).await;
                client.inner.progress.on_report();
            }
            send_server_frame(
                &mut writer,
                json!({"jsonrpc":"2.0","id":pull["id"],"result":report}),
            )
            .await;
        };
        let caller = clock.now() + 40 * step;
        let work = crate::with_caller_deadline(
            bounded.then_some(caller),
            client.get_anchor_diagnostics(file, base),
        );
        let (found, ()) = tokio::join!(work, server);
        assert_eq!(found.expect("pull"), Some(report));
    });
}
