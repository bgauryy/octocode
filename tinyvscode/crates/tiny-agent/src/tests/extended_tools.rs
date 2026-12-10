//! Tests for extended `LspAction` (`References`, `DocumentSymbols`), `DiagnosticsQuery`
//! `waitForDiagnosticsMs`, and the built-in `wasm_eval` tool (`T7b` + `T13b`).

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::mcp::Session;
use crate::rpc::INVALID_PARAMS;
use crate::window::{
    CallContext, DiagnosticsQuery, Edit, LspAction, LspQuery, Notice, ReadResult, SearchQuery,
    SearchResult, WasmEvalQuery, Window,
};

use super::{FakeWindow, result_texts};

#[derive(Default)]
struct RecordingWindow {
    diag: Option<DiagnosticsQuery>,
    lsp: Option<LspQuery>,
    wasm: Option<WasmEvalQuery>,
}

impl Window for RecordingWindow {
    fn read(
        &mut self,
        _call: &CallContext,
        _path: &str,
        _line: Option<usize>,
        _limit: Option<usize>,
    ) -> Result<ReadResult> {
        bail!("unused")
    }

    fn search(&mut self, _call: &CallContext, _query: &SearchQuery) -> Result<SearchResult> {
        bail!("unused")
    }

    fn edit(&mut self, _call: &CallContext, _path: &str, _edit: &Edit) -> Result<String> {
        bail!("unused")
    }

    fn write(
        &mut self,
        _call: &CallContext,
        _path: &str,
        _content: &str,
        _expected_revision: Option<&str>,
    ) -> Result<String> {
        bail!("unused")
    }

    fn context(&mut self, _call: &CallContext) -> Result<Value> {
        Ok(json!({}))
    }

    fn open(
        &mut self,
        _call: &CallContext,
        _path: &str,
        _line: Option<usize>,
        _diff: bool,
    ) -> Result<String> {
        bail!("unused")
    }

    fn notify(&mut self, _call: &CallContext, _notice: &Notice) -> Result<Option<String>> {
        Ok(None)
    }

    fn diagnostics(&mut self, _call: &CallContext, query: &DiagnosticsQuery) -> Result<Value> {
        self.diag = Some(query.clone());
        Ok(json!({ "waitMs": query.wait_for_diagnostics_ms, "total": 0 }))
    }

    fn lsp(&mut self, _call: &CallContext, query: &LspQuery) -> Result<Value> {
        self.lsp = Some(query.clone());
        Ok(json!({ "ok": true }))
    }

    fn wasm_eval(&mut self, _call: &CallContext, query: &WasmEvalQuery) -> Result<Value> {
        self.wasm = Some(query.clone());
        Ok(json!({
            "hasBase64": query.wasm_base64.is_some(),
            "path": query.wasm_path,
            "input": query.input_json,
        }))
    }
}

fn call_on(session: &mut Session, window: &mut impl Window, body: &Value) -> Value {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": body,
    });
    session.answer(&req.to_string(), window).expect("reply")
}

#[test]
fn lsp_supports_references_and_document_symbols_with_strict_validation() {
    let mut session = Session::default();
    let mut win = RecordingWindow::default();

    // `references` requires path, line (>=1), and column (>=1).
    let missing_col = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "lsp",
            "arguments": { "action": "references", "path": "src/lib.rs", "line": 4 }
        }),
    );
    assert_eq!(missing_col["result"]["isError"], true);

    let zero_line = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "lsp",
            "arguments": { "action": "references", "path": "src/lib.rs", "line": 0, "column": 1 }
        }),
    );
    assert_eq!(zero_line["error"]["code"], INVALID_PARAMS);

    let refs_ok = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "lsp",
            "arguments": { "action": "references", "path": "src/lib.rs", "line": 12, "column": 5 }
        }),
    );
    assert_eq!(refs_ok["result"]["isError"], false);
    assert_eq!(
        win.lsp,
        Some(LspQuery {
            refactor: crate::window::RefactorQuery::default(),
            action: LspAction::References,
            query: None,
            path: Some("src/lib.rs".to_owned()),
            line: Some(12),
            column: Some(5),
            limit: 100,
        })
    );

    // `documentSymbols` requires `path` (and rejects path escape).
    let missing_path = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "lsp", "arguments": { "action": "documentSymbols" } }),
    );
    assert_eq!(missing_path["result"]["isError"], true);

    let escape = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "lsp",
            "arguments": { "action": "documentSymbols", "path": "../secret.rs" }
        }),
    );
    assert_eq!(escape["result"]["isError"], true);

    let doc_ok = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "lsp",
            "arguments": { "action": "documentSymbols", "path": "src/lib.rs", "limit": 42 }
        }),
    );
    assert_eq!(doc_ok["result"]["isError"], false);
    assert_eq!(
        win.lsp,
        Some(LspQuery {
            refactor: crate::window::RefactorQuery::default(),
            action: LspAction::DocumentSymbols,
            query: None,
            path: Some("src/lib.rs".to_owned()),
            line: None,
            column: None,
            limit: 42,
        })
    );
}

