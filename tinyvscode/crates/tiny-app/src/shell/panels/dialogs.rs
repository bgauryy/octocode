//! The questions the window asks in a dialog: discarding, deleting, staging everything,
//! running a plugin's command, closing a busy terminal, and unsaved edits; and [`ask`], the
//! one dialog they all use.

use eframe::egui::{self, Align, Context, Key, Layout, RichText, Ui};

use crate::app::{Action, App, Tab, Unsaved};
use crate::scm::diff::DiffAction;
use tiny_ui::design;

/// Answers that destroy work: drawn as danger buttons, and the dialog starts on Cancel.
const DESTRUCTIVE: [&str; 4] = ["Discard", "Delete", "Revert", "Kill and close"];

/// A question in a dialog over the window: a title, whatever `body` draws, and one button per
/// label, at the bottom right. The first label is the answer the question is about and is
/// drawn as the primary button (a danger button when it destroys work); the last changes
/// nothing, and Escape presses it. The keyboard starts on the first button, or on the last for
/// a destructive question, so Enter never destroys by surprise. Returns the index pressed.
pub(super) fn ask(
    ctx: &Context,
    theme: &tiny_ui::theme::Theme,
    title: &str,
    buttons: &[&str],
    body: impl FnOnce(&mut Ui),
) -> Option<usize> {
    let mut pressed = None;
    let danger = buttons
        .first()
        .is_some_and(|first| DESTRUCTIVE.contains(first));
    let focus_at = if danger {
        buttons.len().saturating_sub(1)
    } else {
        0
    };
    let focused_once = egui::Id::unique(("dialog-focus", title));
    egui::Modal::new(egui::Id::unique(title)).show(ctx, |ui| {
        let viewport = ctx.content_rect().size();
        ui.set_width(
            design::DIALOG_WIDTH.min((viewport.x - 4.0 * f32::from(design::PAD)).max(0.0)),
        );
        ui.spacing_mut().item_spacing.y = 2.0 * design::UNIT;
        ui.label(
            RichText::new(title)
                .size(design::TITLE)
                .color(theme.text)
                .strong(),
        );
        // Reserve space for the title and actions, including a wrapped title.
        let header_height = ui.min_rect().height();
        let body_height =
            (viewport.y - header_height - design::BUTTON - 8.0 * f32::from(design::PAD))
                .max(design::ROW);
        egui::ScrollArea::vertical()
            .id_salt(("dialog-body", title))
            .max_height(body_height)
            .auto_shrink([false, true])
            .show(ui, body);
        ui.add_space(design::UNIT);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0 * design::UNIT;
            // Right to left, so the first label ends up leftmost of the group.
            for (index, label) in buttons.iter().enumerate().rev() {
                let response = match index {
                    0 if danger => design::danger_button(ui, label, 0.0),
                    0 => design::primary_button(ui, label, theme.on_accent(), 0.0),
                    _ => design::button(ui, label),
                };
                if index == focus_at && !ui.data(|d| d.get_temp::<bool>(focused_once).is_some()) {
                    response.request_focus();
                    ui.data_mut(|d| d.insert_temp(focused_once, true));
                }
                crate::shell::smoke::publish_button(ctx, label, response.rect);
                if response.clicked() {
                    pressed = Some(index);
                }
            }
        });
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            pressed = buttons.len().checked_sub(1);
        }
    });
    if pressed.is_some() {
        // The next time this question opens, it takes the keyboard again.
        ctx.data_mut(|d| d.remove::<bool>(focused_once));
    }
    pressed
}

impl App {
    pub(crate) fn dialogs(&mut self, ctx: &Context) {
        self.discard_dialog(ctx);
        self.delete_dialog(ctx);
        self.patch_dialog(ctx);
        self.unsaved_dialog(ctx);
        self.stage_all_dialog(ctx);
        self.plugin_terminal_dialog(ctx);
        self.plugin_consent_dialog(ctx);
        self.close_terminal_dialog(ctx);
        self.revert_dialog(ctx);
        self.context_destination_dialog(ctx);
    }

