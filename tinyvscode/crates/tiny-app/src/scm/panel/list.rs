//! The rows of the Source Control list: section headers, changes and recent commits.

use std::path::PathBuf;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, TextFormat, Ui, Vec2};
use tiny_git::{Change, DiffKind};

use super::Group;
use crate::app::{Action, App, Selected};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::look::theme::Theme;

/// Where a row's text starts: past the chevron of the section headers.
const HEADER_TEXT: f32 = 2.5 * design::UNIT + design::INDENT;
/// Where the text of a row inside a section starts.
const CHILD_TEXT: f32 = HEADER_TEXT + design::INDENT;

/// The color of a status letter, from the theme: added and untracked in its added color,
/// deleted in its removed color, renames in the accent, and the rest in the yellow and
/// magenta of its terminal palette, which every theme picks to read on its panels.
fn letter_color(theme: &Theme, letter: char) -> Color32 {
    let ansi = |index: usize| {
        let color = theme.terminal.ansi[index];
        Color32::from_rgb(color.r, color.g, color.b)
    };
    match letter {
        'A' | 'U' => theme.added,
        'D' => theme.removed,
        '!' => ansi(5),
        'R' | 'C' => theme.accent,
        _ => theme.modified,
    }
}

fn letter_meaning(letter: char) -> &'static str {
    match letter {
        'M' => "Modified",
        'A' => "Added",
        'D' => "Deleted",
        'R' => "Renamed",
        'C' => "Copied",
        'T' => "Type changed",
        'U' => "Untracked",
        '!' => "Conflict",
        _ => "Changed",
    }
}

/// Icon buttons laid right to left from `right`, centered on the row `rect`. Each `add`
/// moves `right` past the button and says whether it was clicked.
struct Buttons {
    rect: Rect,
    right: f32,
}

impl Buttons {
    fn add(&mut self, ui: &mut Ui, glyph: &str, tip: &str) -> bool {
        let at = Rect::from_center_size(
            Pos2::new(self.right - design::ICON_BUTTON / 2.0, self.rect.center().y),
            Vec2::splat(design::ICON_BUTTON),
        );
        self.right -= design::ICON_BUTTON;
        ui.put(at, IconButton::new(glyph, tip)).clicked()
    }
}

impl App {
    /// A section header: a chevron, the title and the count. Click to fold; its actions
    /// show while the pointer is on it.
    pub(super) fn group_header(
        &self,
        ui: &mut Ui,
        group: Group,
        count: usize,
        actions: &mut Vec<Action>,
    ) {
        let (rect, response) = design::list_row(ui, false);
        crate::shell::menu::attach_row(
            ui,
            &response,
            crate::shell::menu::key::group(group.index()),
            || crate::shell::menu::Target::ChangeGroup { group },
        );
        let hovered = ui.rect_contains_pointer(rect);
        let folded = self.collapsed[group.index()];
        let chevron = if folded {
            icons::COLLAPSED
        } else {
            icons::EXPANDED
        };
        ui.painter().text(
            Pos2::new(
                rect.left() + 2.5 * design::UNIT + design::UNIT,
                rect.center().y,
            ),
            Align2::CENTER_CENTER,
            chevron,
            FontId::proportional(design::SMALL),
            self.theme.weak_text,
        );
        let pill = design::pill(
            ui,
            rect.right() - f32::from(design::PAD),
            rect.center().y,
            count,
        );
        let title = design::label_galley(
            ui,
            group.title(),
            design::TEXT,
            self.theme.text,
            pill.left() - rect.left() - HEADER_TEXT,
        );
        design::paint_left(ui, rect, rect.left() + HEADER_TEXT, title);

        if hovered && count > 0 {
            let mut buttons = Buttons {
                rect,
                right: pill.left() - design::UNIT,
            };
            match group {
                Group::Staged => {
                    if buttons.add(ui, icons::UNSTAGE, "Unstage all changes") {
                        actions.push(Action::UnstageAll);
                    }
                }
                Group::Changes => {
                    if buttons.add(ui, icons::STAGE, "Stage all changes") {
                        actions.push(Action::StageAll);
                    }
                    if buttons.add(ui, icons::DISCARD, "Discard all changes") {
                        let all = self.status.unstaged().cloned().collect();
                        actions.push(Action::ConfirmDiscard(all));
                    }
                }
                Group::Commits => {}
            }
        }
        if response.clicked() {
            actions.push(Action::ToggleGroup(group));
        }
    }

