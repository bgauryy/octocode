//! Drive the chat pane through egui input and check requests against a real ACP subprocess.
use super::*;
use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use std::time::{Duration, Instant};

const AGENT: &str = r#"
import json,os,sys,time
model="small"
session="primary"
prompt_id=None
failed=False
listing=[dict(sessionId="primary",title="Initial chat"),dict(sessionId="saved",title="Release plan"),dict(sessionId="broken",title="Unavailable chat")]
def send(**obj):
    print(json.dumps(dict(jsonrpc="2.0",**obj)),flush=True)
def options():
    return [dict(id="kind",type="select",category="model",currentValue=model,options=[dict(value=x,name=x.title()) for x in ["small","large"]])]
def update(**fields):
    send(method="session/update",params=dict(sessionId=session,update=fields))
def answer(text):
    update(sessionUpdate="agent_message_chunk",content=dict(type="text",text=text))
def finish(reason="end_turn"):
    send(id=prompt_id,result=dict(stopReason=reason))
for line in sys.stdin:
    obj=json.loads(line)
    req=obj.get("id")
    method=obj.get("method")
    params=obj.get("params",{})
    if method=="initialize":
        send(id=req,result=dict(protocolVersion=1,agentCapabilities=dict(loadSession=True,sessionCapabilities=dict(list={}),_meta={"tinyeditor/sessionSearch":True})))
    elif method=="session/new":
        send(id=req,result=dict(sessionId=session,configOptions=options()))
    elif method=="session/list":
        send(id=req,result=dict(sessions=[dict(row,cwd=params["cwd"]) for row in listing]))
    elif method=="session/load":
        session=params["sessionId"]
        if session=="broken":
            send(id=req,error=dict(code=-32602,message="Saved chat unavailable"))
            continue
        answer("Loaded "+session)
        send(id=req,result=dict(configOptions=options()))
    elif method=="_tinyeditor/session/search":
        results=[dict(sessionId="saved",title="Release plan",snippet="The build matrix passed")] if params["query"]=="matrix" else []
        send(id=req,result=dict(results=results))
    elif method=="session/set_config_option":
        assert params["sessionId"]==session and params["configId"]=="kind"
        model=params["value"]
        send(id=req,result=dict(configOptions=options()))
    elif method=="session/prompt":
        prompt_id=req
        text=params["prompt"][0]["text"]
        if text=="hold":
            answer("Holding on "+model)
        elif text=="approve":
            send(id=77,method="session/request_permission",params=dict(sessionId=session,toolCall=dict(toolCallId="approval",title="Read status?"),options=[dict(optionId="yes",name="Allow once",kind="allow_once"),dict(optionId="no",name="Deny",kind="reject_once")]))
        elif text=="retry me" and not failed:
            failed=True
            send(id=req,error=dict(code=-32603,message="Temporary failure"))
        elif text=="close input":
            os.close(0)
            answer("Input closed")
            finish()
            time.sleep(60)
        else:
            answer("Got "+text)
            finish()
    elif method=="session/cancel":
        finish("cancelled")
    elif req==77 and "result" in obj:
        answer("Approval: "+obj["result"]["outcome"]["optionId"])
        finish()
"#;

fn fixture_app() -> (tempfile::TempDir, tempfile::TempDir, App, Pane) {
    let (home, root, mut app) = fixture();
    let peer = home.path().join("input-peer.py");
    std::fs::write(&peer, AGENT).unwrap();
    app.config.agent.mcp = false;
    for profile in app.config.agent.profiles.values_mut() {
        profile.program = Some("python3".into());
        profile.args = vec![peer.to_string_lossy().into_owned()];
    }
    app.sync_agent_profile();
    let pane = Pane::new(app.ctx.clone(), 460.0);
    (home, root, app, pane)
}

struct Pane {
    ctx: Context,
    bounds: Rect,
}

impl Pane {
    fn new(ctx: Context, width: f32) -> Self {
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        Self {
            ctx,
            bounds: Rect::from_min_size(Pos2::ZERO, vec2(width, 720.0)),
        }
    }

    fn frame(&self, app: &mut App, events: Vec<Event>) {
        self.ctx
            .run_ui(
                RawInput {
                    screen_rect: Some(self.bounds),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let width = ui.available_width();
                    tiny_ui::design::toolbar::row(ui, |ui| {
                        app.agent_panel_toolbar_buttons(ui, crate::agent::AgentTab::Chat, width);
                    });
                    app.agent_chat_body(ui);
                },
            )
            .drop_without_applying_deltas();
    }

    fn visible(&self, label: &str) -> Option<Rect> {
        crate::shell::smoke::button_rect(&self.ctx, label)
            .filter(|rect| self.bounds.contains_rect(*rect))
    }

