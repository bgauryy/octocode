use super::*;
use crate::agent::acp::{AcpPhase, ChatEntry};
use crate::agent::chat_tabs::Place;
use tiny_core::config::AuthKind;

fn fixture() -> (tempfile::TempDir, tempfile::TempDir, App) {
    let home = tempfile::tempdir().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), repo.path().into(), true);
    for id in ["alpha", "beta"] {
        app.config.agent.profiles.insert(
            id.into(),
            AgentProfile {
                kind: AgentKind::Acp,
                program: Some("fixture-agent".into()),
                auth: AuthKind::External,
                ..AgentProfile::default()
            },
        );
    }
    app.config.agent.default_profile = Some("alpha".into());
    app.sync_agent_profile();
    (home, repo, app)
}

#[test]
fn switching_between_api_profiles_continues_the_open_chat() {
    let (_home, _repo, mut app) = fixture();
    for profile in app.config.agent.profiles.values_mut() {
        profile.kind = AgentKind::Api;
    }
    app.sync_agent_profile();
    app.agent.acp.phase = AcpPhase::Idle;
    app.agent.acp.session_id = Some("direct-7".into());
    app.select_agent_profile("beta".into());
    let store = app.store.as_ref().unwrap();
    assert_eq!(
        store.choice(&app.agent_session_key()).unwrap().as_deref(),
        Some("direct-7")
    );
    assert!(app.agent.acp.session_id.is_none());

    // A busy chat stays with its profile.
    app.agent.acp.phase = AcpPhase::Busy;
    app.agent.acp.session_id = Some("direct-8".into());
    app.select_agent_profile("alpha".into());
    let store = app.store.as_ref().unwrap();
    assert_ne!(
        store.choice(&app.agent_session_key()).unwrap().as_deref(),
        Some("direct-8")
    );
}

#[test]
fn switching_chats_retains_the_draft_and_routes_late_events_to_the_origin() {
    let (_home, _repo, mut app) = fixture();
    let token = app.agent.connections.next_generation();
    app.agent.acp.connection_id = token;
    app.agent.acp.draft = "private draft".into();
    app.agent.acp.session_id = Some("remote-1".into());
    app.select_agent_profile("beta".into());
    assert!(app.agent.acp.draft.is_empty());
    assert!(app.agent.acp.client.is_none());
    app.agent.acp.session_id = Some("remote-1".into());
    app.route_acp_event(
        token,
        AcpEvent::AgentChunk {
            session_id: "remote-1".into(),
            text: "private answer".into(),
        },
    );
    assert!(app.agent.acp.entries.is_empty());
    app.select_agent_profile("alpha".into());
    app.drain_worktree_acp_events();
    assert_eq!(app.agent.acp.draft, "private draft");
    assert!(
        matches!(app.agent.acp.entries.as_slice(),[ChatEntry::Agent{text,..}] if text=="private answer")
    );
    assert!(app.agent.acp.client.is_none());
}

#[test]
fn handshake_preserves_unsent_text_and_stale_session_updates_are_ignored() {
    let (_home, _repo, mut app) = fixture();
    app.agent.acp.draft = "not sent".into();
    app.on_acp_event(AcpEvent::SessionReady {
        session_id: "active".into(),
    });
    app.on_acp_event(AcpEvent::UserChunk {
        session_id: "earlier".into(),
        text: "late".into(),
    });
    assert_eq!(app.agent.acp.draft, "not sent");
    assert!(app.agent.acp.entries.is_empty());
    assert_eq!(app.agent.acp.phase, AcpPhase::Idle);
}

/// A chat parked in `namespace` under a fresh generation, with a transcript when `said`.
fn park(app: &mut App, namespace: String, session: &str, said: bool) -> u64 {
    let generation = app.agent.connections.next_generation();
    let mut chat = AcpSession::default();
    chat.connection_id = generation;
    chat.session_id = Some(session.into());
    if said {
        chat.entries.push(ChatEntry::User(session.into()));
    }
    app.agent
        .connections
        .parked_chats
        .insert((namespace, generation), chat);
    generation
}

#[test]
fn a_parked_chat_without_connection_or_transcript_is_never_listed() {
    let (_home, _repo, mut app) = fixture();
    let namespace = app.agent_session_key();
    park(&mut app, namespace, "ghost", false);
    assert!(app.open_chat_choices().is_empty());
}

