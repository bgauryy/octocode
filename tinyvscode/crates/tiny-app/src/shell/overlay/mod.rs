//! The pop-up list at the top of the window: quick open, commands and branches; and the
//! prompt that asks for a file or folder name.
//!
//! `list` ranks, draws and answers the lists; `prompt` is the name box.

use eframe::egui::{self, Context};

use crate::app::App;
use tiny_ui::design;

mod file_nav;
mod lean_overlays;
mod list;
mod open_path;
mod prompt;
mod recent;
mod row;

#[cfg(test)]
mod tests;

pub use prompt::NameFor;
pub(crate) use row::{Span, append_marked, marks};

/// Rows shown at once. The list is a view of the best matches; typing narrows it.
const VISIBLE_ROWS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayKind {
    Files,
    Commands,
    Branches,
    /// The color themes; moving through the list previews each one.
    Themes,
    /// The items of this folder in the app's trash, newest first, to restore one.
    Deleted,
    /// One line of text: a name for a new file or folder, or a new name.
    Prompt(NameFor),
    /// Fuzzy recent project & warm workspace switcher (`File: Open Recent…`).
    Recent,
    /// Path input + native OS dialog fallback for opening/saving folders & workspace files.
    OpenPath(crate::app::workspace::PathPurpose),
    /// `Cmd/Ctrl+T` (`Go to Symbol in Workspace…`).
    Symbols,
    /// `Cmd/Ctrl+Shift+O` or `@` in Quick Open (`Go to Symbol in Editor…`).
    FileSymbols,
    /// `Ctrl+G` or `:line[:col]` in Quick Open (`Go to Line…`).
    GotoLine,
    /// `Shift+F12` LSP references picker.
    References(Vec<tiny_core::lsp::Location>),
    /// Extended LSP jump picker (`TypeDefinition`, `Implementation`, `Declaration`).
    Locations {
        target: tiny_core::lsp::NavTarget,
        locations: Vec<tiny_core::lsp::Location>,
    },
    /// `Cmd/Ctrl+.` LSP quick fixes / code actions picker.
    CodeActions(Vec<tiny_core::lsp::CodeActionItem>),
    /// `Cmd/Ctrl+Shift+B` (`Tasks: Run Task…`).
    Tasks,
    /// `View: Show File Timeline` (Git commits + local file-save snapshots).
    Timeline,
    /// `Profiles: Switch Profile…` (isolated stack profiles).
    Profiles,
}

/// Whether the pointer was pressed outside the overlay's window on this frame. That closes
/// the overlay as Escape does, as VS Code's Quick Open closes when it loses focus and Zed's
/// modals close on a press outside them.
fn pressed_outside(ctx: &Context, window: Option<egui::Rect>) -> bool {
    ctx.input(|input| {
        outside(
            window,
            input.pointer.any_pressed(),
            input.pointer.press_origin(),
        )
    })
}

fn outside(window: Option<egui::Rect>, pressed: bool, at: Option<egui::Pos2>) -> bool {
    pressed && matches!((window, at), (Some(window), Some(at)) if !window.contains(at))
}

/// The width inside a pop-up list's frame: [`design::OVERLAY_WIDTH`] with the frame, or
/// [`design::OVERLAY_SHARE`] of a narrower window.
fn overlay_width(ctx: &Context) -> f32 {
    let outer = design::OVERLAY_WIDTH.min(design::OVERLAY_SHARE * ctx.content_rect().width());
    outer - 2.0 * f32::from(design::PAD)
}

/// Dims what is behind the overlay, so it does not read as part of the views it covers.
/// Panels draw on the background layer too, and were drawn before this.
fn dim_behind(ctx: &Context, app: &App) {
    ctx.layer_painter(egui::LayerId::background()).rect_filled(
        ctx.content_rect(),
        0.0,
        app.theme.background.gamma_multiply(0.55),
    );
}

#[derive(Default)]
pub(super) enum LoadState<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
}

pub struct Overlay {
    kind: OverlayKind,
    query: String,
    cursor: usize,
    fresh: bool,
    /// The rows on show, and the query and candidate count they were ranked for. Ranking
    /// reads every candidate, so it runs when one of the two changes, not on every frame.
    rows: Vec<String>,
    rows_for: Option<(String, usize)>,
    /// Where each file row's name starts (after its folder), for the files list.
    name_at: Vec<usize>,
    /// Each command row's shortcut, and the parts of each row the query matched; made with
    /// the rows.
    details: Vec<Option<String>>,
    marks: Vec<Vec<std::ops::Range<usize>>>,
    /// The cursor moved by a key: scroll its row into view on this frame.
    follow: bool,
    /// The theme on preview, in the theme picker.
    previewed: Option<String>,
    /// Why the prompt's name was refused, shown under the box until the text changes.
    error: Option<String>,
    /// The prompt's name was sent and its result has not come back yet.
    waiting: bool,
    tasks_cache: LoadState<Vec<crate::app::tasks_runner::TaskEntry>>,
    /// The folder listing behind the Open Path candidates, read when the typed path changes.
    path_candidates: Option<open_path::PathCandidates>,
    timeline_cache: Option<(
        std::path::PathBuf,
        LoadState<Vec<crate::editor::timeline::TimelineEntry>>,
    )>,
}

