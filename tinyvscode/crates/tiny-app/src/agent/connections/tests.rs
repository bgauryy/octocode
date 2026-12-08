use super::*;
use crate::agent::acp::{AcpPhase, ChatEntry};
use tiny_config::AuthKind;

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

#[test]
fn connector_arguments_carry_only_metadata_and_explicit_profile_grants() {
    let mut spec = McpServerSpec {
        command: "example".into(),
        ..McpServerSpec::default()
    };
    spec.env
        .insert("FIXTURE_KEY".into(), "sensitive-fixture".into());
    let mut profile = AgentProfile::default();
    assert!(!granted(Some(&profile), "service", &spec));
    spec.enabled = Some(true);
    assert!(!granted(Some(&profile), "service", &spec));
    profile.mcp_servers.push("service".into());
    assert!(granted(Some(&profile), "service", &spec));
    let connector = server_connector(
        Path::new("/tinyeditor"),
        Path::new("/home"),
        "service",
        &spec,
    );
    assert!(connector.env.is_empty());
    assert!(
        !connector
            .args
            .iter()
            .any(|a| a.contains("sensitive-fixture"))
    );
    spec.enabled = Some(false);
    assert!(!granted(Some(&profile), "service", &spec));
}

#[cfg(unix)]
mod split;
