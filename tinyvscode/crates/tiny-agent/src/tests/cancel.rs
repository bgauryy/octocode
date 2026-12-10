//! MCP search cancellation (`notifications/cancelled`) and disconnect propagation tests.

use std::io::{BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use crate::mcp::serve_unix;
use crate::proxy::Proxy;
use crate::rpc;
use crate::socket;
use crate::window::{CallContext, Edit, Notice, ReadResult, SearchQuery, SearchResult, Window};

use super::TempDir;

struct BlockingSearchWindow {
    started_tx: mpsc::Sender<()>,
    visited_before: Arc<AtomicUsize>,
    visited_after: Arc<AtomicUsize>,
    stop_micros: Arc<AtomicUsize>,
}

impl Window for BlockingSearchWindow {
    fn read(
        &mut self,
        _call: &CallContext,
        path: &str,
        line: Option<usize>,
        limit: Option<usize>,
    ) -> Result<ReadResult> {
        Ok(ReadResult::from_text(
            &format!("ok:{path}\n"),
            line,
            limit,
            Some(false),
        ))
    }

    fn search(&mut self, call: &CallContext, _query: &SearchQuery) -> Result<SearchResult> {
        let _ = self.started_tx.send(());
        while !call.is_cancelled() {
            self.visited_before.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1));
        }
        let stop_started = Instant::now();
        // Zero work performed after observing cancellation.
        if !call.is_cancelled() {
            self.visited_after.fetch_add(1, Ordering::Relaxed);
        }
        let elapsed = usize::try_from(stop_started.elapsed().as_micros()).unwrap_or(usize::MAX);
        self.stop_micros.store(elapsed, Ordering::Release);
        bail!("search cancelled")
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

    fn plugin_tool(
        &mut self,
        _call: &CallContext,
        _plugin_id: &str,
        _tool_name: &str,
        _arguments: &Map<String, Value>,
    ) -> Result<Value> {
        bail!("unused")
    }
}

#[test]
fn notifications_cancelled_stops_active_search_and_keeps_connection_usable() {
    let (client, server_sock) = UnixStream::pair().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let before = Arc::new(AtomicUsize::new(0));
    let after = Arc::new(AtomicUsize::new(0));
    let stop_us = Arc::new(AtomicUsize::new(0));

    let mut win = BlockingSearchWindow {
        started_tx,
        visited_before: Arc::clone(&before),
        visited_after: Arc::clone(&after),
        stop_micros: Arc::clone(&stop_us),
    };
    let server = std::thread::spawn(move || serve_unix(server_sock, &mut win));

    let mut writer = client.try_clone().unwrap();
    let mut reader = BufReader::new(client);

    let search_req = json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": { "name": "search", "arguments": { "text": "needle" } }
    });
    writeln!(writer, "{search_req}").unwrap();
    writer.flush().unwrap();

    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    std::thread::sleep(Duration::from_millis(8));

    let cancel_notif = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": 7, "reason": "user stopped" }
    });
    writeln!(writer, "{cancel_notif}").unwrap();
    writer.flush().unwrap();

    // Follow-up request on the exact same connection must succeed with id=8 (no stale id=7 reply).
    let ping_req = json!({ "jsonrpc": "2.0", "id": 8, "method": "ping" });
    writeln!(writer, "{ping_req}").unwrap();
    writer.flush().unwrap();

    let reply_line = rpc::read_line(&mut reader).unwrap().unwrap();
    let reply: Value = serde_json::from_str(&reply_line).unwrap();
    assert_eq!(reply["id"], 8, "cancelled id=7 must not emit a stale reply");

    drop(writer);
    drop(reader);
    server.join().unwrap().unwrap();

    assert!(before.load(Ordering::Acquire) > 0);
    assert_eq!(after.load(Ordering::Acquire), 0);
}

#[test]
fn proxy_propagates_notifications_cancelled_and_stdin_disconnect_to_window() {
    let home = TempDir::new("cancel-home");
    let cwd = TempDir::new("cancel-cwd");
    let sock_path = socket::bind_path(home.path(), cwd.path(), 424_242).unwrap();
    let listener = UnixListener::bind(&sock_path).unwrap();

    let (started_tx, started_rx) = mpsc::channel();
    let before = Arc::new(AtomicUsize::new(0));
    let after = Arc::new(AtomicUsize::new(0));
    let stop_us = Arc::new(AtomicUsize::new(0));
    let before_srv = Arc::clone(&before);
    let after_srv = Arc::clone(&after);
    let stop_srv = Arc::clone(&stop_us);

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut win = BlockingSearchWindow {
            started_tx,
            visited_before: before_srv,
            visited_after: after_srv,
            stop_micros: stop_srv,
        };
        serve_unix(stream, &mut win).unwrap();
    });

    let (mut agent_in, proxy_stdin) = UnixStream::pair().unwrap();
    let (proxy_stdout, agent_out) = UnixStream::pair().unwrap();
    agent_out
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let home_p = home.path().to_path_buf();
    let cwd_p = cwd.path().to_path_buf();
    let proxy_thread = std::thread::spawn(move || {
        let mut proxy = Proxy::new(&home_p, &cwd_p, None);
        let mut out = proxy_stdout;
        proxy.run_concurrent(proxy_stdin, &mut out).unwrap();
    });

    // Start search id=11, cancel via notifications/cancelled, then send read id=12, then disconnect during search id=13.
    writeln!(
        agent_in,
        "{}",
        json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": { "name": "search", "arguments": { "text": "alpha" } }
        })
    )
    .unwrap();
    agent_in.flush().unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    writeln!(
        agent_in,
        "{}",
        json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": { "name": "read", "arguments": { "path": "a.rs" } }
        })
    )
    .unwrap();
    writeln!(
        agent_in,
        "{}",
        json!({
            "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": { "requestId": 11 }
        })
    )
    .unwrap();
    agent_in.flush().unwrap();

    let mut out_reader = BufReader::new(agent_out);
    let line = rpc::read_line(&mut out_reader).unwrap().unwrap();
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["id"], 12);

    // Start search id=13 and abruptly close agent stdin (disconnect).
    writeln!(
        agent_in,
        "{}",
        json!({
            "jsonrpc": "2.0", "id": 13, "method": "tools/call",
            "params": { "name": "search", "arguments": { "text": "beta" } }
        })
    )
    .unwrap();
    agent_in.flush().unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let disconnect_at = Instant::now();
    drop(agent_in);

    proxy_thread.join().unwrap();
    server.join().unwrap();
    assert!(disconnect_at.elapsed() < Duration::from_millis(250));
    assert_eq!(after.load(Ordering::Acquire), 0);
}
