use super::*;
use tiny_agent::acp::{AcpEvent, PermissionOption};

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
        title: "Write file?".into(),
        options: vec![PermissionOption {
            option_id: "allow".into(),
            name: "Allow once".into(),
            kind: "allow_once".into(),
        }],
    });
    for width in [220.0, 300.0, 850.0, 300.0] {
        let ctx = crate::look::typeface::test_context();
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
    use tiny_agent::acp::{AcpCapabilities, SessionSummary};
    let rows = ["First", "Second", "Archive test"].map(|title| SessionSummary {
        id: title.into(),
        title: title.into(),
        updated_at: None,
    });
    let source = Source {
        caps: &AcpCapabilities {
            can_list_sessions: true,
            can_load_session: true,
            ..Default::default()
        },
        rows: &rows,
        idle: true,
        connected: true,
        current: Some("First"),
        path: std::path::Path::new("."),
        namespace: "test",
        store: None,
    };
    for width in [180.0, 224.0, 300.0] {
        for (query, archived, visible) in [
            ("", false, vec!["First", "Second"]),
            ("second", false, vec!["Second"]),
            ("", true, vec!["Archive test"]),
            ("missing", false, vec![]),
        ] {
            let ctx = crate::look::typeface::test_context();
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
                assert!((pair[1].top() - pair[0].bottom()).abs() < 1.0);
            }
        }
    }
}
