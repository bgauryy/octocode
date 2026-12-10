use std::collections::HashSet;

use super::*;

#[test]
fn names_and_shortcuts_are_unique() {
    let titles: HashSet<_> = COMMANDS.iter().map(|command| command.title).collect();
    assert_eq!(titles.len(), COMMANDS.len(), "two commands share a name");
    // One shortcut reaches one command in each place it applies, on both platforms.
    for mac in [true, false] {
        let bound: Vec<_> = COMMANDS
            .iter()
            .filter_map(|command| Some((command.keys_on(mac)?.label_for(mac), command.scope)))
            .collect();
        let combos: HashSet<_> = bound.iter().cloned().collect();
        assert_eq!(
            combos.len(),
            bound.len(),
            "two commands share a shortcut (mac: {mac})"
        );
        // A one-key shortcut is not the first press of a two-key one in the same place.
        for (label, scope) in &bound {
            let Some((first, _)) = label.split_once(' ') else {
                continue;
            };
            assert!(
                !bound
                    .iter()
                    .any(|(l, s)| l == first && (s == scope || *s == Scope::Any)),
                "{first} is a shortcut and the start of {label} (mac: {mac})"
            );
        }
    }
    assert!(find("Git: Commit").is_some() && find("No such command").is_none());
}

#[test]
fn a_more_specific_shortcut_is_tried_before_the_one_it_contains() {
    let position = |title: &str| {
        with_keys()
            .iter()
            .position(|(command, _)| command.title == title)
            .unwrap()
    };
    assert!(position("Show All Commands") < position("Go to File…"));
    assert!(position("File: Save As…") < position("File: Save"));
    assert!(position("Window: Close Window") < position("View: Close Tab"));
    assert!(position("File: New Window") < position("File: New File…"));
    assert!(position("Terminal: New Terminal") < position("View: Toggle Terminal"));
    assert!(position("View: Previous Tab") < position("View: Next Tab"));
    assert!(position("Go to Previous Change") < position("Go to Next Change"));
    // A scoped command is tried before an unscoped one on the same keys.
    if cfg!(target_os = "macos") {
        assert!(position("Terminal: Split Terminal") < position("View: Split Editor"));
    }
}

#[test]
fn a_shortcut_written_to_the_settings_reads_back_as_itself() {
    for (command, keys) in with_keys() {
        let read = crate::host::keys::parse_chord(&keys.chord());
        assert_eq!(
            read.map(Keys::label),
            Some(keys.label()),
            "{}: {}",
            command.title,
            keys.chord()
        );
    }
}

#[test]
fn the_defaults_that_differ_by_platform_follow_vs_code() {
    let label = |title: &str, mac: bool| {
        find(title)
            .unwrap()
            .keys_on(mac)
            .map(|keys| keys.label_for(mac))
            .unwrap_or_default()
    };
    for (title, mac, other) in [
        ("AI Chat: Open CLI Panel", "Cmd+L", "Ctrl+L"),
        ("Edit: Replace", "Cmd+Alt+F", "Ctrl+H"),
        ("Edit: Redo", "Cmd+Shift+Z", "Ctrl+Y"),
        ("Go: Back", "Ctrl+−", "Alt+⏴"),
        ("File: Save All", "Cmd+Alt+S", "Ctrl+K S"),
        ("Fold All", "Cmd+K Cmd+0", "Ctrl+K Ctrl+0"),
        ("Terminal: Split Terminal", "Cmd+\\", "Ctrl+Shift+5"),
        // The terminal keys are the Control key everywhere.
        ("View: Toggle Terminal", "Ctrl+`", "Ctrl+`"),
        ("File: Open Recent…", "Ctrl+R", "Ctrl+R"),
    ] {
        assert_eq!(label(title, true), mac, "{title} on macOS");
        assert_eq!(label(title, false), other, "{title} on Windows and Linux");
    }
}

#[test]
fn labels_follow_the_platform() {
    let palette = find("Show All Commands").unwrap().keys.unwrap();
    assert_eq!(palette.label_for(true), "Cmd+Shift+P");
    assert_eq!(palette.label_for(false), "Ctrl+Shift+P");
    // The terminal keys are Ctrl on every platform.
    let terminal = find("View: Toggle Terminal").unwrap().keys.unwrap();
    assert_eq!(terminal.label_for(true), terminal.label_for(false));
}

/// Whether the README names `text` as a command or key: quoted, bold or in code.
fn guide_names(readme: &str, text: &str) -> bool {
    [
        format!("“{text}”"),
        format!("**{text}**"),
        format!("`{text}`"),
        format!("| {text} |"),
    ]
    .iter()
    .any(|form| readme.contains(form.as_str()))
}

#[test]
fn the_keyboard_guide_lists_every_file_command() {
    let readme = include_str!("../../../../../Keys.md");
    // Commands with a shortcut are in the key table.
    let missing: Vec<&str> = COMMANDS
        .iter()
        .filter(|c| c.title.starts_with("File: ") || c.title.contains("Tabs"))
        .filter(|c| c.keys.is_none() && !guide_names(readme, c.title))
        .map(|c| c.title)
        .collect();
    assert!(missing.is_empty(), "Keys.md does not name: {missing:?}");
}

#[test]
fn the_keyboard_guide_lists_every_shortcut() {
    let readme = include_str!("../../../../../Keys.md");
    // Both platforms' defaults, whichever this build is for.
    let missing: Vec<String> = [true, false]
        .into_iter()
        .flat_map(|mac| {
            COMMANDS.iter().filter_map(move |command| {
                Some((command.title, command.keys_on(mac)?.label_for(mac)))
            })
        })
        .filter(|(_, label)| !guide_names(readme, label))
        .map(|(title, label)| format!("{label} ({title})"))
        .collect();
    assert!(
        missing.is_empty(),
        "Keys.md has no key entry for: {missing:?}"
    );
}

#[test]
fn command_l_opens_the_separate_cli_panel() {
    let command = find("AI Chat: Open CLI Panel").unwrap();
    assert!(matches!((command.action)(), Action::OpenCliChat));
    for mac in [true, false] {
        let keys = command.keys_on(mac).unwrap();
        assert_eq!(keys.key, Key::L);
        assert!(!keys.shell_first);
    }
    assert!(
        find("Agent: Add Editor Context to Chat")
            .unwrap()
            .keys_on(true)
            .is_none()
    );
}
