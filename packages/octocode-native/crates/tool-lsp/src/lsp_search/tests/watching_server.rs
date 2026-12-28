//! A server that watches files hears which scope files changed before a request
//! that reads other files. An outline reads only the anchor, which its own open
//! synchronizes, so it walks nothing.

use super::*;
use octocode_lsp::client::LspClientOptions;
use octocode_lsp::pool::{LspClientPool, LspPoolOptions};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_test_support::json_fixture;
use std::time::Duration;

/// Registers for file events when the first search arrives and logs each one it is sent.
const SERVER: &str = r#"#!/usr/bin/env node
const fs = require('fs');
let buf = Buffer.alloc(0);
// A search is answered once the client has replied to the registration, which
// it does after it recorded it: the answer then proves the client watches.
let registered = false;
let serverWatches = false;
let removeCited = false;
let held = [];
function send(m) {
  const s = JSON.stringify(m);
  process.stdout.write('Content-Length: ' + Buffer.byteLength(s) + '\r\n\r\n' + s);
}
function answerReferences(msg) {
  const uri = msg.params.textDocument.uri;
  const result = [
    { uri, range: { start: { line: 0, character: 5 }, end: { line: 0, character: 11 } } },
    { uri, range: { start: { line: 1, character: 0 }, end: { line: 1, character: 6 } } }
  ];
  if (removeCited) {
    removeCited = false;
    const cited = __dirname + '/b.go';
    result.push({ uri: require('url').pathToFileURL(cited).href,
      range: { start: { line: 0, character: 0 }, end: { line: 0, character: 6 } } });
    fs.unlinkSync(cited);
  }
  send({ jsonrpc: '2.0', id: msg.id, result });
}
function handle(msg) {
  if (msg.method === 'initialize') {
    serverWatches = msg.params.initializationOptions?.files?.watcher === 'server';
    removeCited = msg.params.initializationOptions?.removeCitedOnFirstReference === true;
    send({ jsonrpc: '2.0', id: msg.id, result: { capabilities: { documentSymbolProvider: true, referencesProvider: true, textDocumentSync: 1 } } });
  } else if (msg.method === 'workspace/didChangeWatchedFiles') {
    fs.appendFileSync(__dirname + '/events.txt', JSON.stringify(msg.params) + '\n');
  } else if (msg.method === 'textDocument/documentSymbol') {
    send({ jsonrpc: '2.0', id: msg.id, result: [] });
  } else if (msg.id === 'watch' && !msg.method) {
    registered = true;
    held.splice(0).forEach(answerReferences);
  } else if (msg.method === 'textDocument/references') {
    if (serverWatches) { answerReferences(msg); return; }
    // Registers only now, after the client's first request has already
    // looked for a watching server: the registration arrives late.
    if (registered) { answerReferences(msg); return; }
    held.push(msg);
    if (held.length === 1) send({ jsonrpc: '2.0', id: 'watch', method: 'client/registerCapability', params: { registrations: [{ id: 'w', method: 'workspace/didChangeWatchedFiles', registerOptions: { watchers: [{ globPattern: '**/*' }] } }] } });
  } else if (msg.method === 'exit') {
    process.exit(0);
  } else if (msg.id !== undefined && msg.method) {
    send({ jsonrpc: '2.0', id: msg.id, result: null });
  }
}
process.stdin.on('end', () => process.exit(0));
process.stdin.on('data', (d) => {
  buf = Buffer.concat([buf, d]);
  for (;;) {
    const i = buf.indexOf('\r\n\r\n');
    if (i < 0) return;
    const m = /Content-Length: (\d+)/i.exec(buf.slice(0, i).toString());
    const n = Number(m[1]);
    if (buf.length < i + 4 + n) return;
    const msg = JSON.parse(buf.slice(i + 4, i + 4 + n).toString());
    buf = buf.slice(i + 4 + n);
    handle(msg);
  }
});
"#;

/// A started watching server in a fresh repository, and a runner for rows.
struct Watching {
    root: std::path::PathBuf,
    path: String,
    pool: LspClientPool,
    runtime: tokio::runtime::Runtime,
    execution: crate::lsp_search::LspExecutionConfig,
    paths: octocode_runtime_base::policy::path::PathPolicy,
    _dir: octocode_runtime_base::test_support::Fixture,
}

impl Watching {
    fn new() -> Self {
        Self::with_options(None)
    }

