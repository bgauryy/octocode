//! Server-written text as lspSearch serves it: as the server wrote it, but
//! for the quoted values a read of the file hides and those no file of the
//! row shows. All secrets are fake.

use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;
use serde_json::{Value, json};

/// A fake language server whose hover is `HOVER`, as markdown.
const SERVER: &str = r#"#!/usr/bin/env node
/*CONFIG*/
let buf = Buffer.alloc(0);
function send(m) {
  const s = JSON.stringify(m);
  process.stdout.write('Content-Length: ' + Buffer.byteLength(s) + '\r\n\r\n' + s);
}
function handle(msg) {
  if (msg.method === 'initialize') {
    send({ jsonrpc: '2.0', id: msg.id, result: { capabilities: { hoverProvider: true, textDocumentSync: 1 } } });
  } else if (msg.method === 'textDocument/hover') {
    send({ jsonrpc: '2.0', id: msg.id, result: { contents: { kind: 'markdown', value: HOVER } } });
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

/// The served hover text of `f` declared at line 2 of `a.c` (`source`), when
/// the server answers `hover`.
fn served_hover(source: &str, hover: &str) -> (Value, String) {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.canonicalize().expect("canonical root");
    std::fs::create_dir_all(root.join(".git")).expect("repository");
    std::fs::write(root.join("a.c"), source).expect("source");
    let script = root.join("fake-lsp.js");
    let config = format!(
        "const HOVER = {};",
        serde_json::to_string(hover).expect("hover literal")
    );
    write_executable(&script, SERVER.replace("/*CONFIG*/", &config).as_bytes());
    std::fs::write(
        root.join("lsp-servers.json"),
        json!({"languageServers": {".c": {
            "command": script.to_string_lossy(), "args": [], "languageId": "c"
        }}})
        .to_string(),
    )
    .expect("config");
    let execution = crate::lsp_search::LspExecutionConfig {
        octocode_home: Some(root.clone()),
        ..crate::lsp_search::LspExecutionConfig::with_path()
    };
    octocode_engine::stamp::settle_written_so_far();
    let pool = fake_server_pool();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let row = runtime
        .block_on(crate::lsp_search::execute(
            query(json!({
                "operation": "hover",
                "path": root.join("a.c").to_string_lossy(),
                "symbolName": "f",
                "line": 2
            })),
            &NeverCancel,
            &pool,
            &paths,
            &execution,
            None,
            crate::lsp_search::test_answers(),
        ))
        .expect("row");
    runtime.block_on(pool.clear_all());
    let served = public_row(&row);
    let data = served
        .pointer("/results/0/data")
        .cloned()
        .unwrap_or_else(|| served.clone());
    let text = data
        .pointer("/hover/contents/value")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a hover in {served}"))
        .to_owned();
    (data, text)
}

/// The KELVIN SIGN, which clangd's markdown escaping does not count as a word
/// character: an `_` before it is written `\_`.
const KELVIN: char = '\u{212A}';

/// A doc comment holding a labelled secret: the hover hides its value, as a
/// read of the file does, and keeps its key as the server wrote it (clangd
/// escapes the `_` as markdown, `secret\_Key`).
#[test]
fn a_hover_hides_a_labelled_secret_and_keeps_its_key() {
    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let value = "Hv90128Qz7Wy";
    let source = format!("/** {{\"secret_{KELVIN}ey\":\"{value}\"}} */\nint f(void);\n");
    let hover = format!(
        "### function `f`  \n\n---\n→ `int`  \n{{\"secret\\_{KELVIN}ey\":\"{value}\"}}  \n\n---\n```cpp\nint f(void)\n```"
    );
    let (row, text) = served_hover(&source, &hover);
    assert!(!row.to_string().contains(value), "{row}");
    assert!(
        text.contains(&format!("{{\"secret\\_{KELVIN}ey\":\"[REDACTED")),
        "the key as written: {text}"
    );
    assert_eq!(row["redacted"], true, "{row}");
}

/// A quoted value the server escaped is the file's own when it reads so
/// unescaped: one the file shows stays, one it hides is hidden, and so is a
/// value no file of the row holds.
#[test]
fn a_hover_hides_a_quoted_value_the_files_do_not_show() {
    if !octocode_runtime_base::test_support::require_node() {
        return;
    }
    let secret = "Fake_Value_9876xyz";
    let source =
        format!("/** {{\"secret_key\":\"{secret}\", \"mode\":\"other_name\"}} */\nint f(void);\n");
    let escaped = secret.replace('_', "\\_");
    let hover = format!(
        "### function `f`\n{{\"secret\\_key\":\"{escaped}\"}}\nconst p: \"Zq81ElsewhereOnly\" | \"other\\_name\""
    );
    let (row, text) = served_hover(&source, &hover);
    for shown in ["\"other\\_name\"", "\"secret\\_key\""] {
        assert!(text.contains(shown), "{shown} as written: {text}");
    }
    for hidden in [escaped.as_str(), "Zq81ElsewhereOnly"] {
        assert!(!row.to_string().contains(hidden), "{hidden}: {row}");
    }
    assert_eq!(row["redacted"], true, "{row}");
}

/// The path policy comes before masking: a
/// credential file (`.env`, a private key) is never an anchor. The request
/// is refused before any server starts, with a path-policy code, and the
/// refusal quotes nothing the file holds.
#[test]
fn a_credential_file_is_refused_as_an_anchor() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.canonicalize().expect("canonical root");
    std::fs::create_dir_all(root.join(".git")).expect("repository");
    let token = "ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";
    let files = [
        (".env", format!("GITHUB_TOKEN={token}\n")),
        (
            "id_rsa",
            format!(
                "-----BEGIN OPENSSH PRIVATE KEY-----\n{token}\n-----END OPENSSH PRIVATE KEY-----\n"
            ),
        ),
        (
            "server.pem",
            format!("-----BEGIN PRIVATE KEY-----\n{token}\n-----END PRIVATE KEY-----\n"),
        ),
    ];
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let execution = crate::lsp_search::LspExecutionConfig {
        octocode_home: Some(root.clone()),
        ..crate::lsp_search::LspExecutionConfig::with_path()
    };
    let pool = fake_server_pool();
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    for (name, text) in files {
        std::fs::write(root.join(name), text).expect("credential file");
        for operation in ["hover", "definition", "documentSymbols"] {
            let mut fields = json!({
                "operation": operation,
                "path": root.join(name).to_string_lossy(),
            });
            if operation != "documentSymbols" {
                fields["symbolName"] = json!("GITHUB_TOKEN");
                fields["line"] = json!(1);
            }
            let refused = runtime
                .block_on(crate::lsp_search::execute(
                    query(fields),
                    &NeverCancel,
                    &pool,
                    &paths,
                    &execution,
                    None,
                    crate::lsp_search::test_answers(),
                ))
                .expect_err("a credential file is no anchor");
            let shown = format!("{refused:?}");
            assert!(!refused.retryable, "{name} {operation}: {shown}");
            assert!(!shown.contains(token), "{name} {operation}: {shown}");
            assert_eq!(
                refused.code,
                ErrorCode::PathPolicyDenied,
                "{name} {operation}: a path refusal, not a missing file or server: {shown}"
            );
        }
    }
    runtime.block_on(pool.clear_all());
}
