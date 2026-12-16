//! Workspace-symbol provider coverage and the server result cap.

use super::*;
use crate::lsp_search::ops::Operation;
use crate::lsp_search::source::{SourceCache, snippet_policy};
use octocode_contract_types::LspSearchQuery;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

/// The `lspSearch` row `query` answers from `client` at `path` (the
/// workspace root with `root_only`) over `root`'s `*.ts` files, with its
/// continuation leads.
async fn symbol_row(
    client: &NativeLspClient,
    (root, paths): (&Path, &PathPolicy),
    query: &LspSearchQuery,
    path: &str,
    root_only: bool,
) -> Value {
    let mut sources = SourceCache::new(paths);
    let policy = snippet_policy(paths);
    let scope = crate::lsp_search::scope::Scope::new(
        root.to_string_lossy().into_owned(),
        vec!["*.ts".into()],
    );
    let row = Operation {
        client,
        query,
        sources: &mut sources,
        snippet_policy: &policy,
        cancel: &NeverCancel,
        path,
        scope: &scope,
        root_only,
        line: 0,
        character: 0,
        language_id: Some("typescript"),
        budget: 16_000,
        security: &octocode_runtime_base::security::ContentSecurity::new(),
        anchor_opened: false,
    }
    .run()
    .await
    .expect("provider answer");
    crate::lsp_search::failure::with_next(query, row)
}

