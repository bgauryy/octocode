use std::collections::HashSet;

use super::*;

#[test]
fn names_and_shortcuts_are_unique() {
    let titles: HashSet<_> = COMMANDS.iter().map(|command| command.title).collect();
    assert_eq!(titles.len(), COMMANDS.len(), "two commands share a name");
    let combos: HashSet<_> = with_keys()
        .iter()
        .map(|(_, keys)| keys.label_for(false))
        .collect();
    assert_eq!(
        combos.len(),
        with_keys().len(),
        "two commands share a shortcut"
    );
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
    assert!(position("File: Open Recent…") < position("Go to File…"));
    assert!(position("File: Save As…") < position("File: Save"));
    assert!(position("File: Save All") < position("File: Save"));
    assert!(position("Window: Close Window") < position("View: Close Tab"));
    assert!(position("File: New Window") < position("File: New File…"));
    assert!(position("File: Open Folder…") < position("File: Open…"));
    assert!(position("Terminal: New Terminal") < position("View: Toggle Terminal"));
    assert!(position("View: Previous Tab") < position("View: Next Tab"));
    assert!(position("Go to Previous Change") < position("Go to Next Change"));
    assert!(position("Edit: Redo") < position("Edit: Undo"));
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

#[test]
fn the_readme_lists_every_file_command() {
    let readme = include_str!("../../../../../README.md");
    for command in COMMANDS {
        // Commands with a shortcut are in the key table.
        let file = command.title.starts_with("File: ") || command.title.contains("Tabs");
        if file && command.keys.is_none() {
            assert!(
                readme.contains(&format!("“{}”", command.title)),
                "README.md does not name the command “{}”",
                command.title
            );
        }
    }
}

#[test]
fn the_readme_lists_every_shortcut() {
    let readme = include_str!("../../../../../README.md");
    for (command, keys) in with_keys() {
        let label = keys.label_for(true).replace("Cmd+", "Cmd/Ctrl+");
        assert!(
            readme.contains(&format!("| {label} |")),
            "README.md has no row for {label} ({})",
            command.title
        );
    }
}
