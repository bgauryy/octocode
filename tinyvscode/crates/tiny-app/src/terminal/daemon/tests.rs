//! Proving tests for `--pty-daemon` live reattach ordering, detach cleanup, slow-reader
//! isolation, orphan reaping, and cross-platform loopback-token IPC.

use std::io::Write as _;
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use tiny_agent::LocalStream;

use super::client::{
    DaemonFrame, attach_via_socket, classify_sessions, kill_session, list_sessions, ping_socket,
    read_daemon_frame, reap_orphaned_sessions, spawn_via_socket,
};
use super::server::InProcessDaemon;
use super::{SpawnSpec, socket_path};

fn scratch_home() -> tempfile::TempDir {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-daemon-tests");
    let _ = std::fs::create_dir_all(&base);
    tempfile::TempDir::new_in(base).expect("tempdir")
}

fn sh_spec(cwd: &Path, script: Option<&str>) -> SpawnSpec {
    let args = script.map_or_else(Vec::new, |s| vec!["-c".to_owned(), s.to_owned()]);
    SpawnSpec {
        cwd: cwd.to_path_buf(),
        program: "/bin/sh".to_owned(),
        args,
        env: Vec::new(),
        cols: 80,
        lines: 24,
        cell_width: 8,
        cell_height: 16,
    }
}

#[cfg(unix)]
#[test]
fn daemon_session_survives_detach_buffers_output_and_reattaches_live_pid() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let _daemon = InProcessDaemon::start(sock.clone()).unwrap();

    let stream1 = LocalStream::connect(&sock).unwrap();
    let mut attached1 = spawn_via_socket(stream1, &sh_spec(dir.path(), None)).unwrap();
    let session_id = attached1.id;
    let orig_pid = attached1.shell_pid;

    attached1.write_input(b"printf 'SURVIVED_%s\\n' \"$$\"\n");
    attached1.detach();
    drop(attached1);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut found_output = String::new();
    while Instant::now() < deadline {
        let stream2 = LocalStream::connect(&sock).unwrap();
        let attached2 = attach_via_socket(stream2, session_id, 100, 30, 8, 16)
            .unwrap()
            .expect("session must remain alive after detach");
        assert_eq!(attached2.shell_pid, orig_pid);
        found_output = String::from_utf8_lossy(&attached2.replay).into_owned();
        if found_output.contains(&format!("SURVIVED_{orig_pid}")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        found_output.contains(&format!("SURVIVED_{orig_pid}")),
        "expected live shell PID output after detach/reattach, got: {found_output:?}"
    );

    kill_session(dir.path(), session_id);
    let stream3 = LocalStream::connect(&sock).unwrap();
    assert!(
        attach_via_socket(stream3, session_id, 80, 24, 8, 16)
            .unwrap()
            .is_none()
    );
}

#[cfg(unix)]
#[test]
fn classify_and_reap_distinguish_persistent_sessions_from_orphaned_helpers() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let _daemon = InProcessDaemon::start(sock.clone()).unwrap();
    let spec = sh_spec(dir.path(), None);

    let mut kept = spawn_via_socket(LocalStream::connect(&sock).unwrap(), &spec).unwrap();
    let mut orphan = spawn_via_socket(LocalStream::connect(&sock).unwrap(), &spec).unwrap();
    let (persistent_id, shell_pid) = (kept.id, kept.shell_pid);
    let orphan_id = orphan.id;

    kept.detach();
    orphan.detach();
    drop(kept);
    drop(orphan);
    std::thread::sleep(Duration::from_millis(25));

    let (persistent, orphaned) = classify_sessions(dir.path(), &[persistent_id]);
    assert_eq!(persistent.len(), 1);
    assert_eq!(
        (persistent[0].id, persistent[0].shell_pid),
        (persistent_id, shell_pid)
    );
    assert_eq!(orphaned.len(), 1);
    assert_eq!(orphaned[0].id, orphan_id);

    let reaped = reap_orphaned_sessions(dir.path(), &[persistent_id]);
    assert_eq!(reaped, vec![orphan_id]);
    let remaining = list_sessions(dir.path());
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, persistent_id);
    kill_session(dir.path(), persistent_id);
}

