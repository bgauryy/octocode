//! The editor area's tabs: what each shows, opening, switching and closing them.

use std::path::Path;

use crate::editor::files::{Editor, Viewer};
use crate::scm::commit::CommitView;
use crate::shell::web::WebTab;

use super::App;
use super::actions::{Action, OnActive};
use super::file_ops::Unsaved;
use super::msg::Msg;
use super::settings::CONFIG_TEMPLATE;

#[expect(
    clippy::large_enum_variant,
    reason = "open tabs live in a small Vec<Tab> mutated in place without value-copy churn"
)]
pub enum Tab {
    Diff,
    Editor(Editor),
    /// A file too large to edit, or not UTF-8: read-only.
    Viewer(Viewer),
    /// A web page, or a file shown by the system's web view (image, SVG, PDF, HTML).
    Web(WebTab),
    /// What one commit changed, read-only.
    Commit(CommitView),
    /// Unified multi-file agent changeset review (`Accept` / `Reject` / `Stage`).
    MultiReview(Box<crate::scm::diff::multi_buffer::MultiBufferReview>),
    Output {
        title: String,
        text: String,
    },
    /// Full-canvas Welcome home screen (`--welcome`, empty launch, or `File: Close Folder`).
    Welcome,
}

impl Tab {
    /// The file a tab shows, for the tabs that show one.
    pub(crate) fn path(&self) -> Option<&Path> {
        match self {
            Self::Editor(editor) => Some(&editor.path),
            Self::Viewer(viewer) => Some(&viewer.path),
            Self::Web(tab) => tab.preview_of.as_deref(),
            Self::Diff
            | Self::Output { .. }
            | Self::Commit(_)
            | Self::MultiReview(_)
            | Self::Welcome => None,
        }
    }
}

/// A view of the side bar, chosen on the rail.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SideView {
    SourceControl,
    Files,
    Search,
    Plugins,
}

impl SideView {
    pub const ALL: [Self; 4] = [
        Self::SourceControl,
        Self::Files,
        Self::Search,
        Self::Plugins,
    ];

    /// The name saved in a session and taken by the scripted run.
    pub fn id(self) -> &'static str {
        match self {
            Self::SourceControl => "scm",
            Self::Files => "files",
            Self::Search => "search",
            Self::Plugins => "plugins",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::SourceControl => "Source Control",
            Self::Files => "Files",
            Self::Search => "Search",
            Self::Plugins => "Plugins",
        }
    }
}

impl App {
    pub(crate) fn open_tab(&mut self, tab: Tab) {
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        self.ui_state
            .record_active(self.active_tab, self.tabs.len());
    }

    /// Shows a file in a tab: as a preview when the system's web view can show it (images,
    /// SVG, PDF, HTML), else as text.
    pub(crate) fn open_file_at(&mut self, path: &Path, line: Option<u32>, activate: bool) {
        let full = self.resolve_workspace_path(path);
        if activate
            && let Some(cur) = self.current_jump_entry()
            && (cur.path != full || line.is_some_and(|l| l != cur.line))
        {
            self.jump_history.record(cur);
        }
        if !crate::shell::web::is_previewed(&full) || !crate::shell::web::EMBEDDED {
            return self.open_text(&full, line, activate);
        }
        let is_restricted = self
            .owning_root(&full)
            .map_or(self.restricted && full.starts_with(&self.root), |(_, r)| r);
        if is_restricted {
            // A page, an SVG or a PDF can carry scripts; this folder's are not trusted.
            return self.notify(
                "Trust this folder to preview its files; “Open as text” is not affected",
                true,
            );
        }
        let existing = self.tabs.iter().position(
            |tab| matches!(tab, Tab::Web(web) if web.preview_of.as_deref() == Some(full.as_path())),
        );
        match existing {
            Some(index) if activate => self.active_tab = index,
            Some(_) => {}
            None => {
                self.tabs.push(Tab::Web(WebTab::preview(&full)));
                if activate {
                    self.active_tab = self.tabs.len() - 1;
                }
            }
        }
    }

