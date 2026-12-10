//! Servers that misbehave: garbage on the wire, a full input, floods, a missing program.
#![cfg_attr(
    not(unix),
    allow(unused_imports, reason = "most robustness tests need Unix processes")
)]

use std::sync::mpsc::channel;
use std::time::Instant;

use super::{DEAF_SERVER, FLOODING_SERVER, SERVER, answer_of, python};
use crate::client::reader::STOPPED;
use crate::client::{OnDiagnostics, REQUEST_TIMEOUT, Server, quote_word, split_command};
use crate::features::Position;
use crate::test_dir::TestDir;
use crate::{detect, process};

#[test]
fn a_server_that_sends_garbage_keeps_talking_or_counts_as_exited() {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return;
    };
    let dir = TestDir::new("garbage");
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), SERVER).unwrap();
    let mut server = Server::start(
        &format!("{python} server.py"),
        &root,
        Box::new(|_, _, _| {}),
    )
    .unwrap();
    let file = root.join("a.rs");
    let hover = |server: &mut Server, line| {
        answer_of(|sent| {
            server
                .hover(&file, Position { line, character: 0 }, move |answer| {
                    let _ = sent.send(answer.map(|hover| hover.map(|hover| hover.markdown)));
                })
                .unwrap();
        })
    };
    // A body that is not JSON is skipped; the answer after it still arrives.
    let after_garbage = hover(&mut server, 7).unwrap();
    assert!(after_garbage.is_some_and(|markdown| markdown.contains("fn f()")));
    assert!(!server.has_exited());

    // A message without a length loses the framing: the reader stops, the waiting
    // request hears it, and the server counts as exited although its process runs on.
    let lost = hover(&mut server, 11);
    assert_eq!(lost.map_err(|err| err.to_string()), Err(STOPPED.to_owned()));
    assert!(server.has_exited());
    assert!(server.hover(&file, Position::default(), |_| {}).is_err());
    assert!(server.definition(&file, 1, 1).is_err());
}

/// Dropping a server whose input is full returns: the polite `shutdown` and `exit` never
/// wait for the input, and the process group is stopped after the deadline regardless.
#[test]
fn dropping_a_server_with_a_full_input_does_not_hang() {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return;
    };
    let dir = TestDir::new("deaf");
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), DEAF_SERVER).unwrap();
    let (flooded, replies_queued) = channel();
    let server = Server::start(
        &format!("{python} server.py"),
        &root,
        Box::new(move |_, _, _| {
            let _ = flooded.send(());
        }),
    )
    .unwrap();
    // Every request is read and its reply queued; the input is full well before that.
    replies_queued.recv_timeout(REQUEST_TIMEOUT).unwrap();
    let (dropped, done) = channel();
    std::thread::spawn(move || {
        drop(server);
        let _ = dropped.send(());
    });
    assert_eq!(
        done.recv_timeout(REQUEST_TIMEOUT),
        Ok(()),
        "Drop waited for a full input"
    );
}

/// The reader never waits for the input while the caller writes a large message: a
/// server that asks something mid-message and then floods its output still gets the
/// whole message, and the client keeps working.
#[test]
fn a_server_request_during_a_large_write_does_not_deadlock() {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return;
    };
    let dir = TestDir::new("flood");
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), FLOODING_SERVER).unwrap();
    let mut server = Server::start(
        &format!("{python} server.py"),
        &root,
        Box::new(|_, _, _| {}),
    )
    .unwrap();
    let file = root.join("big.rs");
    let (opened, done) = channel();
    let writer = std::thread::spawn(move || {
        // Four times what a pipe holds on any platform this runs on, many times over.
        let opened_ok = server.open(&file, "rust", &"x".repeat(4 << 20)).is_ok();
        let _ = opened.send(opened_ok);
        (server, file)
    });
    assert_eq!(
        done.recv_timeout(REQUEST_TIMEOUT),
        Ok(true),
        "the open never finished: the reader waited for the input the writer held"
    );
    let (mut server, file) = writer.join().unwrap();
    let hover = answer_of(|sent| {
        server
            .hover(&file, Position::default(), move |answer| {
                let _ = sent.send(answer.unwrap().map(|hover| hover.markdown));
            })
            .unwrap();
    });
    assert_eq!(hover.as_deref(), Some("still talking"));
}

