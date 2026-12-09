//! The entries plugins add: where they show and how they are grouped.

use std::path::Path;

use tiny_core::plugin::{MenuPlace, ResultMode};

use super::{changes, entry, env, plugins, selection, titles};
use crate::app::Action;
use crate::shell::menu::{Item, Section, Target, items};

#[test]
fn plugin_entries_follow_their_place_extension_and_selection() {
    let changes = changes();
    let mut explain = entry(0, "todo.explain", MenuPlace::Editor);
    explain.extensions = vec!["rs".to_owned(), "ts".to_owned()];
    explain.selection = true;
    let mut sort = entry(0, "sort.lines", MenuPlace::Editor);
    sort.result = ResultMode::Replace;
    let plugins = [explain, sort, entry(1, "file.info", MenuPlace::File)];
    let env = env(&changes, &plugins);
    let editor = |path: &str, selection| Target::EditorText {
        path: path.into(),
        line: 5,
        end_line: 6,
        selection,
    };
    let of = |target: &Target| -> Vec<Item> {
        items(target, &env)
            .into_iter()
            .filter(|item| item.section == Section::Plugins)
            .collect()
    };

    // In a Rust file with a selection: both editor entries, last in the menu.
    let target = editor("src/Both.RS", Some(selection()));
    let all = items(&target, &env);
    assert_eq!(all.last().unwrap().section, Section::Plugins);
    let rust = of(&target);
    assert_eq!(titles(&rust), ["Run todo.explain", "Run sort.lines"]);
    assert!(rust.iter().all(|item| item.group.is_none()));
    let Action::RunPluginItem {
        plugin,
        command,
        title,
        call,
    } = &rust[1].action
    else {
        panic!("a plugin entry runs its plugin");
    };
    assert_eq!((*plugin, command.as_str()), (0, "sort.lines"));
    assert_eq!(title, "Plugin 0: Run sort.lines");
    assert_eq!(call.place, MenuPlace::Editor);
    assert_eq!(call.path.as_deref(), Some(Path::new("src/Both.RS")));
    assert_eq!((call.line, call.end_line), (Some(5), Some(6)));
    assert_eq!(call.selection, Some(selection()));
    assert_eq!(call.result, ResultMode::Replace);

    // Without a selection, or in a Markdown file, the filtered entry is not there.
    assert_eq!(
        titles(&of(&editor("src/both.rs", None))),
        ["Run sort.lines"]
    );
    assert_eq!(
        titles(&of(&editor("notes.md", Some(selection())))),
        ["Run sort.lines"]
    );
    // Each place has its own entries.
    let file = of(&Target::File {
        path: "notes.md".into(),
    });
    assert_eq!(titles(&file), ["Run file.info"]);
    assert!(of(&Target::Folder { path: "src".into() }).is_empty());
    assert!(
        of(&Target::Commit {
            hash: String::new(),
            subject: String::new()
        })
        .is_empty()
    );
}

#[test]
fn a_plugin_with_three_entries_gets_a_submenu() {
    let changes = changes();
    let plugins = plugins();
    let env = env(&changes, &plugins);
    let items = items(&Target::Terminal { selection: None }, &env);
    let grouped: Vec<_> = items
        .iter()
        .filter(|item| item.section == Section::Plugins)
        .map(|item| (item.title.as_str(), item.group.as_deref()))
        .collect();
    assert_eq!(
        grouped,
        [
            ("Run solo", None),
            ("Run one", Some("Plugin 1")),
            ("Run two", Some("Plugin 1")),
            ("Run three", Some("Plugin 1")),
        ]
    );
}
