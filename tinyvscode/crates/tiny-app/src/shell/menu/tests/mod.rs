//! The menu table's shared fixtures and the rules every menu follows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use tiny_core::git::{Change, DiffKind, parse_status};
use tiny_core::plugin::{MenuPlace, ResultMode};

use super::{Env, Item, PluginEntry, Section, Selection, TabShows, Target, items};
use crate::scm::panel::Group;

mod entries;
mod plugins;
mod popup;

const ROOT: &str = "/work/repo";

fn entry(plugin: usize, command: &str, place: MenuPlace) -> PluginEntry {
    PluginEntry {
        plugin,
        name: format!("Plugin {plugin}"),
        command: command.to_owned(),
        title: format!("Run {command}"),
        place,
        extensions: Vec::new(),
        selection: false,
        result: ResultMode::Tab,
    }
}

/// `both.rs` staged and changed again, `new.rs` untracked, `gone.rs` deleted.
fn changes() -> Vec<Change> {
    let raw = "1 MM N... 100644 100644 100644 a b src/both.rs\0\
               1 .D N... 100644 100644 000000 a b gone.rs\0? new.rs\0";
    parse_status(raw.as_bytes()).changes
}

fn env<'a>(changes: &'a [Change], plugins: &'a [PluginEntry]) -> Env<'a> {
    Env {
        root: Path::new(ROOT),
        restricted: false,
        trash: true,
        previews: true,
        changes,
        plugins,
    }
}

fn selection() -> Selection {
    Selection {
        text: "  needle here\nsecond line".to_owned(),
        range: (4, 30),
    }
}

/// One target of every kind, and the variations that change which entries apply.
fn targets(changes: &[Change]) -> Vec<Target> {
    let editor = |selection| Target::EditorText {
        path: "src/both.rs".into(),
        line: 12,
        end_line: 13,
        selection,
    };
    let tab = |index, count, path: Option<&str>, shows| Target::EditorTab {
        index,
        count,
        path: path.map(PathBuf::from),
        shows,
    };
    let diff = |kind, selected| Target::DiffLine {
        path: "src/both.rs".into(),
        kind,
        hunk: 1,
        line: Some(7),
        text: "let x = 1;".to_owned(),
        selected,
    };
    let mut targets = vec![
        Target::File {
            path: "src/both.rs".into(),
        },
        Target::File {
            path: format!("{ROOT}/logo.png").into(),
        },
        Target::File {
            path: "/elsewhere/config.toml".into(),
        },
        Target::Folder { path: "src".into() },
        Target::TreeBlank,
        editor(None),
        editor(Some(selection())),
        tab(0, 1, None, TabShows::Other),
        tab(2, 5, Some("src/both.rs"), TabShows::Text),
        tab(4, 5, Some("logo.png"), TabShows::Preview),
        tab(0, 2, Some("page.html"), TabShows::Text),
        Target::ChangeGroup {
            group: Group::Staged,
        },
        Target::ChangeGroup {
            group: Group::Changes,
        },
        Target::Commit {
            hash: "abc1234".to_owned(),
            subject: "Fix it".to_owned(),
        },
        Target::SearchMatch {
            path: "src/both.rs".into(),
            line: 3,
            text: "  found".to_owned(),
        },
        diff(DiffKind::Unstaged, 0),
        diff(DiffKind::Unstaged, 2),
        diff(DiffKind::Staged, 1),
        Target::Terminal { selection: None },
        Target::Terminal {
            selection: Some("text".to_owned()),
        },
        Target::TerminalTab { index: 0, count: 1 },
        Target::TerminalTab { index: 1, count: 3 },
        Target::PluginRow {
            label: "TODO: fix".to_owned(),
            path: Some("src/both.rs".to_owned()),
            line: Some(4),
        },
        Target::PluginRow {
            label: "plain".to_owned(),
            path: None,
            line: None,
        },
        Target::RecentEntry {
            key: "folder:/repo".to_owned(),
            spec: tiny_core::config::WorkspaceSpec::SingleFolder("/repo".into()),
            pinned: false,
        },
        Target::WorkspaceRoot {
            path: "/repo".into(),
            can_remove: true,
        },
    ];
    for change in changes {
        for kind in [DiffKind::Staged, DiffKind::Unstaged] {
            if change.is_in(kind) {
                targets.push(Target::Change {
                    change: change.clone(),
                    kind,
                });
            }
        }
    }
    targets
}

