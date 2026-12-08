//! Right-click menus: one table for every view.
//!
//! A view says what was right-clicked with a [`Target`] and one call to [`attach`]. On that
//! click the app asks [`items`] once for the menu's entries, keeps them while the menu is
//! open, and draws them with [`show`]. Every entry is an [`Action`] the app already knows
//! how to run, so a menu adds no logic of its own.
//!
//! Entries are sorted into the [`Section`]s, which every menu shows in the same order with a
//! separator between them. An entry that cannot apply to the target is left out; one that
//! applies but cannot run now is shown disabled, with the reason as its tooltip.
//!
//! The entries for each kind of target live beside this file: `tree` (files and folders),
//! `editor` (text, tabs and search results), `changes` (Source Control and diffs),
//! `terminal` and `plugins`. `popup` opens and draws a menu; [`key`] names the widgets
//! menus attach to.

use std::path::{Path, PathBuf};

use tiny_git::{Change, DiffKind};
use tiny_plugin::{MenuPlace, ResultMode};

use crate::app::Action;
use crate::scm::panel::Group;

mod changes;
mod editor;
pub mod key;
mod plugins;
mod popup;
mod terminal;
mod tree;
mod workspace;

#[cfg(test)]
mod tests;

pub use key::scripted_key;
pub use popup::{
    Open, Shown, any_open, attach, attach_row, open_scripted, publish, show, take_request,
};

/// The groups of a menu, in the order every menu shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// Closing editor tabs: first, as VS Code's tab menu has it.
    Close,
    Open,
    New,
    Clipboard,
    CopyAs,
    Find,
    Change,
    Modify,
    Window,
    /// Showing the file elsewhere: Finder, the Files view.
    Reveal,
    Plugins,
}

/// The text selected in the editor when its menu opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub text: String,
    /// Where it is in the file, in characters from the start.
    pub range: (usize, usize),
}

/// What an editor tab shows of its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabShows {
    /// The file as text.
    Text,
    /// The file as the system's web view draws it.
    Preview,
    /// No file: a diff, a commit, a web page, output.
    Other,
}

/// What was right-clicked, with the data its entries need. Paths may be relative to the
/// folder; [`items`] resolves them.
#[derive(Debug, Clone)]
pub enum Target {
    File {
        path: PathBuf,
    },
    Folder {
        path: PathBuf,
    },
    /// The empty part of the file tree: the folder itself.
    TreeBlank,
    EditorText {
        path: PathBuf,
        /// The first and last line (1-based) of the selection, or the line of the caret.
        line: u32,
        end_line: u32,
        selection: Option<Selection>,
    },
    EditorTab {
        index: usize,
        /// How many tabs the strip has.
        count: usize,
        path: Option<PathBuf>,
        shows: TabShows,
    },
    Change {
        change: Change,
        kind: DiffKind,
    },
    /// The header of Staged Changes or Changes.
    ChangeGroup {
        group: Group,
    },
    Commit {
        hash: String,
        subject: String,
    },
    SearchMatch {
        path: PathBuf,
        line: u32,
        text: String,
    },
    DiffLine {
        path: PathBuf,
        kind: DiffKind,
        hunk: usize,
        /// The line's number in the file, when it has one there.
        line: Option<u32>,
        text: String,
        /// How many changed lines are selected in the diff.
        selected: usize,
    },
    Terminal {
        selection: Option<String>,
    },
    TerminalTab {
        index: usize,
        count: usize,
    },
    /// A row of a plugin's view.
    PluginRow {
        label: String,
        path: Option<String>,
        line: Option<u32>,
    },
    /// A plugin's status bar item (`MenuPlace::Status`).
    PluginStatus {
        plugin: usize,
    },
    /// A plugin panel's header tab (`MenuPlace::Panel`).
    PluginPanel {
        plugin: usize,
    },
    /// A row in the Welcome screen's `Recent` section.
    RecentEntry {
        key: String,
        spec: tiny_config::WorkspaceSpec,
        pinned: bool,
    },
    /// A root folder header inside a multi-root Explorer view.
    WorkspaceRoot {
        path: PathBuf,
        can_remove: bool,
    },
}

