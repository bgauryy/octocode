//! Real socket → Window → workspace owner → deterministic DAP adapter.
use super::*;

#[test]
fn headless_debug_tool_launches_inspects_and_rejects_stale_controls() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../.octocode/tmp/tiny-debug-tests");
    std::fs::create_dir_all(&base).unwrap();
    let home = tempfile::tempdir_in(&base).unwrap();
    let ws = tempfile::tempdir_in(&base).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (h, w, flag) = (home.path().to_owned(), ws.path().to_owned(), stop.clone());
    let handle = std::thread::spawn(move || {
        super::super::run_headless_until(
            &h,
            Some(w),
            true,
            Some(Duration::from_secs(20)),
            Some(&flag),
        )
    });
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    rpc.init("debug-test");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tiny-lsp/src/dap/fixture.py");
    let adapter = tiny_lsp::join_command(&["python3", fixture.to_str().unwrap()]);
    let initial = rpc.tool_json(
        "debug",
        &json!({"action":"start","adapter":adapter,"arguments":{}}),
    );
    assert_eq!(initial["active"], true);
    let deadline = Instant::now() + Duration::from_secs(10);
    let state = loop {
        let current = rpc.tool_json("debug", &json!({"action":"status"}));
        if current["scopeCount"].as_u64().unwrap_or(0) > 0
            && current["pending"].as_array().is_some_and(Vec::is_empty)
        {
            break current;
        }
        assert!(
            Instant::now() < deadline,
            "debugger did not pause: {current}"
        );
        std::thread::yield_now();
    };
    let args = json!({"action":"variables","reference":8,"sessionId":state["sessionId"],"generation":state["generation"]});
    let variables = rpc.tool_json("debug", &args);
    assert_eq!(variables["items"][0]["value"], "42");
    let rejected = rpc.call(
        "tools/call",
        &json!({"name":"debug","arguments":{
        "action":"next","sessionId":state["sessionId"],"generation":state["generation"].as_u64().unwrap().wrapping_add(1)}}),
    );
    assert_eq!(rejected["result"]["isError"], true);
    let stopped = rpc.tool_json(
        "debug",
        &json!({"action":"stop","sessionId":state["sessionId"],"generation":state["generation"]}),
    );
    assert_eq!(stopped["status"], "Disconnecting…");
    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().unwrap().unwrap();
}
