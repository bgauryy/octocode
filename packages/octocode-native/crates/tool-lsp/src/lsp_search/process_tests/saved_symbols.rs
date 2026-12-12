//! Saved outlines and workspace symbols answer while a server starts
//! (`symbol_cache`): an unchanged file's outline, or an unchanged
//! workspace's symbols, come from disk at once on a fresh pool whose server
//! takes seconds to initialize; a change misses and waits for the server; a
//! dependency's file, memory storage, an answer naming a dependency and an
//! answer from a server with work open save nothing; repeated saved answers
//! start the server once.

use super::*;
use crate::lsp_search::SavedSymbols;
use crate::lsp_search::symbol_cache::{DEFINITION_SAVED, OUTLINE_SAVED, WORKSPACE_SAVED};
use octocode_runtime_base::execution::cancel::NeverCancel;

/// How long the server takes to answer `initialize` once `slow` exists
/// beside it.
const SLOW: Duration = Duration::from_secs(4);

/// A server whose outline is one symbol per non-empty line of the text it
/// holds, and whose workspace symbols are one per `.ts` file under `src`
/// (named by its first line), plus one in `node_modules` once `with-deps`
/// exists beside it. Each start is logged in `spawns.txt`; it answers
/// `initialize` after the milliseconds `slow` holds, when it exists, and,
/// once `busy` exists beside it, keeps a `$/progress` load open from
/// `initialized` on. Once `busy-after` exists beside it, its first
/// definition begins work it never ends, announced before the answer (as
/// rust-analyzer begins its later indexing and check phases once it
/// answers), so the client holds that work open by the time the answer
/// arrives.
const SYMBOL_SERVER: &str = r#"#!/usr/bin/env node
const fs = require('fs');
const path = require('path');
const { pathToFileURL } = require('url');
fs.appendFileSync(__dirname + '/spawns.txt', process.pid + '\n');
const slowFile = __dirname + '/slow';
const slow = fs.existsSync(slowFile) ? Number(fs.readFileSync(slowFile, 'utf8')) : 0;
const texts = new Map();
let later = false;
let buf = Buffer.alloc(0);
function send(m) {
  const s = JSON.stringify(m);
  process.stdout.write('Content-Length: ' + Buffer.byteLength(s) + '\r\n\r\n' + s);
}
const at = (line, length) => ({ start: { line, character: 0 }, end: { line, character: length } });
function outline(text) {
  return text.split('\n').map((line, i) => [line.trim(), i, line.length]).filter(([name]) => name)
    .map(([name, line, length]) => ({ name, kind: 12, range: at(line, length), selectionRange: at(line, length) }));
}
function symbol(file) {
  const first = fs.readFileSync(file, 'utf8').split('\n')[0].trim();
  return { name: first, kind: 12, location: { uri: pathToFileURL(file).href, range: at(0, first.length) } };
}
function workspace() {
  const src = path.join(__dirname, 'src');
  const found = fs.readdirSync(src).filter((name) => name.endsWith('.ts')).sort()
    .map((name) => symbol(path.join(src, name)));
  if (fs.existsSync(__dirname + '/with-deps')) found.push(symbol(path.join(__dirname, 'node_modules/x/index.ts')));
  return found;
}
function handle(msg) {
  const p = msg.params || {};
  if (msg.method === 'initialize') {
    setTimeout(() => send({ jsonrpc: '2.0', id: msg.id, result: { capabilities: {
      documentSymbolProvider: true, workspaceSymbolProvider: true, definitionProvider: true,
      textDocumentSync: 1 } } }), slow);
  } else if (msg.method === 'initialized') {
    if (fs.existsSync(__dirname + '/busy')) {
      send({ jsonrpc: '2.0', id: 'busy', method: 'window/workDoneProgress/create', params: { token: 'load' } });
      send({ jsonrpc: '2.0', method: '$/progress', params: { token: 'load', value: { kind: 'begin', title: 'Indexing' } } });
    }
  } else if (msg.method === 'textDocument/didOpen') {
    texts.set(p.textDocument.uri, p.textDocument.text);
  } else if (msg.method === 'textDocument/didChange') {
    texts.set(p.textDocument.uri, p.contentChanges[p.contentChanges.length - 1].text);
  } else if (msg.method === 'textDocument/documentSymbol') {
    send({ jsonrpc: '2.0', id: msg.id, result: outline(texts.get(p.textDocument.uri) || '') });
  } else if (msg.method === 'textDocument/definition') {
    if (fs.existsSync(__dirname + '/busy-after') && !later) {
      later = true;
      send({ jsonrpc: '2.0', id: 'later', method: 'window/workDoneProgress/create', params: { token: 'later' } });
      send({ jsonrpc: '2.0', method: '$/progress', params: { token: 'later', value: { kind: 'begin', title: 'Indexing' } } });
    }
    const target = path.join(__dirname, 'src/b.ts');
    send({ jsonrpc: '2.0', id: msg.id, result: [{ uri: pathToFileURL(target).href, range: at(0, 4) }] });
  } else if (msg.method === 'workspace/symbol') {
    send({ jsonrpc: '2.0', id: msg.id, result: workspace() });
  } else if (msg.method === 'exit') {
    process.exit(0);
  } else if (msg.id !== undefined && msg.method) {
    send({ jsonrpc: '2.0', id: msg.id, result: null });
  }
}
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