#[test]
fn a_program_that_is_not_a_server_is_reported() {
    let dir = tempfile::TempDir::new().unwrap();
    let err = Server::start(
        "no-such-language-server --stdio",
        dir.path(),
        Box::new(|_, _, _| {}),
    )
    .err()
    .unwrap();
    assert!(
        format!("{err:#}").contains("no-such-language-server"),
        "{err:#}"
    );
    assert!(Server::start("  ", dir.path(), Box::new(|_, _, _| {})).is_err());
    // A program that exits without answering: the reader sees the end of its output.
    if cfg!(unix) {
        let err = Server::start("true", dir.path(), Box::new(|_, _, _| {}))
            .err()
            .unwrap();
        assert!(format!("{err:#}").contains("did not start"), "{err:#}");
    }
}

#[cfg(unix)]
#[test]
fn a_server_whose_path_has_a_space_starts() {
    use std::os::unix::fs::PermissionsExt;

    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return;
    };
    let dir = TestDir::new("space");
    let root = dir.path().to_path_buf();
    let servers = root.join("my servers");
    std::fs::create_dir_all(&servers).unwrap();
    std::fs::write(servers.join("server.py"), SERVER).unwrap();
    // The launcher checks the environment a gem install's `env GEM_PATH=…` prefix sets.
    let launcher = servers.join("fake ls");
    std::fs::write(
        &launcher,
        format!(
            "#!/bin/sh\n[ \"$GEM_PATH\" = \"{0}\" ] || exit 7\nexec {python} \"$(dirname \"$0\")/server.py\" \"$@\"\n",
            servers.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    let found = detect::Found {
        path: launcher.clone(),
        args: vec!["--stdio".to_owned()],
        env: vec![(
            "GEM_PATH".to_owned(),
            servers.to_string_lossy().into_owned(),
        )],
        how: detect::How::ServerHome,
    };
    let line = found.command_line();
    assert_eq!(
        split_command(&line).unwrap(),
        [
            "env",
            &format!("GEM_PATH={}", servers.display()),
            &launcher.to_string_lossy(),
            "--stdio"
        ]
    );

    let (reported, reports) = channel();
    let on_diagnostics: OnDiagnostics = Box::new(move |path, _version, diagnostics| {
        let _ = reported.send((path, diagnostics));
    });
    let mut server = Server::start(&line, &root, on_diagnostics).unwrap();
    let file = root.join("a.rs");
    server.open(&file, "rust", "x").unwrap();
    let (path, diagnostics) = reports.recv_timeout(REQUEST_TIMEOUT).unwrap();
    assert_eq!((path, diagnostics.len()), (file, 2));
}

#[cfg(unix)]
#[test]
fn dropping_a_server_kills_its_child_processes() {
    use std::os::unix::fs::PermissionsExt;

    let Some(python) = python() else {
        return;
    };
    let dir = TestDir::new("group");
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), SERVER).unwrap();
    let pid_file = root.join("sleep.pid");
    let launcher = root.join("wrap.sh");
    std::fs::write(
        &launcher,
        format!(
            "#!/bin/sh\nsleep 60 &\necho $! > '{}'\nexec {python} '{}'\n",
            pid_file.display(),
            root.join("server.py").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();

    let server = Server::start(
        &quote_word(&launcher.to_string_lossy()),
        &root,
        Box::new(|_, _, _| {}),
    )
    .unwrap();
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    while !pid_file.is_file() && Instant::now() < deadline {
        std::thread::sleep(process::POLL);
    }
    let sleeper: i32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    drop(server);

    let deadline = Instant::now() + REQUEST_TIMEOUT;
    while process::alive(sleeper) && Instant::now() < deadline {
        std::thread::sleep(process::POLL);
    }
    assert!(
        !process::alive(sleeper),
        "the server's background child survived Drop"
    );
}
