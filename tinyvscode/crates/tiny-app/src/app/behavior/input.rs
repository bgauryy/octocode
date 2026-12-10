//! User input is delivered to the actual widgets; assertions concern emitted intent.
use crate::shell::search_view::{Asked, SearchState};
use egui::{Context, Event, Key, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use tiny_ui::theme::Theme;

fn frame(ctx: &Context, search: &mut SearchState, events: Vec<Event>) -> (Asked, egui::FullOutput) {
    let mut asked = Asked::default();
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 480.0))),
            events,
            ..Default::default()
        },
        |ui| asked = search.show(ui, &Theme::dark()),
    );
    output.textures_delta.clear();
    (asked, output)
}

#[test]
fn typing_unicode_and_enter_requests_search_without_losing_focus() {
    let ctx = tiny_ui::typeface::test_context();
    let mut search = SearchState::default();
    search.focus = true;
    frame(&ctx, &mut search, vec![]);
    frame(&ctx, &mut search, vec![Event::Text("café 🐙".into())]);
    let (asked, _) = frame(
        &ctx,
        &mut search,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(asked.search);
    assert_eq!(search.query.text, "café 🐙");
    assert!(ctx.memory(egui::Memory::focused).is_some());
}

#[test]
fn pointer_click_on_replace_all_emits_one_request() {
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    let mut search = SearchState::default();
    search.query.text = "needle".into();
    search.show_replace = true;
    let (_, output) = frame(&ctx, &mut search, vec![]);
    let bounds = output
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .iter()
        .find_map(|(_, node)| {
            (node.label() == Some("Replace All"))
                .then(|| node.bounds())
                .flatten()
        })
        .expect("Replace All is accessible");
    #[expect(
        clippy::cast_possible_truncation,
        reason = "widget bounds fit screen coordinates"
    )]
    let point = pos2(
        (bounds.x0 + bounds.width() / 2.0) as f32,
        (bounds.y0 + bounds.height() / 2.0) as f32,
    );
    for pressed in [true, false] {
        let (asked, _) = frame(&ctx, &mut search, pointer(point, pressed));
        assert_eq!(asked.replace_all, !pressed);
    }
    assert!(!frame(&ctx, &mut search, vec![]).0.replace_all);
}

#[test]
fn wheel_scroll_changes_reachable_rows_without_changing_selection() {
    use egui::{MouseWheelSource, MouseWheelUnit, TouchPhase};
    use tiny_ui::{design, list::virtual_list};
    let ctx = tiny_ui::typeface::test_context();
    let mut selected = None;
    let mut visible = Vec::new();
    let mut run = |events| {
        visible.clear();
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 240.0))),
                events,
                ..Default::default()
            },
            |ui| {
                virtual_list(
                    ui,
                    egui::Id::unique("behavior-scroll"),
                    design::ROW,
                    2_000,
                    None,
                    None,
                    |ui, rows| {
                        for row in rows {
                            let (rect, response) = design::list_row(ui, selected == Some(row));
                            if ui.clip_rect().contains(rect.center()) {
                                visible.push((row, rect.center()));
                            }
                            if response.clicked() {
                                selected = Some(row);
                            }
                        }
                    },
                );
            },
        );
        output.textures_delta.clear();
        (visible.clone(), selected)
    };
    let (first, _) = run(vec![]);
    let (row, point) = first[first.len() / 2];
    for pressed in [true, false] {
        run(pointer(point, pressed));
    }
    let (_, selection) = run(vec![]);
    assert_eq!(selection, Some(row));
    run(vec![
        Event::PointerMoved(point),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -800.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Trackpad,
            modifiers: Modifiers::NONE,
        },
    ]);
    run(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: egui::Vec2::ZERO,
        phase: TouchPhase::End,
        source: MouseWheelSource::Trackpad,
        modifiers: Modifiers::NONE,
    }]);
    // Aim only once the actual row geometry settles, including inertial motion.
    let mut previous = run(vec![]).0;
    let mut frames = 0;
    let (scrolled, selection) = loop {
        let current = run(vec![]);
        if current.0 == previous {
            break current;
        }
        previous = current.0;
        frames += 1;
        assert!(frames < 600, "wheel input never settled");
    };
    assert!(scrolled[0].0 > first.last().unwrap().0);
    assert_eq!(
        selection,
        Some(row),
        "scrolling must not select a different item"
    );
    assert!(scrolled.len() < 2_000, "offscreen rows stay virtualized");
    let (next, point) = scrolled[scrolled.len() / 2];
    for pressed in [true, false] {
        run(pointer(point, pressed));
    }
    assert_eq!(run(vec![]).1, Some(next));
}

fn pointer(point: egui::Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(point),
        Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}
