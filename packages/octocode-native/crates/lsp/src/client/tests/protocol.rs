//! Wire protocol: `initialize` parameters, position encoding, and retryable errors.

use super::*;
use crate::client::lifecycle::{extract_position_encoding, initialize_params};
use crate::client::requests::is_retryable_error;
use octocode_engine::error::Error;
use serde_json::json;

fn rpc_error(error: Value) -> Error {
    Error::rpc(octocode_engine::error::RpcError::from_value(error))
}

#[test]
fn content_modified_detected_by_typed_error_code() {
    assert!(is_retryable_error(&rpc_error(
        json!({"code": -32801, "message": "content modified"})
    )));
}

#[test]
fn content_modified_not_triggered_by_phrase_in_payload() {
    // A payload that merely mentions the phrase or the number, with a
    // different code, must NOT be treated as ContentModified.
    assert!(!is_retryable_error(&rpc_error(json!({
        "code": -32603,
        "message": "docs say: content modified by user (-32801)"
    }))));
}

#[test]
fn content_modified_not_triggered_by_other_codes_or_untyped_text() {
    assert!(!is_retryable_error(&rpc_error(
        json!({"code": -328011, "message": "x"})
    )));
    // Rendered text is never parsed back into a code.
    assert!(!is_retryable_error(&Error::new(
        "LSP error: {\"code\":-32801,\"message\":\"content modified\"}",
    )));
}

#[test]
fn server_cancelled_is_retried_only_when_the_server_asks_for_a_retrigger() {
    assert!(is_retryable_error(&rpc_error(json!({
        "code": -32802, "message": "cancelled", "data": {"retriggerRequest": true}
    }))));
    assert!(!is_retryable_error(&rpc_error(
        json!({"code": -32802, "message": "cancelled"})
    )));
    assert!(!is_retryable_error(&rpc_error(json!({
        "code": -32802, "message": "cancelled", "data": {"retriggerRequest": false}
    }))));
    assert!(!is_retryable_error(&rpc_error(
        json!({"code": -32800, "message": "request cancelled"})
    )));
}

#[test]
fn extract_position_encoding_reads_server_choice() {
    // Server echoes the negotiated encoding.
    let result = json!({ "capabilities": { "positionEncoding": "utf-16" } });
    assert_eq!(
        extract_position_encoding(&result).as_deref(),
        Some("utf-16")
    );

    // A non-conformant server that ignored our utf-16-only advertisement.
    let result = json!({ "capabilities": { "positionEncoding": "utf-8" } });
    assert_eq!(extract_position_encoding(&result).as_deref(), Some("utf-8"));

    // Omitted ⇒ None (spec default is utf-16).
    let result = json!({ "capabilities": {} });
    assert_eq!(extract_position_encoding(&result), None);

    // No capabilities at all.
    assert_eq!(extract_position_encoding(&json!({})), None);
}

#[test]
fn initialize_advertises_push_diagnostics_so_servers_publish_them() {
    let config = LspLanguageServerConfig {
        command: "typescript-language-server".into(),
        args: Some(vec!["--stdio".into()]),
        workspace_root: std::env::temp_dir().to_string_lossy().into_owned(),
        language_id: Some("typescript".into()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    };
    let params = initialize_params(&config).expect("initialize params");
    assert_eq!(
        params.pointer("/capabilities/textDocument/publishDiagnostics/versionSupport"),
        Some(&json!(true)),
        "{params}"
    );
}

#[test]
fn initialize_declares_only_what_the_client_handles() {
    let params = initialize_params(&ts_config()).expect("initialize params");
    let stale = params
        .pointer("/capabilities/general/staleRequestSupport")
        .expect("staleRequestSupport");
    assert_eq!(stale["cancel"], json!(true));
    let retried: Vec<&str> = stale["retryOnContentModified"]
        .as_array()
        .expect("method list")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for method in [
        "textDocument/definition",
        "textDocument/references",
        "textDocument/hover",
        "callHierarchy/incomingCalls",
        "workspace/symbol",
        "textDocument/diagnostic",
    ] {
        assert!(
            retried.contains(&method),
            "{method} is retried: {retried:?}"
        );
    }
    // We never send didSave, so we must not claim it.
    assert_eq!(
        params.pointer("/capabilities/textDocument/synchronization/didSave"),
        None
    );
    // serverStatus is rust-analyzer's extension only.
    assert_eq!(params.pointer("/capabilities/experimental"), None);
    assert_eq!(
        params.pointer("/capabilities/general/positionEncodings"),
        Some(&json!(["utf-16"]))
    );

    let mut rust = ts_config();
    rust.command = "/home/u/.cargo/bin/rust-analyzer".into();
    let params = initialize_params(&rust).expect("initialize params");
    assert_eq!(
        params.pointer("/capabilities/experimental/serverStatusNotification"),
        Some(&json!(true))
    );
}

/// A server picks kinds from the set the client advertises, and falls back to
/// the first LSP 1.0 kinds when none is sent: a struct then reads as a class
/// and an enum member as an enum. Every kind the protocol defines is advertised
/// for both symbol requests.
#[test]
fn symbol_kinds_are_advertised_for_document_and_workspace_symbols() {
    let params = initialize_params(&ts_config()).expect("initialize params");
    for pointer in [
        "/capabilities/textDocument/documentSymbol/symbolKind/valueSet",
        "/capabilities/workspace/symbol/symbolKind/valueSet",
    ] {
        let kinds = params
            .pointer(pointer)
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("{pointer} is sent"));
        // Struct (23) and EnumMember (22) are newer than the LSP 1.0 set.
        for kind in [22, 23] {
            assert!(
                kinds.contains(&json!(kind)),
                "{pointer}: {kind} in {kinds:?}"
            );
        }
    }
}

