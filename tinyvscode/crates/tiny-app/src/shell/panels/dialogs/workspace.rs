use crate::app::App;
impl App {
    pub(super) fn workspace_close_dialog(&mut self, ctx: &egui::Context) {
        let Some(key) = self.ui_state.workspace_close.clone() else {
            return;
        };
        let summary = self.workspace_close_summary(&key);
        let answer = super::ask(
            ctx,
            &self.theme,
            "Close workspace?",
            &[
                "Keep running",
                "Close and resume later",
                "Stop and close",
                "Cancel",
            ],
            |ui| {
                ui.label(summary);
                ui.label("Close and resume later saves editor drafts and detaches terminals. Running agents and debuggers stay in the background. Stop and close ends their processes after saving state.");
            },
        );
        if let Some(answer) = answer {
            self.ui_state.workspace_close = None;
            match answer {
                0 => self.keep_workspace_running(&key),
                1 => self.checkpoint_and_close_workspace(&key, false),
                2 => self.checkpoint_and_close_workspace(&key, true),
                _ => {}
            }
        }
    }
}

impl App {
    pub(super) fn exit_checkpoint_dialog(&mut self, ctx: &egui::Context) {
        if self.ui_state.exit_question {
            if let Some(answer) = super::ask(
                ctx,
                &self.theme,
                "Stop running work and close?",
                &["Stop and close", "Cancel"],
                |ui| {
                    ui.label("Agent and debugger processes stop when this window closes. Terminal daemon sessions remain available for reconnection. State is checkpointed first.");
                },
            ) {
                self.ui_state.exit_question = false;
                if answer == 0 {
                    self.begin_exit_checkpoint();
                }
            }
        } else if self.ui_state.exit_checkpoint.is_some()
            && super::ask(
                ctx,
                &self.theme,
                "Saving workspace state…",
                &["Cancel"],
                |ui| {
                    ui.label("Waiting for durable checkpoints before closing.");
                },
            )
            .is_some()
        {
            self.ui_state.exit_checkpoint = None;
        }
    }
}
