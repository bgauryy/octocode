//! The prompt for a name: a new file or folder, or a new name for one.

use std::path::{Path, PathBuf};

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Align2, Context, Frame, Key, Margin};

use super::{Overlay, dim_behind, pressed_outside};
use crate::app::{Action, App};
use crate::look::design;

/// What a name typed into the prompt is for. Paths are full paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameFor {
    /// A new file in this folder; the name may hold folders to create (`dir/name`).
    NewFile(PathBuf),
    /// A new folder in this folder.
    NewFolder(PathBuf),
    /// A new name for this file or folder, in the same folder.
    Rename(PathBuf),
    /// Name of a new isolated stack profile (`<base_home>/profiles/<name>`).
    NewProfile,
    /// LSP symbol rename at `at` in `path`.
    RenameSymbol {
        path: PathBuf,
        at: usize,
        current: String,
    },
}

impl NameFor {
    /// The line above the box.
    pub(super) fn title(&self, root: &Path) -> String {
        let shown = |path: &Path| {
            let inside = crate::editor::fileops::relative_to(root, path);
            inside.map_or_else(
                || {
                    path.file_name().map_or_else(
                        || path.display().to_string(),
                        |name| name.to_string_lossy().into_owned(),
                    )
                },
                |relative| relative.display().to_string(),
            )
        };
        match self {
            Self::NewFile(dir) if dir == root => "New file in the open folder".to_owned(),
            Self::NewFolder(dir) if dir == root => "New folder in the open folder".to_owned(),
            Self::NewFile(dir) => format!("New file in {}", shown(dir)),
            Self::NewFolder(dir) => format!("New folder in {}", shown(dir)),
            Self::Rename(path) => format!("Rename {}", shown(path)),
            Self::NewProfile => {
                "New isolated stack profile name (e.g. python, rust, web, go)".to_owned()
            }
            Self::RenameSymbol { current, .. } => {
                format!("Rename symbol `{current}` across workspace")
            }
        }
    }

    /// The text the box starts with, and how much of it to select: a rename starts on the
    /// current name with its stem selected, so typing replaces the name and keeps the
    /// extension.
    pub(super) fn start(&self) -> (String, usize) {
        match self {
            Self::NewFile(_) | Self::NewFolder(_) | Self::NewProfile => (String::new(), 0),
            Self::Rename(path) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                // A leading dot is part of the name (`.env`), not an extension.
                let stem = name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len());
                let stem = name[..stem].chars().count();
                (name, stem)
            }
            Self::RenameSymbol { current, .. } => {
                let len = current.chars().count();
                (current.clone(), len)
            }
        }
    }

    /// Why `typed` cannot be used, before the disk is asked.
    pub(super) fn problem(&self, typed: &str) -> Option<&'static str> {
        match self {
            // `dir/name` is allowed: each part must be a name.
            Self::NewFile(_) => {
                if typed.is_empty() {
                    return crate::editor::fileops::name_problem(typed);
                }
                typed
                    .split(std::path::is_separator)
                    .find_map(crate::editor::fileops::name_problem)
            }
            Self::NewFolder(_) | Self::Rename(_) => crate::editor::fileops::name_problem(typed),
            Self::NewProfile => tiny_config::sanitize_profile_name(typed)
                .err()
                .map(|_| "Profile name must be 1..=32 ASCII letters, digits, '-' or '_'"),
            Self::RenameSymbol { .. } => (typed.is_empty()
                || typed.chars().any(char::is_whitespace))
            .then_some("Identifier cannot be empty or contain whitespace"),
        }
    }
}

impl Overlay {
    /// The prompt: a title, one line of text and the reason a name was refused. Enter sends
    /// the name; the prompt stays until the result comes back, and closes when it worked.
    pub(super) fn show_prompt(&mut self, ctx: &Context, app: &mut App, what: &NameFor) -> bool {
        let mut open = true;
        let mut send = false;
        ctx.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, Key::Escape) {
                open = false;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::Enter) {
                send = true;
            }
        });
        let weak = app.theme.weak_text;
        let title = what.title(&app.root);
        let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::same(design::PAD));
        dim_behind(ctx, app);
        let window = egui::Window::new("overlay")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .anchor(Align2::CENTER_TOP, [0.0, design::OVERLAY_TOP])
            .show(ctx, |ui| {
                ui.set_width(super::overlay_width(ui.ctx()));
                ui.spacing_mut().item_spacing.y = design::UNIT;
                ui.label(egui::RichText::new(title).size(design::SMALL).color(weak));
                let mut output = egui::TextEdit::singleline(&mut self.query)
                    .margin(Margin::symmetric(design::PAD, design::PAD / 2))
                    .desired_width(f32::INFINITY)
                    .show(ui);
                if std::mem::take(&mut self.fresh) {
                    output.response.request_focus();
                    let (_, selected) = what.start();
                    let range = CCursorRange::two(CCursor::new(0), CCursor::new(selected));
                    output.state.cursor.set_char_range(Some(range));
                    output.state.store(ui.ctx(), output.response.id);
                }
                if output.response.changed() {
                    self.error = None;
                }
                if let Some(error) = &self.error {
                    ui.label(
                        egui::RichText::new(error.as_str())
                            .size(design::SMALL)
                            .color(ui.visuals().error_fg_color),
                    );
                }
            });
        if pressed_outside(ctx, window.map(|window| window.response.rect)) {
            open = false;
        }
        if send && !self.waiting {
            let typed = self.query.trim();
            if let Some(problem) = what.problem(typed) {
                self.error = Some(problem.to_owned());
            } else {
                self.waiting = true;
                self.error = None;
                app.actions
                    .push(Action::Named(what.clone(), typed.to_owned()));
            }
        }
        open
    }
}
