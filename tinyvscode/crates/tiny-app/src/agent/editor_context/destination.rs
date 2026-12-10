//! Choose the receiving account before attaching any editor text to an unbound chat.
use crate::app::{Action, App};
use tiny_core::config::AgentKind;

impl App {
    pub(crate) fn choosing_context_destination(&self) -> bool {
        self.agent.pending_context.is_some()
    }

    pub(crate) fn context_destination_dialog(&mut self, ctx: &egui::Context) {
        let Some(context) = self.agent.pending_context.as_ref() else {
            return;
        };
        let mut target = None;
        let mut configure = false;
        let modal =
            egui::Modal::new(egui::Id::unique("editor-context-destination")).show(ctx, |ui| {
                ui.heading("Choose a chat for this context");
                ui.label(&context.label);
                tiny_ui::scroll::vertical()
                    .max_height(ctx.content_rect().height() * 0.5)
                    .show(ui, |ui| {
                        for (id, profile) in &self.config.agent.profiles {
                            if profile.kind != AgentKind::Terminal {
                                let name =
                                    crate::agent::provider_icons::profile_label(id, Some(profile));
                                let button = ui.button(name.as_ref());
                                crate::shell::smoke::publish_button(
                                    ctx,
                                    &format!("Attach to {id}"),
                                    button.rect,
                                );
                                if button.clicked() {
                                    target = Some(id.clone());
                                }
                            }
                        }
                    });
                if ui.button("Configure providers…").clicked() {
                    configure = true;
                }
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
            });
        if let Some(id) = target {
            self.choose_context_destination(id);
        } else if configure || modal.should_close() {
            self.agent.pending_context = None;
            if configure {
                self.actions.push(Action::OpenSettings);
            }
        }
    }

    pub(super) fn choose_context_destination(&mut self, id: String) {
        if !self
            .config
            .agent
            .profiles
            .get(&id)
            .is_some_and(|p| p.kind != AgentKind::Terminal)
        {
            return;
        }
        let Some(attachment) = self.agent.pending_context.take() else {
            return;
        };
        let outside = attachment
            .path
            .as_deref()
            .is_some_and(|path| self.context_path(path).is_err());
        if self.restricted || outside {
            self.notify(
                "Trust the source folder before attaching this context",
                true,
            );
            return;
        }
        if self.dock_profile() == Some(id.as_str()) {
            self.with_dock_chat(|app| app.stage_context(attachment));
        } else {
            self.select_agent_profile(id);
            self.stage_context(attachment);
        }
    }
}