#[cfg(unix)]
#[test]
fn quiet_detach_marks_session_unattached_and_disconnects_retained_reader() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let _daemon = InProcessDaemon::start(sock.clone()).unwrap();

    let mut attached = spawn_via_socket(
        LocalStream::connect(&sock).unwrap(),
        &sh_spec(dir.path(), None),
    )
    .unwrap();
    let id = attached.id;
    let mut retained_reader = attached.reader.try_clone().unwrap();
    let _ = retained_reader.set_read_timeout(Some(Duration::from_millis(200)));

    attached.detach();
    drop(attached.writer);

    let deadline = Instant::now() + Duration::from_millis(250);
    let mut saw_detached = false;
    while Instant::now() < deadline {
        if let Some(info) = list_sessions(dir.path()).into_iter().find(|s| s.id == id)
            && !info.attached
        {
            saw_detached = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        saw_detached,
        "quiet detach left session marked attached: {:?}",
        list_sessions(dir.path())
    );

    // Reattach a second window, emit output, and verify the old retained reader receives 0 bytes.
    let mut second = attach_via_socket(LocalStream::connect(&sock).unwrap(), id, 80, 24, 8, 16)
        .unwrap()
        .expect("reattach live session");
    second.write_input(b"printf 'POST_DETACH_SECRET_PAYLOAD\\n'\n");
    std::thread::sleep(Duration::from_millis(40));

    let mut leaked = 0usize;
    while let Ok(DaemonFrame::Output(bytes)) = read_daemon_frame(&mut retained_reader) {
        leaked += bytes.len();
    }
    assert_eq!(
        leaked, 0,
        "retained reader after detach received {leaked} leaked bytes"
    );
    kill_session(dir.path(), id);
}

#[cfg(unix)]
#[test]
fn live_reattach_during_streaming_output_preserves_exact_byte_continuity() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let _daemon = InProcessDaemon::start(sock.clone()).unwrap();

    // Emit 12,000 fixed-width numbered lines continuously (~240 KiB < 512 KiB replay cap) so
    // replay + live stream must reconstruct a gapless, duplicate-free suffix ending at DONE.
    let script = "awk 'BEGIN { for (i = 0; i < 12000; i++) printf \"ROW:%06d:abcdefgh\\n\", i; printf \"STREAM_DONE\\n\" }'";
    let mut ok_trials = 0usize;
    for trial in 0..12 {
        let mut first = spawn_via_socket(
            LocalStream::connect(&sock).unwrap(),
            &sh_spec(dir.path(), Some(script)),
        )
        .unwrap();
        let (id, orig_pid) = (first.id, first.shell_pid);

        // Wait until at least one live frame has started flowing, then detach mid-flight.
        let _ = first.reader.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = read_daemon_frame(&mut first.reader);
        first.detach();
        drop(first);

        let attached_res =
            attach_via_socket(LocalStream::connect(&sock).unwrap(), id, 80, 24, 8, 16);
        let Ok(Some(mut second)) = attached_res else {
            panic!(
                "trial {trial}: live attach failed: {:?}",
                attached_res.err()
            );
        };
        assert_eq!(second.shell_pid, orig_pid);

        let mut combined = std::mem::take(&mut second.replay);
        let _ = second.reader.set_read_timeout(Some(Duration::from_secs(5)));
        if second.initial_exited.is_none() {
            loop {
                match read_daemon_frame(&mut second.reader) {
                    Ok(DaemonFrame::Output(chunk)) => combined.extend_from_slice(&chunk),
                    Ok(DaemonFrame::Exited) => break,
                    Ok(DaemonFrame::ForegroundProc(_)) => {}
                    Err(err) => panic!("trial {trial}: frame decode error after attach: {err}"),
                }
            }
        }
        let text = String::from_utf8_lossy(&combined);
        assert!(
            text.ends_with("STREAM_DONE\r\n") || text.ends_with("STREAM_DONE\n"),
            "trial {trial}: missing STREAM_DONE suffix (len={}, tail={:?})",
            text.len(),
            &text[text.len().saturating_sub(40)..]
        );
        let after_first_nl = text.find('\n').map_or(&text[..], |pos| &text[pos + 1..]);
        let mut prev_num: Option<usize> = None;
        for raw_line in after_first_nl.lines() {
            let line = raw_line.trim_end_matches('\r');
            if line == "STREAM_DONE" {
                assert_eq!(prev_num, Some(11_999), "trial {trial}: truncated");
                break;
            }
            let num_str = line
                .strip_prefix("ROW:")
                .and_then(|s| s.strip_suffix(":abcdefgh"))
                .unwrap_or_else(|| panic!("trial {trial}: corrupted line: {line:?}"));
            let num: usize = num_str.parse().unwrap();
            if let Some(p) = prev_num {
                assert_eq!(num, p + 1, "trial {trial}: gap or dup at {p} -> {num}");
            }
            prev_num = Some(num);
        }
        ok_trials += 1;
    }
    assert_eq!(ok_trials, 12);
}