    pub(super) fn change_row(
        &self,
        ui: &mut Ui,
        change: &Change,
        kind: DiffKind,
        actions: &mut Vec<Action>,
    ) {
        let staged = kind == DiffKind::Staged;
        let selected = self
            .selected
            .as_ref()
            .is_some_and(|open| open.kind == kind && open.change.path == change.path);
        let (rect, response) = design::list_row(ui, selected);
        let key = crate::shell::menu::key::change(kind, &change.path);
        crate::shell::menu::attach_row(ui, &response, key, || crate::shell::menu::Target::Change {
            change: change.clone(),
            kind,
        });
        // Row buttons show for the row under the pointer and for the open one, so a long
        // list is names and letters, not a wall of buttons.
        let show_buttons = selected || ui.rect_contains_pointer(rect);
        let letter = change.letter(staged);

        // The letter, in a column of its own at the right edge.
        let letter_right = rect.right() - f32::from(design::PAD);
        ui.painter().text(
            Pos2::new(letter_right - design::LETTER / 2.0, rect.center().y),
            Align2::CENTER_CENTER,
            letter,
            FontId::proportional(design::TEXT),
            letter_color(&self.theme, letter),
        );
        let mut right = letter_right - design::LETTER - design::UNIT;
        if show_buttons {
            right = change_buttons(ui, rect, right, change, staged, actions) - design::UNIT;
        }
        self.change_label(ui, rect, right, change, letter);

        let tip = format!("{} · {}", change.path.display(), letter_meaning(letter));
        if response.on_hover_text(tip).clicked() {
            actions.push(Action::Select(Selected {
                change: change.clone(),
                kind,
            }));
        }
    }

    /// A change's name and folder, from the row's text column to `right`.
    fn change_label(&self, ui: &Ui, rect: Rect, right: f32, change: &Change, letter: char) {
        let name = change
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = change
            .path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let body = egui::TextStyle::Body.resolve(ui.style());
        let mut text = egui::text::LayoutJob::default();
        // The dot: changed by something other than this window since it was last looked at
        // (a terminal command, an agent, another program).
        if self.changed_marks.contains(&change.path) {
            text.append(
                &format!("{} ", icons::UNSAVED),
                0.0,
                TextFormat::simple(body.clone(), self.theme.link),
            );
        }
        let mut name_format = TextFormat::simple(body, self.theme.text);
        if letter == 'D' {
            // As file lists do: a deleted file is struck through.
            name_format.strikethrough = Stroke::new(1.0, self.theme.weak_text);
        }
        text.append(&name, 0.0, name_format);
        if !folder.is_empty() {
            text.append(
                &folder,
                2.0 * design::UNIT,
                TextFormat::simple(FontId::proportional(design::SMALL), self.theme.weak_text),
            );
        }
        let left = rect.left() + CHILD_TEXT;
        let galley = design::one_line(ui, text, right - left);
        design::paint_left(ui, rect, left, galley);
    }