    fn with_options(options: Option<Value>) -> Self {
        let dir = octocode_runtime_base::test_support::Fixture::new();
        let root = dir.0.canonicalize().expect("canonical root");
        std::fs::create_dir_all(root.join(".git")).expect("repository");
        let script = root.join("fake-lsp.js");
        crate::lsp_search::tests::write_executable(&script, SERVER.as_bytes());
        let anchor = root.join("a.go");
        std::fs::write(&anchor, "func helper() {}\nhelper()\n").expect("anchor");
        std::fs::write(
            root.join("lsp-servers.json"),
            json!({"languageServers": {".go": {
                "command": script.to_string_lossy(), "args": [], "languageId": "go",
                "initializationOptions": options
            }}})
            .to_string(),
        )
        .expect("config");
        let execution = crate::lsp_search::LspExecutionConfig {
            octocode_home: Some(root.clone()),
            ..crate::lsp_search::LspExecutionConfig::with_path()
        };
        let pool = LspClientPool::new(LspPoolOptions {
            client: LspClientOptions {
                settle_cap: Some(Duration::ZERO),
            },
            ..LspPoolOptions::default()
        });
        let paths = octocode_runtime_base::test_support::workspace_policy(&root);
        Self {
            path: anchor.to_string_lossy().into_owned(),
            root,
            pool,
            runtime: tokio::runtime::Runtime::new().expect("rt"),
            execution,
            paths,
            _dir: dir,
        }
    }

    fn run(&self, row: Value) -> Value {
        self.runtime
            .block_on(crate::lsp_search::execute(
                query(row),
                &NeverCancel,
                &self.pool,
                &self.paths,
                &self.execution,
                None,
                crate::lsp_search::test_answers(),
            ))
            .expect("row")
    }

    fn references(&self) -> Value {
        self.run(json!({"operation": "references", "path": self.path, "symbolName": "helper", "line": 1}))
    }

    fn events(&self) -> String {
        std::fs::read_to_string(self.root.join("events.txt")).unwrap_or_default()
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.runtime.block_on(self.pool.clear_all());
    }
}

#[test]
fn a_change_between_the_first_and_second_request_reaches_the_server() {
    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let watching = Watching::new();
    // The server answers only once the client has recorded its registration,
    // which is after the first request's own sync looked: the first request
    // must still leave a snapshot for the second to compare with.
    watching.references();
    std::fs::write(watching.root.join("b.go"), "helper()\n").expect("new file");
    octocode_engine::stamp::settle_written_so_far();
    watching.references();
    assert!(
        watching.events().contains("b.go"),
        "the second request reports the change: {}",
        watching.events()
    );
}

#[test]
fn rust_defaults_send_unopened_file_changes_before_the_next_search() {
    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let watching =
        Watching::with_options(Some(octocode_lsp::config::rust_analyzer_headless_options()));
    watching.references();
    let path = watching.root.join("b.go");
    std::fs::write(&path, "helper()\n").expect("new importer");
    octocode_engine::stamp::settle_written_so_far();
    watching.references();
    let events = watching.events();
    assert!(
        events.contains("b.go"),
        "the first request after an unopened file changes must notify the server: {events}"
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_watched_source_fails_synchronization_explicitly() {
    use std::os::unix::fs::PermissionsExt;

    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let watching = Watching::new();
    watching.references();
    let path = watching.root.join("unreadable.go");
    std::fs::write(&path, "helper()\n").expect("source");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o0)).expect("deny reads");
    if std::fs::read(&path).is_ok() {
        // A privileged test process cannot create this permission failure.
        return;
    }
    let result = watching.runtime.block_on(crate::lsp_search::execute(
        query(json!({
            "operation": "references", "path": watching.path,
            "symbolName": "helper", "line": 1
        })),
        &NeverCancel,
        &watching.pool,
        &watching.paths,
        &watching.execution,
        None,
        crate::lsp_search::test_answers(),
    ));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("restore reads");
    let error = result.expect_err("an incomplete snapshot cannot produce complete coverage");
    assert_eq!(error.code, ErrorCode::DocumentSyncFailed);
    assert!(error.retryable);
}

#[test]
fn an_outline_walks_no_scope_and_a_search_still_reports_changes() {
    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let watching = Watching::new();
    watching.references();
    watching.references();
    std::fs::write(watching.root.join("b.go"), "helper()\n").expect("new file");
    octocode_engine::stamp::settle_written_so_far();
    watching.run(json!({"operation": "documentSymbols", "path": watching.path}));
    assert_eq!(watching.events(), "", "an outline walks no scope");
    watching.references();
    assert!(
        watching.events().contains("b.go"),
        "a search still reports the change: {}",
        watching.events()
    );
}

