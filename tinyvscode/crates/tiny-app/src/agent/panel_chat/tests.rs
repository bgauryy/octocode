//! The chat body's layout: its column, its cards and its compact composer.

mod regions {
    use super::super::*;

    #[test]
    fn composer_stays_inside_the_dock_and_aligns_with_the_transcript() {
        for (width, height) in [(220.0, 55.0), (300.0, 500.0), (1250.0, 800.0)] {
            let bounds =
                egui::Rect::from_min_size(egui::pos2(77.0, 30.0), egui::vec2(width, height));
            let (stream, composer) = chat_regions(bounds, 62.0);
            assert!(bounds.contains_rect(composer) && bounds.contains_rect(stream));
            assert!(stream.bottom() <= composer.top());
            assert_eq!(stream.x_range(), composer.x_range());
            assert!((bounds.bottom() - composer.bottom() - 8.0).abs() < f32::EPSILON);
            assert!(composer.width() <= CHAT_MEASURE);
        }
    }
}

mod cards {
    use super::super::*;
    use crate::shell::smoke::button_rect;

    /// A question's buttons stand in the same column as the composer below them, in a
    /// narrow dock and in an editor many times wider than the conversation.
    #[test]
    fn approval_cards_stand_in_the_column_of_the_conversation() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.chat_demo("ask");
        for width in [300.0, 1400.0] {
            let ctx = tiny_ui::typeface::test_context();
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 700.0));
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| app.agent_chat_body(ui),
            )
            .textures_delta
            .clear();
            // The composer shows where the conversation's column is: beside the history
            // panel in a wide chat, the whole dock in a narrow one.
            let allow = button_rect(&ctx, "acp-perm:Allow once").unwrap();
            let input = button_rect(&ctx, "acp-input").unwrap();
            let column = input.x_range().expand(f32::from(2 * design::PAD));
            assert!(
                column.contains(allow.left()) && column.contains(allow.right()),
                "at {width}: {allow:?} leaves the column {column:?}"
            );
            assert!(allow.top() >= f32::from(design::PAD), "{allow:?}");
        }
    }

    /// In a short dock the cards keep the room above the composer: a question's own answer
    /// field and Reply remain reachable by scrolling without covering the composer.
    #[test]
    fn a_short_dock_scrolls_to_every_control_without_covering_the_composer() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.chat_demo("ask");
        for width in [300.0, 1400.0] {
            let ctx = tiny_ui::typeface::test_context();
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 360.0));
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| app.agent_chat_body(ui),
            )
            .textures_delta
            .clear();
            let shown = button_rect(&ctx, "acp-cards").unwrap();
            let input = button_rect(&ctx, "acp-input").unwrap();
            for label in [
                "acp-perm:Allow once",
                "acp-ask-custom-input",
                "acp-ask-custom-reply",
            ] {
                let mut control = button_rect(&ctx, label).unwrap();
                if !shown.contains_rect(control) {
                    for frame in 0..12 {
                        let events = if frame == 0 {
                            vec![
                                egui::Event::PointerMoved(shown.center()),
                                egui::Event::MouseWheel {
                                    unit: egui::MouseWheelUnit::Point,
                                    phase: egui::TouchPhase::Move,
                                    source: egui::MouseWheelSource::Unknown,
                                    delta: egui::vec2(0.0, -500.0),
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ]
                        } else {
                            vec![]
                        };
                        ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(bounds),
                                events,
                                time: Some(f64::from(frame + 1) / 10.0),
                                ..Default::default()
                            },
                            |ui| app.agent_chat_body(ui),
                        )
                        .drop_without_applying_deltas();
                    }
                    control = button_rect(&ctx, label).unwrap();
                }
                assert!(
                    shown.contains_rect(control),
                    "at {width}: {label} {control:?} is outside the cards in view {shown:?}"
                );
            }
            assert!(shown.bottom() <= input.top(), "{shown:?} covers {input:?}");
        }
    }
}

mod compact {
    use super::super::*;
    use crate::shell::smoke::button_rect;
    use tiny_core::agent::acp::ModelOptions;

    #[test]
    fn short_composer_fits_send_and_the_selected_model() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.agent.acp.models = Some(ModelOptions {
            config_id: "model".into(),
            current: "long".into(),
            choices: vec![("long".into(), "Long model name ".repeat(32))],
        });
        app.config.agent.default_profile = Some("bound".into());
        for (kind, direct) in [
            (tiny_core::config::AgentKind::Api, true),
            (tiny_core::config::AgentKind::Acp, false),
            (tiny_core::config::AgentKind::Terminal, false),
            (tiny_core::config::AgentKind::Codex, false),
        ] {
            app.config.agent.profiles.insert(
                "bound".into(),
                tiny_core::config::AgentProfile {
                    kind,
                    models: vec!["long".into()],
                    ..Default::default()
                },
            );
            for session in [None, Some("restored")] {
                app.agent.acp.session_id = session.map(str::to_owned);
                let ctx = tiny_ui::typeface::test_context();
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(120.0, 55.0));
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ui| {
                        app.agent_chat_body(ui);
                    },
                )
                .textures_delta
                .clear();
                let send = button_rect(&ctx, "Send").unwrap();
                let model = button_rect(&ctx, "Session model");
                assert_eq!(model.is_some(), direct);
                let Some(model) = model else { continue };
                assert!(bounds.contains_rect(send), "{send:?}");
                assert!(bounds.contains_rect(model), "{model:?}");
                assert!(model.right() <= send.left(), "{model:?} overlaps {send:?}");
            }
        }
    }
}
