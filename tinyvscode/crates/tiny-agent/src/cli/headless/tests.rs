use super::*;
use serde_json::json;
use std::{sync::Arc, time::Duration};

#[test]
fn prompts_are_single_arguments_and_resume_is_explicit() {
    let prompt = "--help ; $(touch should-not-exist)\n🦀";
    for provider in Provider::ALL {
        let args = provider.args(prompt, Some("session-a"));
        // Last, whole, once: a bare argument after `--` or `-p`.
        if provider.prompt_on_stdin() {
            // On standard input, never among the arguments.
            assert!(!args.iter().any(|arg| arg.contains(prompt)), "{provider:?}");
        } else {
            assert_eq!(args.last().unwrap(), prompt);
            assert_eq!(args.iter().filter(|arg| arg.contains(prompt)).count(), 1);
        }
        assert!(args.iter().any(|arg| arg == "session-a"));
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("skip-permissions") || arg == "--force")
        );
    }
}

#[test]
fn each_vendor_stream_yields_text_and_an_explicit_session() {
    for row in [
        json!({"type":"assistant","session_id":"a","message":{"content":[{"type":"text","text":"hello"}]}}),
        json!({"type":"item.completed","thread_id":"a","item":{"type":"agent_message","text":"hello"}}),
        json!({"event":"step_update","conversation_id":"a","step_update":{"step_type":"agent_response","text_delta":"hello"}}),
    ] {
        let events = output::decode(&row.to_string());
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Session(id) if id == "a"))
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Text(text) if text == "hello"))
        );
    }
}

/// A CLI that fails on stderr alone (Cursor's sign-in, Codex outside a repository) has its
/// last stderr line shown as the reason.
#[cfg(unix)]
#[test]
fn a_failure_told_only_on_stderr_is_the_turns_reason() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let program = home.path().join("fake-cursor");
    std::fs::write(
        &program,
        "#!/bin/sh\necho 'starting' >&2\necho 'Error: Authentication required.' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let request = Request {
        provider: Provider::Cursor,
        program,
        root: home.path().into(),
        prompt: "hi".into(),
        session: None,
        extra_args: Vec::new(),
        env: Vec::new(),
        launcher: std::env::current_exe().unwrap(),
        socket: None,
        home: home.path().into(),
        servers: Vec::new(),
        access: tiny_config::CliAccess::Own,
        auth: tiny_config::CliAuth::Subscription,
        key_ref: None,
    };
    let run = start(request, Arc::new(|| {})).unwrap();
    let mut reason = None;
    loop {
        match run.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Error(text) => reason = Some(text),
            Event::Finished { success, .. } => {
                assert!(!success);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(reason.as_deref(), Some("Error: Authentication required."));
}

#[test]
fn real_processes_keep_output_separate_and_cancel_reaps_the_child() {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/cli-chat");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let peer = dir.path().join("peer.py");
    std::fs::write(&peer, r"
import json,sys,time
prompt=sys.argv[-1]
print(json.dumps(dict(type='assistant',session_id=prompt,message=dict(content=[dict(type='text',text=prompt)]))),flush=True)
if prompt=='hold': time.sleep(60)
").unwrap();
    let launch = |prompt: &str| {
        start(
            Request {
                provider: Provider::Claude,
                program: "python3".into(),
                root: dir.path().into(),
                prompt: prompt.into(),
                session: None,
                extra_args: vec![peer.to_string_lossy().into_owned()],
                env: vec![],
                launcher: "unused".into(),
                socket: None,
                home: dir.path().into(),
                servers: vec![],
                access: tiny_config::CliAccess::Own,
                auth: tiny_config::CliAuth::Subscription,
                key_ref: None,
            },
            Arc::new(|| {}),
        )
        .unwrap()
    };
    let a = launch("hold");
    let b = launch("other 🦀");
    let mut text = String::new();
    loop {
        match b.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Text(chunk) => text.push_str(&chunk),
            Event::Finished { success, cancelled } => {
                assert!(success && !cancelled);
                break;
            }
            Event::Error(error) => panic!("{error}"),
            _ => {}
        }
    }
    assert_eq!(text, "other 🦀");
    a.cancel();
    loop {
        if let Event::Finished { cancelled, .. } =
            a.events.recv_timeout(Duration::from_secs(10)).unwrap()
        {
            assert!(cancelled);
            break;
        }
    }
}

#[test]
fn partial_text_is_not_duplicated_by_the_final_assistant_snapshot() {
    let mut decoder = output::Decoder::default();
    let mut text = String::new();
    for row in [
        json!({"type":"stream_event","event":{"delta":{"type":"text_delta","text":"hello 🦀"}}}),
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"hello 🦀"}]}}),
        json!({"type":"assistant","message":{"content":[{"type":"text","text":" next"}]}}),
    ] {
        for event in decoder.line(&row.to_string()) {
            if let Event::Text(chunk) = event {
                text.push_str(&chunk);
            }
        }
    }
    // The snapshot of the streamed message adds nothing; the next message is a new paragraph.
    assert_eq!(text, "hello 🦀\n\nnext");
}

