//! Scripted protocol tests for `workspace/symbol` capability detection and queries.

use std::sync::mpsc::channel;

use serde_json::json;

use super::{SYNC_SERVER, Scripted, answer_of, python, scripted};
use crate::client::{OnDiagnostics, Server, quote_word};
use crate::features::WorkspaceSymbolInfo;
use crate::test_dir::TestDir;

#[test]
fn workspace_symbol_capability_and_query_against_scripted_server() {
    let Some(Scripted {
        mut server, file, ..
    }) = scripted("workspace-symbol")
    else {
        return;
    };
    let root = file.parent().unwrap().to_path_buf();
    assert!(server.capabilities().workspace_symbol);

    let alpha = answer_of(|sent| {
        server
            .workspace_symbols("Alpha", move |answer| {
                let _ = sent.send(answer.unwrap());
            })
            .unwrap();
    });
    assert_eq!(
        alpha,
        vec![
            WorkspaceSymbolInfo {
                name: "AlphaStruct".into(),
                kind: "struct",
                container_name: Some("alpha_mod".into()),
                path: root.join("src/alpha.rs"),
                line: 5,
                column: 12,
            },
            WorkspaceSymbolInfo {
                name: "alpha_fn".into(),
                kind: "fn",
                container_name: None,
                path: root.join("src/alpha.rs"),
                line: 1,
                column: 1,
            },
        ]
    );

    let empty = answer_of(|sent| {
        server
            .workspace_symbols("Null", move |answer| {
                let _ = sent.send(answer.unwrap());
            })
            .unwrap();
    });
    assert!(empty.is_empty());
}

#[test]
fn workspace_symbol_capability_is_false_when_server_omits_provider() {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return;
    };
    let dir = TestDir::new("ws-no-provider");
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), SYNC_SERVER).unwrap();
    let (reported, _rx) = channel();
    let on_diagnostics: OnDiagnostics = Box::new(move |_, version, _| {
        let _ = reported.send(version);
    });
    let line = format!("{python} server.py {}", quote_word(&json!(2).to_string()));
    let server = Server::start(&line, &root, on_diagnostics).unwrap();
    assert!(!server.capabilities().workspace_symbol);
}