#[test]
fn go_runtimes_share_busy_hosts_and_keep_explicit_parallelism() {
    paused(|clock| async move {
        let launch = |config, busy: fn() -> bool| {
            NativeLspClient::launched_with_pressure(
                config,
                LspClientOptions::default(),
                clock.lsp(),
                Launch::Asked,
                busy,
            )
        };
        let procs =
            |client: &NativeLspClient| client.config().env.as_ref()?.get("GOMAXPROCS").cloned();
        let gc = |client: &NativeLspClient| client.config().env.as_ref()?.get("GOGC").cloned();
        assert_eq!(procs(&launch(ts_config(), || true)), None);
        let cores = octocode_engine::cpu::host_cores();
        for (command, workers) in [
            ("/opt/bin/gopls", cores.div_ceil(2)),
            ("tsgo", cores.saturating_sub(cores.isqrt()).max(1)),
            ("tsc", cores.saturating_sub(cores.isqrt()).max(1)),
        ] {
            let mut config = ts_config();
            config.command = command.into();
            config.args = Some(vec!["--lsp".into()]);
            let idle = launch(config.clone(), || false);
            let busy = launch(config.clone(), || true);
            assert_eq!(procs(&idle), None);
            assert_eq!(procs(&busy), Some(workers.to_string()));
            assert_eq!(busy.inner.config_digest, idle.inner.config_digest);
            assert_eq!(gc(&idle), None);
            assert_eq!(gc(&busy).as_deref(), Some("200"));
            let mut uncapped = config.clone();
            uncapped.max_memory_mb = Some(0);
            assert_eq!(gc(&launch(uncapped, || true)), None);
            let mut verbatim = config.clone();
            verbatim.language_id = Some("asm".into());
            assert_eq!(launch(verbatim, || true).config().env, None);
            config.env = Some(
                [
                    ("GOMAXPROCS".into(), "7".into()),
                    ("GOGC".into(), "50".into()),
                ]
                .into(),
            );
            let custom = launch(config, || true);
            assert_eq!(procs(&custom).as_deref(), Some("7"));
            assert_eq!(gc(&custom).as_deref(), Some("50"));
        }
    });
}