/// A repository (`.git`, its `.gitignore` leaving out `node_modules`)
/// served by [`SYMBOL_SERVER`] for `.ts`, its files written an hour ago, and
/// a home for the store apart from it.
struct Workspace {
    _dir: Fixture,
    root: PathBuf,
    _home: Fixture,
    store: PathBuf,
}

impl Workspace {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = Fixture::new();
        let root = dir.0.canonicalize().expect("canonical root");
        std::fs::create_dir_all(root.join(".git")).expect("repository");
        let home = Fixture::new();
        let workspace = Self {
            _dir: dir,
            store: octocode_runtime_base::cache::Directory::LspSymbols.path(&home.0),
            _home: home,
            root,
        };
        workspace.write(".gitignore", "node_modules/\n");
        for (name, text) in files {
            workspace.write(name, text);
        }
        crate::lsp_search::tests::write_executable(&workspace.script(), SYMBOL_SERVER);
        workspace
    }

    fn script(&self) -> PathBuf {
        self.root.join("fake-lsp.js")
    }

    /// Write `text` to `name`, last modified an hour ago: the workspace
    /// fingerprint counts no file as just written.
    fn write(&self, name: &str, text: &str) {
        let path = self.root.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(&path, text).expect("write");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open")
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(3_600))
            .expect("age");
    }

    /// The settings of a call whose saved answers go to `store` (none:
    /// memory storage).
    fn execution(&self, store: Option<PathBuf>) -> crate::lsp_search::LspExecutionConfig {
        crate::lsp_search::LspExecutionConfig {
            saved_symbols: SavedSymbols::new(store),
            ..super::lifecycle::execution_config(&self.root, &self.script(), "plaintext")
        }
    }

    /// The entries the store holds.
    fn saved(&self) -> usize {
        std::fs::read_dir(&self.store)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "entry"))
            .count()
    }

    fn spawns(&self) -> usize {
        std::fs::read_to_string(self.root.join("spawns.txt"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    /// Every later start of the server answers `initialize` after [`SLOW`];
    /// `false` makes them fast again.
    fn slow_start(&self, slow: bool) {
        let marker = self.root.join("slow");
        if slow {
            std::fs::write(marker, SLOW.as_millis().to_string()).expect("slow");
        } else {
            let _ = std::fs::remove_file(marker);
        }
    }
}

/// One `query` on `pool`, with how long it took.
fn timed(
    runtime: &tokio::runtime::Runtime,
    pool: &LspClientPool,
    workspace: &Workspace,
    execution: &crate::lsp_search::LspExecutionConfig,
    query: &serde_json::Value,
) -> (serde_json::Value, Duration) {
    let paths = octocode_runtime_base::test_support::workspace_policy(&workspace.root);
    let began = Instant::now();
    let row = runtime
        .block_on(crate::lsp_search::execute(
            serde_json::from_value(query.clone()).expect("query"),
            &NeverCancel,
            pool,
            &paths,
            execution,
            None,
            crate::lsp_search::test_answers(),
        ))
        .expect("row");
    assert_row_contract(ToolId::LspSearch, &row);
    (row, began.elapsed())
}

/// A row's answer: an outline's `symbols`, or the `matches` of workspace
/// symbols.
fn rows(row: &serde_json::Value) -> serde_json::Value {
    row.get("symbols")
        .or_else(|| row.get("matches"))
        .cloned()
        .unwrap_or_default()
}

fn warns(row: &serde_json::Value, warning: &str) -> bool {
    row["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|note| note == warning)
}

/// Wait until `pool` holds a started server: the background start a saved
/// answer began.
fn wait_started(pool: &LspClientPool) {
    let deadline = Instant::now() + SLOW * 5;
    while pool.is_empty() {
        assert!(
            Instant::now() < deadline,
            "the server was started in the background"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A live outline is saved; on a fresh pool whose server takes seconds to
/// start, the unchanged file's outline answers in well under a second with
/// the same rows and the saved-outline warning, and starts the server in the
/// background; once it is ready it answers live. An edited file misses and
/// waits for the server.
#[test]
fn an_unchanged_outline_answers_from_disk_while_its_server_starts() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[("src/a.ts", "alpha\nbeta\n")]);
    let execution = workspace.execution(Some(workspace.store.clone()));
    let query = serde_json::json!({
        "operation": "documentSymbols",
        "path": workspace.root.join("src/a.ts").to_string_lossy(),
    });
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let live_pool = fake_server_pool();
    let (live, _) = timed(&runtime, &live_pool, &workspace, &execution, &query);
    runtime.block_on(live_pool.clear_all());
    assert!(!warns(&live, OUTLINE_SAVED), "{live}");
    assert_eq!(workspace.saved(), 1, "the live outline is saved: {live}");

    workspace.slow_start(true);
    let cold = fake_server_pool();
    let spawned = workspace.spawns();
    let (saved, took) = timed(&runtime, &cold, &workspace, &execution, &query);
    assert!(
        took < Duration::from_secs(1),
        "answered at once: {took:?} / {saved}"
    );
    assert!(warns(&saved, OUTLINE_SAVED), "{saved}");
    assert_eq!(rows(&saved), rows(&live), "the same rows");
    assert!(
        rows(&saved).as_array().is_some_and(|rows| rows.len() == 2),
        "{saved}"
    );
    wait_started(&cold);
    assert_eq!(workspace.spawns(), spawned + 1, "one background start");
    let (ready, _) = timed(&runtime, &cold, &workspace, &execution, &query);
    assert!(
        !warns(&ready, OUTLINE_SAVED),
        "a ready server answers live: {ready}"
    );
    assert_eq!(rows(&ready), rows(&live));
    runtime.block_on(cold.clear_all());

    workspace.write("src/a.ts", "gamma\n");
    let edited_pool = fake_server_pool();
    let (edited, took) = timed(&runtime, &edited_pool, &workspace, &execution, &query);
    runtime.block_on(edited_pool.clear_all());
    assert!(
        took >= SLOW,
        "an edited file waits for its server: {took:?}"
    );
    assert!(!warns(&edited, OUTLINE_SAVED), "{edited}");
    assert!(edited.to_string().contains("gamma"), "{edited}");
    assert_eq!(
        workspace.saved(),
        2,
        "the edited file's outline is saved too"
    );
}

/// A host that serves later calls writes a live outline after its reply:
/// the reply returns while the write still waits, and the write lands once
/// it may. A one-shot host replies after its write (the test above).
#[test]
fn a_serving_host_writes_the_outline_after_its_reply() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[("src/a.ts", "alpha\nbeta\n")]);
    let (open, saved_symbols) = SavedSymbols::new(Some(workspace.store.clone()))
        .writing_after_reply(true)
        .gated(SLOW);
    let execution = crate::lsp_search::LspExecutionConfig {
        saved_symbols,
        ..workspace.execution(None)
    };
    let query = serde_json::json!({
        "operation": "documentSymbols",
        "path": workspace.root.join("src/a.ts").to_string_lossy(),
    });
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let pool = fake_server_pool();
    let (live, _) = timed(&runtime, &pool, &workspace, &execution, &query);
    assert!(!warns(&live, OUTLINE_SAVED), "{live}");
    assert_eq!(workspace.saved(), 0, "the reply came before the write");
    open.send(()).expect("open");
    runtime.block_on(pool.clear_all());
    // A runtime's shutdown waits for its blocking work: the write.
    drop(runtime);
    assert_eq!(workspace.saved(), 1, "the write landed after the reply");
}

/// A live definition is saved; on a fresh pool whose server takes seconds
/// to start, the unchanged workspace's definition answers at once with the
/// same rows and the saved-definition warning. An edit anywhere the
/// workspace fingerprint covers misses and waits for the server.
#[test]
fn an_unchanged_definition_answers_from_disk_while_its_server_starts() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[("src/a.ts", "beta\n"), ("src/b.ts", "beta\n")]);
    let execution = workspace.execution(Some(workspace.store.clone()));
    let query = serde_json::json!({
        "operation": "definition",
        "path": workspace.root.join("src/a.ts").to_string_lossy(),
        "symbolName": "beta",
        "line": 1,
    });
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let live_pool = fake_server_pool();
    let (live, _) = timed(&runtime, &live_pool, &workspace, &execution, &query);
    runtime.block_on(live_pool.clear_all());
    assert!(!warns(&live, DEFINITION_SAVED), "{live}");
    assert_eq!(workspace.saved(), 1, "the live definition is saved: {live}");
    let live_rows = location_rows(&live);
    assert_eq!(live_rows.len(), 1, "{live}");

    workspace.slow_start(true);
    let cold = fake_server_pool();
    let (saved, took) = timed(&runtime, &cold, &workspace, &execution, &query);
    assert!(took < SLOW, "answered at once: {took:?} / {saved}");
    assert!(warns(&saved, DEFINITION_SAVED), "{saved}");
    assert_eq!(location_rows(&saved), live_rows, "the same rows");
    wait_started(&cold);
    runtime.block_on(cold.clear_all());

    // Another file of the workspace changed: the saved answer misses.
    workspace.write("src/c.ts", "gamma\n");
    let edited_pool = fake_server_pool();
    let (edited, took) = timed(&runtime, &edited_pool, &workspace, &execution, &query);
    runtime.block_on(edited_pool.clear_all());
    assert!(took >= SLOW, "an edit waits for the server: {took:?}");
    assert!(!warns(&edited, DEFINITION_SAVED), "{edited}");

    // Memory storage saves and reads nothing.
    let memory = workspace.execution(None);
    let cold = fake_server_pool();
    let (unsaved, _) = timed(&runtime, &cold, &workspace, &memory, &query);
    runtime.block_on(cold.clear_all());
    assert!(!warns(&unsaved, DEFINITION_SAVED), "{unsaved}");
}

