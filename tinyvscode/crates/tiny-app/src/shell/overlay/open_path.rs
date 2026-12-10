//! `OverlayKind::OpenPath`: keyboard-first filesystem path bar with `Tab` completion,
//! `~` home expansion, live directory listing, and a `[Browse…]` button that invokes the
//! off-thread native OS file/folder dialog (`dialog_os`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, Context, CornerRadius, Key, Margin, Sense, Ui};

use super::{Overlay, VISIBLE_ROWS, dim_behind, pressed_outside};
use crate::app::workspace::PathPurpose;
use crate::app::{Action, App};
use tiny_ui::design;
use tiny_ui::icons;

/// How long a folder listing is shown before the folder is read again, so a file made
/// meanwhile turns up without the folder being read on every frame.
const LISTING_FRESH: Duration = Duration::from_secs(2);

/// The candidates for one typed path, and when its folder was read.
pub(super) struct PathCandidates {
    query: String,
    purpose: PathPurpose,
    read_at: Instant,
    items: Arc<Vec<(PathBuf, bool)>>,
}

impl Overlay {
    /// The candidates for the typed path. The folder is read when the path or the purpose
    /// changes and again after [`LISTING_FRESH`], never once a frame: a large folder or a
    /// slow volume would otherwise stall the window for as long as the overlay is open.
    fn path_candidates(&mut self, purpose: PathPurpose) -> Arc<Vec<(PathBuf, bool)>> {
        let fresh = self.path_candidates.as_ref().is_some_and(|kept| {
            kept.query == self.query
                && kept.purpose == purpose
                && kept.read_at.elapsed() < LISTING_FRESH
        });
        if !fresh {
            let items = Arc::new(list_completions(&expand_tilde(&self.query), purpose));
            self.path_candidates = Some(PathCandidates {
                query: self.query.clone(),
                purpose,
                read_at: Instant::now(),
                items,
            });
        }
        self.path_candidates
            .as_ref()
            .map(|kept| Arc::clone(&kept.items))
            .unwrap_or_default()
    }

    pub(super) fn show_open_path(
        &mut self,
        ctx: &Context,
        app: &mut App,
        purpose: PathPurpose,
    ) -> bool {
        self.seed_open_path_query(&app.root, purpose);
        let expanded = expand_tilde(&self.query);
        let candidates = self.path_candidates(purpose);
        let len = candidates.len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
        let (mut open, submit, tab_complete) = self.read_open_path_keys(ctx, len);

        if tab_complete && let Some((cand_path, is_dir)) = candidates.get(self.cursor) {
            let mut next = cand_path.to_string_lossy().into_owned();
            if *is_dir && !next.ends_with(std::path::MAIN_SEPARATOR) {
                next.push(std::path::MAIN_SEPARATOR);
            }
            self.query = next;
            self.cursor = 0;
        }

        let follow = std::mem::take(&mut self.follow);
        dim_behind(ctx, app);
        let colors = (app.theme.text, app.theme.weak_text);
        let (win_rect, browse_clicked, row_clicked) =
            self.draw_open_path_window(ctx, purpose, &candidates, follow, colors);

        if pressed_outside(ctx, win_rect) {
            open = false;
        }
        if browse_clicked {
            let start_dir = if expanded.is_dir() {
                expanded
            } else {
                expanded
                    .parent()
                    .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
            };
            crate::shell::dialog_os::spawn_os_picker(
                purpose,
                &start_dir,
                default_save_name(purpose),
                app.tx.clone(),
                ctx.clone(),
            );
            return false;
        }
        if let Some((clicked_path, is_dir)) = row_clicked {
            let folder_mode = matches!(
                purpose,
                PathPurpose::OpenFolder
                    | PathPurpose::OpenFolderNewWindow
                    | PathPurpose::AddFolderToWorkspace
            );
            if is_dir && !folder_mode {
                self.query = format!("{}{}", clicked_path.display(), std::path::MAIN_SEPARATOR);
                self.cursor = 0;
                return true;
            }
            app.actions.push(Action::PickedPath {
                purpose,
                path: clicked_path,
            });
            return false;
        }
        if submit {
            let target = expand_tilde(self.query.trim());
            if target.as_os_str().is_empty() {
                self.error = Some("Enter a path or click Browse…".to_owned());
                return true;
            }
            app.actions.push(Action::PickedPath {
                purpose,
                path: target,
            });
            return false;
        }
        open
    }

