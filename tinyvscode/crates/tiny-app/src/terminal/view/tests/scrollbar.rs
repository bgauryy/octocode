use super::*;

#[cfg(unix)]
#[test]
fn scrollbar_track_click_and_drag_move_history_without_selecting_text() {
    let ansi = crate::terminal::ansi_palette(&Palette::DARK);
    let mut terminal = spawn_3000_scrollback_terminal(&ansi);
    let ctx = tiny_ui::typeface::test_context();
    tiny_ui::design::apply(&ctx, tiny_ui::design::TEXT);
    let mut view = TermView::default();
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 240.));
    let middle = Pos2::new(bounds.right() - 2., bounds.center().y);
    let top = Pos2::new(middle.x, bounds.top() + 2.);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for (index, events) in [
        vec![],
        vec![egui::Event::PointerMoved(middle)],
        vec![button(middle, true)],
        vec![button(middle, false)],
    ]
    .into_iter()
    .enumerate()
    {
        let _ = step_terminal_view(
            &ctx,
            bounds,
            &mut view,
            &mut terminal,
            f64::from(u32::try_from(index).unwrap()) / 10.,
            events,
        );
    }
    let middle_offset = terminal.snapshot(&ansi).display_offset;
    assert!(
        middle_offset > 100 && middle_offset < 2900,
        "track click: {middle_offset}"
    );
    for (time, events) in [
        (0.4, vec![button(middle, true)]),
        (0.5, vec![egui::Event::PointerMoved(top)]),
        (0.6, vec![button(top, false)]),
    ] {
        let _ = step_terminal_view(&ctx, bounds, &mut view, &mut terminal, time, events);
    }
    assert!(
        terminal.snapshot(&ansi).display_offset > middle_offset,
        "drag should reach older history"
    );
    assert!(
        terminal.selection_text().is_none(),
        "scrollbar drag must not select terminal text"
    );
}
