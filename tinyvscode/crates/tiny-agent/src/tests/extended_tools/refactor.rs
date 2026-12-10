use super::*;

#[test]
fn refactoring_previews_require_complete_inputs_and_dispatch_typed_queries() {
    let mut session = Session::default();
    let mut win = RecordingWindow::default();
    for (args, action) in [
        (
            json!({"action":"rename","path":"a.rs","line":1,"column":4,"newName":"better"}),
            LspAction::Rename,
        ),
        (
            json!({"action":"formatting","path":"a.rs","tabSize":2,"insertSpaces":false}),
            LspAction::Formatting,
        ),
        (
            json!({"action":"codeActions","path":"a.rs","line":1,"column":4}),
            LspAction::CodeActions,
        ),
    ] {
        let reply = call_on(
            &mut session,
            &mut win,
            &json!({"name":"lsp","arguments":args}),
        );
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        let query = win.lsp.take().unwrap();
        assert_eq!(query.action, action);
        if action == LspAction::Rename {
            assert_eq!(query.refactor.new_name.as_deref(), Some("better"));
        }
        if action == LspAction::Formatting {
            assert_eq!(query.refactor.insert_spaces, Some(false));
        }
    }
    for args in [
        json!({"action":"rename","path":"a.rs","line":1,"column":1}),
        json!({"action":"formatting","path":"a.rs","tabSize":2}),
        json!({"action":"codeActions","path":"a.rs"}),
    ] {
        let reply = call_on(
            &mut session,
            &mut win,
            &json!({"name":"lsp","arguments":args}),
        );
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        assert!(win.lsp.is_none());
    }
}
