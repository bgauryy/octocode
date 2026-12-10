use super::*;
use tiny_core::config::PersonalSettings;

fn entry(view: &KeysView, keymap: &Keymap, title: &str) -> Entry {
    view.entries(keymap, &BTreeMap::new())
        .into_iter()
        .find(|entry| entry.title == title)
        .unwrap()
}

#[test]
fn a_new_shortcut_is_saved_applies_and_resets_to_the_default() {
    let home = super::super::test_home::personal_home("tiny-app-tests");
    let title = "View: Toggle Terminal";
    let command = crate::shell::commands::find(title).unwrap();
    let (defaults, _) = Keymap::build(&BTreeMap::new());
    let view = KeysView::default();
    let keys = with_press(None, Modifiers::COMMAND | Modifiers::ALT, Key::K, false).unwrap();
    let settings = PersonalSettings::load(home.path()).unwrap();
    let change = bind(&defaults, &entry(&view, &defaults, title), keys);
    let reply = change.run(home.path(), Some(settings));
    assert!(reply.status.starts_with(title), "{}", reply.status);
    let settings = reply.settings.unwrap();
    let (keymap, problems) = Keymap::build(&settings.config.keys);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(keymap.keys(command).map(Keys::label), Some(keys.label()));

    let reset = Change::Shortcut(title.into(), None, String::new());
    let settings = reset.run(home.path(), Some(settings)).settings.unwrap();
    assert!(settings.config.keys.is_empty());
    assert!(
        PersonalSettings::load(home.path())
            .unwrap()
            .config
            .keys
            .is_empty()
    );
}

#[test]
fn keys_another_command_has_are_named_before_and_after_saving() {
    let (defaults, _) = Keymap::build(&BTreeMap::new());
    let save = crate::shell::commands::find("File: Save").unwrap();
    let view = KeysView {
        taken: save.keys,
        ..KeysView::default()
    };
    let terminal = entry(&view, &defaults, "View: Toggle Terminal");
    let (allowed, text) = view.warning(&defaults, &terminal);
    assert!(allowed && text.contains("File: Save"), "{text}");
    let Change::Shortcut(_, chord, saved) = bind(&defaults, &terminal, save.keys.unwrap()) else {
        unreachable!("bind makes a shortcut change")
    };
    assert!(saved.ends_with("taken from File: Save"), "{saved}");
    assert_eq!(chord.as_deref(), Some("cmd+s"));
    // A plugin command cannot take a built-in shortcut.
    let plugin = Entry {
        plugin: true,
        ..terminal
    };
    assert!(!view.warning(&defaults, &plugin).0);
}

#[test]
fn a_second_press_makes_a_two_key_shortcut_that_reads_back() {
    let first = with_press(None, Modifiers::COMMAND, Key::K, false).unwrap();
    assert_eq!(with_press(None, Modifiers::NONE, Key::A, false), None);
    let both = with_press(Some(first), Modifiers::NONE, Key::A, false).unwrap();
    assert_eq!(both.chord(), "cmd+k a");
    assert_eq!(
        parse_chord(&both.chord()).map(Keys::label),
        Some(both.label())
    );
    // A plugin command keeps one press: the next one starts over.
    let again = with_press(Some(first), Modifiers::COMMAND, Key::J, true).unwrap();
    assert!(again.then.is_none() && again.key == Key::J);
}