/// A server that waited out its load of a request's file answers that
/// request live, as it answered it before, while work it begins later is
/// open (rust-analyzer's indexing and check phases after its first
/// answers): what answers does not depend on when that work begins. The
/// store still holds the answer for a server that has not loaded the file.
#[test]
fn a_server_that_loaded_the_file_answers_live_while_later_work_runs() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[("src/a.ts", "beta\n"), ("src/b.ts", "beta\n")]);
    let execution = workspace.execution(Some(workspace.store.clone()));
    let file = workspace.root.join("src/a.ts");
    let definition = serde_json::json!({
        "operation": "definition",
        "path": file.to_string_lossy(),
        "symbolName": "beta",
        "line": 1,
    });
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let live_pool = fake_server_pool();
    let _ = timed(&runtime, &live_pool, &workspace, &execution, &definition);
    runtime.block_on(live_pool.clear_all());
    assert_eq!(workspace.saved(), 1, "the live definition is saved");

    std::fs::write(workspace.root.join("busy-after"), "").expect("busy-after");
    let pool = fake_server_pool();
    // The outline starts the server and opens the file without the load
    // wait a definition pays.
    let outline =
        serde_json::json!({"operation": "documentSymbols", "path": file.to_string_lossy()});
    let _ = timed(&runtime, &pool, &workspace, &execution, &outline);
    let (first, _) = timed(&runtime, &pool, &workspace, &execution, &definition);
    assert!(!warns(&first, DEFINITION_SAVED), "answered live: {first}");
    let (again, _) = timed(&runtime, &pool, &workspace, &execution, &definition);
    assert!(
        !warns(&again, DEFINITION_SAVED),
        "the server that loaded the file answers live with work open: {again}"
    );
    assert_eq!(again, first, "the same answer");
    runtime.block_on(pool.clear_all());
}

