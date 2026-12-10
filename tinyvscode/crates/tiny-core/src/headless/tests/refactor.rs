use super::*;

#[test]
fn headless_refactoring_previews_reach_lsp_and_never_modify_files() {
    let Some(py) = python3_program() else { return };
    let home = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let source = "fn hi() -> i32 { 1 }\n";
    std::fs::write(ws.path().join("hello.rs"), source).unwrap();
    let (handle, stop, _) = spawn_headless(home.path(), ws.path(), true, Some(py));
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    rpc.init("refactor-preview");
    for args in [
        json!({"action":"rename","path":"hello.rs","line":1,"column":4,"newName":"better"}),
        json!({"action":"formatting","path":"hello.rs","tabSize":2,"insertSpaces":true}),
        json!({"action":"codeActions","path":"hello.rs","line":1,"column":4}),
    ] {
        let result = rpc.tool_json("lsp", &args);
        assert_eq!(result["serverStatus"], "running", "{result}");
        assert_eq!(result["result"]["preview"], true, "{result}");
        let edit = if args["action"] == "codeActions" {
            &result["result"]["actions"][0]["edit"]
        } else {
            &result["result"]
        };
        assert_eq!(edit["changes"][0]["path"], "hello.rs");
        assert_eq!(edit["changes"][0]["edits"][0]["column"], 4);
        assert_eq!(
            std::fs::read_to_string(ws.path().join("hello.rs")).unwrap(),
            source
        );
    }
    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().unwrap().unwrap();
}