#[test]
fn leaving_an_empty_unconnected_chat_drops_it_instead_of_parking_a_ghost() {
    let (_home, _repo, mut app) = fixture();
    let namespace = app.agent_session_key();
    let target = park(&mut app, namespace, "kept", true);
    app.restore_parallel_chat(target);
    assert_eq!(app.agent.acp.connection_id, target);
    assert!(app.agent.connections.parked_chats.is_empty());
    assert!(app.open_chat_choices().is_empty());
}

#[test]
fn restoring_never_overwrites_an_occupied_parked_place() {
    let (_home, _repo, mut app) = fixture();
    let namespace = app.agent_session_key();
    let occupant = park(&mut app, namespace.clone(), "occupant", true);
    let target = park(&mut app, namespace.clone(), "target", true);
    app.agent.acp.connection_id = occupant;
    app.agent.acp.entries.push(ChatEntry::User("shown".into()));
    app.restore_parallel_chat(target);
    assert_eq!(
        app.agent.acp.connection_id, occupant,
        "the shown chat stays"
    );
    let parked = &app.agent.connections.parked_chats;
    assert_eq!(parked.len(), 2);
    assert_eq!(
        parked[&(namespace.clone(), occupant)].session_id.as_deref(),
        Some("occupant")
    );
    assert!(parked.contains_key(&(namespace, target)));
}

#[test]
fn opening_a_session_another_profile_holds_shows_that_chat_without_a_second_connection() {
    let (_home, _repo, mut app) = fixture();
    app.agent.acp.session_id = Some("alpha-chat".into());
    app.agent.acp.phase = AcpPhase::Idle;
    let beta = history_key(profile_key(&app.config, Some("beta")).as_deref(), &app.root);
    let target = park(&mut app, beta, "beta-chat", true);
    app.switch_acp_session("beta-chat");
    assert_eq!(app.current_profile_name(), Some("beta"));
    assert_eq!(app.agent.acp.connection_id, target);
    assert_eq!(app.agent.acp.session_id.as_deref(), Some("beta-chat"));
    assert!(app.agent.acp.client.is_none(), "nothing was launched");
}

#[test]
fn a_blocked_profile_switch_reports_false_and_keeps_the_selection() {
    let (_home, _repo, mut app) = fixture();
    app.agent.connections.drawing_dock = true;
    assert!(!app.open_profile_chat("beta", None));
    app.agent.connections.drawing_dock = false;
    assert_eq!(app.current_profile_name(), Some("alpha"));
}

#[test]
fn the_tab_row_lists_the_shown_and_parked_chats_and_a_click_switches_tabs() {
    let (_home, _repo, mut app) = fixture();
    let namespace = app.agent_session_key();
    let first = park(&mut app, namespace.clone(), "first", true);
    let shown = app.agent.connections.next_generation();
    app.agent.acp.connection_id = shown;
    app.agent.acp.entries.push(ChatEntry::User("shown".into()));
    let order = |app: &App| -> Vec<_> {
        app.chat_tabs()
            .iter()
            .map(|tab| (tab.generation, tab.shown))
            .collect()
    };
    assert_eq!(order(&app), [(first, false), (shown, true)]);
    app.restore_parallel_chat(first);
    assert_eq!(
        order(&app),
        [(first, true), (shown, false)],
        "same tabs, new selection"
    );
    app.agent.connections.drawing_dock = true;
    assert!(
        app.chat_tabs().is_empty(),
        "the split dock does not switch chats"
    );
}

#[test]
fn closing_a_tab_drops_an_idle_chat_and_refuses_a_working_one() {
    let (_home, _repo, mut app) = fixture();
    let namespace = app.agent_session_key();
    let idle = park(&mut app, namespace.clone(), "idle", true);
    let busy = park(&mut app, namespace.clone(), "busy", true);
    let parked = |app: &App, generation| {
        app.agent
            .connections
            .parked_chats
            .contains_key(&(app.agent_session_key(), generation))
    };
    app.agent
        .connections
        .parked_chats
        .get_mut(&(namespace, busy))
        .unwrap()
        .phase = AcpPhase::Busy;
    app.close_chat_tab(busy);
    assert!(parked(&app, busy));
    assert!(app.chat_tabs().iter().any(|tab| tab.working));
    app.close_chat_tab(idle);
    assert!(!parked(&app, idle));
}