    /// Shows a file as text in a tab, at `line` (1-based) when given. The file is read on a
    /// background thread; `activate` switches to its tab when it arrives.
    pub(crate) fn open_text(&mut self, full: &Path, line: Option<u32>, activate: bool) {
        let full = full.to_owned();
        let existing = self.tabs.iter().position(|tab| {
            matches!(tab, Tab::Editor(_) | Tab::Viewer(_))
                && tab.path().is_some_and(|open| open == full)
        });
        if let Some(index) = existing {
            match &mut self.tabs[index] {
                Tab::Editor(editor) => editor.scroll_to_line = line.or(editor.scroll_to_line),
                Tab::Viewer(viewer) => viewer.scroll_to_line = line.or(viewer.scroll_to_line),
                Tab::Diff
                | Tab::Output { .. }
                | Tab::Web(_)
                | Tab::Commit(_)
                | Tab::MultiReview(_)
                | Tab::Welcome => {}
            }
            if activate {
                self.active_tab = index;
                self.ui_state.record_active(index, self.tabs.len());
            }
            return;
        }
        // Asked again before the first read came back: one tab is enough.
        if !self.opening_paths.insert(full.clone()) {
            return;
        }
        self.opening += 1;
        let language = self.languages.shared(&full);
        self.spawn(move || Msg::Opened {
            result: crate::editor::files::open(&full, language),
            path: full,
            line,
            activate,
        });
    }

    pub(super) fn open_settings(&mut self) {
        let path = self.config_file.path().to_owned();
        if !path.exists()
            && let Err(err) = std::fs::write(&path, CONFIG_TEMPLATE)
        {
            return self.notify(format!("could not create {}: {err}", path.display()), true);
        }
        self.open_file_at(&path, None, true);
    }

    /// Points the tabs of a renamed file, or of the files in a renamed folder, at the new
    /// path. Unsaved text stays in its tab and saves to the new path.
    pub(super) fn tabs_follow(&mut self, from: &Path, to: &Path) {
        let mut moved = Vec::new();
        for tab in &mut self.tabs {
            let Some(rest) = tab.path().and_then(|open| open.strip_prefix(from).ok()) else {
                continue;
            };
            let new = if rest.as_os_str().is_empty() {
                to.to_owned()
            } else {
                to.join(rest)
            };
            match tab {
                Tab::Editor(editor) => {
                    let old = std::mem::replace(&mut editor.path, new.clone());
                    moved.push((old, new, editor.text.clone()));
                }
                Tab::Viewer(viewer) => viewer.path = new,
                Tab::Web(web) => *web = WebTab::preview(&new),
                Tab::Diff
                | Tab::Output { .. }
                | Tab::Commit(_)
                | Tab::MultiReview(_)
                | Tab::Welcome => {}
            }
        }
        // The language server knows the file by its path: close the old one, open the new.
        for (old, new, text) in moved {
            self.diagnostics.remove(&old);
            self.lsp_close(&old);
            self.lsp_sync(&new, text, false);
        }
    }

    /// The action a palette command for "the file on show" stands for, if it has one now.
    pub(super) fn on_active(&mut self, command: OnActive) -> Option<Action> {
        // A rename while the Files view has the keyboard (F2) is for its selected row.
        if command == OnActive::Rename
            && crate::editor::files::tree_focused(&self.ctx)
            && let Some(selected) = crate::editor::files::selected(&self.ctx)
        {
            return Some(Action::Rename(selected));
        }
        let path = self
            .tabs
            .get(self.active_tab)
            .and_then(Tab::path)
            .map(Path::to_owned);
        // New files go beside the file on show, or in the open folder.
        let folder = || {
            path.as_deref()
                .and_then(Path::parent)
                .filter(|dir| self.owning_root(dir).is_some())
                .unwrap_or(&self.root)
                .to_owned()
        };
        match command {
            OnActive::NewFile | OnActive::NewFolder if self.workspace_spec.is_empty() => {
                return Some(Action::PromptOpenFolder);
            }
            OnActive::NewFile => return Some(Action::NewFile(folder())),
            OnActive::NewFolder => return Some(Action::NewFolder(folder())),
            OnActive::CloseOtherTabs => return Some(Action::CloseOtherTabs(self.active_tab)),
            _ => {}
        }
        let Some(path) = path else {
            self.notify("This command is for the file in the tab on show", true);
            return None;
        };
        Some(match command {
            OnActive::Rename => Action::Rename(path),
            OnActive::Duplicate => Action::Duplicate(path),
            OnActive::Delete => Action::ConfirmDelete(path),
            OnActive::CopyPath => Action::CopyText(path.display().to_string()),
            OnActive::CopyRelativePath => {
                Action::CopyText(self.inside(&path)?.display().to_string())
            }
            OnActive::Reveal => Action::Reveal(path),
            OnActive::NewFile | OnActive::NewFolder | OnActive::CloseOtherTabs => return None,
        })
    }

