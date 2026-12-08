use serde_json::json;

use super::*;

#[test]
fn capabilities_accept_booleans_and_option_objects() {
    let parsed = capabilities_of(&json!({ "capabilities": {
        "hoverProvider": { "workDoneProgress": true },
        "definitionProvider": true,
        "workspaceSymbolProvider": { "workDoneProgress": true },
        "completionProvider": { "triggerCharacters": [".", ":"], "resolveProvider": true },
        "signatureHelpProvider": { "triggerCharacters": ["("], "retriggerCharacters": [","] }
    }}));
    assert_eq!(
        parsed,
        Capabilities {
            hover: true,
            definition: true,
            workspace_symbol: true,
            completion: Some(CompletionOptions {
                trigger_characters: vec![".".into(), ":".into()],
                resolve: true,
            }),
            signature_help: Some(SignatureOptions {
                trigger_characters: vec!["(".into()],
                retrigger_characters: vec![",".into()],
            }),
            text_sync: TextSync::default(),
            ..Capabilities::default()
        }
    );
    let bool_ws = capabilities_of(&json!({ "capabilities": {
        "workspaceSymbolProvider": true
    }}));
    assert!(bool_ws.workspace_symbol);
    let none = capabilities_of(&json!({ "capabilities": {
        "hoverProvider": false, "workspaceSymbolProvider": false, "completionProvider": null
    }}));
    assert_eq!(none, Capabilities::default());
    assert_eq!(capabilities_of(&Value::Null), Capabilities::default());
}
