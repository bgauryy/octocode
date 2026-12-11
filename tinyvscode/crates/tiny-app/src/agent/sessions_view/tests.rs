use super::*;
use tiny_core::agent::acp::{AcpCapabilities, AcpEvent, PermissionOption, SessionSummary};

#[test]
fn history_keeps_running_controls_inside_narrow_and_wide_panes() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.agent.acp.phase = AcpPhase::Busy;
    app.agent.acp.session_id = Some("active".into());
    app.agent.acp.browser.open = Some(true);
    app.on_acp_event(AcpEvent::PermissionRequest {
        session_id: "active".into(),
        request_id: 1,
        kind: tiny_core::agent::acp::PromptKind::Permission,
        title: "Write file?".into(),
        options: vec![PermissionOption {
            option_id: "allow".into(),
            name: "Allow once".into(),
            kind: "allow_once".into(),
        }],
    });
    for width in [220.0, 300.0, 850.0, 300.0] {
        let ctx = tiny_ui::typeface::test_context();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 300.0));
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| app.agent_chat_body(ui),
        )
        .textures_delta
        .clear();
        for label in ["acp-perm:Allow once", "Stop"] {
            let rect = crate::shell::smoke::button_rect(&ctx, label).unwrap();
            assert!(bounds.contains_rect(rect), "{label} at {width}: {rect:?}");
        }
    }
}

#[test]
fn search_filters_row_actions_and_empty_results_have_separate_targets() {
    use crate::shell::smoke::button_rect;
    use tiny_core::agent::acp::{AcpCapabilities, SessionSummary};
    let rows = ["First", "Second", "Archive test"].map(|title| SessionSummary {
        plan_progress: None,
        id: title.into(),
        title: title.into(),
        updated_at: None,
        updated_at_unix: None,
    });
    let source = Source {
        parked: &[],
        others: &[],
        caps: &AcpCapabilities {
            can_list_sessions: true,
            can_load_session: true,
            ..Default::default()
        },
        rows: &rows,
        idle: true,
        parallel: false,
        connected: true,
        current: Some("First"),
        path: std::path::Path::new("."),
        namespace: "test",
        store: None,
        badges: &HashMap::new(),
    };
    for width in [180.0, 224.0, 300.0] {
        for (query, archived, visible) in [
            ("", false, vec!["First", "Second"]),
            ("second", false, vec!["Second"]),
            ("", true, vec!["Archive test"]),
            ("missing", false, vec![]),
        ] {
            let ctx = tiny_ui::typeface::test_context();
            ctx.enable_accesskit();
            let mut browser = SessionBrowser {
                query: query.into(),
                archived,
                archive_flags: HashMap::from([("Archive test".into(), true)]),
                ..SessionBrowser::default()
            };
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 300.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    browser.draw(ui, &source, true).unwrap();
                },
            );
            out.textures_delta.clear();
            let btn =
                |label: &str| button_rect(&ctx, label).unwrap_or_else(|| panic!("Missing {label}"));
            let search = btn("Search sessions");
            let filter = btn("Archived sessions");
            assert!(filter.left() - btn("Recent sessions").right() >= design::UNIT);
            assert!(search.top() - btn("New Session").bottom() >= design::UNIT);
            assert!(filter.top() - search.bottom() >= design::UNIT);
            if visible.is_empty() {
                assert!(
                    out.platform_output
                        .accesskit_update
                        .unwrap()
                        .nodes
                        .iter()
                        .any(|(_, n)| n.label() == Some("No matching sessions.")
                            || n.value() == Some("No matching sessions."))
                );
                continue;
            }
            let rects: Vec<_> = visible
                .iter()
                .map(|title| btn(&format!("session:{title}")))
                .collect();
            let toggle = btn(if archived {
                "Restore session"
            } else {
                "Archive session"
            });
            let gap = rects[0].top() - filter.bottom();
            let clearance = toggle.left() - rects.last().unwrap().right();
            assert!(
                (gap - 2.0 * design::UNIT).abs() < 0.5,
                "list gap at {width}: {gap}"
            );
            assert!(
                (clearance - design::UNIT).abs() < 0.5,
                "row clearance at {width}: {clearance}"
            );
            assert!(toggle.height() >= design::ROW && toggle.right() <= width);
            for pair in rects.windows(2) {
                assert!((pair[1].top() - pair[0].bottom() - design::UNIT).abs() < 1.0);
            }
        }
    }
}