#[test]
fn closing_the_shown_tab_shows_its_neighbour() {
    let (_home, _repo, mut app) = fixture();
    let namespace = app.agent_session_key();
    let before = park(&mut app, namespace, "before", true);
    let shown = app.agent.connections.next_generation();
    app.agent.acp.connection_id = shown;
    app.agent.acp.entries.push(ChatEntry::User("shown".into()));
    app.close_chat_tab(shown);
    assert_eq!(app.agent.acp.connection_id, before);
    let tabs = app.chat_tabs();
    assert_eq!(tabs.len(), 1);
    assert!(tabs[0].shown);
}

/// Each tab keeps its own agent: a chat of another profile is a tab, and a click brings
/// that profile back with its own conversation, never the one carried from the tab left.
#[test]
fn tabs_span_agents_and_a_click_shows_that_agent_with_its_own_chat() {
    let (_home, _repo, mut app) = fixture();
    for profile in app.config.agent.profiles.values_mut() {
        profile.kind = AgentKind::Api;
    }
    app.sync_agent_profile();
    let chat = |app: &mut App, session: &str| {
        let generation = app.agent.connections.next_generation();
        app.agent.acp.connection_id = generation;
        app.agent.acp.phase = AcpPhase::Idle;
        app.agent.acp.session_id = Some(session.into());
        app.agent.acp.entries.push(ChatEntry::User(session.into()));
        generation
    };
    let alpha = chat(&mut app, "alpha-1");
    app.show_agent_profile("beta".into());
    let beta = chat(&mut app, "beta-1");
    let places = |app: &App| -> Vec<_> {
        app.chat_tabs()
            .into_iter()
            .map(|tab| (tab.generation, tab.shown, tab.place))
            .collect()
    };
    assert_eq!(
        places(&app),
        [
            (alpha, false, Place::Main("alpha".into())),
            (beta, true, Place::Here)
        ]
    );
    let tabs = app.chat_tabs();
    assert!(tabs[0].agent.contains("alpha") && tabs[1].agent.contains("beta"));
    assert!(app.show_chat_tab(&tabs[0]));
    assert_eq!(app.current_profile_name(), Some("alpha"));
    assert_eq!(app.agent.acp.session_id.as_deref(), Some("alpha-1"));
    assert_eq!(
        places(&app),
        [
            (alpha, true, Place::Here),
            (beta, false, Place::Main("beta".into()))
        ]
    );
    app.close_chat_tab(beta);
    assert_eq!(places(&app), [(alpha, true, Place::Here)]);
}

#[test]
fn closing_the_shown_tab_hands_the_screen_to_another_agents_chat() {
    let (_home, _repo, mut app) = fixture();
    let alpha = app.agent.connections.next_generation();
    app.agent.acp.connection_id = alpha;
    app.agent.acp.entries.push(ChatEntry::User("alpha".into()));
    app.show_agent_profile("beta".into());
    let beta = app.agent.connections.next_generation();
    app.agent.acp.connection_id = beta;
    app.agent.acp.entries.push(ChatEntry::User("beta".into()));
    app.close_chat_tab(beta);
    assert_eq!(app.current_profile_name(), Some("alpha"));
    assert_eq!(app.agent.acp.connection_id, alpha);
    assert_eq!(app.chat_tabs().len(), 1, "the closed chat is gone");
}

#[test]
fn a_new_chat_offers_every_chat_agent_the_one_on_show_first() {
    let (_home, _repo, mut app) = fixture();
    app.show_agent_profile("beta".into());
    let names: Vec<_> = app
        .new_chat_agents()
        .into_iter()
        .map(|(name, _, enabled)| (name, enabled))
        .collect();
    assert_eq!(names, [("beta".into(), true), ("alpha".into(), true)]);
}

#[cfg(unix)]
mod split;

#[cfg(unix)]
mod parallel;

#[cfg(unix)]
mod chat_input;

#[cfg(unix)]
mod background;

#[cfg(unix)]
mod background_more;

#[cfg(unix)]
mod background_queue;