#[test]
fn diagnostics_parses_and_validates_wait_for_diagnostics_ms() {
    let mut session = Session::default();
    let mut win = RecordingWindow::default();

    let default_call = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "diagnostics", "arguments": {} }),
    );
    assert_eq!(default_call["result"]["isError"], false);
    assert_eq!(
        win.diag.as_ref().map(|q| q.wait_for_diagnostics_ms),
        Some(0)
    );

    let valid = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "diagnostics",
            "arguments": { "path": "src/main.rs", "waitForDiagnosticsMs": 5000 }
        }),
    );
    assert_eq!(valid["result"]["isError"], false);
    assert_eq!(
        win.diag.as_ref().map(|q| q.wait_for_diagnostics_ms),
        Some(5_000)
    );

    let negative = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "diagnostics", "arguments": { "waitForDiagnosticsMs": -1 } }),
    );
    assert_eq!(negative["error"]["code"], INVALID_PARAMS);

    let too_large = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "diagnostics", "arguments": { "waitForDiagnosticsMs": 5001 } }),
    );
    assert_eq!(too_large["error"]["code"], INVALID_PARAMS);
}

#[test]
fn wasm_eval_validates_mutually_exclusive_inputs_paths_defaults_and_dispatch() {
    let mut session = Session::default();
    let mut win = RecordingWindow::default();

    // Neither wasmBase64 nor wasmPath -> schema `oneOf` rejects with INVALID_PARAMS.
    let neither = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "wasm_eval", "arguments": {} }),
    );
    assert_eq!(neither["error"]["code"], INVALID_PARAMS);

    // Both wasmBase64 and wasmPath -> schema `oneOf` XOR rejects with INVALID_PARAMS.
    let both = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "wasm_eval",
            "arguments": { "wasmBase64": "AGFzbQEAAAA=", "wasmPath": "mod.wasm" }
        }),
    );
    assert_eq!(both["error"]["code"], INVALID_PARAMS);

    // Empty wasmBase64 -> INVALID_PARAMS.
    let empty_b64 = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "wasm_eval", "arguments": { "wasmBase64": "" } }),
    );
    assert_eq!(empty_b64["error"]["code"], INVALID_PARAMS);

    // Path traversal or .git -> error.
    let escape = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "wasm_eval", "arguments": { "wasmPath": "../escape.wasm" } }),
    );
    assert_eq!(escape["result"]["isError"], true);

    let git_path = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "wasm_eval", "arguments": { "wasmPath": ".git/hook.wasm" } }),
    );
    assert_eq!(git_path["result"]["isError"], true);

    // Valid wasmPath with omitted inputJson defaults to "{}".
    let path_ok = call_on(
        &mut session,
        &mut win,
        &json!({ "name": "wasm_eval", "arguments": { "wasmPath": "tools/calc.wasm" } }),
    );
    assert_eq!(path_ok["result"]["isError"], false);
    assert_eq!(
        win.wasm,
        Some(WasmEvalQuery {
            plugin_id: None,
            wasm_base64: None,
            wasm_path: Some("tools/calc.wasm".to_owned()),
            input_json: "{}".to_owned(),
        })
    );

    // Valid wasmBase64 with explicit inputJson.
    let b64_ok = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "wasm_eval",
            "arguments": { "wasmBase64": "AGFzbQEAAAA=", "inputJson": "{\"n\":7}" }
        }),
    );
    assert_eq!(b64_ok["result"]["isError"], false);
    assert_eq!(
        win.wasm,
        Some(WasmEvalQuery {
            plugin_id: None,
            wasm_base64: Some("AGFzbQEAAAA=".to_owned()),
            wasm_path: None,
            input_json: "{\"n\":7}".to_owned(),
        })
    );

    // Default Window::wasm_eval bails cleanly when not overridden.
    let mut default_win = FakeWindow::with_files(&[]);
    let unavailable = call_on(
        &mut session,
        &mut default_win,
        &json!({ "name": "wasm_eval", "arguments": { "wasmBase64": "AGFzbQEAAAA=" } }),
    );
    assert_eq!(unavailable["result"]["isError"], true);
    assert!(result_texts(&unavailable)[0].contains("wasm_eval is not available"));
}

#[test]
fn lsp_supports_type_def_implementation_declaration_and_inlay_hints() {
    let mut session = Session::default();
    let mut win = RecordingWindow::default();

    for (name, expected) in [
        ("typeDefinition", LspAction::TypeDefinition),
        ("implementation", LspAction::Implementation),
        ("declaration", LspAction::Declaration),
    ] {
        let missing = call_on(
            &mut session,
            &mut win,
            &json!({ "name": "lsp", "arguments": { "action": name, "path": "src/lib.rs" } }),
        );
        assert_eq!(missing["result"]["isError"], true, "{name}");

        let ok = call_on(
            &mut session,
            &mut win,
            &json!({
                "name": "lsp",
                "arguments": { "action": name, "path": "src/lib.rs", "line": 7, "column": 12 }
            }),
        );
        assert_eq!(ok["result"]["isError"], false, "{name}");
        assert_eq!(win.lsp.as_ref().map(|q| q.action), Some(expected));
    }

    let inlays = call_on(
        &mut session,
        &mut win,
        &json!({
            "name": "lsp",
            "arguments": { "action": "inlayHints", "path": "src/lib.rs", "line": 1, "limit": 80 }
        }),
    );
    assert_eq!(inlays["result"]["isError"], false);
    assert_eq!(
        win.lsp,
        Some(LspQuery {
            refactor: crate::window::RefactorQuery::default(),
            action: LspAction::InlayHints,
            query: None,
            path: Some("src/lib.rs".to_owned()),
            line: Some(1),
            column: None,
            limit: 80,
        })
    );
}

mod refactor;