#[test]
fn launch_overlays_include_editor_and_skills_without_rewriting_workspace_settings() {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/cli-chat");
    std::fs::create_dir_all(&base).unwrap();
    let home = tempfile::tempdir_in(base).unwrap();
    for provider in Provider::ALL {
        let request = Request {
            provider,
            program: provider.executable().into(),
            root: home.path().into(),
            prompt: "inspect".into(),
            session: None,
            extra_args: vec![],
            env: vec![],
            launcher: "/path with space/tinyeditor".into(),
            socket: Some("/private/socket".into()),
            home: home.path().into(),
            servers: vec![],
            access: tiny_config::CliAccess::Own,
            auth: tiny_config::CliAuth::Subscription,
            key_ref: None,
        };
        let mut command = std::process::Command::new(&request.program);
        let overlay = config::configure(&request, &mut command).unwrap();
        let args: Vec<_> = command
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        match provider {
            Provider::Claude | Provider::Codex => {
                assert!(args.iter().any(|arg| arg.contains("tinyeditor-skills")));
                assert!(args.iter().any(|arg| arg.contains("--workspace-skills")));
            }
            Provider::Cursor => {
                let path = overlay.as_ref().unwrap().path();
                let value: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(path.join("mcp.json")).unwrap()).unwrap();
                assert_eq!(
                    value["mcpServers"]["tinyeditor-skills"]["args"],
                    json!(["--workspace-skills"])
                );
                assert_eq!(args[0], "--plugin-dir");
            }
            Provider::Antigravity => assert!(args.is_empty()),
            Provider::OpenCode => {
                let overlay = command
                    .get_envs()
                    .find(|(key, _)| *key == "OPENCODE_CONFIG_CONTENT")
                    .and_then(|(_, value)| value)
                    .map(|value| {
                        serde_json::from_str::<serde_json::Value>(&value.to_string_lossy()).unwrap()
                    })
                    .unwrap();
                assert_eq!(overlay["mcp"]["tinyeditor-skills"]["type"], "local");
                assert!(args.is_empty());
            }
        }
        assert!(!home.path().join(".agents").exists());
        assert!(!home.path().join(".cursor").exists());
    }
}

/// A CLI that stops to ask a yes/no question (a sign-in consent) can never be
/// answered here: the turn ends at once with the question as its reason, not after a wait.
#[cfg(unix)]
#[test]
fn a_cli_waiting_for_an_answer_ends_the_turn_with_the_question() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let program = home.path().join("fake-cli");
    std::fs::write(
        &program,
        "#!/bin/sh\nprintf '\\nOpening authentication page in your browser. Do you want to continue? [Y/n]: '\nsleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let request = Request {
        provider: Provider::Cursor,
        program,
        root: home.path().into(),
        prompt: "hi".into(),
        session: None,
        extra_args: Vec::new(),
        env: Vec::new(),
        launcher: std::env::current_exe().unwrap(),
        socket: None,
        home: home.path().into(),
        servers: Vec::new(),
        access: tiny_config::CliAccess::Own,
        auth: tiny_config::CliAuth::Subscription,
        key_ref: None,
    };
    let started = std::time::Instant::now();
    let run = start(request, Arc::new(|| {})).unwrap();
    let mut reason = None;
    loop {
        match run.events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::Error(text) => reason = reason.or(Some(text)),
            Event::Finished { success, cancelled } => {
                assert!(!success && !cancelled);
                break;
            }
            _ => {}
        }
    }
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    let reason = reason.unwrap();
    assert!(
        reason.contains("Do you want to continue? [Y/n]"),
        "{reason}"
    );
}

/// `OpenCode`'s access flag and the person's own arguments are options of `run`, so `run`
/// comes first; the prompt is not among the arguments.
#[test]
fn opencode_launches_run_first_then_its_options() {
    let provider = Provider::OpenCode;
    let mut argv: Vec<String> = provider
        .subcommand()
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    argv.extend(provider.access_args(tiny_config::CliAccess::Full, &[]));
    argv.extend(["-m".to_owned(), "opencode/model".to_owned()]);
    argv.extend(provider.args("hello", Some("ses_1")));
    assert_eq!(
        argv,
        [
            "run",
            "--auto",
            "-m",
            "opencode/model",
            "--format",
            "json",
            "--standalone",
            "--session",
            "ses_1"
        ]
    );
}