    /// An agent's Revert restores many files at once, so it asks first.
    fn revert_dialog(&mut self, ctx: &Context) {
        let Some((client, files)) = &self.confirm_revert else {
            return;
        };
        let title = format!("Revert {files} file(s) changed by {client}?");
        let answer = ask(ctx, &self.theme, &title, &["Revert", "Cancel"], |ui| {
            ui.label(
                "Each file goes back to how it was before the agent's first edit. Files with \
                 unsaved edits, or changed after the agent's edit, are kept as they are.",
            );
        });
        if let Some(button) = answer
            && let Some((client, _)) = self.confirm_revert.take()
            && button == 0
        {
            self.revert_agent_changeset(&client);
        }
    }

    fn discard_dialog(&mut self, ctx: &Context) {
        let Some(changes) = &self.confirm_discard else {
            return;
        };
        let what = match changes.as_slice() {
            [one] => one.path.display().to_string(),
            many => format!("{} files", many.len()),
        };
        let untracked = changes
            .iter()
            .filter(|change| change.is_untracked())
            .count();
        let answer = ask(
            ctx,
            &self.theme,
            "Discard changes?",
            &["Discard", "Cancel"],
            |ui| {
                ui.label(format!(
                    "This throws away your changes to {what}. It cannot be undone."
                ));
                if untracked > 0 {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("{untracked} untracked file(s) will be deleted."),
                    );
                }
            },
        );
        if let Some(button) = answer {
            let changes = self.confirm_discard.take().unwrap_or_default();
            if button == 0 {
                self.actions.push(Action::Discard(changes));
            }
        }
    }

    /// A delete that cannot be undone, or that would lose unsaved edits, asks first.
    fn delete_dialog(&mut self, ctx: &Context) {
        let Some(asked) = &self.confirm_delete else {
            return;
        };
        let name = asked
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (question, verb) = (format!("Delete {name}?"), "Delete");
        let (files, unsaved) = (asked.files, asked.unsaved);
        let answer = ask(ctx, &self.theme, &question, &[verb, "Cancel"], |ui| {
            if let Some(files) = files {
                ui.label(match files {
                    1 => "The folder holds 1 file.".to_owned(),
                    files => format!("The folder holds {files} files."),
                });
            }
            if unsaved {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "An open tab of it has unsaved edits; they are lost.",
                );
            }
            ui.label(
                "Undo in the Files view, or “File: Restore Deleted…”, brings it back for a \
                 week; a file git tracks can also be restored from git.",
            );
        });
        if let Some(button) = answer
            && let Some(asked) = self.confirm_delete.take()
            && button == 0
        {
            self.actions.push(Action::Delete(asked.path));
        }
    }

    /// Discarding a hunk or lines from a menu asks first, as discarding a file does.
    fn patch_dialog(&mut self, ctx: &Context) {
        let Some(action) = &self.confirm_patch else {
            return;
        };
        let what = match action {
            DiffAction::Hunk(..) => "this hunk",
            DiffAction::Lines(..) => "the selected lines",
        };
        let answer = ask(
            ctx,
            &self.theme,
            "Discard changes?",
            &["Discard", "Cancel"],
            |ui| {
                ui.label(format!(
                    "This throws away your changes in {what}. It cannot be undone."
                ));
            },
        );
        if let Some(button) = answer
            && let Some(action) = self.confirm_patch.take()
            && button == 0
        {
            self.actions.push(Action::Patch(action));
        }
    }

    /// "Commit" with nothing staged: offer to stage everything first.
    fn stage_all_dialog(&mut self, ctx: &Context) {
        if !self.ask_stage_all {
            return;
        }
        let count = self.status.unstaged().count();
        let buttons = ["Stage all and commit", "Cancel"];
        let answer = ask(ctx, &self.theme, "Nothing is staged", &buttons, |ui| {
            ui.label(format!(
                "Stage all {count} changed file(s) and commit them?"
            ));
        });
        if let Some(button) = answer {
            self.ask_stage_all = false;
            if button == 0 {
                self.commit_now(true);
            }
        }
    }

    /// A plugin asked to run a command line: the user sees it and decides.
    fn plugin_terminal_dialog(&mut self, ctx: &Context) {
        let Some((plugin, command)) = &self.ask_terminal else {
            return;
        };
        let title = format!("Plugin {plugin} wants to run a command");
        let answer = ask(ctx, &self.theme, &title, &["Run", "Don't run"], |ui| {
            ui.label("It will run in a new terminal, in this folder, as you:");
            ui.add(egui::Label::new(RichText::new(command.as_str()).monospace()).wrap());
        });
        if let Some(button) = answer
            && let Some((plugin, command)) = self.ask_terminal.take()
            && button == 0
        {
            self.run_in_terminal(plugin, command);
        }
    }

    /// Closing a terminal tab with a foreground command running asks before killing it.
    fn close_terminal_dialog(&mut self, ctx: &Context) {
        let Some((_, proc_name)) = &self.confirm_close_terminal else {
            return;
        };
        let title = format!("Close terminal running “{proc_name}”?");
        let answer = ask(
            ctx,
            &self.theme,
            &title,
            &["Kill and close", "Cancel"],
            |ui| {
                ui.label("Closing this terminal tab will terminate the running process.");
            },
        );
        if let Some(button) = answer
            && let Some((tab_id, _)) = self.confirm_close_terminal.take()
            && button == 0
            && let Some(index) = self.terminals.iter().position(|t| t.id == tab_id)
        {
            self.force_close_terminal(index);
        }
    }

    /// The question about unsaved edits: which file or how many, and whether a save failed.
    fn unsaved_question(&self, unsaved: &Unsaved, failed: &[String]) -> String {
        let dirty = |tab: &Tab| matches!(tab, Tab::Editor(editor) if editor.dirty);
        match unsaved {
            Unsaved::Tab(path) if !failed.is_empty() => {
                let name = path.file_name().unwrap_or_default();
                format!("{} could not be saved", name.to_string_lossy())
            }
            Unsaved::Tab(path) => {
                let name = path.file_name().unwrap_or_default();
                format!("Save the changes to {}?", name.to_string_lossy())
            }
            Unsaved::Quit if !failed.is_empty() => {
                format!("{} open file(s) could not be saved", failed.len())
            }
            Unsaved::Quit => {
                let count = self.tabs.iter().filter(|tab| dirty(tab)).count();
                format!("Save the changes to {count} open file(s) before closing?")
            }
        }
    }

    /// Asks what to do with unsaved edits before a tab or the window closes.
    fn unsaved_dialog(&mut self, ctx: &Context) {
        // Tabs with unsaved edits that "Close Others" or "Close All" left: one question each.
        if self.unsaved.is_none()
            && let Some(path) = self.close_queue.pop()
        {
            self.unsaved = Some(Unsaved::Tab(path));
        }
        let Some(unsaved) = self.unsaved.clone() else {
            return;
        };
        // The tab is found by its file each frame: tabs can close while the question is open.
        let asked_tab = match &unsaved {
            Unsaved::Tab(path) => {
                let found = crate::app::editor_index(&self.tabs, path);
                if found.is_none() {
                    self.unsaved = None;
                    return;
                }
                found
            }
            Unsaved::Quit => None,
        };
        // With saving on, the question comes only for edits a save could not write: it says
        // why, and Save tries again, writing over a change made on disk.
        let failed: Vec<String> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(index, _)| asked_tab.is_none_or(|asked| asked == *index))
            .filter_map(|(_, tab)| match tab {
                Tab::Editor(editor) if editor.dirty => editor.save_error.clone(),
                _ => None,
            })
            .collect();
        let question = self.unsaved_question(&unsaved, &failed);
        let buttons = ["Save", "Don't save", "Cancel"];
        let answer = ask(ctx, &self.theme, &question, &buttons, |ui| {
            for why in &failed {
                ui.label(why.as_str());
            }
            if failed.is_empty() {
                ui.label("Your edits are lost if you do not save them.");
            } else {
                ui.label(
                    "Save writes your edits, also over a change made on disk; Don't save \
                     leaves the file on disk as it is and your edits are lost.",
                );
            }
        });
        let Some(button) = answer else { return };
        self.unsaved = None;
        if button == 2 {
            return;
        }
        if button == 0 {
            let targets = match asked_tab {
                Some(index) => index..index + 1,
                None => 0..self.tabs.len(),
            };
            for index in targets {
                // The user chose to save: also over a change made on disk.
                if let Some(Tab::Editor(editor)) = self.tabs.get_mut(index)
                    && editor.dirty
                    && let Err(err) = editor.keep_mine()
                {
                    // Nothing closes while a file could not be saved.
                    return self.fail(err);
                }
            }
            self.actions.push(Action::Refresh);
        }
        if let Some(index) = asked_tab {
            self.close_tab(index);
        } else {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
