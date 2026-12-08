use eframe::egui::{Context, Event, Key, Modifiers, PointerButton, RawInput};

use super::dialogs::ask;

const BUTTONS: [&str; 3] = ["Save", "Don't save", "Cancel"];

/// One frame with the question on show and these events; returns its answer.
fn frame(ctx: &Context, events: Vec<Event>) -> Option<usize> {
    let theme = crate::look::theme::Theme::light();
    let mut answer = None;
    let input = RawInput {
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        answer = ask(ui.ctx(), &theme, "Close?", &BUTTONS, |ui| {
            ui.label("Your edits are lost.");
        });
    });
    output.textures_delta.clear();
    answer
}

#[test]
fn a_click_on_each_button_answers_with_that_button() {
    for (index, label) in BUTTONS.into_iter().enumerate() {
        let ctx = crate::look::typeface::test_context();
        // The first frame lays the dialog out; the pointer arrives, presses, releases.
        assert_eq!(frame(&ctx, Vec::new()), None);
        assert_eq!(frame(&ctx, Vec::new()), None);
        let pos = crate::shell::smoke::button_rect(&ctx, label)
            .unwrap()
            .center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, vec![Event::PointerMoved(pos)]), None);
        assert_eq!(frame(&ctx, vec![button(true)]), None);
        assert_eq!(frame(&ctx, vec![button(false)]), Some(index), "{label}");
    }
}

#[test]
fn escape_answers_with_the_last_button() {
    let ctx = crate::look::typeface::test_context();
    frame(&ctx, Vec::new());
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(frame(&ctx, vec![escape]), Some(BUTTONS.len() - 1));
}
