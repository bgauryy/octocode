//! Cross-platform `LocalListener` & `LocalStream` loopback token auth and `Proxy` forwarding tests (`V11`).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::json;

use crate::local_ipc::{LocalListener, LocalStream, generate_fallback_token_bytes};
use crate::mcp::{serve_connection, serve_local};
use crate::proxy::Proxy;
use crate::socket;

use super::{FakeWindow, result_texts};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-agent-tests")
            .join(format!("ipc-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&base).expect("create scratch dir");
        Self(base)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn loopback_token_round_trips_json_rpc_via_proxy_and_keeps_connection() {
    let scratch = ScratchDir::new("loopback-proxy");
    let home = scratch.0.join("home");
    let work = scratch.0.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let run_dir = socket::create_run_dir(&home).unwrap();
    let canon_work = work.canonicalize().unwrap();
    let endpoint = run_dir.join(format!("{}-900001.sock", socket::root_hash(&canon_work)));

    let listener = LocalListener::bind_loopback_token(&endpoint).expect("bind loopback");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&endpoint).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "loopback endpoint file must be mode 0600");
    }

    let server = std::thread::spawn(move || {
        let stream = listener.accept().expect("accept authed client");
        let mut win = FakeWindow::with_files(&[("src/lib.rs", "pub fn hi() {}\n", true)]);
        serve_local(stream, &mut win).unwrap();
        win
    });

    let mut proxy = Proxy::new(&home, &work, None);
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "clientInfo": { "name": "win-agent" } }
    });
    proxy.answer(&init.to_string()).unwrap();

    let call = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "read", "arguments": { "path": "src/lib.rs" } }
    });
    let reply = proxy.answer(&call.to_string()).unwrap();
    drop(proxy);

    let win = server.join().unwrap();
    assert_eq!(reply["result"]["isError"], false);
    assert_eq!(result_texts(&reply)[1], "pub fn hi() {}\n");
    assert_eq!(
        win.calls,
        vec![("read".to_owned(), Some("win-agent".to_owned()))]
    );
}

#[test]
fn loopback_listener_rejects_wrong_token_missing_token_and_oversized_auth_peers() {
    let scratch = ScratchDir::new("loopback-reject");
    let endpoint = scratch.0.join("ep.sock");
    let listener = LocalListener::bind_loopback_token(&endpoint).expect("bind loopback");
    let port = match &listener {
        LocalListener::Loopback { port, .. } => *port,
        #[cfg(unix)]
        LocalListener::Unix(_) => panic!("expected loopback listener"),
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    // 1. Wrong 64-hex token must be rejected and closed.
    let bad_client = std::thread::spawn(move || {
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        s.write_all(format!("AUTH {}\n", "0".repeat(64)).as_bytes())
            .unwrap();
        s.flush().unwrap();
        let mut buf = [0u8; 16];
        let _ = s.read(&mut buf);
    });
    let err = listener.accept().unwrap_err();
    assert!(
        err.to_string()
            .contains("unauthenticated loopback IPC client"),
        "{err:#}"
    );
    bad_client.join().unwrap();

    // 2. Peer sending raw JSON-RPC without AUTH header must be rejected.
    let no_auth = std::thread::spawn(move || {
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        s.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")
            .unwrap();
        s.flush().unwrap();
    });
    let err2 = listener.accept().unwrap_err();
    assert!(
        err2.to_string()
            .contains("unauthenticated loopback IPC client"),
        "{err2:#}"
    );
    no_auth.join().unwrap();

    // 3. Peer closing immediately without sending anything (EOF) must be rejected.
    let eof_peer = std::thread::spawn(move || {
        let _s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    });
    let err3 = listener.accept().unwrap_err();
    assert!(
        err3.to_string()
            .contains("unauthenticated loopback IPC client"),
        "{err3:#}"
    );
    eof_peer.join().unwrap();

    // 4. Oversized auth line (> 128 bytes without newline) must be rejected immediately.
    let flood_peer = std::thread::spawn(move || {
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        let _ = s.write_all(&vec![b'A'; 256]);
        let _ = s.flush();
    });
    let err4 = listener.accept().unwrap_err();
    assert!(
        err4.to_string()
            .contains("unauthenticated loopback IPC client"),
        "{err4:#}"
    );
    flood_peer.join().unwrap();

    // 5. Legitimate client using LocalStream::connect still succeeds afterward!
    let ep_copy = endpoint.clone();
    let ok_client = std::thread::spawn(move || {
        let mut s = LocalStream::connect(&ep_copy).expect("connect valid");
        s.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}\n")
            .unwrap();
        s.flush().unwrap();
        let mut reader = std::io::BufReader::new(s);
        crate::rpc::read_line(&mut reader)
            .unwrap()
            .expect("ping reply line")
    });
    let accepted = listener.accept().expect("accept valid");
    let mut win = FakeWindow::with_files(&[]);
    let srv = std::thread::spawn(move || serve_connection(accepted, &mut win).unwrap());
    let resp = ok_client.join().unwrap();
    assert!(resp.contains("\"id\":9"), "{resp}");
    srv.join().unwrap();
}

#[test]
fn loopback_set_nonblocking_and_fallback_token_entropy_work() {
    let scratch = ScratchDir::new("loopback-nb");
    let endpoint = scratch.0.join("nb.sock");
    let listener = LocalListener::bind_loopback_token(&endpoint).expect("bind loopback");
    listener.set_nonblocking(true).expect("set nonblocking");
    let err = listener.accept().unwrap_err();
    let is_would_block = err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
    });
    assert!(is_would_block, "expected WouldBlock, got: {err:#}");

    let a = generate_fallback_token_bytes();
    let b = generate_fallback_token_bytes();
    assert_ne!(a, b);
    assert_ne!(a, [0u8; 32]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let home = super::TempDir::new("u600-home");
        let work = super::TempDir::new("u600-work");
        let sock = socket::bind_path(home.path(), work.path(), 910_001).expect("bind_path");
        let _unix_listener = LocalListener::bind(&sock).expect("bind unix");
        let mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "Unix socket must be mode 0600");
    }
}