#[test]
fn rust_foreground_start_leaves_index_priming_to_prewarm_and_respects_overrides() {
    paused(|clock| async move {
        let mut config = ts_config();
        config.command = "rust-analyzer".into();
        config.language_id = Some("rust".into());
        let launch = |config, mode| {
            NativeLspClient::launched_with_pressure(
                config,
                LspClientOptions::default(),
                clock.lsp(),
                mode,
                || true,
            )
        };
        let asked = launch(config.clone(), Launch::Asked);
        let prewarm = launch(config.clone(), Launch::Prewarm);
        let params =
            |client: &NativeLspClient| lifecycle::initialize_params(client.config()).unwrap();
        let key = "/initializationOptions/cachePriming/enable";
        let idle = NativeLspClient::launched_with_pressure(
            config.clone(),
            LspClientOptions::default(),
            clock.lsp(),
            Launch::Asked,
            || false,
        );
        assert_eq!(
            params(&idle).pointer(key),
            cfg!(target_os = "macos").then_some(&json!(false))
        );
        assert_eq!(params(&asked).pointer(key), Some(&json!(false)));
        assert_eq!(params(&prewarm).pointer(key), None);
        assert_eq!(asked.inner.config_digest, prewarm.inner.config_digest);
        let workers = "/initializationOptions/numThreads";
        assert_eq!(params(&asked).pointer(workers), Some(&json!(1)));
        assert_eq!(
            params(&idle).pointer(workers),
            cfg!(target_os = "macos").then_some(&json!(1))
        );
        assert_eq!(params(&prewarm).pointer(workers), None);
        // The main request worker is independent of the global indexing pool.
        assert_eq!(asked.config().env, config.env);
        for name in ["RAYON_NUM_THREADS", "RAYON_RS_NUM_CPUS"] {
            let mut custom = config.clone();
            custom.env = Some([(name.to_owned(), "4".to_owned())].into());
            let client = launch(custom.clone(), Launch::Asked);
            assert_eq!(client.config().env, custom.env);
        }
        for count in [json!(4), Value::Null] {
            config.initialization_options = Some(json!({"numThreads": count}));
            let client = launch(config.clone(), Launch::Asked);
            assert_eq!(params(&client).pointer(workers), Some(&count));
        }
        for setting in [json!({"enable":true}), json!({"numThreads":2})] {
            config.initialization_options = Some(json!({"cachePriming":setting}));
            let client = launch(config.clone(), Launch::Asked);
            assert_eq!(params(&client).pointer(workers), None);
            assert_eq!(
                params(&client)["initializationOptions"]["cachePriming"],
                setting
            );
        }
    });
}

#[test]
fn rust_analyzer_client_starts_headless_unless_the_caller_overrides() {
    let mut config = ts_config();
    config.command = "rust-analyzer".into();
    let client = NativeLspClient::new(config.clone());
    let options = client
        .inner
        .config
        .initialization_options
        .clone()
        .expect("headless defaults");
    assert_eq!(options.pointer("/procMacro/enable"), Some(&json!(false)));
    assert_eq!(
        options.pointer("/cargo/buildScripts/enable"),
        Some(&json!(false))
    );
    assert_eq!(options.pointer("/checkOnSave"), Some(&json!(false)));
    assert_eq!(options.pointer("/cachePriming"), None);

    config.initialization_options = Some(json!({"cargo": {"buildScripts": {"enable": true}}}));
    let client = NativeLspClient::new(config);
    let options = client
        .inner
        .config
        .initialization_options
        .clone()
        .expect("options");
    assert_eq!(
        options.pointer("/cargo/buildScripts/enable"),
        Some(&json!(true))
    );
    assert_eq!(options.pointer("/procMacro/enable"), Some(&json!(false)));

    // typescript-language-server runs headless too (see
    // `typescript_headless_options`); servers with no defaults are untouched.
    let ts = NativeLspClient::new(ts_config());
    assert_eq!(
        ts.inner
            .config
            .initialization_options
            .as_ref()
            .and_then(|options| options.get("disableAutomaticTypingAcquisition")),
        Some(&json!(true))
    );
    let mut other = ts_config();
    other.command = "custom-unknown-lsp".into();
    assert!(
        NativeLspClient::new(other)
            .inner
            .config
            .initialization_options
            .is_none()
    );
}

#[test]
fn initialize_offers_file_events_to_servers_that_register_for_them() {
    let params = initialize_params(&ts_config()).expect("initialize params");
    let watched = params
        .pointer("/capabilities/workspace/didChangeWatchedFiles")
        .expect("didChangeWatchedFiles");
    assert_eq!(watched["dynamicRegistration"], json!(true));
    assert_eq!(watched["relativePatternSupport"], json!(true));
}

