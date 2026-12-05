//! Connections that stall: a peer that never asks, never reads, or leaves
//! while a write waits holds up neither the call, the server's exit nor its
//! shutdown.

use super::*;

/// How long a test waits for what only a stalled server never does.
const BOUND: Duration = Duration::from_secs(5);

/// A server that is asked to stop leaves although a client connected and
/// never sent its request: a connection that asked nothing has no call to
/// drain.
#[tokio::test]
async fn a_stop_ends_a_server_whose_client_never_asked() {
    let fixture = Fixture::new();
    let socket = fixture.home.path().join("serve-stall.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
    let daemon = std::rc::Rc::new(Daemon::new(socket.clone()));
    tokio::task::LocalSet::new()
        .run_until(async {
            let server_daemon = std::rc::Rc::clone(&daemon);
            let server = tokio::task::spawn_local(async move {
                serve_on(listener, &server_daemon, IDLE_EXIT, || {}).await;
            });
            // Connected, silent, and kept open for the whole test.
            let _silent = tokio::net::UnixStream::connect(&socket)
                .await
                .expect("connect");
            tokio::time::sleep(Duration::from_millis(50)).await;
            stop_in(socket.parent().expect("dir"));
            tokio::time::timeout(BOUND, server)
                .await
                .expect("a silent connection held up the stop")
                .expect("server");
        })
        .await;
    shut_down(&daemon).await;
}

/// A server with nothing asked of it leaves at its idle expiry although a
/// client stays connected without sending a request.
#[tokio::test]
async fn a_connection_that_never_asks_does_not_keep_a_server_alive() {
    let fixture = Fixture::new();
    let socket = fixture.home.path().join("serve-silent.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
    let daemon = std::rc::Rc::new(Daemon::new(socket.clone()));
    tokio::task::LocalSet::new()
        .run_until(async {
            let server_daemon = std::rc::Rc::clone(&daemon);
            let server = tokio::task::spawn_local(async move {
                serve_on(listener, &server_daemon, Duration::from_millis(300), || {}).await;
            });
            let _silent = tokio::net::UnixStream::connect(&socket)
                .await
                .expect("connect");
            tokio::time::timeout(BOUND, server)
                .await
                .expect("a silent connection kept an idle server alive")
                .expect("server");
        })
        .await;
    shut_down(&daemon).await;
}

/// A server draining its calls tells the client waiting for it (`cache
/// clear`) how many it waits for, then says it is alive for as long as the
/// drain runs, then that it stopped: the frames come whole and in order.
#[tokio::test]
async fn a_draining_server_keeps_telling_its_waiter_it_is_alive() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut client, server) = tokio::net::UnixStream::pair().expect("pair");
    let mut daemon = Daemon::new(PathBuf::new());
    daemon.pace.heartbeat = Duration::from_millis(20);
    client
        .write_all(b"{\"stop\":true,\"drain\":true}\n")
        .await
        .expect("stop");
    assert!(handle(&daemon, server, "stop".into(), || {}).await);
    daemon.tell_draining(1).await;
    daemon
        .telling_waiters(tokio::time::sleep(Duration::from_millis(150)))
        .await;
    shut_down(&daemon).await;
    let mut heard = String::new();
    client.read_to_string(&mut heard).await.expect("read");
    let lines: Vec<&str> = heard.lines().collect();
    assert_eq!(lines.first(), Some(&"{\"draining\":1}"));
    assert_eq!(lines.last(), Some(&"{\"stopped\":true}"));
    let between = lines.get(1..lines.len() - 1).unwrap_or_default();
    assert!(
        !between.is_empty(),
        "no heartbeat during the drain: {heard}"
    );
    assert!(
        between.iter().all(|line| *line == "{\"alive\":true}"),
        "{heard}"
    );
}

