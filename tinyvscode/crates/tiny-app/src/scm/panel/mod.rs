//! The Source Control view: commit box, Staged Changes, Changes and recent commits.

mod commit_box;
mod list;

use eframe::egui::{Key, Modifiers, RichText, ScrollArea, Ui};
use tiny_git::{Change, DiffKind, Status};

use crate::app::App;
use crate::look::design;

/// A collapsible section of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Staged,
    Changes,
    Commits,
}

impl Group {
    /// The position of the group's flag in `App::collapsed`.
    pub(crate) fn index(self) -> usize {
        self as usize
    }

    fn title(self) -> &'static str {
        match self {
            Self::Staged => "Staged Changes",
            Self::Changes => "Changes",
            Self::Commits => "Commits",
        }
    }
}

/// One row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScmRow {
    /// A section header with the number of rows the section has, shown or not.
    Header(Group, usize),
    /// A change of that group, as its index into `Status::changes`.
    Change(DiffKind, usize),
    /// A recent commit, as its index into `App::commits`.
    Commit(usize),
}

/// The list top to bottom: Staged Changes when there are any, Changes, then the recent
/// commits when there are any. A collapsed group keeps its header and drops its rows.
pub(crate) fn rows(status: &Status, collapsed: [bool; 3], commits: usize) -> Vec<ScmRow> {
    let group = |kind: DiffKind, belongs: fn(&Change) -> bool| {
        status
            .changes
            .iter()
            .enumerate()
            .filter(move |(_, change)| belongs(change))
            .map(move |(index, _)| ScmRow::Change(kind, index))
    };
    let mut rows = Vec::with_capacity(status.changes.len() + commits + 3);
    let section = |rows: &mut Vec<ScmRow>, group: Group, members: Vec<ScmRow>| {
        rows.push(ScmRow::Header(group, members.len()));
        if !collapsed[group.index()] {
            rows.extend(members);
        }
    };
    let staged: Vec<ScmRow> = group(DiffKind::Staged, Change::is_staged).collect();
    if !staged.is_empty() {
        section(&mut rows, Group::Staged, staged);
    }
    section(
        &mut rows,
        Group::Changes,
        group(DiffKind::Unstaged, Change::is_unstaged).collect(),
    );
    if commits > 0 {
        section(
            &mut rows,
            Group::Commits,
            (0..commits).map(ScmRow::Commit).collect(),
        );
    }
    rows
}