#[test]
fn history_labels_session_ages_at_each_boundary() {
    const DAY: u64 = 86_400;
    for (age, label) in [
        (0, "Last 24 hours"),
        (DAY - 1, "Last 24 hours"),
        (DAY, "Last 7 days"),
        (7 * DAY, "Last 30 days"),
        (30 * DAY, "Older"),
    ] {
        assert_eq!(row::age_group(age), label);
    }
}

#[test]
fn archive_restore_and_busy_current_session_work_in_both_layouts() {
    use crate::shell::smoke::button_rect;
    use tiny_core::agent::acp::{AcpCapabilities, SessionSummary};
    let home = tempfile::tempdir().unwrap();
    let (store, _) = tiny_core::config::Store::open(home.path()).unwrap();
    let title = "Investigate the slow release build and validate the resulting package";
    let rows =
        [("other", "Another session"), ("current", title)].map(|(id, title)| SessionSummary {
            plan_progress: None,
            id: id.into(),
            title: title.into(),
            updated_at: Some("today".into()),
            updated_at_unix: Some(1),
        });
    let source = Source {
        parked: &[],
        others: &[],
        caps: &AcpCapabilities {
            can_load_session: true,
            ..Default::default()
        },
        rows: &rows,
        idle: false,
        parallel: false,
        connected: true,
        current: Some("current"),
        path: home.path(),
        namespace: "account",
        store: Some(&store),
        badges: &HashMap::new(),
    };
    for (narrow, width) in [(true, 180.0), (false, 248.0)] {
        let mut browser = SessionBrowser {
            open: Some(true),
            ..Default::default()
        };
        let ctx = tiny_ui::typeface::test_context();
        let draw = |browser: &mut SessionBrowser, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 360.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert!(browser.draw(ui, &source, narrow).unwrap().is_none());
                },
            )
            .textures_delta
            .clear();
        };
        let click = |browser: &mut SessionBrowser, name: &str| {
            let pos = button_rect(&ctx, name).unwrap().center();
            for pressed in [true, false] {
                draw(
                    browser,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            draw(browser, vec![]);
        };
        draw(&mut browser, vec![]);
        click(&mut browser, "session:Another session");
        assert_eq!(browser.open, Some(true));
        click(&mut browser, "Archive session");
        assert!(store.choice(&source.key("current")).unwrap().is_some());
        click(&mut browser, "Archived sessions");
        click(&mut browser, "Restore session");
        assert!(store.choice(&source.key("current")).unwrap().is_none());
        click(&mut browser, "Recent sessions");
        click(&mut browser, &format!("session:{title}"));
        assert_eq!(browser.open, Some(!narrow));
    }
}

#[test]
fn compact_history_preserves_a_disconnect_action_while_stopping() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.agent.acp.phase = AcpPhase::Cancelling;
    app.agent.acp.browser.open = Some(true);
    let ctx = tiny_ui::typeface::test_context();
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(180.0, 300.0));
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            ..Default::default()
        },
        |ui| {
            assert!(app.session_navigation(ui));
        },
    )
    .textures_delta
    .clear();
    assert!(bounds.contains_rect(crate::shell::smoke::button_rect(&ctx, "Disconnect").unwrap()));
}

