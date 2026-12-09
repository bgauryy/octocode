use super::*;
use std::sync::{Arc, mpsc};
use std::time::Duration;

#[test]
fn launch_and_attach_configure_breakpoints_step_and_inspect_variables() {
    for attach in [false, true] {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let fixture = root.join("../tiny-lsp/src/dap/fixture.py");
        let command = tiny_core::lsp::join_command(&["python3", fixture.to_str().unwrap()]);
        let (wake, ready) = mpsc::channel();
        let session = Session::start(
            &command,
            root,
            true,
            Arc::new(move || {
                let _ = wake.send(());
            }),
        )
        .unwrap();
        let mut debug = Debugger {
            session: Some(session),
            attach,
            arguments: "{}".into(),
            ..Debugger::default()
        };
        debug
            .breakpoints
            .insert(PathBuf::from("example.py"), BTreeSet::from([2]));
        debug.request("initialize", &json!({"adapterID":"test"}));
        let wait = |debug: &mut Debugger| {
            while debug.variables.is_empty() {
                ready
                    .recv_timeout(Duration::from_secs(10))
                    .expect("adapter progress");
                debug.poll();
                assert!(debug.session.is_some(), "{}", debug.status);
            }
        };
        wait(&mut debug);
        assert_eq!(debug.variables[0]["value"], "42");
        assert_eq!(debug.frames[0]["id"], 7);
        for command in ["next", "stepIn", "stepOut"] {
            debug.request(command, &json!({"threadId":1}));
            debug.invalidate();
            wait(&mut debug);
            assert_eq!(debug.thread, Some(1));
        }
        debug.request("disconnect", &json!({}));
        while debug.session.is_some() {
            ready.recv_timeout(Duration::from_secs(10)).unwrap();
            debug.poll();
        }
        assert!(debug.frames.is_empty());
    }
}

#[test]
fn late_variables_cannot_repopulate_after_resume_or_frame_change() {
    let mut debug = Debugger::default();
    debug.pending.insert(4, ("variables".into(), debug.epoch));
    debug.invalidate();
    debug.message(&json!({"type":"response","request_seq":4,"success":true,
        "body":{"variables":[{"name":"stale"}]}}));
    assert!(debug.variables.is_empty());
    assert!(debug.pending.is_empty());
}

/// Run explicitly with `TINYEDITOR_TEST_DEBUGPY` pointing at an isolated Python with debugpy.
#[test]
#[ignore = "requires an installed external debugpy adapter"]
fn real_debugpy_launch_breakpoint_step_and_locals() {
    let python = std::env::var("TINYEDITOR_TEST_DEBUGPY").expect("isolated debugpy Python");
    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../.octocode/tmp/tiny-leftovers");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let source = dir.path().join("sample.py");
    std::fs::write(&source, "answer = 41\nanswer += 1\nprint(answer)\n").unwrap();
    let (wake, ready) = mpsc::channel();
    let session = Session::start(
        &tiny_core::lsp::join_command(&[python.as_str(), "-m", "debugpy.adapter"]),
        dir.path().to_owned(),
        true,
        Arc::new(move || {
            let _ = wake.send(());
        }),
    )
    .unwrap();
    let mut debug = Debugger {
        session: Some(session),
        arguments: json!({"program":source,
        "console":"internalConsole", "justMyCode":true})
        .to_string(),
        ..Debugger::default()
    };
    debug.breakpoints.insert(source, BTreeSet::from([2]));
    debug.request("initialize", &json!({"adapterID":"debugpy", "pathFormat":"path", "linesStartAt1":true, "columnsStartAt1":true}));
    let wait = |debug: &mut Debugger, expected: &str| {
        while !debug
            .variables
            .iter()
            .any(|v| v["name"] == "answer" && v["value"] == expected)
        {
            ready
                .recv_timeout(Duration::from_secs(20))
                .expect("debugpy progress");
            debug.poll();
            assert!(debug.session.is_some(), "{}", debug.status);
        }
    };
    wait(&mut debug, "41");
    debug.request("next", &json!({"threadId":debug.thread}));
    debug.invalidate();
    wait(&mut debug, "42");
}
