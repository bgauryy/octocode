use super::*;
use egui::{Event, ImeEvent, Key, Modifiers, RawInput};

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn composition_owns_escape_and_enter_until_committed() {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("cli-ime");
    let frames = [
        vec![
            Event::Ime(ImeEvent::Preedit {
                text: "ni".into(),
                active_range_chars: None,
            }),
            key(Key::Escape, Modifiers::NONE),
        ],
        vec![key(Key::Enter, Modifiers::NONE)],
        vec![
            Event::Ime(ImeEvent::Commit("你".into())),
            key(Key::Enter, Modifiers::COMMAND),
        ],
    ];
    for events in frames {
        ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                assert_eq!(
                    composer_keys(ui.ctx(), id, true, (true, false)),
                    (false, false)
                );
                assert!(ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { .. }))));
            },
        )
        .drop_without_applying_deltas();
    }
}

#[test]
fn send_chords_match_chat_and_preserve_newline_and_unfocused_input() {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("cli-keys");
    let closed = |running| (running, false);
    let listing = |running| (running, true);
    for (pressed, mods, focused, state, expected) in [
        (
            Key::Enter,
            Modifiers::NONE,
            true,
            closed(false),
            (true, false),
        ),
        (
            Key::Enter,
            Modifiers::COMMAND,
            true,
            closed(false),
            (true, false),
        ),
        (
            Key::Enter,
            Modifiers::SHIFT,
            true,
            closed(false),
            (false, false),
        ),
        (
            Key::Enter,
            Modifiers::COMMAND,
            false,
            closed(false),
            (false, false),
        ),
        (
            Key::Escape,
            Modifiers::NONE,
            true,
            closed(true),
            (false, true),
        ),
        (
            Key::Escape,
            Modifiers::NONE,
            true,
            closed(false),
            (false, false),
        ),
        // An open `/` or `@` list owns Enter and Escape; Cmd+Enter sends past it.
        (
            Key::Enter,
            Modifiers::NONE,
            true,
            listing(false),
            (false, false),
        ),
        (
            Key::Enter,
            Modifiers::COMMAND,
            true,
            listing(false),
            (true, false),
        ),
        (
            Key::Escape,
            Modifiers::NONE,
            true,
            listing(true),
            (false, false),
        ),
    ] {
        ctx.run_ui(
            RawInput {
                events: vec![key(pressed, mods)],
                ..Default::default()
            },
            |ui| {
                assert_eq!(composer_keys(ui.ctx(), id, focused, state), expected);
            },
        )
        .drop_without_applying_deltas();
    }
}

#[test]
fn live_phases_expose_polite_accessible_status_without_stealing_focus() {
    use super::super::session::Phase;
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let input = egui::Id::unique("reader-focus");
    for phase in [
        Phase::Thinking,
        Phase::Working("Read file".into()),
        Phase::Responding,
        Phase::Stopping,
    ] {
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            ui.add(TextEdit::singleline(&mut String::new()).id(input))
                .request_focus();
            live_status(ui, &phase, None);
            assert!(ui.memory(|memory| memory.has_focus(input)));
        });
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.as_ref().unwrap();
        assert!(
            tree.nodes.iter().any(|(_, node)| {
                (node.label() == Some(phase.label().as_str())
                    || node.value() == Some(phase.label().as_str()))
                    && node.live() == Some(egui::accesskit::Live::Polite)
            }),
            "the actual phase must be announced, not only the generic progress mark"
        );
        output.drop_without_applying_deltas();
    }
}

#[test]
fn cli_composer_keeps_an_accessible_name_after_typing() {
    let home = crate::agent::tests::tmp_dir();
    let root = crate::agent::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    for draft in ["", "Explain this change"] {
        app.agent.cli_chat.active_mut().draft = draft.into();
        let mut frame = ctx.run_ui(RawInput::default(), |ui| app.cli_composer(ui, true));
        frame.textures_delta.clear();
        let tree = frame.platform_output.accesskit_update.as_ref().unwrap();
        let input = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == egui::Role::MultilineTextInput)
            .unwrap();
        assert_eq!(input.1.label(), Some("Message the CLI"));
        frame.drop_without_applying_deltas();
    }
}

#[test]
fn enter_in_an_open_at_list_takes_the_file_and_the_next_enter_sends() {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("cli-at-list");
    let files = ["README.md".to_owned(), "src/main.rs".to_owned()].into();
    let slash = Slash::new(
        false,
        false,
        std::path::Path::new("/fixture"),
        std::path::Path::new("/fixture-home"),
    );
    let mut draft = "fix @mai".to_owned();
    let press = |draft: &mut String| {
        let mut sent = false;
        ctx.run_ui(
            RawInput {
                events: vec![key(Key::Enter, Modifiers::NONE)],
                ..Default::default()
            },
            |ui| {
                let open = composer::list_keys(ui.ctx(), id, draft, (&slash, &files));
                sent = composer_keys(ui.ctx(), id, true, (false, open)).0;
            },
        )
        .drop_without_applying_deltas();
        sent
    };
    assert!(!press(&mut draft), "the list takes Enter");
    assert_eq!(draft, "fix @src/main.rs ");
    assert!(press(&mut draft), "no list: Enter sends");
}

#[test]
fn append_reference_quotes_a_label_with_spaces_and_spaces_existing_text() {
    let mut draft = "fix".to_owned();
    append_reference(&mut draft, "src/main.rs");
    assert_eq!(draft, "fix @src/main.rs ");
    let mut empty = String::new();
    append_reference(&mut empty, "notes with spaces.md");
    assert_eq!(empty, "@\"notes with spaces.md\" ");
}

#[test]
fn dropping_a_workspace_file_inserts_an_at_reference_and_a_foreign_file_is_refused() {
    let home = crate::agent::tests::tmp_dir();
    let root = crate::agent::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let file = app.root.join("chart.png");
    std::fs::write(&file, b"png").unwrap();
    app.insert_cli_file_reference(&file);
    assert_eq!(app.agent.cli_chat.active().draft, "@chart.png ");

    let before = app.agent.cli_chat.active().draft.clone();
    let outside = home.path().join("private.md");
    std::fs::write(&outside, "secret").unwrap();
    app.insert_cli_file_reference(&outside);
    assert_eq!(
        app.agent.cli_chat.active().draft,
        before,
        "a file outside the trusted workspace is refused"
    );
}