/// Several saved answers on a cold pool start its server once, as a
/// prewarm: under the runtime's prewarm bounds (one start in flight per
/// server, a cooldown after it), which track the server's key.
#[test]
fn repeated_saved_answers_start_their_server_once() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[("src/a.ts", "alpha\n")]);
    let execution = workspace.execution(Some(workspace.store.clone()));
    let query = serde_json::json!({
        "operation": "documentSymbols",
        "path": workspace.root.join("src/a.ts").to_string_lossy(),
    });
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let live_pool = fake_server_pool();
    let _ = timed(&runtime, &live_pool, &workspace, &execution, &query);
    runtime.block_on(live_pool.clear_all());
    assert_eq!(workspace.saved(), 1);

    workspace.slow_start(true);
    let cold = fake_server_pool();
    let spawned = workspace.spawns();
    for _ in 0..3 {
        let (saved, _) = timed(&runtime, &cold, &workspace, &execution, &query);
        assert!(warns(&saved, OUTLINE_SAVED), "{saved}");
    }
    let paths = octocode_runtime_base::test_support::workspace_policy(&workspace.root);
    let file = workspace
        .root
        .join("src/a.ts")
        .to_string_lossy()
        .into_owned();
    let Ok(target) = crate::lsp_search::discover_server(
        &serde_json::from_value(query.clone()).expect("query"),
        file,
        &paths,
        &execution,
    ) else {
        panic!("the file has a server");
    };
    let key = octocode_lsp::pool::canonical_lsp_key(&target.config).expect("key");
    assert!(
        execution
            .prewarm_state
            .lock()
            .expect("prewarm state")
            .tracks(&key),
        "the background start went through the prewarm bounds"
    );
    wait_started(&cold);
    let (ready, _) = timed(&runtime, &cold, &workspace, &execution, &query);
    assert!(!warns(&ready, OUTLINE_SAVED), "{ready}");
    assert_eq!(
        workspace.spawns(),
        spawned + 1,
        "one background start for three saved answers"
    );
    runtime.block_on(cold.clear_all());
}

