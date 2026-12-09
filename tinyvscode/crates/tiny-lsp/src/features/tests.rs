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

#[test]
fn formatting_is_negotiated_and_its_edits_apply_in_order() {
    let parsed = capabilities_of(&json!({ "capabilities": {
        "documentFormattingProvider": true,
        "documentRangeFormattingProvider": { "workDoneProgress": true }
    }}));
    assert!(parsed.refactor.formatting && parsed.refactor.range_formatting);
    assert!(
        !capabilities_of(&json!({ "capabilities": {} }))
            .refactor
            .formatting
    );

    let edits = text_edits_of(&json!([
        { "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 2 } },
          "newText": "" },
        { "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } },
          "newText": "    " }
    ]));
    assert_eq!(edits.len(), 2);
    assert_eq!(apply_text_edits("  a\nb\n", &edits), "a\n    b\n");
    assert!(text_edits_of(&Value::Null).is_empty());
}

#[test]
fn extended_navigation_and_inlay_capabilities_are_negotiated() {
    let parsed = capabilities_of(&json!({ "capabilities": {
        "inlayHintProvider": { "resolveProvider": false },
        "typeDefinitionProvider": true,
        "implementationProvider": { "id": "impl" },
        "declarationProvider": true
    }}));
    assert!(parsed.inlay_hint);
    assert!(parsed.refactor.supports_nav(NavTarget::TypeDefinition));
    assert!(parsed.refactor.supports_nav(NavTarget::Implementation));
    assert!(parsed.refactor.supports_nav(NavTarget::Declaration));
}