    fn seed_open_path_query(&mut self, root: &Path, purpose: PathPurpose) {
        if !self.fresh || !self.query.is_empty() {
            return;
        }
        let seed = if root.as_os_str().is_empty() {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("~"))
        } else {
            root.to_path_buf()
        };
        let mut s = seed.to_string_lossy().into_owned();
        if !s.ends_with(std::path::MAIN_SEPARATOR) {
            s.push(std::path::MAIN_SEPARATOR);
        }
        if matches!(purpose, PathPurpose::SaveWorkspaceAs) {
            s.push_str("project.code-workspace");
        }
        self.query = s;
    }

    fn read_open_path_keys(&mut self, ctx: &Context, len: usize) -> (bool, bool, bool) {
        let mut open = true;
        let mut submit = false;
        let mut tab_complete = false;
        ctx.input_mut(|input| {
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Escape) {
                open = false;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::ArrowDown) && len > 0 {
                self.cursor = (self.cursor + 1) % len;
                self.follow = true;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::ArrowUp) && len > 0 {
                self.cursor = (self.cursor + len - 1) % len;
                self.follow = true;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Tab) {
                tab_complete = true;
            }
            if tiny_ui::input::take_key(input, egui::Modifiers::NONE, Key::Enter) {
                submit = true;
            }
        });
        (open, submit, tab_complete)
    }

    fn draw_open_path_window(
        &mut self,
        ctx: &Context,
        purpose: PathPurpose,
        candidates: &[(PathBuf, bool)],
        follow: bool,
        colors: (Color32, Color32),
    ) -> (Option<egui::Rect>, bool, Option<(PathBuf, bool)>) {
        let mut browse_clicked = false;
        let mut row_clicked = None;
        let mut cursor = self.cursor;
        let frame = design::overlay_frame(&ctx.global_style());
        let win = egui::Window::new("overlay-open-path")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .anchor(Align2::CENTER_TOP, [0.0, design::OVERLAY_TOP])
            .show(ctx, |ui| {
                ui.set_width(super::overlay_width(ui.ctx()));
                ui.spacing_mut().item_spacing.y = design::UNIT;
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text(purpose_hint(purpose))
                            .margin(Margin::symmetric(design::PAD, design::PAD / 2))
                            .desired_width(ui.available_width() - 96.0),
                    );
                    if std::mem::take(&mut self.fresh) {
                        edit.request_focus();
                    }
                    if edit.changed() {
                        cursor = 0;
                        self.error = None;
                    }
                    if design::button(ui, "Browse…").clicked() {
                        browse_clicked = true;
                    }
                });
                if let Some(err) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                }
                if !candidates.is_empty() {
                    design::tight(ui, |ui| {
                        tiny_ui::scroll::vertical()
                            .max_height(design::OVERLAY_ROWS * design::ROW)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (idx, (path, is_dir)) in candidates.iter().enumerate() {
                                    if draw_candidate(
                                        ui,
                                        path,
                                        *is_dir,
                                        idx == cursor,
                                        follow,
                                        colors,
                                    ) {
                                        row_clicked = Some((path.clone(), *is_dir));
                                    }
                                }
                            });
                    });
                }
            });
        self.cursor = cursor;
        (win.map(|w| w.response.rect), browse_clicked, row_clicked)
    }
}

fn purpose_hint(purpose: PathPurpose) -> &'static str {
    match purpose {
        PathPurpose::OpenFileOrFolder => "Open file, folder, or .code-workspace (Tab completes)",
        PathPurpose::OpenFolder => "Open folder in this window (Tab completes)",
        PathPurpose::OpenFolderNewWindow => "Open folder in a new window",
        PathPurpose::OpenWorkspaceFile => "Path to .code-workspace file",
        PathPurpose::AddFolderToWorkspace => "Folder to add to current workspace",
        PathPurpose::SaveAs => "Save active file as…",
        PathPurpose::SaveWorkspaceAs => "Save .code-workspace file as…",
    }
}