#[test]
fn queued_watcher_reads_share_only_a_future_capture_of_the_same_scope() {
    use octocode_lsp::client::{WatchSync, WatchedFileUpdate};
    use scope::probe::{Work, measure};
    use std::sync::Arc;

    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let watching = Watching::new();
    watching.references();
    let root = watching.root.to_string_lossy().into_owned();
    let config = default_server_for_file(&watching.path, &root, watching.execution.discovery_ref())
        .expect("watching fixture");
    let go = scope::Scope::new(root.clone(), vec!["*.go".into()]);
    let js = scope::Scope::new(root, vec!["*.js".into()]);
    let work = Arc::new(Work::default());
    watching.runtime.block_on(measure(&work, async {
        let client = watching
            .pool
            .started(&config)
            .await
            .expect("pool")
            .expect("client");
        assert!(client.has_watched_snapshot());
        // Keep the lock until all four callers have polled. Dropping the
        // first queued request must leave another caller able to lead.
        let mut held = Box::pin(client.sync_watched_files(WatchSync::BeforeRead, |_| {
            std::future::pending::<octocode_engine::error::Result<WatchedFileUpdate>>()
        }));
        let mut cancelled = Box::pin(sync_watched_files(
            &go,
            &client,
            &NeverCancel,
            WatchSync::BeforeRead,
        ));
        let mut first = Box::pin(sync_watched_files(
            &go,
            &client,
            &NeverCancel,
            WatchSync::BeforeRead,
        ));
        let mut second = Box::pin(sync_watched_files(
            &go,
            &client,
            &NeverCancel,
            WatchSync::BeforeRead,
        ));
        let mut other = Box::pin(sync_watched_files(
            &js,
            &client,
            &NeverCancel,
            WatchSync::BeforeRead,
        ));
        tokio::select! {
            biased;
            _ = &mut held => panic!("lock released"),
            _ = &mut cancelled => panic!("queued"),
            _ = &mut first => panic!("queued"),
            _ = &mut second => panic!("queued"),
            _ = &mut other => panic!("queued"),
            () = std::future::ready(()) => {}
        }
        drop(cancelled);
        drop(held);
        let (first, second, other) = tokio::join!(first, second, other);
        let first = first.expect("first").expect("go");
        let second = second.expect("second").expect("go");
        let other = other.expect("other").expect("js");
        assert_eq!(Work::get(&work.walks), 2, "one capture per waiting scope");
        assert_eq!(first.observed, second.observed);
        assert_ne!(first.fingerprint, other.fingerprint);
        std::fs::write(watching.root.join("new.go"), "package scope\n").expect("new file");
        let later = sync_watched_files(&go, &client, &NeverCancel, WatchSync::BeforeRead)
            .await
            .expect("later")
            .expect("go");
        assert_eq!(
            Work::get(&work.walks),
            3,
            "late arrivals need a new capture"
        );
        assert_ne!(first.fingerprint, later.fingerprint);
    }));
}

#[test]
fn a_watched_page_reuses_its_capture_and_preserves_unchanged_continuations() {
    use scope::probe::{Work, measure};
    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let watching = Watching::new();
    watching.references(); // Establish the server's late watcher registration.
    let changed = watching.root.join("b.go");
    std::fs::write(&changed, "package scope\n").expect("fresh source");
    let work = std::sync::Arc::new(Work::default());
    let first = watching
        .runtime
        .block_on(measure(
            &work,
            crate::lsp_search::execute(
                query(json!({"operation":"references", "path":watching.path,
                "symbolName":"helper", "line":1, "limit":1})),
                &NeverCancel,
                &watching.pool,
                &watching.paths,
                &watching.execution,
                None,
                crate::lsp_search::test_answers(),
            ),
        ))
        .expect("first page");
    assert_eq!(
        Work::get(&work.walks),
        1,
        "watching and sealing share the successful capture: {first}"
    );
    let next = first
        .pointer("/next/nextPage/input/queries/0")
        .expect("small page has executable continuation")
        .clone();
    let second = watching.run(next.clone());
    assert!(
        second.get("errorCode").is_none(),
        "unchanged scope: {second}"
    );
    assert_eq!(second["pagination"]["hasMore"], false, "{second}");
    // Another file of the scope changed: the rows not yet served did not,
    // so the walk goes on; an edited anchor restarts it.
    std::fs::write(&changed, "package edited\n").expect("change source");
    let current = watching.run(next.clone());
    assert!(
        current.get("errorCode").is_none(),
        "unrelated edit: {current}"
    );
    assert_eq!(location_rows(&current), location_rows(&second));
    std::fs::write(
        watching.root.join("a.go"),
        "func helper() {}\nhelper() // edited\n",
    )
    .expect("edit anchor");
    let stale = watching.run(next);
    assert_eq!(
        stale["errorCode"], "staleSnapshot",
        "edited anchor: {stale}"
    );
}

#[test]
fn late_watcher_registration_cannot_prove_a_page_after_a_cited_file_disappears() {
    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let watching = Watching::with_options(Some(json_fixture(
        r#"{"removeCitedOnFirstReference": true}"#,
    )));
    std::fs::write(watching.root.join("b.go"), "helper()\n").expect("cited source");
    let first = watching.run(json!({"operation":"references", "path":watching.path,
        "symbolName":"helper", "line":1, "limit":1}));
    assert!(
        !watching.root.join("b.go").exists(),
        "provider removed its cited source"
    );
    let next = first
        .pointer("/next/nextPage/input/queries/0")
        .expect("small page has executable continuation")
        .clone();
    // The cited file was gone before page 1 read its rows: page 1 withheld
    // them, and the rows it left (the anchor's) are unchanged, so the walk
    // serves them once, as a restart would.
    let second = watching.run(next);
    assert!(second.get("errorCode").is_none(), "{second}");
    let lines = location_rows(&first)
        .iter()
        .chain(location_rows(&second).iter())
        .map(|row| row["line"].as_u64().expect("line"))
        .collect::<Vec<_>>();
    assert_eq!(lines, [1, 2], "{first} / {second}");
}
