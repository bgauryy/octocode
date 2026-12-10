use super::*;

fn key(modifiers: Modifiers, pressed: bool) -> Event {
    Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

#[test]
fn exact_chords_preserve_shift_enter_and_key_release_in_the_same_frame() {
    let ctx = crate::typeface::test_context();
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![
                key(Modifiers::SHIFT, true),
                key(Modifiers::NONE, true),
                key(Modifiers::NONE, false),
            ],
            ..Default::default()
        },
        |ui| {
            ui.input_mut(|input| {
                assert!(take_key(input, Modifiers::NONE, Key::Enter));
                assert!(!take_key(input, Modifiers::NONE, Key::Enter));
                assert_eq!(input.events.len(), 2);
                assert!(take_key(input, Modifiers::SHIFT, Key::Enter));
                assert!(matches!(input.events[0], Event::Key { pressed: false, .. }));
            });
        },
    );
    output.textures_delta.clear();
}

#[test]
fn command_chord_matches_native_command_but_not_extra_alt() {
    let ctx = crate::typeface::test_context();
    let native = if cfg!(target_os = "macos") {
        Modifiers::MAC_CMD
    } else {
        Modifiers::CTRL
    } | Modifiers::COMMAND;
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![key(native | Modifiers::ALT, true), key(native, true)],
            ..Default::default()
        },
        |ui| {
            ui.input_mut(|input| {
                assert!(take_key(input, Modifiers::COMMAND, Key::Enter));
                assert_eq!(input.events.len(), 1);
                assert!(!take_key(input, Modifiers::COMMAND, Key::Enter));
            });
        },
    );
    output.textures_delta.clear();
}

#[test]
fn custom_text_surface_takes_events_once_without_stealing_pointer_events() {
    let ctx = crate::typeface::test_context();
    let mut output = ctx.run_ui(
        egui::RawInput {
            events: vec![
                Event::Text("hello".into()),
                key(Modifiers::NONE, true),
                Event::PointerMoved(egui::pos2(20.0, 20.0)),
            ],
            ..Default::default()
        },
        |ui| {
            ui.input_mut(|input| {
                assert_eq!(take_text_events(input).len(), 2);
                assert!(take_text_events(input).is_empty());
                assert!(matches!(input.events[0], Event::PointerMoved(_)));
            });
        },
    );
    output.textures_delta.clear();
}