/// A server with work open may answer with part of its project: its answer
/// is returned but not saved.
#[test]
fn an_answer_from_a_server_with_work_open_is_not_saved() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[("src/a.ts", "alpha\n")]);
    std::fs::write(workspace.root.join("busy"), "").expect("busy");
    let execution = workspace.execution(Some(workspace.store.clone()));
    let query = serde_json::json!({
        "operation": "documentSymbols",
        "path": workspace.root.join("src/a.ts").to_string_lossy(),
    });
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let pool = fake_server_pool();
    let (busy, _) = timed(&runtime, &pool, &workspace, &execution, &query);
    runtime.block_on(pool.clear_all());
    assert!(busy.to_string().contains("alpha"), "answered: {busy}");
    assert_eq!(workspace.saved(), 0, "nothing saved: {busy}");
}

/// Memory storage keeps no outline, so a fresh pool waits for its server;
/// a file in a dependency tree answers live and is never saved.
#[test]
fn memory_storage_and_a_dependency_file_save_no_outline() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[
        ("src/a.ts", "alpha\n"),
        ("node_modules/x/index.ts", "dependency\n"),
    ]);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let source = serde_json::json!({
        "operation": "documentSymbols",
        "path": workspace.root.join("src/a.ts").to_string_lossy(),
    });
    let memory = workspace.execution(None);
    let pool = fake_server_pool();
    timed(&runtime, &pool, &workspace, &memory, &source);
    runtime.block_on(pool.clear_all());
    workspace.slow_start(true);
    let cold = fake_server_pool();
    let (row, took) = timed(&runtime, &cold, &workspace, &memory, &source);
    runtime.block_on(cold.clear_all());
    assert!(took >= SLOW, "nothing saved, so it waits: {took:?} / {row}");
    assert!(!warns(&row, OUTLINE_SAVED), "{row}");
    workspace.slow_start(false);

    let execution = workspace.execution(Some(workspace.store.clone()));
    let dependency = serde_json::json!({
        "operation": "documentSymbols",
        "path": workspace.root.join("node_modules/x/index.ts").to_string_lossy(),
    });
    let pool = fake_server_pool();
    let (row, _) = timed(&runtime, &pool, &workspace, &execution, &dependency);
    runtime.block_on(pool.clear_all());
    assert!(
        row.to_string().contains("dependency"),
        "answered live: {row}"
    );
    assert_eq!(workspace.saved(), 0, "a dependency's outline is not saved");
}