#[test]
fn a_server_that_registers_for_file_events_receives_them() {
    paused(|clock| async move {
        use super::document_sync::{
            client_with_fake_server_using, read_client_frame, send_server_frame,
        };
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        assert!(!client.watches_files().await);
        send_server_frame(
        &mut writer,
        json!({"jsonrpc":"2.0","id":"w","method":"client/registerCapability","params":{"registrations":[{
            "id":"watch","method":"workspace/didChangeWatchedFiles",
            "registerOptions":{"watchers":[{"globPattern":"**/*.ts"}]}
        }]}}),
    )
    .await;
        let reply = read_client_frame(&mut reader).await;
        assert_eq!(reply["id"], "w");
        assert!(client.watches_files().await, "the registration is noted");
        let root = TmpDir::new();
        let unchanged = |_: &str, before: &str, after: &str| before == after;
        client
            .sync_watched_files(WatchSync::BeforeRead, |previous| {
                std::future::ready(WatchedFileUpdate::new(
                    &root,
                    &[root.to_path_buf()],
                    previous.as_deref(),
                    std::collections::BTreeMap::new(),
                    unchanged,
                ))
            })
            .await
            .expect("initial snapshot");
        client
            .sync_watched_files(WatchSync::BeforeRead, |previous| {
                std::future::ready(WatchedFileUpdate::new(
                    &root,
                    &[root.to_path_buf()],
                    previous.as_deref(),
                    std::collections::BTreeMap::from([("new.ts".to_owned(), "new".to_owned())]),
                    unchanged,
                ))
            })
            .await
            .expect("notify");
        let event = read_client_frame(&mut reader).await;
        assert_eq!(event["method"], "workspace/didChangeWatchedFiles");
        assert_eq!(
            event["params"]["changes"][0]["uri"],
            crate::uri::path_to_uri(&root.join("new.ts").to_string_lossy()).expect("uri")
        );
    });
}