    #[track_caller]
    fn click(&self, app: &mut App, label: &str) {
        self.frame(app, vec![]);
        self.frame(app, vec![]);
        let pos = self
            .visible(label)
            .unwrap_or_else(|| panic!("{label} missing from the chat pane"))
            .center();
        self.frame(app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(
                app,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }

    fn text(&self, app: &mut App, text: &str) {
        self.frame(app, vec![Event::Text(text.to_owned())]);
    }

    fn key(&self, app: &mut App, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(
                app,
                vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                }],
            );
        }
    }

    fn submit(&self, app: &mut App, text: &str) {
        self.click(app, "acp-input");
        self.text(app, text);
        self.click(app, "Send");
    }

    #[track_caller]
    fn wait(&self, app: &mut App, condition: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !condition(app) {
            assert!(
                Instant::now() < deadline,
                "agent did not reach expected state, phase: {:?}",
                app.agent.acp.phase
            );
            app.receive();
            self.frame(app, vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn saw(app: &App, expected: &str) -> bool {
    app.agent
        .acp
        .entries
        .iter()
        .any(|entry| matches!(entry, ChatEntry::Agent { text, .. } if text == expected))
}

#[test]
fn chat_pane_sends_queues_edits_cancels_resumes_and_retries_through_acp() {
    let (_home, _root, mut app, pane) = fixture_app();
    pane.submit(&mut app, "hold");
    pane.wait(&mut app, |app| saw(app, "Holding on small"));

    pane.click(&mut app, "acp-input");
    pane.text(&mut app, "first");
    pane.key(&mut app, Key::Enter, Modifiers::NONE);
    pane.submit(&mut app, "second");
    assert_eq!(app.agent.acp.queue.len(), 2);
    pane.click(&mut app, "Edit queued 0");
    assert_eq!(app.agent.acp.draft, "first");
    pane.click(&mut app, "Remove queued 0");
    assert!(app.agent.acp.queue.is_empty());
    pane.click(&mut app, "Send");
    pane.click(&mut app, "Stop");
    pane.wait(&mut app, |app| app.agent.acp.phase == AcpPhase::Idle);
    assert!(app.agent.acp.queue.is_held());
    assert!(!saw(&app, "Got first"));
    pane.click(&mut app, "Resume queue");
    pane.wait(&mut app, |app| {
        saw(app, "Got first") && app.agent.acp.phase == AcpPhase::Idle
    });

    pane.submit(&mut app, "retry me");
    pane.wait(&mut app, |app| {
        app.agent.acp.entries.iter().any(
            |entry| matches!(entry, ChatEntry::Note { text, .. } if text.contains("Temporary failure")),
        )
    });
    pane.click(&mut app, "Retry");
    pane.wait(&mut app, |app| saw(app, "Got retry me"));
}

#[test]
fn chat_pane_selects_models_and_profiles_and_answers_approvals() {
    let (_home, _root, mut app, pane) = fixture_app();
    for (prompt, option, reply) in [
        ("approve", "Allow once", "Approval: yes"),
        ("approve", "Deny", "Approval: no"),
    ] {
        pane.submit(&mut app, prompt);
        pane.wait(&mut app, |app| !app.agent.acp.pending.is_empty());
        pane.click(&mut app, &format!("acp-perm:{option}"));
        pane.wait(&mut app, |app| {
            saw(app, reply) && app.agent.acp.phase == AcpPhase::Idle
        });
        assert!(app.agent.acp.pending.is_empty());
    }
    pane.click(&mut app, "Session model");
    pane.click(&mut app, "Session model: large");
    pane.wait(&mut app, |app| {
        app.agent
            .acp
            .models
            .as_ref()
            .is_some_and(|model| model.current == "large")
    });
    pane.submit(&mut app, "hold");
    pane.wait(&mut app, |app| saw(app, "Holding on large"));
    pane.click(&mut app, "Stop");
    pane.wait(&mut app, |app| app.agent.acp.phase == AcpPhase::Idle);

    pane.click(&mut app, "acp-input");
    pane.text(&mut app, "alpha draft");
    pane.click(&mut app, "Chat profile");
    pane.click(&mut app, "profile:beta");
    assert_eq!(app.current_profile_name(), Some("beta"));
    assert!(app.agent.acp.draft.is_empty());
    pane.click(&mut app, "Chat profile");
    pane.click(&mut app, "profile:alpha");
    assert_eq!(app.agent.acp.draft, "alpha draft");
}

#[test]
fn chat_history_search_switch_archive_restore_and_return_to_a_parked_chat() {
    let (_home, _root, mut app, pane) = fixture_app();
    pane.submit(&mut app, "first topic");
    pane.wait(&mut app, |app| {
        app.agent.acp.sessions.len() == 3 && saw(app, "Got first topic")
    });
    let first = app.agent.acp.connection_id;
    pane.click(&mut app, "acp-input");
    pane.text(&mut app, "keep this draft");
    pane.click(&mut app, "Chat history");
    assert!(app.sessions_open(pane.bounds.width()));
    pane.click(&mut app, "Search sessions");
    pane.text(&mut app, "matrix");
    pane.wait(&mut app, |_| pane.visible("search-hit:saved").is_some());
    pane.click(&mut app, "search-hit:saved");
    pane.wait(&mut app, |app| {
        app.agent.acp.phase == AcpPhase::Idle && saw(app, "Loaded saved")
    });
    assert!(!app.sessions_open(pane.bounds.width()));

    pane.click(&mut app, "Chat history");
    pane.click(&mut app, "Search sessions");
    pane.key(&mut app, Key::A, Modifiers::COMMAND);
    pane.text(&mut app, "Release plan");
    pane.click(&mut app, "Archive session");
    pane.click(&mut app, "Archived sessions");
    assert!(pane.visible("session:Release plan").is_some());
    pane.click(&mut app, "Restore session");
    pane.click(&mut app, "Recent sessions");
    pane.click(&mut app, "session:Release plan");
    assert!(!app.sessions_open(pane.bounds.width()));

    pane.click(&mut app, "Chat history");
    pane.click(&mut app, "Search sessions");
    pane.key(&mut app, Key::A, Modifiers::COMMAND);
    pane.text(&mut app, "Initial chat");
    pane.click(&mut app, "session:Initial chat");
    assert_eq!(app.agent.acp.connection_id, first);
    assert_eq!(app.agent.acp.draft, "keep this draft");
    assert!(saw(&app, "Got first topic"));
}

#[test]
fn a_rejected_saved_chat_can_return_to_the_original_transcript_and_draft() {
    let (_home, _root, mut app, pane) = fixture_app();
    pane.submit(&mut app, "previous work");
    pane.wait(&mut app, |app| {
        app.agent.acp.sessions.len() == 3 && saw(app, "Got previous work")
    });
    let original = app.agent.acp.connection_id;
    pane.click(&mut app, "acp-input");
    pane.text(&mut app, "unsent draft");
    pane.click(&mut app, "Chat history");
    pane.click(&mut app, "session:Unavailable chat");
    pane.wait(&mut app, |app| {
        app.agent.acp.connection_id != original
            && app.agent.acp.phase == AcpPhase::Idle
            && app.agent.acp.entries.iter().any(
                |entry| matches!(entry, ChatEntry::Note { text, .. } if text.contains("Saved chat unavailable")),
            )
    });
    pane.click(&mut app, "Chat history");
    pane.click(&mut app, "session:Initial chat");
    assert_eq!(app.agent.acp.connection_id, original);
    assert_eq!(app.agent.acp.draft, "unsent draft");
    assert!(saw(&app, "Got previous work"));
}

#[test]
fn transport_write_failure_keeps_the_transcript_draft_and_model() {
    let (_home, _root, mut app, pane) = fixture_app();
    pane.submit(&mut app, "close input");
    pane.wait(&mut app, |app| {
        saw(app, "Input closed")
            && app.agent.acp.phase == AcpPhase::Idle
            && app.agent.acp.sessions.len() == 3
    });
    // The pipe writer notices the peer's closed input after its first failed write.
    pane.wait(&mut app, |app| {
        app.agent
            .acp
            .client
            .as_ref()
            .is_some_and(|client| client.cancel("primary").is_err())
    });
    // With no selected session, navigation reuses the existing transport.
    app.agent.acp.session_id = None;
    pane.click(&mut app, "acp-input");
    pane.text(&mut app, "keep this draft");
    pane.click(&mut app, "New Chat");
    assert_eq!(app.agent.acp.phase, AcpPhase::Idle);
    assert!(saw(&app, "Input closed"));
    assert_eq!(app.agent.acp.draft, "keep this draft");
    assert!(app.agent.acp.models.is_some());
    pane.click(&mut app, "Chat history");
    pane.click(&mut app, "session:Release plan");
    assert_eq!(app.agent.acp.phase, AcpPhase::Idle);
    assert_eq!(app.agent.acp.session_id, None);
    assert!(saw(&app, "Input closed"));
    assert_eq!(app.agent.acp.draft, "keep this draft");
}

#[test]
fn choosing_an_offline_model_connects_without_sending_a_draft() {
    let (_home, _root, mut app, pane) = fixture_app();
    app.agent.acp.draft = "Do not send me".into();
    app.agent.acp.models = Some(tiny_core::agent::acp::ModelOptions {
        config_id: "prior-model".into(),
        current: "cached-small".into(),
        choices: vec![
            ("cached-small".into(), "Cached small".into()),
            ("cached-large".into(), "Cached large".into()),
        ],
    });
    pane.click(&mut app, "Session model");
    assert!(app.agent.acp.client.is_none());
    pane.click(&mut app, "Session model: cached-large");
    pane.wait(&mut app, |_| pane.visible("Session model: large").is_some());
    assert_eq!(app.agent.acp.models.as_ref().unwrap().current, "small");
    assert_eq!(app.agent.acp.draft, "Do not send me");
    assert!(app.agent.acp.entries.is_empty());
}
