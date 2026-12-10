use super::*;
use tiny_core::agent::acp::SessionSummary;

#[test]
fn session_status_changes_do_not_move_the_title_or_archive_target() {
    let rows = rows(&[("s1", "A long session title")]);
    for width in [180.0, 248.0, 300.0] {
        let ctx = tiny_ui::typeface::test_context();
        let mut previous = None;
        for status in [
            None,
            Some("running"),
            Some("waiting for approval · queued 12"),
        ] {
            let badges = status
                .map(|s| HashMap::from([("s1".into(), s.into())]))
                .unwrap_or_default();
            let source = Source {
                parked: &[],
                others: &[],
                connected: true,
                idle: false,
                parallel: true,
                caps: &tiny_core::agent::acp::AcpCapabilities::default(),
                rows: &rows,
                current: Some("s1"),
                path: std::path::Path::new("."),
                namespace: "test",
                store: None,
                badges: &badges,
            };
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 200.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    row::session_row(
                        ui,
                        &source,
                        &rows[0],
                        (false, Some(60)),
                        10.0 * design::UNIT,
                    );
                },
            )
            .drop_without_applying_deltas();
            let targets = ["session:A long session title", "Archive session"]
                .map(|key| crate::shell::smoke::button_rect(&ctx, key).unwrap());
            if let Some(previous) = previous {
                assert_eq!(targets, previous);
            }
            assert!(targets[0].right() <= targets[1].left());
            previous = Some(targets);
        }
    }
}

fn rows(titles: &[(&str, &str)]) -> Vec<SessionSummary> {
    titles
        .iter()
        .map(|(id, title)| SessionSummary {
            plan_progress: None,
            id: (*id).into(),
            title: (*title).into(),
            updated_at: None,
            updated_at_unix: None,
        })
        .collect()
}

#[test]
fn a_rename_shows_over_the_providers_title_in_every_listing_until_cleared() {
    let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    assert!(app.store.is_some());
    let namespace = app.agent_history_key();
    let path = app.history_root(0);
    app.agent.acp.sessions = rows(&[("s1", "Provider title"), ("s2", "Other")]);
    app.apply_history(
        0,
        (&namespace, &path),
        Selection::Rename("s1".into(), "  Release checklist ".into()),
    );
    assert_eq!(app.agent.acp.sessions[0].title, "Release checklist");
    app.agent.acp.sessions = rows(&[("s1", "Provider title"), ("s2", "Other")]);
    app.show_stored_titles(0, &namespace, &path);
    assert_eq!(app.agent.acp.sessions[0].title, "Release checklist");
    assert_eq!(app.agent.acp.sessions[1].title, "Other");
    app.apply_history(
        0,
        (&namespace, &path),
        Selection::Rename("s1".into(), " ".into()),
    );
    app.agent.acp.sessions = rows(&[("s1", "Provider title")]);
    app.show_stored_titles(0, &namespace, &path);
    assert_eq!(app.agent.acp.sessions[0].title, "Provider title");
}

#[test]
fn badges_say_what_the_open_session_does_and_what_parked_ones_hold() {
    use crate::agent::acp::queue::Queued;
    let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let acp = &mut app.agent.acp;
    assert!(acp.queue.push(Queued::text("for the old chat")).is_ok());
    acp.queue.park(Some("old"), Some("open"));
    acp.session_id = Some("open".into());
    acp.phase = AcpPhase::Busy;
    assert!(acp.queue.push(Queued::text("next")).is_ok());
    let badges = app.session_badges(0);
    assert_eq!(badges.get("old").map(String::as_str), Some("queued 1"));
    assert_eq!(
        badges.get("open").map(String::as_str),
        Some("running · queued 1")
    );
    app.agent.acp.pending.push(crate::agent::acp::Permission {
        request_id: 1,
        kind: tiny_core::agent::acp::PromptKind::Permission,
        title: "Run tests".into(),
        options: Vec::new(),
        custom_draft: String::new(),
    });
    assert_eq!(
        app.session_badges(0).get("open").map(String::as_str),
        Some("waiting for approval · queued 1")
    );
    app.agent.acp.pending.clear();
    app.agent.acp.queue.remove(0);
    app.agent.acp.phase = AcpPhase::Idle;
    assert!(!app.session_badges(0).contains_key("open"));
}

#[test]
fn searching_finds_the_open_chats_messages_off_the_ui_thread() {
    let ctx = egui::Context::default();
    let entries = vec![
        crate::agent::acp::ChatEntry::User("Why does the release build take ten minutes?".into()),
        crate::agent::acp::ChatEntry::User("unrelated".into()),
    ];
    let mut bodies = search::BodySearch::default();
    bodies.update(&ctx, "RELEASE build", &entries);
    let deadline = std::time::Instant::now() + std::time::Duration::from_mins(1);
    while bodies.hits().is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "the search never finished"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(bodies.hits().unwrap().len(), 1);
    assert!(bodies.hits().unwrap()[0].contains("release build"));
    bodies.update(&ctx, "", &entries);
    assert!(bodies.hits().is_none());
}

#[test]
fn drawer_filters_follow_navigation_without_copying_session_results() {
    let previous = SessionBrowser {
        archived: true,
        query: "release".into(),
        open: Some(true),
        ..Default::default()
    };
    let mut next = SessionBrowser::default();
    next.follow_navigation(&previous);
    assert!(next.archived);
    assert_eq!(next.query, "release");
    assert_eq!(next.open, Some(true));
    assert!(next.others.hits.is_empty());
}