fn default_save_name(purpose: PathPurpose) -> Option<&'static str> {
    match purpose {
        PathPurpose::SaveWorkspaceAs => Some("project.code-workspace"),
        _ => None,
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if (raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\"))
        && let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
    {
        let home_path = PathBuf::from(home);
        let rest = raw.trim_start_matches('~').trim_start_matches(['/', '\\']);
        if rest.is_empty() {
            return home_path;
        }
        return home_path.join(rest);
    }
    PathBuf::from(raw)
}

fn list_completions(expanded: &Path, purpose: PathPurpose) -> Vec<(PathBuf, bool)> {
    let raw_str = expanded.to_string_lossy();
    let (dir, prefix) = if raw_str.ends_with(std::path::MAIN_SEPARATOR) && expanded.is_dir() {
        (expanded, "")
    } else {
        let parent = expanded.parent().unwrap_or_else(|| Path::new("."));
        let name = expanded
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        (parent, name)
    };
    let folder_only = matches!(
        purpose,
        PathPurpose::OpenFolder
            | PathPurpose::OpenFolderNewWindow
            | PathPurpose::AddFolderToWorkspace
    );
    let prefix_low = prefix.to_lowercase();
    let mut items: Vec<(PathBuf, bool, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && !prefix.starts_with('.') {
                return None;
            }
            if !prefix_low.is_empty() && !name.to_lowercase().starts_with(&prefix_low) {
                return None;
            }
            let is_dir = entry.file_type().ok()?.is_dir();
            if folder_only && !is_dir {
                return None;
            }
            Some((entry.path(), is_dir, name.to_lowercase()))
        })
        .collect();
    items.sort_by(|a, b| (!a.1, &a.2).cmp(&(!b.1, &b.2)));
    items.truncate(VISIBLE_ROWS);
    items.into_iter().map(|(p, d, _)| (p, d)).collect()
}

fn draw_candidate(
    ui: &mut Ui,
    path: &Path,
    is_dir: bool,
    selected: bool,
    follow: bool,
    (text_col, weak_col): (Color32, Color32),
) -> bool {
    let pad = f32::from(design::PAD);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), design::ROW),
        Sense::click(),
    );
    let radius = CornerRadius::same(design::RADIUS);
    if selected {
        ui.painter()
            .rect_filled(rect, radius, design::selected_fill(ui));
        if follow {
            response.scroll_to_me(None);
        }
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius, design::hover_fill(ui));
    }
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    let glyph = if is_dir { icons::FOLDER } else { icons::OPEN };
    let label = if is_dir {
        format!("{glyph}  {name}/")
    } else {
        format!("{glyph}  {name}")
    };
    let col = if is_dir { text_col } else { weak_col };
    let gal = design::label_galley(ui, &label, design::TEXT, col, rect.width() - 2.0 * pad);
    design::paint_left(ui, rect, rect.left() + pad, gal);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::overlay::OverlayKind;

    /// The folder was once read on every frame the overlay was open. It is read when the
    /// typed path changes, and what was listed is shown until then.
    #[test]
    fn the_folder_is_read_when_the_path_changes_not_on_every_frame() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("alpha.rs"), "").unwrap();
        let purpose = PathPurpose::OpenFileOrFolder;
        let typed = format!("{}{}", dir.path().display(), std::path::MAIN_SEPARATOR);
        let mut overlay = Overlay::with_query(OverlayKind::OpenPath(purpose), typed.clone());
        let names = |items: &[(PathBuf, bool)]| -> Vec<String> {
            items
                .iter()
                .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };

        let first = overlay.path_candidates(purpose);
        assert_eq!(names(&first), ["alpha.rs"]);
        // A second frame with the same path: the same listing, not a second read.
        std::fs::write(dir.path().join("beta.rs"), "").unwrap();
        let second = overlay.path_candidates(purpose);
        assert!(Arc::ptr_eq(&first, &second));
        // The path changed: the folder is read again.
        overlay.query = format!("{typed}b");
        assert_eq!(names(&overlay.path_candidates(purpose)), ["beta.rs"]);
    }
}
