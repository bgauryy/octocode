//! Plugins in menus: the entries plugins add with `[[menu]]`, and the menu of a row of a
//! plugin's view.

use std::path::Path;

use tiny_core::plugin::{MenuPlace, ResultMode};

use super::{Env, Item, PluginCall, PluginEntry, Section, Selection, Target};
use crate::app::Action;

/// Where a plugin may add entries for this target, the file they are about, the lines and
/// the selected text.
fn plugin_call(target: &Target, env: &Env) -> Option<PluginCall> {
    let resolve = |path: &Path| env.root.join(path);
    let (place, path, lines, selection) = match target {
        Target::File { path } => (MenuPlace::File, Some(resolve(path)), None, None),
        Target::Folder { path } => (MenuPlace::Folder, Some(resolve(path)), None, None),
        Target::TreeBlank => (MenuPlace::Folder, Some(env.root.to_owned()), None, None),
        Target::EditorText {
            path,
            line,
            end_line,
            selection,
        } => (
            MenuPlace::Editor,
            Some(resolve(path)),
            Some((*line, *end_line)),
            selection.clone(),
        ),
        Target::EditorTab { path, .. } => {
            (MenuPlace::Tab, path.as_deref().map(resolve), None, None)
        }
        Target::Change { change, .. } => {
            (MenuPlace::Change, Some(resolve(&change.path)), None, None)
        }
        Target::SearchMatch { path, line, .. } => (
            MenuPlace::Search,
            Some(resolve(path)),
            Some((*line, *line)),
            None,
        ),
        Target::Terminal { selection } => (
            MenuPlace::Terminal,
            None,
            None,
            selection.as_ref().map(|text| Selection {
                text: text.clone(),
                range: (0, 0),
            }),
        ),
        Target::PluginRow { path, line, .. } => (
            MenuPlace::PluginRow,
            path.as_deref().map(|p| resolve(Path::new(p))),
            line.map(|l| (l, l)),
            None,
        ),
        Target::PluginStatus { .. } => (MenuPlace::Status, None, None, None),
        Target::PluginPanel { .. } => (MenuPlace::Panel, None, None, None),
        Target::ChangeGroup { .. }
        | Target::Commit { .. }
        | Target::DiffLine { .. }
        | Target::TerminalTab { .. }
        | Target::RecentEntry { .. }
        | Target::WorkspaceRoot { .. } => return None,
    };
    Some(PluginCall {
        place,
        // The folder itself is the empty relative path.
        path: path.map(|full| {
            full.strip_prefix(env.root)
                .map(Path::to_owned)
                .unwrap_or(full)
        }),
        line: lines.map(|(line, _)| line),
        end_line: lines.map(|(_, end)| end),
        selection,
        result: ResultMode::Tab,
    })
}

/// Adds the entries plugins add for this target, filtered by place, file extension and
/// selection. One or two entries of a plugin are listed; three or more go in a submenu
/// named after the plugin.
pub(super) fn add(list: &mut Vec<Item>, target: &Target, env: &Env) {
    let Some(call) = plugin_call(target, env) else {
        return;
    };
    let extension = call
        .path
        .as_deref()
        .and_then(Path::extension)
        .map(|extension| extension.to_string_lossy().to_lowercase());
    let owner_plugin = match target {
        Target::PluginStatus { plugin } | Target::PluginPanel { plugin, .. } => Some(*plugin),
        _ => None,
    };
    let fits = |entry: &PluginEntry| {
        entry.place == call.place
            && owner_plugin.is_none_or(|wanted| entry.plugin == wanted)
            && (!entry.selection || call.selection.is_some())
            && (entry.extensions.is_empty()
                || extension
                    .as_ref()
                    .is_some_and(|extension| entry.extensions.contains(extension)))
    };
    let chosen: Vec<&PluginEntry> = env.plugins.iter().filter(|entry| fits(entry)).collect();
    for entry in &chosen {
        let of_plugin = chosen
            .iter()
            .filter(|other| other.plugin == entry.plugin)
            .count();
        let mut item = Item::new(
            Section::Plugins,
            &entry.title,
            Action::RunPluginItem {
                plugin: entry.plugin,
                command: entry.command.clone(),
                title: format!("{}: {}", entry.name, entry.title),
                call: PluginCall {
                    result: entry.result,
                    ..call.clone()
                },
            },
        );
        item.group = (of_plugin >= 3).then(|| entry.name.clone());
        list.push(item);
    }
}

/// A row of a plugin's view: open the place it names, copy its path or its label.
pub(super) fn row(root: &Path, label: &str, path: Option<&str>, line: Option<u32>) -> Vec<Item> {
    let mut list = Vec::new();
    if let Some(path) = path {
        let full = root.join(path);
        list.push(Item::new(
            Section::Open,
            "Open",
            match line {
                Some(line) => Action::OpenFileAt(full.clone(), line),
                None => Action::OpenFile(full.clone()),
            },
        ));
        list.push(
            Item::new(
                Section::CopyAs,
                "Copy Path",
                Action::CopyText(full.display().to_string()),
            )
            .command("File: Copy Path"),
        );
    }
    list.push(Item::new(
        Section::CopyAs,
        "Copy Label",
        Action::CopyText(label.to_owned()),
    ));
    list
}