    /// Closes the tabs `closing` picks, by their place in the strip. A tab with unsaved
    /// edits stays until the user has answered for it. `stay_on` is the tab to show after.
    pub(super) fn close_tabs(&mut self, closing: impl Fn(usize) -> bool, stay_on: Option<usize>) {
        let mut stay_on = stay_on;
        for index in (0..self.tabs.len()).rev() {
            if !closing(index) {
                continue;
            }
            if self.autosave_on() {
                self.save_tab(index, false);
            }
            match &self.tabs[index] {
                Tab::Editor(editor) if editor.dirty => self.close_queue.push(editor.path.clone()),
                _ => {
                    self.close_tab(index);
                    // The tabs after a closed one move one place down.
                    if let Some(stay_on) = &mut stay_on
                        && index < *stay_on
                    {
                        *stay_on -= 1;
                    }
                }
            }
        }
        if let Some(stay_on) = stay_on.filter(|index| *index < self.tabs.len()) {
            self.active_tab = stay_on;
        }
    }

    /// Closes a tab, asking first when it holds unsaved edits.
    pub(crate) fn ask_close_tab(&mut self, index: usize) {
        // With saving on, closing saves; only edits that could not be saved ask.
        if self.autosave_on() {
            self.save_tab(index, false);
        }
        if matches!(self.tabs.get(index), Some(Tab::Editor(editor)) if editor.dirty) {
            self.unsaved = self.tabs[index]
                .path()
                .map(|path| Unsaved::Tab(path.to_owned()));
        } else {
            self.close_tab(index);
        }
    }

    pub(crate) fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if matches!(self.tabs.get(index), Some(Tab::Diff)) {
            self.selected = None;
            self.diff = None;
            self.watch_selected();
        }
        if let Tab::Editor(editor) = self.tabs.remove(index) {
            let closed_path = editor.path.clone();
            self.lsp_close(&closed_path);
            self.keep_history(editor);
            let rel = self.rel_posix(&closed_path);
            self.emit_plugin_event(
                "file:closed",
                rel.as_deref(),
                None,
                serde_json::json!({ "path": rel }),
            );
        }
        let was_active = self.active_tab == index;
        let mru_fallback = self.ui_state.on_tab_closed(index);
        if was_active && let Some(prev) = mru_fallback.filter(|&i| i < self.tabs.len()) {
            self.active_tab = prev;
        } else if self.active_tab >= index {
            self.active_tab = self.active_tab.saturating_sub(1);
        }
    }

    /// Shows a side-bar view; choosing the one on show hides the side bar.
    pub(crate) fn show_view(&mut self, view: SideView) {
        if self.show_sidebar && self.active_rail_plugin.is_none() && self.side_view == view {
            if view == SideView::Search {
                self.search.cancel_running();
            }
            self.show_sidebar = false;
            return;
        }
        self.active_rail_plugin = None;
        self.show_sidebar = true;
        self.side_view = view;
        if view == SideView::Files {
            if !self.tree.is_loaded() {
                self.tree_stale = false;
            } else if std::mem::take(&mut self.tree_stale) {
                self.tree.refresh();
                for extra in &mut self.extra_roots {
                    extra.tree.refresh();
                }
            }
        }
        if view == SideView::Plugins {
            // The plugin panels hidden with their close button come back with the view.
            (self.show_plugin_right, self.show_plugin_bottom) = (true, true);
            for index in 0..self.plugins.len() {
                self.refresh_views(index, true);
            }
        }
    }
}

/// The editor tab of `path` among `tabs`, if one is open. A free function, so the caller can
/// keep using other fields of the window while it holds the editor.
pub(crate) fn editor_mut<'a>(tabs: &'a mut [Tab], path: &Path) -> Option<&'a mut Editor> {
    tabs.iter_mut().find_map(|tab| match tab {
        Tab::Editor(editor) if editor.path == path => Some(editor),
        _ => None,
    })
}

/// The index of the editor tab of `path` among `tabs`.
pub(crate) fn editor_index(tabs: &[Tab], path: &Path) -> Option<usize> {
    tabs.iter()
        .position(|tab| matches!(tab, Tab::Editor(editor) if editor.path == path))
}

/// [`editor_mut`], to read.
pub(crate) fn editor_ref<'a>(tabs: &'a [Tab], path: &Path) -> Option<&'a Editor> {
    tabs.iter().find_map(|tab| match tab {
        Tab::Editor(editor) if editor.path == path => Some(editor),
        _ => None,
    })
}
