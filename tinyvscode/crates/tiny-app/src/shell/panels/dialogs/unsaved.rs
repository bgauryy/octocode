use super::{Context, ask};
use crate::app::{Action, App, Tab, Unsaved};
impl App {
    /// Asks what to do with unsaved edits before a tab or the window closes.
    pub(super) fn unsaved_dialog(&mut self, ctx: &Context) {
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
        let buttons: &[&str] = if asked_tab.is_none() {
            &["Save", "Don't save", "Keep for later", "Cancel"]
        } else {
            &["Save", "Don't save", "Cancel"]
        };
        let answer = ask(ctx, &self.theme, &question, buttons, |ui| {
            for why in &failed {
                ui.label(why.as_str());
            }
            if asked_tab.is_none() {
                ui.label("Keep for later checkpoints drafts without writing the files. Running agents and debuggers stop when the window closes.");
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
        if button == buttons.len() - 1 {
            return;
        }
        if asked_tab.is_none() && button == 2 {
            self.begin_exit_checkpoint();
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
            if button == 1 {
                for tab in &mut self.tabs {
                    if let Tab::Editor(editor) = tab {
                        editor.dirty = false;
                    }
                }
            }
            self.begin_exit_checkpoint();
        }
    }
}