#[cfg(unix)]
#[test]
fn paused_reader_never_stalls_list_sessions_and_delivers_exact_digest() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let _daemon = InProcessDaemon::start(sock.clone()).unwrap();

    let script = "awk 'BEGIN { s = \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\\n\"; for (i = 0; i < 96000; i++) printf \"%s\", s }'";
    let unit = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\r\n";
    let expected_len = unit.len() * 96_000;
    let mut expected_hash = 0xcbf2_9ce4_8422_2325_u64;
    for _ in 0..96_000 {
        for &b in unit {
            expected_hash ^= u64::from(b);
            expected_hash = expected_hash.wrapping_mul(0x0100_0000_01b3);
        }
    }

    let mut attached = spawn_via_socket(
        LocalStream::connect(&sock).unwrap(),
        &sh_spec(dir.path(), Some(script)),
    )
    .unwrap();

    std::thread::sleep(Duration::from_millis(120));

    let t0 = Instant::now();
    let sessions = list_sessions(dir.path());
    let list_elapsed = t0.elapsed();
    assert!(
        !sessions.is_empty(),
        "list_sessions failed ({list_elapsed:?})"
    );
    assert!(
        list_elapsed < Duration::from_millis(50),
        "list_sessions blocked behind paused reader for {list_elapsed:?}"
    );

    let mut actual_len = attached.replay.len();
    let mut actual_hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in &attached.replay {
        actual_hash ^= u64::from(b);
        actual_hash = actual_hash.wrapping_mul(0x0100_0000_01b3);
    }
    let _ = attached
        .reader
        .set_read_timeout(Some(Duration::from_secs(10)));
    loop {
        match read_daemon_frame(&mut attached.reader) {
            Ok(DaemonFrame::Output(chunk)) => {
                actual_len += chunk.len();
                for &b in &chunk {
                    actual_hash ^= u64::from(b);
                    actual_hash = actual_hash.wrapping_mul(0x0100_0000_01b3);
                }
            }
            Ok(DaemonFrame::Exited) => break,
            Ok(DaemonFrame::ForegroundProc(_)) => {}
            Err(err) => panic!("paused reader stream failed after resume: {err}"),
        }
    }
    assert_eq!(actual_len, expected_len);
    assert_eq!(actual_hash, expected_hash);
}

#[test]
fn loopback_token_daemon_authenticates_and_serves_full_wire_lifecycle() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let _daemon = InProcessDaemon::start_loopback(sock.clone()).unwrap();

    let descriptor = std::fs::read_to_string(&sock).expect("loopback endpoint file");
    assert!(descriptor.starts_with("tinyeditor-loopback-v1\n"));
    let port: u16 = descriptor
        .lines()
        .find_map(|l| l.strip_prefix("port="))
        .expect("port")
        .parse()
        .expect("u16 port");
    let token = descriptor
        .lines()
        .find_map(|l| l.strip_prefix("token="))
        .expect("token");
    assert_eq!(token.len(), 64);

    let mut rogue = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let _ = rogue.set_read_timeout(Some(Duration::from_millis(500)));
    rogue
        .write_all(format!("AUTH {}\n", "0".repeat(64)).as_bytes())
        .unwrap();
    let mut probe = [0u8; 8];
    assert_eq!(std::io::Read::read(&mut rogue, &mut probe).unwrap_or(0), 0);

    ping_socket(&sock).expect("authenticated loopback ping");
    assert!(list_sessions(dir.path()).is_empty());

    #[cfg(unix)]
    {
        let mut s1 = spawn_via_socket(
            LocalStream::connect(&sock).unwrap(),
            &sh_spec(dir.path(), None),
        )
        .unwrap();
        let (id, pid) = (s1.id, s1.shell_pid);
        s1.write_input(b"printf 'LOOPBACK_OK_%s\\n' \"$$\"\n");
        s1.detach();
        drop(s1);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = String::new();
        while Instant::now() < deadline {
            let s2 = attach_via_socket(LocalStream::connect(&sock).unwrap(), id, 80, 24, 8, 16)
                .unwrap()
                .expect("reattach over loopback");
            assert_eq!(s2.shell_pid, pid);
            seen = String::from_utf8_lossy(&s2.replay).into_owned();
            if seen.contains(&format!("LOOPBACK_OK_{pid}")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            seen.contains(&format!("LOOPBACK_OK_{pid}")),
            "got: {seen:?}"
        );
        assert_eq!(list_sessions(dir.path()).len(), 1);
        kill_session(dir.path(), id);
        assert!(list_sessions(dir.path()).is_empty());
    }
}

#[cfg(unix)]
#[test]
fn background_foreground_resolver_executes_zero_ps_spawns_on_caller_thread() {
    use super::foreground::{ForegroundPidChange, ForegroundResolver, thread_ps_spawns};
    use std::sync::mpsc::channel;

    let (tx, rx) = channel();
    let resolver = ForegroundResolver::spawn(move |name| {
        let _ = tx.send(name);
    });
    resolver.notify_change(ForegroundPidChange::ChildPid(std::process::id()));
    assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap().is_some());
    assert_eq!(
        thread_ps_spawns(),
        0,
        "must spawn 0 `/bin/ps` on caller thread"
    );
}
