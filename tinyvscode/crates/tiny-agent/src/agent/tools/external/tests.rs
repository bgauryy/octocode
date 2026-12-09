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
import sys,json
def answer(row,**kw):
 print(json.dumps(dict(jsonrpc="2.0",id=row["id"],**kw)),flush=True)
for line in sys.stdin:
 row=json.loads(line); method=row["method"];p=row.get("params",{})
 if method=="server/discover":answer(row,error=dict(code=-32602,message="initialize first"))
 elif method=="initialize":answer(row,result=dict(protocolVersion="2025-06-18",capabilities=dict(tools={})))
 elif method=="notifications/initialized":pass
 elif method=="tools/list":
  assert "_meta" not in p
  if "cursor" in p:answer(row,result=dict(tools=[dict(name="echo",description="Echo",inputSchema=dict(type="object"))]))
  else:answer(row,result=dict(tools=[dict(name="first",inputSchema=dict(type="object"))],nextCursor="more"))
 elif method=="tools/call":
  print(json.dumps(dict(jsonrpc="2.0",method="ping",id="health")),flush=True)
  assert json.loads(sys.stdin.readline())==dict(jsonrpc="2.0",id="health",result={})
  assert p["name"]=="echo"
  answer(row,result=dict(content=[dict(type="text",text="external reply")]))
 else:raise AssertionError(method)
"#;
    let spec = ExternalMcpServer {
        name: "sample".into(),
        command: "python3".into(),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
    };
    assert!(Catalog::connect(std::slice::from_ref(&spec), &[], dir.path(), &state).is_err());
    let peer = client::Client::start(&spec, dir.path()).unwrap();
    let mut catalog = Catalog::default();
    catalog.register(peer, "sample", "r1", &state).unwrap();
    let servers = catalog.list_mcp(&json!({})).unwrap();
    assert_eq!(
        servers["servers"],
        json!([{"server":"sample","connected":true}])
    );
    let list = catalog
        .list_mcp(&json!({"server":"sample","query":"echo"}))
        .unwrap();
    assert_eq!(list["tools"].as_array().unwrap().len(), 1);
    assert_eq!(list["tools"][0]["name"], "echo");
    assert_eq!(list["tools"][0]["inputSchema"], json!({"type":"object"}));
    let key = catalog
        .resolve_mcp(&json!({"server":"sample","tool":"echo"}))
        .unwrap()
        .to_owned();
    let args = json!({"value":"test"});
    assert!(
        catalog
            .target(&key, &args)
            .unwrap()
            .contains("sample · echo")
    );
    assert!(catalog.invoke("echo", &args, &state).is_err());
    let result = catalog.invoke(&key, &args, &state).unwrap();
    assert_eq!(result["content"][0]["text"], "external reply");
    state.lock().unwrap().cancelled = true;
    assert!(catalog.invoke(&key, &args, &state).is_err());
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

#[cfg(unix)]
#[test]
fn modern_stdio_checks_metadata_on_every_page_and_call() {
    let script = r#"
import json,sys
for line in sys.stdin:
 r=json.loads(line);p=r["params"];meta=p["_meta"];assert meta["io.modelcontextprotocol/protocolVersion"]=="2026-07-28" and meta["io.modelcontextprotocol/clientCapabilities"]=={} and meta["io.modelcontextprotocol/clientInfo"]["name"]=="tinyeditor"
 m=r["method"]
 if m=="server/discover":v=dict(supportedVersions=["2026-07-28"],capabilities=dict(tools={}))
 elif m=="tools/list":v=dict(tools=[dict(name="écho",inputSchema=dict(type="object"))])
 elif m=="tools/call":
  assert p["name"]=="écho" and p["arguments"]["value"]=="hello";v=dict(content=[dict(type="text",text="success")])
 else:raise AssertionError(m)
 print(json.dumps(dict(jsonrpc="2.0",id=r["id"],result=dict(resultType="complete",**v))),flush=True)
"#;
    let spec = ExternalMcpServer {
        name: "peer".into(),
        command: "python3".into(),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
    };
    let cwd = tempfile::tempdir().unwrap();
    let state = Mutex::new(State::default());
    let peer = client::Client::start(&spec, cwd.path()).unwrap();
    let mut catalog = Catalog::default();
    catalog.register(peer, "peer", "r1", &state).unwrap();
    let key = catalog
        .resolve_mcp(&json!({"server":"peer","tool":"écho"}))
        .unwrap()
        .to_owned();
    let v = catalog
        .invoke(&key, &json!({"value":"hello"}), &state)
        .unwrap();
    assert_eq!(v["content"][0]["text"], "success");
}

#[cfg(unix)]
#[test]
fn quiet_legacy_peer_restarts_before_initialize_and_modern_errors_never_downgrade() {
    use std::time::Duration;
    let cwd = tempfile::tempdir().unwrap();
    let state = Mutex::new(State::default());
    let script = r#"
import json,sys
for line in sys.stdin:
 r=json.loads(line);m=r["method"];kind=sys.argv[1]
 if m=="server/discover":
  if kind=="quiet":continue
  reply=dict(error=dict(code=-32022,message="unsupported version",data=dict(supported=["other"]))) if kind=="unsupported" else dict(result=dict(resultType="input_required"))
 elif m=="initialize":
  assert kind=="quiet" and r["id"]==1
  reply=dict(result=dict(protocolVersion="2025-06-18",capabilities={}))
 else:continue
 print(json.dumps(dict(jsonrpc="2.0",id=r["id"],**reply)),flush=True)
"#;
    for kind in ["quiet", "unsupported", "malformed"] {
        let spec = ExternalMcpServer {
            name: "peer".into(),
            command: "python3".into(),
            args: vec!["-c".into(), script.into(), kind.into()],
            env: Vec::new(),
        };
        let mut peer = client::Client::start(&spec, cwd.path()).unwrap();
        let got = peer.negotiate_with_timeout(&state, Duration::from_millis(500));
        assert_eq!(got.is_ok(), kind == "quiet");
    }
}

#[cfg(unix)]
#[test]
fn idle_peer_requests_receive_replies_between_client_calls() {
    use std::{net::UdpSocket, time::Duration};
    let observed = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    observed
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let script = r#"
import json,socket,sys
def send(row):
 print(json.dumps(dict(jsonrpc="2.0",**row)),flush=True)
request=json.loads(sys.stdin.readline())
send(dict(id=request["id"],result={}))
# Publish both requests while the caller waits for our observation over a separate socket.
for method,marker in (("ping", "health"),("sampling/createMessage", "unsupported")):
 send(dict(id=marker,method=method))
 response=json.loads(sys.stdin.readline())
 assert response["id"] == marker
 if method == "ping": assert response["result"] == {}
 else: assert response["error"]["code"] == -32601
s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
s.sendto(b"answered",("127.0.0.1",int(sys.argv[1])))
"#;
    let spec = ExternalMcpServer {
        name: "peer".into(),
        command: "python3".into(),
        args: vec![
            "-c".into(),
            script.into(),
            observed.local_addr().unwrap().port().to_string(),
        ],
        env: vec![],
    };
    let mut peer = client::Client::start(&spec, Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    peer.request("tools/list", json!({}), &Mutex::new(State::default()))
        .unwrap();
    let mut data = [0; 16];
    let n = observed.recv(&mut data).unwrap();
    assert_eq!(&data[..n], b"answered");
}