/// Unchanged workspace symbols answer from disk while the server starts,
/// whatever changed under `node_modules`; a source edit misses and waits for
/// the server; an answer naming a dependency's file is not saved.
#[test]
fn unchanged_workspace_symbols_answer_from_disk_and_a_source_edit_misses() {
    if !require_node() {
        return;
    }
    let workspace = Workspace::new(&[
        ("src/a.ts", "alpha\n"),
        ("src/b.ts", "beta\n"),
        ("node_modules/x/index.ts", "dependency\n"),
    ]);
    let execution = workspace.execution(Some(workspace.store.clone()));
    let query = serde_json::json!({
        "operation": "workspaceSymbol", "symbolName": "a",
        "path": workspace.root.join("src/a.ts").to_string_lossy(),
    });
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let pool = fake_server_pool();
    let (live, _) = timed(&runtime, &pool, &workspace, &execution, &query);
    runtime.block_on(pool.clear_all());
    assert!(lists_path(&live, "src/b.ts"), "{live}");
    assert_eq!(workspace.saved(), 1, "the live answer is saved: {live}");

    // A dependency's change is no part of the workspace's fingerprint.
    workspace.write("node_modules/x/index.ts", "upgraded dependency\n");
    workspace.slow_start(true);
    let cold = fake_server_pool();
    let (saved, took) = timed(&runtime, &cold, &workspace, &execution, &query);
    assert!(
        took < Duration::from_secs(1),
        "answered at once: {took:?} / {saved}"
    );
    assert!(warns(&saved, WORKSPACE_SAVED), "{saved}");
    assert_eq!(rows(&saved), rows(&live), "the same rows");
    wait_started(&cold);
    runtime.block_on(cold.clear_all());

    workspace.write("src/b.ts", "bravo\n");
    let edited_pool = fake_server_pool();
    let (edited, took) = timed(&runtime, &edited_pool, &workspace, &execution, &query);
    runtime.block_on(edited_pool.clear_all());
    assert!(took >= SLOW, "a source edit waits for the server: {took:?}");
    assert!(!warns(&edited, WORKSPACE_SAVED), "{edited}");
    assert!(edited.to_string().contains("bravo"), "{edited}");
    assert_eq!(workspace.saved(), 2);

    // A new source keys anew: the live answer, which names a dependency's
    // file, is not saved.
    workspace.slow_start(false);
    workspace.write("with-deps", "");
    workspace.write("src/c.ts", "charlie\n");
    let pool = fake_server_pool();
    let (with_dependency, _) = timed(&runtime, &pool, &workspace, &execution, &query);
    runtime.block_on(pool.clear_all());
    assert!(
        !warns(&with_dependency, WORKSPACE_SAVED),
        "{with_dependency}"
    );
    assert!(
        lists_path(&with_dependency, "node_modules/x/index.ts"),
        "{with_dependency}"
    );
    assert_eq!(
        workspace.saved(),
        2,
        "an answer naming a dependency is not saved"
    );
}