/// How a `[tasks]` entry of the settings is listed.
const TASK_PREFIX: &str = "Task: ";
const TRUST: &str = "Trust This Folder";

impl Overlay {
    pub fn new(kind: OverlayKind) -> Self {
        let query = match &kind {
            OverlayKind::Prompt(what) => what.start().0,
            _ => String::new(),
        };
        Self {
            kind,
            query,
            cursor: 0,
            fresh: true,
            rows: Vec::new(),
            rows_for: None,
            name_at: Vec::new(),
            details: Vec::new(),
            marks: Vec::new(),
            follow: false,
            previewed: None,
            error: None,
            waiting: false,
            tasks_cache: LoadState::Idle,
            path_candidates: None,
            timeline_cache: None,
        }
    }

    pub fn set_tasks_loaded(&mut self, tasks: Vec<crate::app::tasks_runner::TaskEntry>) {
        self.tasks_cache = LoadState::Ready(tasks);
        self.rows_for = None;
    }

    pub fn set_timeline_loaded(
        &mut self,
        path: std::path::PathBuf,
        entries: Vec<crate::editor::timeline::TimelineEntry>,
    ) {
        if self
            .timeline_cache
            .as_ref()
            .is_none_or(|(wanted, _)| wanted == &path)
        {
            self.timeline_cache = Some((path, LoadState::Ready(entries)));
            self.rows_for = None;
        }
    }

    pub fn invalidate_candidates(&mut self) {
        self.rows_for = None;
    }

    /// What the overlay lists, for a scripted run's report.
    pub fn kind(&self) -> &OverlayKind {
        &self.kind
    }

    /// Whether this is the prompt for a name.
    pub fn is_prompt(&self) -> bool {
        matches!(self.kind, OverlayKind::Prompt(_))
    }

    #[cfg(any(test, feature = "scripted"))]
    /// For a scripted run: types `name` into the prompt and presses Enter.
    pub fn type_name(&mut self, name: &str) -> Option<crate::app::Action> {
        let OverlayKind::Prompt(what) = &self.kind else {
            return None;
        };
        name.clone_into(&mut self.query);
        if let Some(problem) = what.problem(name) {
            self.error = Some(problem.to_owned());
            return None;
        }
        self.waiting = true;
        self.error = None;
        Some(crate::app::Action::Named(what.clone(), name.to_owned()))
    }

    /// The name was refused: the prompt stays open with the reason under the box.
    pub fn refuse(&mut self, reason: String) {
        self.error = Some(reason);
        self.waiting = false;
    }

    /// An overlay with text already typed into it.
    pub fn with_query(kind: OverlayKind, query: String) -> Self {
        Self {
            query,
            ..Self::new(kind)
        }
    }

    /// Draws the overlay. Returns `false` once it should close.
    pub fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        match &self.kind {
            OverlayKind::Prompt(what) => {
                let what = what.clone();
                self.show_prompt(ctx, app, &what)
            }
            OverlayKind::Recent => self.show_recent(ctx, app),
            OverlayKind::Symbols => self.show_symbols(ctx, app),
            OverlayKind::FileSymbols => self.show_file_symbols(ctx, app),
            OverlayKind::GotoLine => self.show_goto_line(ctx, app),
            OverlayKind::References(locs) => {
                let locs = locs.clone();
                self.show_references(ctx, app, &locs)
            }
            OverlayKind::Locations { target, locations } => {
                let (target, locations) = (*target, locations.clone());
                self.show_nav_locations(ctx, app, target, &locations)
            }
            OverlayKind::CodeActions(items) => {
                let items = items.clone();
                self.show_code_actions(ctx, app, &items)
            }
            OverlayKind::Tasks => self.show_tasks(ctx, app),
            OverlayKind::Timeline => self.show_timeline(ctx, app),
            OverlayKind::Profiles => self.show_profiles(ctx, app),
            OverlayKind::OpenPath(purpose) => {
                let purpose = *purpose;
                self.show_open_path(ctx, app, purpose)
            }
            _ => self.show_list(ctx, app),
        }
    }
}
