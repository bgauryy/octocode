//! Regression tests for window-side terminal session defects: disconnect visibility without
//! killing a new owner's session, non-existent shell error reporting, and local `shell_pid`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{AnsiPalette, GridSize, Terminal};
use crate::daemon;

const GRID: GridSize = GridSize {
    columns: 80,
    lines: 24,
};

/// A scratch home and workspace folder under the repository's temporary data folder.
fn scratch() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-session-defects");
    let _ = std::fs::create_dir_all(&base);
    let tmp = tempfile::TempDir::new_in(base).expect("tempdir");
    let (home, folder) = (tmp.path().join("home"), tmp.path().join("ws"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    (tmp, home, folder)
}

fn persistent(home: &Path, folder: &Path, program: &str) -> Terminal {
    Terminal::spawn_persistent(
        home,
        folder,
        folder,
        0,
        None,
        Some((program.to_owned(), Vec::new())),
        GRID,
        Arc::new(|| {}),
        1_000,
        None,
    )
    .unwrap()
}

/// Pumps the terminal until `done` or the limit; returns whether `done` held.
fn pump_until(terminal: &mut Terminal, limit: Duration, done: impl Fn(&Terminal) -> bool) -> bool {
    let palette = AnsiPalette::default_dark();
    let deadline = Instant::now() + limit;
    loop {
        terminal.pump(&palette);
        if done(terminal) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Defect 3. When the daemon drops this window's connection (here: another window attaches
/// the same session), the terminal displays a disconnect notice, marks itself disconnected, and
/// closing the disconnected tab does NOT kill the session the new window now owns.
#[test]
fn losing_the_daemon_connection_is_shown_to_the_user() {
    let (_tmp, home, folder) = scratch();
    let _daemon = daemon::in_process::InProcessDaemon::start(daemon::socket_path(&home)).unwrap();

    let mut terminal = persistent(&home, &folder, "/bin/sh");
    assert!(
        pump_until(&mut terminal, Duration::from_secs(5), |t| t
            .daemon_id()
            .is_some()),
        "the daemon session never started"
    );
    let id = terminal.daemon_id().unwrap();
    let before = terminal.screen_text();

    // Another window attaches the same session; the daemon disconnects this one.
    let stream = daemon::try_connect(&home).unwrap();
    let other = daemon::attach_via_socket(stream, id, 80, 24, 8, 16)
        .unwrap()
        .expect("the session is live");

    let noticed = pump_until(&mut terminal, Duration::from_secs(3), |t| {
        t.disconnected() && t.screen_text() != before
    });
    assert!(
        noticed,
        "the tab lost its connection, yet it neither reports disconnect nor shows a notice"
    );
    assert!(terminal.screen_text().contains("Disconnected"));

    // Closing the disconnected tab must NOT kill the session that `other` now owns.
    terminal.mark_kill_on_close();
    drop(terminal);
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        daemon::list_sessions(&home)
            .iter()
            .any(|s| s.id == id && s.exited.is_none()),
        "closing a disconnected tab killed the session owned by the new window"
    );

    daemon::kill_session(&home, id);
    drop(other);
}

/// Defect 4. A shell that cannot start (here: a program that does not exist) surfaces an error
/// in the terminal buffer, records `take_spawn_error`, and marks the terminal exited.
#[test]
fn a_shell_that_cannot_start_is_reported() {
    let (_tmp, home, folder) = scratch();
    let mut terminal = persistent(&home, &folder, "/nonexistent/tinyeditor-no-such-shell");
    let reported = pump_until(&mut terminal, Duration::from_secs(4), |t| {
        t.exited() && !t.screen_text().trim().is_empty()
    });
    assert!(
        reported,
        "the shell never started, yet the tab is blank and not marked exited"
    );
    let spawn_err = terminal.take_spawn_error();
    assert!(
        spawn_err
            .as_deref()
            .is_some_and(|e| e.contains("Could not start shell")),
        "expected spawn error message, got: {spawn_err:?}"
    );
}

/// Issue 10. In-process `Terminal::spawn` records the spawned child's `shell_pid()`.
#[test]
fn in_process_terminal_spawn_records_shell_pid() {
    let (_tmp, _home, folder) = scratch();
    let term = Terminal::spawn(
        &folder,
        Some((
            "/bin/sh".to_owned(),
            vec!["-c".to_owned(), "sleep 0.2".to_owned()],
        )),
        GRID,
        Arc::new(|| {}),
        500,
        None,
    )
    .unwrap();
    assert!(
        term.shell_pid().is_some_and(|pid| pid > 1),
        "in-process Terminal::spawn must expose shell_pid()"
    );
}

/// A program that reads nothing, a paste larger than every buffer on the way to it, then the
/// tab is closed. The kill once waited in the writer's queue behind the paste, which waited
/// on the daemon, which waited on the program: the shell outlived its tab for good.
#[cfg(unix)]
#[test]
fn closing_a_tab_kills_its_shell_while_its_input_is_stuck() {
    use std::os::unix::fs::PermissionsExt as _;

    let (_tmp, home, folder) = scratch();
    let _daemon = daemon::in_process::InProcessDaemon::start(daemon::socket_path(&home)).unwrap();
    let quiet = folder.join("quiet.sh");
    std::fs::write(
        &quiet,
        "#!/bin/sh\nstty raw -echo\ntouch ready\nexec sleep 600\n",
    )
    .unwrap();
    std::fs::set_permissions(&quiet, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut terminal = persistent(&home, &folder, &quiet.to_string_lossy());
    assert!(pump_until(&mut terminal, Duration::from_secs(10), |t| {
        t.daemon_id().is_some()
    }));
    let id = terminal.daemon_id().unwrap();
    // Raw mode first: the terminal then holds what is typed until the program reads it.
    let ready = folder.join("ready");
    assert!(pump_until(&mut terminal, Duration::from_secs(10), |_| {
        ready.exists()
    }));

    // The daemon takes the first paste and waits on the program with it; the pastes after
    // it then wait on the daemon, in the socket and in this window's queue.
    for _ in 0..4 {
        terminal.write("a line nobody reads\n".repeat(64 * 1024).into_bytes());
    }
    terminal.mark_kill_on_close();
    drop(terminal);

    let deadline = Instant::now() + Duration::from_secs(10);
    let alive = || {
        daemon::list_sessions(&home)
            .iter()
            .any(|session| session.id == id && session.exited.is_none())
    };
    while alive() {
        if Instant::now() >= deadline {
            daemon::kill_session(&home, id);
            panic!("the shell outlived its closed tab");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A paste larger than the terminal's kernel buffer, into a program that reads it all: every
/// byte arrives, in order.
#[cfg(unix)]
#[test]
fn a_paste_larger_than_the_terminal_buffer_arrives_whole() {
    use std::fmt::Write as _;
    use std::os::unix::fs::PermissionsExt as _;

    let (_tmp, home, folder) = scratch();
    let _daemon = daemon::in_process::InProcessDaemon::start(daemon::socket_path(&home)).unwrap();
    let (script, out) = (folder.join("keep.sh"), folder.join("out.txt"));
    std::fs::write(&script, "#!/bin/sh\nstty -echo\nexec cat > out.txt\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut terminal = persistent(&home, &folder, &script.to_string_lossy());
    assert!(pump_until(&mut terminal, Duration::from_secs(10), |t| {
        t.daemon_id().is_some()
    }));
    let id = terminal.daemon_id().unwrap();
    // The script has to reach `cat` first: until then the shell would read the lines.
    assert!(pump_until(&mut terminal, Duration::from_secs(10), |_| out.exists()));

    let mut pasted = String::new();
    for n in 0..40_000 {
        writeln!(pasted, "line {n:06} of the paste").unwrap();
    }
    terminal.write(pasted.clone().into_bytes());
    let arrived = pump_until(&mut terminal, Duration::from_secs(20), |_| {
        std::fs::metadata(&out).is_ok_and(|meta| meta.len() >= pasted.len() as u64)
    });
    let got = std::fs::read_to_string(&out).unwrap_or_default();
    daemon::kill_session(&home, id);
    assert!(
        arrived && got == pasted,
        "{} of {} bytes arrived",
        got.len(),
        pasted.len()
    );
}

#[test]
fn missing_saved_process_restores_output_without_starting_a_replacement() {
    let (_tmp, home, folder) = scratch();
    let marker = folder.join("unexpected-shell");
    let terminal = Terminal::spawn_persistent(
        &home,
        &folder,
        &folder,
        42,
        Some("previous output\r\n"),
        Some(("/usr/bin/touch".into(), vec![marker.display().to_string()])),
        GRID,
        Arc::new(|| {}),
        1000,
        None,
    )
    .unwrap();
    assert!(terminal.disconnected());
    assert!(terminal.shell_pid().is_none());
    assert!(terminal.screen_text().contains("previous output"));
    assert!(
        !marker.exists(),
        "restoring a dead session must never execute its program"
    );
    assert!(!daemon::socket_path(&home).exists());
}