/// A server that accepts a request and never answers is left behind by the
/// call that waited on it: the next call finds no socket there and starts a
/// new server, instead of waiting out the same silence again. The wedged
/// process is not touched.
#[tokio::test]
async fn a_server_that_went_silent_is_not_reconnected_to() {
    let fixture = Fixture::new();
    let socket = fixture.home.path().join("serve-wedged.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
    // Accepts, reads nothing, writes nothing, stays open.
    let wedged = std::thread::spawn(move || {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept() {
            held.push(stream);
        }
    });
    let silence = Duration::from_millis(100);
    let input = json!({});
    let bound = socket_identity(&socket);
    let mut stream = connect(&socket).await.expect("first call connects");
    let first = exchange(
        &mut stream,
        &request(&input, Path::new("/w")),
        None,
        silence,
        std::future::pending(),
        std::future::pending::<()>(),
        || {},
        |_| {},
    )
    .await;
    assert_eq!(first, Err(Failed::Stalled(silence)));
    super::client::discard_stalled(&socket, bound);
    assert!(
        connect(&socket).await.is_none(),
        "the second call does not reconnect to the wedged server"
    );
    // A successor that took the path keeps it.
    let successor = std::os::unix::net::UnixListener::bind(&socket).expect("rebind");
    // (A filesystem may reuse the inode: then the two are not told apart.)
    if socket_identity(&socket) != bound {
        super::client::discard_stalled(&socket, bound);
        assert!(connect(&socket).await.is_some(), "a live successor stays");
    }
    drop(successor);
    drop(stream);
    // The wedged thread ends when its listener drops with the process; it holds
    // nothing this test must stop.
    drop(wedged);
}

#[tokio::test]
async fn client_streaming_request_across_idle_boundary_completes_without_mid_read_drop() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let fixture = Fixture::new();
    let socket = fixture.home.path().join("serve-boundary.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
    let daemon = std::rc::Rc::new(Daemon::new(socket.clone()));
    let cwd = fixture.dir("a");
    let id = fixture.identity(&cwd);
    let env = served_env(fixture.env.clone());
    let proc_id = own_process_identity();
    let input = json!({ "queries": [{ "matchString": ["alpha"], "path": "." }] });
    let req = Request {
        tool: "localSearch",
        input: &input,
        json_out: true,
        cwd: &cwd,
        env: &env,
        identity: &id,
        process: &proc_id,
        surface: Surface::Cli,
    }
    .line();
    tokio::task::LocalSet::new()
        .run_until(async {
            // Queue a partial request before polling the server. Two checks
            // are already due: one may accept it, and the next must retain
            // the connected stream even though no complete request arrived.
            let mut client = tokio::net::UnixStream::connect(&socket)
                .await
                .expect("connect");
            let bytes = req.trim_end_matches('\n').as_bytes();
            let mid = bytes.len() / 2;
            client.write_all(&bytes[..mid]).await.expect("first half");
            let server_daemon = std::rc::Rc::clone(&daemon);
            let mut serving = Box::pin(async move {
                serve_on_since(
                    listener,
                    &server_daemon,
                    BOUND,
                    std::time::Instant::now() - BOUND * 2,
                    || {},
                )
                .await;
            });
            let mut leaving = std::pin::pin!(daemon.leaving());
            std::future::poll_fn(|cx| {
                assert!(
                    serving.as_mut().poll(cx).is_pending(),
                    "an accepted partial request keeps the server alive"
                );
                assert!(
                    leaving.as_mut().poll(cx).is_pending(),
                    "expired idle checks must not close the accepted stream"
                );
                std::task::Poll::Ready(())
            })
            .await;
            let server = tokio::task::spawn_local(serving);
            client.write_all(&bytes[mid..]).await.expect("second half");
            client.write_all(b"\n").await.expect("newline");
            let mut reader = BufReader::new(client);
            let mut line = String::new();
            let n = reader.read_line(&mut line).await.expect("reply");
            assert!(
                n > 0,
                "request accepted before idle expiry must receive a reply"
            );
            let reply: Value = serde_json::from_str(&line).expect("json");
            assert_eq!(reply["exit"], 0, "{reply}");
            drop(reader);
            daemon.stop.notify_one();
            server.await.expect("server");
        })
        .await;
    shut_down(&daemon).await;
}

#[tokio::test]
async fn stop_frame_succeeds_immediately_even_when_all_execution_slots_are_saturated() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let fixture = Fixture::new();
    let socket = fixture.home.path().join("serve-saturated.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
    let daemon = std::rc::Rc::new(Daemon::new(socket.clone()));
    // Saturate all 64 tool execution slots (`exec_slots`), leaving queued/control
    // connection slots available.
    let held_exec = daemon
        .exec_slots
        .clone()
        .acquire_many_owned(u32::try_from(crate::cli::serve::pool::MAX_CONNECTIONS).expect("64"))
        .await
        .expect("hold all 64 exec slots");
    let mut reader = tokio::task::LocalSet::new()
        .run_until(async {
            let server_daemon = std::rc::Rc::clone(&daemon);
            let server = tokio::task::spawn_local(async move {
                serve_on(listener, &server_daemon, IDLE_EXIT, || {}).await;
            });
            let mut control = tokio::net::UnixStream::connect(&socket)
                .await
                .expect("control connect");
            control
                .write_all(b"{\"stop\":true,\"drain\":true}\n")
                .await
                .expect("send stop");
            let mut reader = BufReader::new(control);
            let mut line = String::new();
            let n = tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut line))
                .await
                .expect("stop handled without waiting on exec_slots")
                .expect("read");
            assert!(n > 0, "{line}");
            let reply: Value = serde_json::from_str(&line).expect("json");
            assert_eq!(reply["draining"], 0, "{reply}");
            server.await.expect("server exits");
            reader
        })
        .await;
    drop(held_exec);
    shut_down(&daemon).await;
    let mut stopped_line = String::new();
    reader
        .read_line(&mut stopped_line)
        .await
        .expect("read stopped");
    let stopped: Value = serde_json::from_str(&stopped_line).expect("json");
    assert_eq!(stopped["stopped"], true, "{stopped}");
}