#[test]
fn a_long_history_lays_out_the_rows_on_show_and_filters_without_allocating() {
    let rows = long_history_rows();
    let source = Source {
        parked: &[],
        others: &[],
        caps: &AcpCapabilities {
            can_list_sessions: true,
            can_load_session: true,
            ..Default::default()
        },
        rows: &rows,
        idle: true,
        parallel: false,
        connected: true,
        current: None,
        path: std::path::Path::new("."),
        namespace: "test",
        store: None,
        badges: &HashMap::new(),
    };
    let ctx = tiny_ui::typeface::test_context();
    let mut browser = SessionBrowser::default();
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300.0, 220.0),
            )),
            ..Default::default()
        },
        |ui| {
            browser.draw(ui, &source, true).unwrap();
        },
    );
    out.textures_delta.clear();
    let texts = out
        .shapes
        .iter()
        .filter(|shape| matches!(shape.shape, egui::Shape::Text(_)))
        .count();
    assert!(
        texts < 60,
        "{texts} texts laid out for 2,000 rows in a 220-point list"
    );
    assert!(
        out.shapes.len() < 300,
        "{} shapes emitted for 2,000 rows in a 220-point list",
        out.shapes.len()
    );
    assert_eq!(browser.cache.builds, 1);

    // Repeating a frame with unchanged list and query must not re-filter or re-lowercase.
    let mut second = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300.0, 220.0),
            )),
            ..Default::default()
        },
        |ui| {
            browser.draw(ui, &source, true).unwrap();
        },
    );
    second.textures_delta.clear();
    assert_eq!(browser.cache.builds, 1);

    // Changing the query triggers a single filter pass.
    browser.query = "1999".into();
    let mut third = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300.0, 220.0),
            )),
            ..Default::default()
        },
        |ui| {
            browser.draw(ui, &source, true).unwrap();
        },
    );
    third.textures_delta.clear();
    assert_eq!(browser.cache.builds, 2);
    assert_eq!(browser.cache.entries.len(), 1);

    for (title, needle, found) in [
        ("Fix THE Parser", "the par", true),
        ("Fix the parser", "", true),
        ("Ünïcode Title", "ünï", true),
        ("Straße", "sse", false),
        ("short", "longer than it", false),
    ] {
        assert_eq!(
            filters::contains_lowercased(title, needle),
            title.to_lowercase().contains(needle),
            "{title:?} / {needle:?}"
        );
        assert_eq!(filters::contains_lowercased(title, needle), found);
    }
}

#[test]
fn a_row_changed_in_place_rebuilds_the_filtered_list() {
    let mut rows = long_history_rows();
    let middle = rows.len() / 2;
    let caps = AcpCapabilities {
        can_list_sessions: true,
        ..Default::default()
    };
    let badges = HashMap::new();
    let mut cache = filters::FilteredCache::default();
    let mut flags = HashMap::new();
    let mut sync = |cache: &mut filters::FilteredCache, rows: &[SessionSummary], query: &str| {
        let source = Source {
            parked: &[],
            others: &[],
            caps: &caps,
            rows,
            idle: true,
            parallel: false,
            connected: true,
            current: None,
            path: std::path::Path::new("."),
            namespace: "test",
            store: None,
            badges: &badges,
        };
        cache.sync(0, false, query, &source, &mut flags, 0).unwrap();
    };
    sync(&mut cache, &rows, "renamed");
    assert_eq!(cache.builds, 1);
    assert!(cache.entries.is_empty());
    let (ptr, len) = (rows.as_ptr(), rows.len());
    rows[middle].title = "Renamed middle".into();
    rows[middle].id = "fresh-session".into();
    assert_eq!((rows.as_ptr(), rows.len()), (ptr, len));
    sync(&mut cache, &rows, "renamed");
    assert_eq!(cache.builds, 2);
    assert!(matches!(
        cache.entries.as_slice(),
        [filters::ListEntry::Session { index, .. }] if *index == middle
    ));
    sync(&mut cache, &rows, "renamed");
    assert_eq!(cache.builds, 2);
}

fn long_history_rows() -> Vec<SessionSummary> {
    (0..2_000)
        .map(|n| SessionSummary {
            plan_progress: None,
            id: format!("id-{n}"),
            title: format!("Session Number {n}"),
            updated_at: None,
            updated_at_unix: None,
        })
        .collect()
}