fn titles(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.title.as_str()).collect()
}

/// Plugin entries in every place: one plugin with a single entry, one with three.
fn plugins() -> Vec<PluginEntry> {
    let places = [
        MenuPlace::File,
        MenuPlace::Folder,
        MenuPlace::Editor,
        MenuPlace::Tab,
        MenuPlace::Change,
        MenuPlace::Search,
        MenuPlace::Terminal,
    ];
    places
        .into_iter()
        .flat_map(|place| {
            [
                entry(0, "solo", place),
                entry(1, "one", place),
                entry(1, "two", place),
                entry(1, "three", place),
            ]
        })
        .collect()
}

#[test]
fn every_menu_shows_its_sections_in_the_one_order() {
    let (changes, plugins) = (changes(), plugins());
    let mut seen = HashSet::new();
    for restricted in [false, true] {
        let env = Env {
            restricted,
            ..env(&changes, &plugins)
        };
        for target in targets(&changes) {
            let items = items(&target, &env);
            assert!(
                items.is_sorted_by_key(|item| item.section),
                "{target:?}: {:?}",
                titles(&items)
            );
            seen.extend(items.iter().map(|item| item.section as usize));
        }
    }
    // The sample targets reach every section, so the order is checked for each.
    assert_eq!(seen.len(), Section::Plugins as usize + 1);
}

#[test]
fn no_menu_names_two_entries_alike() {
    let (changes, plugins) = (changes(), plugins());
    let env = env(&changes, &plugins);
    for target in targets(&changes) {
        let items = items(&target, &env);
        let unique: HashSet<_> = items
            .iter()
            .map(|item| (item.group.as_deref(), item.title.as_str()))
            .collect();
        assert_eq!(
            unique.len(),
            items.len(),
            "{target:?}: {:?}",
            titles(&items)
        );
    }
}

#[test]
fn an_entry_is_named_as_its_palette_command() {
    let (changes, plugins) = (changes(), plugins());
    let env = env(&changes, &plugins);
    let mut checked = 0;
    for target in targets(&changes) {
        for item in items(&target, &env) {
            let Some(title) = item.command else { continue };
            assert!(
                crate::shell::commands::find(title).is_some(),
                "{} names the command {title}, which the palette does not have",
                item.title
            );
            // One command has one name: the palette's, without its "File:" or "Git:".
            if let Some(bare) = title
                .strip_prefix("File: ")
                .or_else(|| title.strip_prefix("Git: "))
            {
                assert_eq!(item.title, bare, "{target:?}");
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
    // And the other way: every "File:" command of the palette that acts on a file is
    // in the menu of a file or a folder.
    let mut in_menus: HashSet<String> = HashSet::new();
    for target in [
        Target::File {
            path: "src/both.rs".into(),
        },
        Target::Folder { path: "src".into() },
    ] {
        in_menus.extend(items(&target, &env).into_iter().map(|item| item.title));
    }
    for command in crate::shell::commands::COMMANDS {
        // Window, workspace, and active-buffer File commands live in the top File menu,
        // not on a single right-clicked tree entry.
        if let Some(bare) = command.title.strip_prefix("File: ")
            && !matches!(
                bare,
                "New Window"
                    | "Open…"
                    | "Open Folder…"
                    | "Open Folder in New Window…"
                    | "Open Workspace from File…"
                    | "Open Recent…"
                    | "Add Folder to Workspace…"
                    | "Save"
                    | "Save As…"
                    | "Save All"
                    | "Save Workspace As…"
                    | "Duplicate Workspace"
                    | "Toggle Auto Save"
                    | "Revert File"
                    | "Close Folder"
                    | "Undo File Operation"
                    | "Restore Deleted…"
            )
        {
            assert!(in_menus.contains(bare), "{bare} is in no file menu");
        }
    }
}
