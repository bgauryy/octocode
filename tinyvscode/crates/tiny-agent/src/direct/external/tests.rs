use super::*;
use serde_json::json;

#[cfg(unix)]
#[test]
fn offline_external_server_lists_pages_then_runs_exact_tool() {
    let state = Mutex::new(State::default());
    let dir = tempfile::tempdir().unwrap();
    // The production constructor exclusively accepts approved Tinyeditor wrappers.
    // Exercise the protocol itself against an independent local stdio peer.
    let script = r#"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}';;
    *'"method":"notifications/initialized"'*) ;;
    *'"id":2'*) echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"first","inputSchema":{"type":"object"}}],"nextCursor":"more"}}';;
    *'"method":"tools/list"'*) case "$line" in *'"cursor":"more"'*) echo '{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"echo","description":"Echo","inputSchema":{"type":"object"}}]}}';; *) exit 1;; esac;;
    *'"method":"tools/call"'*) case "$line" in *'"name":"echo"'*) echo '{"jsonrpc":"2.0","id":4,"result":{"content":[{"type":"text","text":"external reply"}]}}';; *) exit 1;; esac;;
    *) exit 1;;
  esac
done
"#;
    let spec = ExternalMcpServer {
        name: "sample".into(),
        command: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
    };
    assert!(Catalog::connect(std::slice::from_ref(&spec), dir.path(), &state).is_err());
    let peer = client::Client::start(&spec, dir.path()).unwrap();
    let mut catalog = Catalog::default();
    catalog.register(peer, "sample", &state).unwrap();
    assert_eq!(catalog.definitions().count(), 2);
    let key = function_name("sample", "echo");
    let args = json!({"value":"test"});
    assert!(
        catalog
            .target(&key, &args)
            .unwrap()
            .contains("sample · echo")
    );
    assert!(catalog.call("echo", &args, &state).is_err());
    let result = catalog.call(&key, &args, &state).unwrap();
    assert_eq!(result["content"][0]["text"], "external reply");
    state.lock().unwrap().cancelled = true;
    assert!(catalog.call(&key, &args, &state).is_err());
}

#[cfg(unix)]
#[test]
fn dropping_the_connector_terminates_its_transport_descendants() {
    use std::time::{Duration, Instant};

    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-live-group-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let spec = ExternalMcpServer {
        name: "example".into(),
        command: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            "/bin/sleep 60 & echo $! > child.pid; wait".into(),
        ],
        env: Vec::new(),
    };
    let peer = client::Client::start(&spec, dir.path()).unwrap();
    let pid_file = dir.path().join("child.pid");
    let until = Instant::now() + Duration::from_secs(2);
    let pid = loop {
        if let Ok(pid) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = pid.trim().parse::<u32>()
        {
            break pid;
        }
        assert!(Instant::now() < until, "connector did not start its child");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(crate::proc_group::is_pid_alive(pid));
    drop(peer);
    let until = Instant::now() + Duration::from_secs(2);
    while crate::proc_group::is_pid_alive(pid) {
        assert!(
            Instant::now() < until,
            "connector transport child survived teardown"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