/// A server may hold several file-watch registrations: dropping one leaves
/// the client sending events for the rest, until the last is dropped.
#[test]
fn one_unregistration_ends_only_its_own_file_watch() {
    paused(|clock| async move {
        use super::document_sync::{
            client_with_fake_server_using, read_client_frame, send_server_frame,
        };
        let (client, mut reader, mut writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let watch = |id: &str| {
            json!({"id": id, "method": "workspace/didChangeWatchedFiles",
                "registerOptions": {"watchers": [{"globPattern": "**/*.ts"}]}})
        };
        send_server_frame(
            &mut writer,
            json!({"jsonrpc":"2.0","id":"r","method":"client/registerCapability",
                "params":{"registrations":[watch("a"), watch("b")]}}),
        )
        .await;
        assert_eq!(read_client_frame(&mut reader).await["id"], "r");
        let unregister = |request: &str, id: &str| {
            json!({"jsonrpc":"2.0","id":request,"method":"client/unregisterCapability",
                "params":{"unregisterations":[{"id":id,"method":"workspace/didChangeWatchedFiles"}]}})
        };
        send_server_frame(&mut writer, unregister("u1", "a")).await;
        assert_eq!(read_client_frame(&mut reader).await["id"], "u1");
        assert!(client.watches_files().await, "registration b is still live");
        send_server_frame(&mut writer, unregister("u2", "b")).await;
        assert_eq!(read_client_frame(&mut reader).await["id"], "u2");
        assert!(!client.watches_files().await, "no registration is live");
    });
}

#[test]
fn watched_snapshots_are_captured_in_commit_order() {
    paused(|clock| async move {
        use super::document_sync::{client_with_fake_server_using, read_client_frame};
        use std::collections::BTreeMap;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let (client, mut reader, _writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let root = TmpDir::new();
        let stage = AtomicUsize::new(0);
        let (release, released) = tokio::sync::oneshot::channel();
        let (first_root, first_stage) = (&root, &stage);
        let mut first = Box::pin(client.sync_watched_files(
            WatchSync::BeforeRead,
            |previous| async move {
                assert!(previous.is_none());
                first_stage.store(1, Ordering::SeqCst);
                released.await.expect("release first capture");
                first_stage.store(2, Ordering::SeqCst);
                WatchedFileUpdate::new(
                    first_root,
                    &[first_root.to_path_buf()],
                    previous.as_deref(),
                    BTreeMap::from([("a.rs".to_owned(), "one".to_owned())]),
                    |_, before, after| before == after,
                )
            },
        ));
        tokio::select! {
            biased;
            result = &mut first => panic!("first capture must wait: {result:?}"),
            () = std::future::ready(()) => {}
        }
        assert_eq!(stage.load(Ordering::SeqCst), 1);
        // The server registered during two concurrent reads. Both saw
        // an empty baseline, but only one walk should run under the lock.
        let mut late = Box::pin(
            client.sync_watched_files(WatchSync::InitialOnly, |_| async {
                Err::<WatchedFileUpdate, _>(rpc_error(json!({"message":"redundant capture"})))
            }),
        );
        tokio::select! {
            biased;
            result = &mut late => panic!("baseline still pending: {result:?}"),
            () = std::future::ready(()) => {}
        }
        let mut second = Box::pin(
            client.sync_watched_files(WatchSync::BeforeRead, |previous| {
                assert_eq!(
                    stage.load(Ordering::SeqCst),
                    2,
                    "capture is inside the lock"
                );
                assert_eq!(
                    previous
                        .as_ref()
                        .and_then(|files| files.get(&*root.join("a.rs").to_string_lossy())),
                    Some(&"one".to_owned()),
                    "the second capture compares with the committed first snapshot"
                );
                stage.store(3, Ordering::SeqCst);
                std::future::ready(WatchedFileUpdate::new(
                    &root,
                    &[root.to_path_buf()],
                    previous.as_deref(),
                    BTreeMap::from([
                        ("a.rs".to_owned(), "one".to_owned()),
                        ("b.rs".to_owned(), "two".to_owned()),
                    ]),
                    |_, before, after| before == after,
                ))
            }),
        );
        tokio::select! {
            biased;
            result = &mut second => panic!("second capture must wait: {result:?}"),
            () = std::future::ready(()) => {}
        }
        assert_eq!(stage.load(Ordering::SeqCst), 1);
        release.send(()).expect("release");
        first.await.expect("first sync");
        late.await
            .expect("the first capture already installed the baseline");
        second.await.expect("second sync");
        let event = read_client_frame(&mut reader).await;
        assert_eq!(
            event["params"]["changes"].as_array().expect("events").len(),
            1
        );
        assert_eq!(event["params"]["changes"][0]["type"], 1);
        assert!(
            event["params"]["changes"][0]["uri"]
                .as_str()
                .expect("uri")
                .ends_with("/b.rs")
        );
    });
}

#[test]
fn cancelling_a_watched_update_retires_only_after_enqueue() {
    paused(|clock| async move {
        use super::document_sync::client_with_fake_server_using;
        use std::collections::BTreeMap;
        use tokio::io::AsyncReadExt;

        let (client, mut reader, _writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 1).await;
        let root = TmpDir::new();
        let root = &root.0;
        let capture = |files| {
            client.sync_watched_files(WatchSync::BeforeRead, move |previous| {
                std::future::ready(WatchedFileUpdate::new(
                    root,
                    std::slice::from_ref(root),
                    previous.as_deref(),
                    files,
                    |_, before, after| before == after,
                ))
            })
        };
        capture(BTreeMap::new()).await.expect("baseline");

        let mut preparing = Box::pin(client.sync_watched_files(WatchSync::BeforeRead, |_| {
            std::future::pending::<octocode_engine::error::Result<WatchedFileUpdate>>()
        }));
        tokio::select! {
            biased;
            result = &mut preparing => panic!("capture must wait: {result:?}"),
            () = std::future::ready(()) => {}
        }
        drop(preparing);
        assert!(client.is_alive().await, "no event left the client");

        // One byte proves the Created event is in the writer's hands.
        // The one-byte pipe prevents the rest of the frame from flushing.
        let mut creating = Box::pin(capture(BTreeMap::from([("new.rs".into(), "one".into())])));
        tokio::select! {
            result = &mut creating => panic!("write must wait: {result:?}"),
            first = reader.read_u8() => { first.expect("first byte"); }
        }
        drop(creating);
        // The file disappeared before retry. Comparing two empty snapshots
        // would now miss the deletion of a file the server may have seen.
        assert!(
            capture(BTreeMap::new()).await.is_err(),
            "unsafe session reused"
        );
        assert!(!client.is_alive().await);
    });
}

#[test]
fn a_failed_watched_event_write_preserves_the_committed_snapshot() {
    paused(|clock| async move {
        use super::document_sync::client_with_fake_server_using;
        use std::collections::BTreeMap;
        use std::sync::atomic::{AtomicBool, Ordering};

        let (client, reader, _writer) =
            client_with_fake_server_using(client_on(&clock, ts_config()), 64 * 1024).await;
        let root = TmpDir::new();
        let first = BTreeMap::from([("a.rs".to_owned(), "before".to_owned())]);
        client
            .sync_watched_files(WatchSync::BeforeRead, |previous| {
                std::future::ready(WatchedFileUpdate::new(
                    &root,
                    &[root.to_path_buf()],
                    previous.as_deref(),
                    first.clone(),
                    |_, before, after| before == after,
                ))
            })
            .await
            .expect("baseline");
        drop(reader);
        let prepared = AtomicBool::new(false);
        let result = client
            .sync_watched_files(WatchSync::BeforeRead, |previous| {
                prepared.store(true, Ordering::SeqCst);
                std::future::ready(WatchedFileUpdate::new(
                    &root,
                    &[root.to_path_buf()],
                    previous.as_deref(),
                    BTreeMap::from([("a.rs".to_owned(), "after".to_owned())]),
                    |_, before, after| before == after,
                ))
            })
            .await;
        assert!(
            prepared.load(Ordering::SeqCst),
            "the write, not capture, failed"
        );
        assert!(result.is_err());
        // The committed snapshot is the baseline, keyed by absolute path.
        let committed = BTreeMap::from([(
            root.join("a.rs").to_string_lossy().into_owned(),
            "before".to_owned(),
        )]);
        assert_eq!(
            client
                .inner
                .watched_files
                .lock()
                .expect("snapshot")
                .as_deref()
                .map(|snapshot| &**snapshot),
            Some(&committed)
        );
    });
}

#[tokio::test]
async fn a_failed_first_watched_capture_requires_a_fresh_session() {
    use super::document_sync::client_with_fake_server_using;
    use std::collections::BTreeMap;

    let (client, _reader, _writer) =
        client_with_fake_server_using(NativeLspClient::new(ts_config()), 64 * 1024).await;
    assert!(client.is_alive().await);
    let failed = client
        .sync_watched_files(WatchSync::BeforeRead, |previous| async move {
            assert!(previous.is_none());
            Err::<WatchedFileUpdate, _>(Error::new("capture failed"))
        })
        .await
        .expect_err("initial capture fails");
    assert_eq!(failed.reason, "capture failed");

    // The server's original file disappeared before capture became readable.
    // No successful snapshot exists from which to derive its Deleted event.
    let root = TmpDir::new();
    let retry = client
        .sync_watched_files(WatchSync::BeforeRead, |previous| {
            std::future::ready(WatchedFileUpdate::new(
                &root,
                &[root.to_path_buf()],
                previous.as_deref(),
                BTreeMap::new(),
                |_, before, after| before == after,
            ))
        })
        .await;
    assert!(
        retry.is_err(),
        "a retry cannot silently accept an event-free baseline"
    );
    assert!(
        !client.is_alive().await,
        "the pool must replace the stale session"
    );
    assert!(!client.has_watched_snapshot());

    let (fresh, _fresh_reader, _fresh_writer) =
        client_with_fake_server_using(NativeLspClient::new(ts_config()), 64 * 1024).await;
    fresh
        .sync_watched_files(WatchSync::BeforeRead, |previous| {
            assert!(previous.is_none());
            std::future::ready(WatchedFileUpdate::new(
                &root,
                &[root.to_path_buf()],
                previous.as_deref(),
                BTreeMap::new(),
                |_, before, after| before == after,
            ))
        })
        .await
        .expect("a freshly indexed session establishes the current baseline");
    assert!(fresh.is_alive().await);
    assert!(fresh.has_watched_snapshot());
}

#[tokio::test]
async fn a_cancelled_first_watched_capture_requires_a_fresh_session() {
    use super::document_sync::client_with_fake_server_using;
    let (client, _reader, _writer) =
        client_with_fake_server_using(NativeLspClient::new(ts_config()), 64 * 1024).await;
    let mut capture = Box::pin(client.sync_watched_files(WatchSync::BeforeRead, |_| {
        std::future::pending::<octocode_engine::error::Result<WatchedFileUpdate>>()
    }));
    tokio::select! {
        biased;
        result = &mut capture => panic!("capture must wait: {result:?}"),
        () = std::future::ready(()) => {}
    }
    assert!(client.is_alive().await);
    drop(capture);
    assert!(
        !client.is_alive().await,
        "dropped bootstrap capture cannot be reused"
    );
    assert!(!client.has_watched_snapshot());
}