#[test]
fn workspace_symbol_provider_coverage_is_unknown_without_losing_semantic_rows() {
    assert!(
        node_available(),
        "Node is required for the real LSP fixture"
    );
    let (_dir, root, script) = fixture();
    let server = FAKE_SERVER
        .replace("hoverProvider: true", "workspaceSymbolProvider: true, documentSymbolProvider: true")
        .replace(
            "  } else if (msg.method === 'textDocument/hover') {\n    process.exit(3);",
            r#"  } else if (msg.method === 'workspace/symbol') {
    const names = msg.params.query === 'missing' ? [] : ['普通', 'Alias', 'Shared', 'Shared'];
    const uri = require('url').pathToFileURL(require('path').join(process.cwd(), 'a.ts')).href;
    const symbols = names.map((name, line) => ({name, kind: 12,
      containerName: line === 3 ? 'Shadow' : 'Module',
      location: {uri, range: {start: {line, character: line === 0 ? 3 : 0}, end: {line, character: 8}}}}));
    send({jsonrpc:'2.0', id:msg.id, result:symbols});
  } else if (msg.method === 'textDocument/documentSymbol') {
    send({jsonrpc:'2.0', id:msg.id, result:[{name:'ordinary',kind:12,
      range:{start:{line:0,character:0},end:{line:0,character:8}},
      selectionRange:{start:{line:0,character:0},end:{line:0,character:8}}}]});"#,
        );
    crate::lsp_search::tests::write_executable(&script, server.as_bytes());
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let path = root.join("a.ts").to_string_lossy().into_owned();
    tokio::runtime::Runtime::new().expect("rt").block_on(async {
        let client = NativeLspClient::new(config(&root, &script, None));
        client.start().await.expect("server starts");
        for root_only in [false, true] {
            let anchor = if root_only {
                root.to_string_lossy().into_owned()
            } else {
                path.clone()
            };
            let wire = json!({"operation":"workspaceSymbol","path":anchor,"symbolName":"Shared"});
            let query: LspSearchQuery = serde_json::from_value(wire.clone()).expect("query");
            let row = symbol_row(&client, (&root, &paths), &query, &anchor, root_only).await;
            if root_only {
                // A directory or workspaceRoot search asked only the project
                // the server loaded for it, which its warning names.
                assert_eq!(row["isPartial"], true, "{row}");
                assert_eq!(
                    row["partialReasons"],
                    json_fixture(r#"["workspaceSymbolOneProject"]"#),
                    "{row}"
                );
                let project = octocode_lsp::config::directory_representative(&anchor, &anchor)
                    .expect("a source file loads the project");
                let project = Path::new(&project)
                    .strip_prefix(&root)
                    .expect("inside the root")
                    .to_string_lossy()
                    .into_owned();
                assert!(
                    row["warnings"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|warning| {
                            warning.as_str().is_some_and(|text| {
                                text.contains(&format!("project that holds {project}"))
                            })
                        }),
                    "{row}"
                );
            } else {
                assert!(
                    row.get("isPartial").is_none(),
                    "unknown coverage is not a proven loss: {row}"
                );
            }
            assert!(row.get("terminalLimit").is_none());
            let found = row["matches"].as_array().expect("semantic matches");
            assert_eq!(
                found
                    .iter()
                    .map(|value| value["symbolName"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                ["Shared", "Shared", "普通", "Alias"]
            );
            assert_eq!(found[0]["containerName"], "Module");
            assert_eq!(found[1]["containerName"], "Shadow");
            let identities = found
                .iter()
                .map(|value| {
                    (
                        value["path"].clone(),
                        value["line"].clone(),
                        value["endLine"].clone(),
                    )
                })
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(identities.len(), 4);
            assert_eq!(found[2]["line"], 1);
            assert!(found[2].get("column").is_none() && found[2].get("endLine").is_none());
            assert_row_contract(ToolId::LspSearch, &row);
        }
        // An empty workspace-symbol answer is an empty row with its notice
        // and recovery leads, not a partial one.
        for (operation, name, partial) in [
            ("workspaceSymbol", Some("missing"), false),
            ("documentSymbols", None, false),
        ] {
            let mut wire = json!({"operation":operation,"path":path});
            if let Some(name) = name {
                wire["symbolName"] = json!(name);
            }
            let query: LspSearchQuery = serde_json::from_value(wire.clone()).expect("query");
            let row = symbol_row(&client, (&root, &paths), &query, &path, false).await;
            assert_eq!(
                row.get("isPartial")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                partial,
                "{row}"
            );
            assert_row_contract(ToolId::LspSearch, &row);
        }
        client.stop().await.expect("fixture server closed");
    });
}

/// A file of a member crate and the directories of any member all run from
/// the Cargo workspace: one language server starts for all of them.
#[test]
fn directories_of_a_cargo_workspace_share_one_language_server() {
    if !require_node() {
        return;
    }
    let (_dir, root, script) = fixture();
    let server = FAKE_SERVER
        .replace(
            "    send({ jsonrpc: '2.0', id: msg.id, result: { capabilities: { hoverProvider: true, textDocumentSync: 1 } } });",
            "    fs.appendFileSync(__dirname + '/roots.txt', msg.params.rootUri + '\\n');\n    send({ jsonrpc: '2.0', id: msg.id, result: { capabilities: { workspaceSymbolProvider: true, textDocumentSync: 1 } } });",
        );
    assert_ne!(server, FAKE_SERVER, "the root log is injected");
    crate::lsp_search::tests::write_executable(&script, &server);
    std::fs::write(
        root.join("lsp-servers.json"),
        json!({"languageServers": {".rs": {
            "command": script.to_string_lossy(), "args": [], "languageId": "rust"
        }}})
        .to_string(),
    )
    .expect("config");
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = ['crates/*']\n",
    )
    .expect("workspace");
    for member in ["io", "runtime"] {
        let crate_dir = root.join("crates").join(member);
        std::fs::create_dir_all(crate_dir.join("src")).expect("crate");
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            format!("[package]\nname = '{member}'\n"),
        )
        .expect("manifest");
        std::fs::write(crate_dir.join("src/lib.rs"), "pub fn f() {}\n").expect("source");
    }
    let execution = crate::lsp_search::LspExecutionConfig {
        octocode_home: Some(root.clone()),
        ..crate::lsp_search::LspExecutionConfig::with_path()
    };
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let pool = LspClientPool::new(LspPoolOptions::default());
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    for anchor in [
        "crates/io/src/lib.rs",
        "crates/io",
        "crates/runtime/src",
        ".",
    ] {
        let wire = json!({"operation":"workspaceSymbol","symbolName":"f",
            "path": root.join(anchor).canonicalize().expect("anchor").to_string_lossy()});
        let row = runtime
            .block_on(crate::lsp_search::execute(
                serde_json::from_value(wire).expect("query"),
                &NeverCancel,
                &pool,
                &paths,
                &execution,
                None,
                crate::lsp_search::test_answers(),
            ))
            .expect("row");
        assert!(row.get("errorCode").is_none(), "{anchor}: {row}");
    }
    runtime.block_on(pool.clear_all());
    let roots = std::fs::read_to_string(root.join("roots.txt")).expect("started");
    let expected = octocode_lsp::uri::path_to_uri(&root.to_string_lossy()).expect("uri");
    assert_eq!(roots.lines().collect::<Vec<_>>(), [expected.as_str()]);
}

/// A server that caps `workspace/symbol` (tsgo 256, gopls 100, rust-analyzer
/// 128, clangd 100) says so when an answer has exactly that many symbols; one
/// short of it does not. Only the capped answer is partial
/// (`workspaceSymbolCoverageUnknown`), and tsgo's also routes `.ts` elsewhere.
#[test]
fn workspace_symbols_at_the_server_limit_say_capped() {
    assert!(
        node_available(),
        "Node is required for the real LSP fixture"
    );
    for (named, limit) in [
        ("tsgo", 256),
        ("gopls", 100),
        ("rust-analyzer", 128),
        ("clangd", 100),
    ] {
        let (_dir, root, _script) = fixture();
        // Named for the server, so octocode takes its limit; `Cap<n>` answers n rows.
        let tsgo = root.join(named);
        let server = FAKE_SERVER
        .replace("hoverProvider: true", "workspaceSymbolProvider: true")
        .replace(
            "  } else if (msg.method === 'textDocument/hover') {\n    process.exit(3);",
            r#"  } else if (msg.method === 'workspace/symbol') {
    const count = Number(msg.params.query.slice(3));
    const uri = require('url').pathToFileURL(require('path').join(process.cwd(), 'a.ts')).href;
    const symbols = Array.from({length: count}, (_, line) => ({name: msg.params.query + '_' + line, kind: 12,
      location: {uri, range: {start: {line, character: 0}, end: {line, character: 4}}}}));
    send({jsonrpc:'2.0', id:msg.id, result:symbols});"#,
        );
        crate::lsp_search::tests::write_executable(&tsgo, server.as_bytes());
        let paths = octocode_runtime_base::test_support::workspace_policy(&root);
        let path = root.join("a.ts").to_string_lossy().into_owned();
        tokio::runtime::Runtime::new().expect("rt").block_on(async {
            let client = NativeLspClient::new(config(&root, &tsgo, None));
            assert_eq!(client.workspace_symbol_limit(), Some(limit));
            client.start().await.expect("server starts");
            for (name, capped) in [
                (format!("Cap{limit}"), true),
                (format!("Cap{}", limit - 1), false),
            ] {
                let wire = json!({"operation":"workspaceSymbol", "path":path, "symbolName":name});
                let query: LspSearchQuery = serde_json::from_value(wire.clone()).expect("query");
                let row = symbol_row(&client, (&root, &paths), &query, &path, false).await;
                let reasons = if capped {
                    json_fixture(r#"["workspaceSymbolCoverageUnknown"]"#)
                } else {
                    Value::Null
                };
                assert_eq!(row["partialReasons"], reasons, "{name}");
                let says_capped = row["warnings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|warning| {
                        warning.as_str().is_some_and(|text| {
                            text.contains(&format!("at most {limit} workspace symbols"))
                        })
                    });
                assert_eq!(says_capped, capped, "{name}: {row}");
                // Only tsgo has another configured server to route to.
                assert_eq!(
                    row.to_string()
                        .contains("route .ts to typescript-language-server"),
                    capped && named == "tsgo",
                    "{named} {name}: {row}"
                );
                assert_row_contract(ToolId::LspSearch, &row);
            }
            client.stop().await.expect("fixture server closed");
        });
    }
}

/// A fake `.ts` server that, like typescript-language-server, answers
/// `workspace/symbol` for the projects of the first document it holds open
/// only, and lists a project's symbols only once its file answered a
/// `textDocument/typeDefinition` (a hover does not wait for the project):
/// `Target` lives in `m01`'s source. Every `didOpen`, request and
/// `workspace/symbol` is logged.
fn member_server() -> String {
    FAKE_SERVER
        .replace("hoverProvider: true", "workspaceSymbolProvider: true")
        .replace(
            "  } else if (msg.method === 'textDocument/hover') {\n    process.exit(3);",
            r#"  } else if (msg.method === 'textDocument/didOpen') {
    open.push(msg.params.textDocument.uri);
    fs.appendFileSync(__dirname + '/opened.txt', msg.params.textDocument.uri + '\n');
  } else if (msg.method === 'textDocument/didClose') {
    open.splice(open.indexOf(msg.params.textDocument.uri), 1);
  } else if (msg.method === 'textDocument/hover') {
    send({jsonrpc:'2.0', id:msg.id, result: null});
  } else if (msg.method === 'textDocument/typeDefinition') {
    loaded.add(msg.params.textDocument.uri);
    send({jsonrpc:'2.0', id:msg.id, result: []});
  } else if (msg.method === 'workspace/symbol') {
    fs.appendFileSync(__dirname + '/asked.txt', msg.params.query + '\n');
    const uri = require('url').pathToFileURL(require('path').join(__dirname, 'packages/m01/src/b.ts')).href;
    const found = open[0] === uri && loaded.has(uri) && msg.params.query === 'Target';
    send({jsonrpc:'2.0', id:msg.id, result: found ? [{name:'Target', kind:12,
      location: {uri, range: {start: {line: 0, character: 16}, end: {line: 0, character: 22}}}}] : []});"#,
        )
        .replace("let buf = Buffer.alloc(0);", "const open = [];\nconst loaded = new Set();\nlet buf = Buffer.alloc(0);")
}

/// A monorepo of `members` TypeScript projects (`packages/m00`, ...; `Target` lives in
/// the second, `m01`) under `root`, served by [`member_server`]
/// through the user's `lsp-servers.json`.
fn monorepo(root: &Path, members: usize) -> crate::lsp_search::LspExecutionConfig {
    let script = root.join("member-server.js");
    crate::lsp_search::tests::write_executable(&script, member_server().as_bytes());
    std::fs::write(
        root.join("lsp-servers.json"),
        json!({"languageServers": {".ts": {
            "command": script.to_string_lossy(), "args": [], "languageId": "typescript"
        }}})
        .to_string(),
    )
    .expect("config");
    std::fs::write(
        root.join("package.json"),
        r#"{"workspaces":["packages/*"]}"#,
    )
    .expect("workspace");
    for index in 0..members {
        let member = root.join("packages").join(format!("m{index:02}"));
        std::fs::create_dir_all(member.join("src")).expect("member");
        std::fs::write(member.join("tsconfig.json"), "{}").expect("tsconfig");
        let file = if index == 1 { "b.ts" } else { "m.ts" };
        std::fs::write(
            member.join("src").join(file),
            "export function Target() {}\n",
        )
        .expect("source");
    }
    crate::lsp_search::LspExecutionConfig {
        octocode_home: Some(root.to_path_buf()),
        ..crate::lsp_search::LspExecutionConfig::with_path()
    }
}

/// The row of a `Target` workspace-symbol search of `directory`.
async fn monorepo_row(
    directory: &Path,
    allowed: &Path,
    execution: &crate::lsp_search::LspExecutionConfig,
) -> Value {
    let paths = octocode_runtime_base::test_support::workspace_policy(allowed);
    let pool = LspClientPool::new(LspPoolOptions::default());
    let wire = json!({"operation":"workspaceSymbol","symbolName":"Target",
        "path": directory.to_string_lossy()});
    let row = crate::lsp_search::execute(
        serde_json::from_value(wire).expect("query"),
        &NeverCancel,
        &pool,
        &paths,
        execution,
        None,
        crate::lsp_search::test_answers(),
    )
    .await
    .expect("row");
    pool.clear_all().await;
    row
}

/// With no file given, a symbol that lives in a member other than the first
/// is found: one server is opened on a file of every member, the row is not
/// partial, and no off-root warning is stated for a file nobody gave.
#[test]
fn a_directory_search_of_a_monorepo_searches_every_member() {
    if !require_node() {
        return;
    }
    let (_dir, root, _script) = fixture();
    let outer = root.join("outer");
    let mono = outer.join("mono");
    std::fs::create_dir_all(&mono).expect("mono");
    std::fs::write(outer.join("tsconfig.json"), "{}").expect("outer project");
    let execution = monorepo(&mono, 3);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let row = runtime.block_on(monorepo_row(&mono, &mono, &execution));
    assert!(row.get("errorCode").is_none(), "{row}");
    let found = filed(&row);
    assert_eq!(found.len(), 1, "{row}");
    assert!(found[0].0.ends_with("packages/m01/src/b.ts"), "{row}");
    assert!(row.get("partialReasons").is_none(), "{row}");
    let warnings = row["warnings"].to_string();
    assert!(!warnings.contains("allowed roots"), "{warnings}");
    assert_row_contract(ToolId::LspSearch, &row);
    let opened = std::fs::read_to_string(mono.join("opened.txt")).expect("opened");
    assert_eq!(opened.lines().count(), 3, "one file per member: {opened}");
    let asked = std::fs::read_to_string(mono.join("asked.txt")).expect("asked");
    assert_eq!(asked.lines().count(), 3, "one query per member: {asked}");
}

/// A folder of members that is neither a member nor the workspace root
/// (`packages`) is searched from the workspace listing them: every member's
/// project is loaded, not only the first file's.
#[test]
fn a_folder_of_members_is_searched_from_its_workspace() {
    if !require_node() {
        return;
    }
    let (_dir, root, _script) = fixture();
    let execution = monorepo(&root, 3);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let row = runtime.block_on(monorepo_row(&root.join("packages"), &root, &execution));
    assert!(row.get("errorCode").is_none(), "{row}");
    assert_eq!(filed(&row).len(), 1, "{row}");
    assert!(row.get("partialReasons").is_none(), "{row}");
    assert_row_contract(ToolId::LspSearch, &row);
}

/// Members past [`SEARCHED_MEMBERS`] are not opened: the row is partial and
/// names them, with a related search for each.
#[test]
fn members_past_the_bound_are_named_in_a_partial_row() {
    if !require_node() {
        return;
    }
    use crate::lsp_search::ops::SEARCHED_MEMBERS;
    let (_dir, root, _script) = fixture();
    let execution = monorepo(&root, SEARCHED_MEMBERS + 2);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let row = runtime.block_on(monorepo_row(&root, &root, &execution));
    assert_eq!(
        row["partialReasons"],
        json_fixture(r#"["workspaceSymbolOneProject"]"#),
        "{row}"
    );
    let opened = std::fs::read_to_string(root.join("opened.txt")).expect("opened");
    assert_eq!(opened.lines().count(), SEARCHED_MEMBERS, "{opened}");
    let asked = std::fs::read_to_string(root.join("asked.txt")).expect("asked");
    assert_eq!(asked.lines().count(), SEARCHED_MEMBERS, "{asked}");
    let warnings = row["warnings"].to_string();
    assert!(
        warnings.contains(&format!("{SEARCHED_MEMBERS} were searched"))
            && warnings.contains("packages/m"),
        "{warnings}"
    );
    let leads = row["related"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|lead| lead["tool"] == "lspSearch")
        .count();
    assert_eq!(leads, 2, "{row}");
    assert_eq!(filed(&row).len(), 1, "{row}");
}

/// A file search answers for the project of its own file, not for the
/// project of whichever document an earlier call left open: the server
/// scopes `workspace/symbol` by the first document it holds open, so the
/// search opens its file alone and waits for its project first.
#[test]
fn a_file_search_is_scoped_to_its_own_file_after_an_earlier_call_opened_another() {
    if !require_node() {
        return;
    }
    let (_dir, root, _script) = fixture();
    let execution = monorepo(&root, 3);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let rows = runtime.block_on(async {
        let paths = octocode_runtime_base::test_support::workspace_policy(&root);
        let pool = LspClientPool::new(LspPoolOptions::default());
        let mut rows = Vec::new();
        for wire in [
            json!({"operation":"hover","symbolName":"Target","line":1,
                "path": root.join("packages/m00/src/m.ts").to_string_lossy()}),
            json!({"operation":"workspaceSymbol","symbolName":"Target",
                "path": root.join("packages/m01/src/b.ts").to_string_lossy()}),
        ] {
            rows.push(
                crate::lsp_search::execute(
                    serde_json::from_value(wire).expect("query"),
                    &NeverCancel,
                    &pool,
                    &paths,
                    &execution,
                    None,
                    crate::lsp_search::test_answers(),
                )
                .await
                .expect("row"),
            );
        }
        pool.clear_all().await;
        rows
    });
    let row = &rows[1];
    assert!(row.get("errorCode").is_none(), "{row}");
    assert_eq!(filed(row).len(), 1, "{row}");
    assert!(row.get("partialReasons").is_none(), "{row}");
}

/// A served workspaceSymbol row's symbols, each with the file it is filed
/// under (`files[].matches`).
fn filed(row: &Value) -> Vec<(String, Value)> {
    row["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|file| {
            let path = file["path"].as_str().unwrap_or_default().to_owned();
            file["matches"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |found| (path.clone(), found.clone()))
        })
        .collect()
}

/// A search that names no file or `workspaceRoot` runs from the working
/// directory, whose inferred project root can lie above the allowed roots:
/// the server runs at the widest allowed directory, and no note about "this
/// file" is stated, for none was given. A file anchor keeps its note.
#[test]
fn a_directory_search_states_no_off_root_note_for_a_file_nobody_gave() {
    let (_dir, root, _script) = fixture();
    let mono = root.join("outer/mono");
    std::fs::create_dir_all(&mono).expect("mono");
    std::fs::write(root.join("outer/package.json"), "{}").expect("outer project");
    std::fs::write(mono.join("m.ts"), "").expect("source");
    let paths = octocode_runtime_base::test_support::workspace_policy(&mono);
    let discovery = octocode_lsp::config::LspDiscoveryOptions::default();
    let query: LspSearchQuery =
        serde_json::from_value(json!({"operation":"workspaceSymbol","symbolName":"Target"}))
            .expect("query");
    for (anchor, note) in [(mono.clone(), false), (mono.join("m.ts"), true)] {
        let (workspace, stated) = crate::lsp_search::session::resolve_workspace(
            &query,
            &anchor.to_string_lossy(),
            &paths,
            &discovery,
        )
        .expect("a workspace");
        assert_eq!(Path::new(&workspace), mono, "{anchor:?}");
        assert_eq!(stated.is_some(), note, "{anchor:?}: {stated:?}");
    }
}