    /// A recent commit. Clicking copies its hash.
    pub(super) fn commit_row(&self, ui: &mut Ui, index: usize, actions: &mut Vec<Action>) {
        let Some(commit) = self.commits.get(index) else {
            return;
        };
        // The commit whose tab is on show is marked, as the open change is.
        let open = matches!(
            self.tabs.get(self.active_tab),
            Some(crate::app::Tab::Commit(view)) if view.hash == commit.hash
        );
        let (rect, response) = design::list_row(ui, open);
        crate::shell::menu::attach_row(
            ui,
            &response,
            crate::shell::menu::key::commit(index),
            || crate::shell::menu::Target::Commit {
                hash: commit.hash.clone(),
                subject: commit.subject.clone(),
            },
        );
        // The hash has a column of its own at the right, so a long subject cannot push it
        // out of the row; the subject and the date share what is left.
        let hash = design::label_galley(
            ui,
            &commit.hash,
            design::SMALL,
            self.theme.weak_text,
            f32::INFINITY,
        );
        let hash_left = rect.right() - f32::from(design::PAD) - hash.size().x;
        design::paint_left(ui, rect, hash_left, hash);
        let mut text = egui::text::LayoutJob::default();
        if !commit.graph.is_empty() {
            text.append(
                &commit.graph,
                0.0,
                TextFormat::simple(FontId::monospace(design::SMALL), self.theme.accent),
            );
        }
        let mut subject_gap = 0.0;
        if let Some(first_ref) = commit
            .refs
            .split(',')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            // The branch or tag as a tinted chip in the row's own font, as VS Code's graph
            // labels its refs: `HEAD -> main` reads as `main`, `tag: v1` as `v1`.
            let name = first_ref
                .strip_prefix("HEAD -> ")
                .or_else(|| first_ref.strip_prefix("tag: "))
                .unwrap_or(first_ref);
            let chip = TextFormat {
                background: crate::look::theme::mix(self.theme.panel, self.theme.accent, 0.16),
                ..TextFormat::simple(FontId::proportional(design::SMALL), self.theme.text)
            };
            text.append(&format!("\u{2009}{name}\u{2009}"), 0.0, chip);
            subject_gap = 1.5 * design::UNIT;
        }
        let mut left = rect.left() + CHILD_TEXT;
        let right = hash_left - 2.0 * design::UNIT;
        if !text.is_empty() {
            let prefix = design::one_line(ui, text, (right - left) * 0.4);
            let width = prefix.size().x;
            design::paint_left(ui, rect, left, prefix);
            left += width;
        }
        let mut text = egui::text::LayoutJob::default();
        text.append(
            &commit.subject,
            subject_gap,
            TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), self.theme.text),
        );
        text.append(
            &commit.date,
            2.0 * design::UNIT,
            TextFormat::simple(FontId::proportional(design::SMALL), self.theme.weak_text),
        );
        let galley = design::one_line(ui, text, right - left);
        design::paint_left(ui, rect, left, galley);
        let tip = format!(
            "{} · {} · {}\n{}\n{}\nClick to see what it changed",
            commit.hash, commit.author, commit.date, commit.refs, commit.subject
        );
        if response.on_hover_text(tip).clicked() {
            actions.push(Action::ShowCommit {
                hash: commit.hash.clone(),
                subject: commit.subject.clone(),
            });
        }
    }
}

/// A change row's buttons, right to left from `right`: stage or unstage, discard, open.
/// Returns where the last button's left edge is.
fn change_buttons(
    ui: &mut Ui,
    rect: Rect,
    right: f32,
    change: &Change,
    staged: bool,
    actions: &mut Vec<Action>,
) -> f32 {
    let paths = || -> Vec<PathBuf> {
        // A rename is two index entries: stage or unstage both names together.
        change
            .orig_path
            .iter()
            .cloned()
            .chain([change.path.clone()])
            .collect()
    };
    let mut buttons = Buttons { rect, right };
    if staged {
        if buttons.add(ui, icons::UNSTAGE, "Unstage changes") {
            actions.push(Action::Unstage(paths()));
        }
    } else {
        if buttons.add(ui, icons::STAGE, "Stage changes") {
            actions.push(Action::Stage(paths()));
        }
        if buttons.add(ui, icons::DISCARD, "Discard changes") {
            actions.push(Action::ConfirmDiscard(vec![change.clone()]));
        }
    }
    if buttons.add(ui, icons::OPEN, "Open file") {
        actions.push(Action::OpenFile(change.path.clone()));
    }
    buttons.right
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_decorations_leave_commit_subject_visible() {
        let root = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.commits = vec![tiny_git::Commit {
            refs: format!("HEAD -> {}", "long/".repeat(40)),
            subject: "Fix".into(),
            hash: "76d9cf1".into(),
            ..Default::default()
        }];
        let ctx = app.ctx.clone();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 100.0))),
                ..Default::default()
            },
            |ui| app.commit_row(ui, 0, &mut Vec::new()),
        );
        output.textures_delta.clear();
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(t) if t.galley.rows.iter().any(|row| {
                row.glyphs.iter().map(|g| g.chr).collect::<String>().contains("Fix")
            }))
        }));
    }
}