impl App {
    pub(crate) fn scm_panel(&mut self, ui: &mut Ui) {
        if self.repo.is_none() {
            design::padded(ui, |ui| {
                ui.add_space(design::UNIT);
                ui.label(RichText::new("No source control").color(self.theme.text));
                ui.label(
                    RichText::new(
                        "This folder is not inside a git repository. Files, search and the \
                         terminal still work.",
                    )
                    .size(design::SMALL)
                    .color(self.theme.weak_text),
                );
            });
            return;
        }

        design::padded(ui, |ui| self.commit_box(ui));
        ui.add_space(design::UNIT);
        if self.status.changes.is_empty() {
            design::padded(ui, |ui| {
                ui.label(
                    RichText::new("No changes: the working tree is clean.")
                        .size(design::SMALL)
                        .color(self.theme.weak_text),
                );
            });
        }

        // Only the rows in view are laid out, so a repository with tens of thousands of
        // changed files scrolls like one with ten.
        let rows = std::mem::take(&mut self.scm_rows);
        let mut actions = Vec::new();
        self.handle_scm_keys(ui, &rows, &mut actions);
        design::tight(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show_rows(
                ui,
                design::ROW,
                rows.len(),
                |ui, range| {
                    let cursor = self.ui_state.scm_cursor;
                    if self.ui_state.scm_keyboard.take() == Some(true) {
                        // A key moved the cursor this frame: keep its row in view.
                        design::motion::reveal_row(ui, range.start, cursor, design::ROW, false);
                        self.ui_state.scm_keyboard = Some(false);
                    }
                    let shown = self.ui_state.scm_keyboard.is_some();
                    for (index, row) in rows[range.clone()].iter().enumerate() {
                        let top = ui.cursor().top();
                        match *row {
                            ScmRow::Header(group, count) => {
                                self.group_header(ui, group, count, &mut actions);
                            }
                            ScmRow::Change(kind, index) => {
                                if let Some(change) = self.status.changes.get(index) {
                                    self.change_row(ui, change, kind, &mut actions);
                                }
                            }
                            ScmRow::Commit(index) => self.commit_row(ui, index, &mut actions),
                        }
                        if shown && range.start + index == cursor {
                            design::focus_outline(ui, top..=ui.cursor().top());
                        }
                    }
                },
            );
        });
        self.scm_rows = rows;
        self.actions.extend(actions);
    }

    fn handle_scm_keys(&mut self, ui: &Ui, rows: &[ScmRow], actions: &mut Vec<crate::app::Action>) {
        if rows.is_empty()
            || !crate::shell::list_nav::panel_has_keys(ui, "scm")
            || ui.ctx().egui_wants_keyboard_input()
        {
            return;
        }
        self.ui_state.scm_cursor = self.ui_state.scm_cursor.min(rows.len() - 1);
        let step = crate::shell::list_nav::consume_vertical_nav(
            ui.ctx(),
            rows.len(),
            &mut self.ui_state.scm_cursor,
        );
        if step.as_ref().is_some_and(|s| s.moved) {
            self.ui_state.scm_keyboard = Some(true);
        } else if ui.input(|i| i.pointer.any_click()) {
            self.ui_state.scm_keyboard = None;
        }
        if let Some(step) = step
            && step.activated
        {
            match rows[self.ui_state.scm_cursor] {
                ScmRow::Header(group, _) => {
                    actions.push(crate::app::Action::ToggleGroup(group));
                }
                ScmRow::Change(kind, idx) => {
                    if let Some(change) = self.status.changes.get(idx).cloned() {
                        actions.push(crate::app::Action::Select(crate::app::Selected {
                            change,
                            kind,
                        }));
                    }
                }
                ScmRow::Commit(idx) => {
                    if let Some(commit) = self.commits.get(idx) {
                        actions.push(crate::app::Action::ShowCommit {
                            hash: commit.hash.clone(),
                            subject: commit.subject.clone(),
                        });
                    }
                }
            }
        }
        ui.ctx().input_mut(|input| {
            if let Some(ScmRow::Change(kind, idx)) = rows.get(self.ui_state.scm_cursor).copied()
                && let Some(change) = self.status.changes.get(idx)
            {
                let paths = || {
                    change
                        .orig_path
                        .iter()
                        .cloned()
                        .chain([change.path.clone()])
                        .collect()
                };
                if input.consume_key(Modifiers::NONE, Key::S) && kind == DiffKind::Unstaged {
                    actions.push(crate::app::Action::Stage(paths()));
                } else if input.consume_key(Modifiers::NONE, Key::U) && kind == DiffKind::Staged {
                    actions.push(crate::app::Action::Unstage(paths()));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use tiny_git::parse_status;

    use super::*;

    #[test]
    fn rows_list_each_group_under_its_header() {
        let open = [false; 3];
        let clean = rows(&Status::default(), open, 0);
        assert_eq!(clean, [ScmRow::Header(Group::Changes, 0)]);

        // One path staged and modified again, one untracked; two commits.
        let raw = "1 MM N... 100644 100644 100644 a b both.rs\0? new.rs\0";
        let status = parse_status(raw.as_bytes());
        assert_eq!(
            rows(&status, open, 2),
            [
                ScmRow::Header(Group::Staged, 1),
                ScmRow::Change(DiffKind::Staged, 0),
                ScmRow::Header(Group::Changes, 2),
                ScmRow::Change(DiffKind::Unstaged, 0),
                ScmRow::Change(DiffKind::Unstaged, 1),
                ScmRow::Header(Group::Commits, 2),
                ScmRow::Commit(0),
                ScmRow::Commit(1),
            ]
        );

        // A folded group keeps its header and its count.
        let mut folded = open;
        folded[Group::Changes.index()] = true;
        folded[Group::Commits.index()] = true;
        assert_eq!(
            rows(&status, folded, 2),
            [
                ScmRow::Header(Group::Staged, 1),
                ScmRow::Change(DiffKind::Staged, 0),
                ScmRow::Header(Group::Changes, 2),
                ScmRow::Header(Group::Commits, 2),
            ]
        );
    }
}