/// A menu entry a plugin adds with `[[menu]]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    /// The plugin's place in the app's list, and its name.
    pub plugin: usize,
    pub name: String,
    pub command: String,
    pub title: String,
    pub place: MenuPlace,
    /// Lower-case file extensions the entry is for; empty for every file.
    pub extensions: Vec<String>,
    /// Only with selected text.
    pub selection: bool,
    pub result: ResultMode,
}

/// What a plugin's menu entry was chosen on, handed to the plugin with its command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginCall {
    pub place: MenuPlace,
    /// Relative to the folder.
    pub path: Option<PathBuf>,
    pub line: Option<u32>,
    pub end_line: Option<u32>,
    pub selection: Option<Selection>,
    pub result: ResultMode,
}

/// What [`items`] needs to know besides the target.
pub struct Env<'a> {
    pub root: &'a Path,
    /// The folder is not trusted: nothing runs in it.
    pub restricted: bool,
    /// A delete goes to the system's Trash, so it does not have to ask.
    pub trash: bool,
    /// The app has a web view to preview images, PDF and HTML files with.
    pub previews: bool,
    pub changes: &'a [Change],
    pub plugins: &'a [PluginEntry],
}

/// One entry of a menu.
#[derive(Debug, Clone)]
pub struct Item {
    pub title: String,
    pub section: Section,
    pub action: Action,
    /// Why the entry cannot run now. It is shown disabled with this as its tooltip.
    pub disabled: Option<&'static str>,
    /// The palette command the entry stands for: its shortcut is shown beside the title.
    pub command: Option<&'static str>,
    /// The submenu the entry is in: a plugin's name, when it adds three entries or more.
    pub group: Option<String>,
}

impl Item {
    fn new(section: Section, title: &str, action: Action) -> Self {
        Self {
            title: title.to_owned(),
            section,
            action,
            disabled: None,
            command: None,
            group: None,
        }
    }

    fn command(mut self, command: &'static str) -> Self {
        self.command = Some(command);
        self
    }

    fn disabled_when(mut self, off: bool, reason: &'static str) -> Self {
        self.disabled = off.then_some(reason);
        self
    }
}

const NO_SHELL: &str = "Trust this folder to open a terminal here";
const NO_SELECTION: &str = "Select text first";

/// The entries of the menu for `target`, in the order they are shown.
pub fn items(target: &Target, env: &Env) -> Vec<Item> {
    let root = env.root;
    let mut list = match target {
        Target::File { path } => tree::file(env, path),
        Target::Folder { path } => tree::folder(env, path),
        Target::TreeBlank => tree::blank(env),
        Target::EditorText {
            path,
            line,
            selection,
            ..
        } => editor::text(env, path, *line, selection.as_ref()),
        Target::EditorTab {
            index,
            count,
            path,
            shows,
        } => editor::tab(env, *index, *count, path.as_deref(), *shows),
        Target::Change { change, kind } => changes::change(root, change, *kind),
        Target::ChangeGroup { group } => changes::group(env, *group),
        Target::Commit { hash, subject } => changes::commit(hash, subject),
        Target::SearchMatch { path, line, text } => editor::search_match(root, path, *line, text),
        Target::DiffLine {
            path,
            kind,
            hunk,
            line,
            text,
            selected,
        } => changes::diff_line(root, path, *kind, *hunk, *line, text, *selected),
        Target::Terminal { selection } => terminal::terminal(selection.is_some()),
        Target::TerminalTab { index, count } => terminal::tab(*index, *count),
        Target::PluginRow { label, path, line } => {
            plugins::row(root, label, path.as_deref(), *line)
        }
        Target::PluginStatus { .. } | Target::PluginPanel { .. } => Vec::new(),
        Target::RecentEntry { key, spec, pinned } => workspace::recent_entry(key, spec, *pinned),
        Target::WorkspaceRoot { path, can_remove } => {
            workspace::workspace_root(env, path, *can_remove)
        }
    };
    plugins::add(&mut list, target, env);
    // Stable: within a section the entries keep the order above.
    list.sort_by_key(|item| item.section);
    list
}
