use super::acp::AcpPhase;
use crate::app::App;
impl App {
    pub(super) fn choose_chat_model(&mut self, slot: usize, value: &str) {
        if self.restricted {
            return;
        }
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if *s.phase != AcpPhase::Idle {
            return;
        }
        if let (Some(client), Some(session), Some(options)) =
            (s.client.as_ref(), s.session_id.as_ref(), s.models.as_ref())
        {
            match client.set_model(session, options, value) {
                Ok(()) => *s.phase = AcpPhase::Configuring,
                Err(err) => self.fail(err),
            }
        }
    }
}

pub(super) fn picker(
    ui: &mut egui::Ui,
    model: Option<&tiny_agent::acp::ModelOptions>,
    caption: &str,
    weak: egui::Color32,
    enabled: bool,
    workspace: Option<(&std::path::Path, &str)>,
) -> Option<String> {
    let Some(model) = model else {
        if !caption.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(caption)
                        .size(crate::look::design::SMALL)
                        .color(weak),
                )
                .truncate(),
            )
            .on_hover_text(caption);
        }
        return None;
    };
    let current = model
        .choices
        .iter()
        .find(|(value, _)| value == &model.current)
        .map_or(model.current.as_str(), |(_, name)| name.as_str());
    let mut selected = None;
    ui.add_enabled_ui(enabled, |ui| {
        use crate::look::design::toolbar;
        let limit = ui.available_width().min(160.0);
        let label = if limit < 2.0 * toolbar::TARGET {
            crate::look::icons::EXPANDED
        } else {
            current
        };
        let trigger = toolbar::control(
            ui,
            label,
            &format!("Session model · {current}"),
            false,
            limit,
        );
        crate::shell::smoke::publish_button(ui.ctx(), "Session model", trigger.rect);
        let preferences = trigger.id.with(workspace);
        if trigger.clicked()
            && let Some((root, profile)) = workspace
        {
            let ctx = ui.ctx().clone();
            let (root, profile) = (root.to_owned(), profile.to_owned());
            ctx.data_mut(|data| data.remove::<Vec<String>>(preferences));
            std::thread::spawn(move || {
                let ids = tiny_agent::workspace_mcp::model_preferences(&root)
                    .ok()
                    .and_then(|mut by_profile| by_profile.remove(&profile))
                    .unwrap_or_default();
                ctx.data_mut(|data| data.insert_temp(preferences, ids));
                ctx.request_repaint();
            });
        }
        egui::Popup::menu(&trigger).show(|ui| {
            ui.set_max_width(ui.ctx().content_rect().width().min(320.0));
            egui::ScrollArea::vertical().show(ui, |ui| {
                let preferred: Vec<String> = ui
                    .ctx()
                    .data_mut(|data| data.get_temp(preferences))
                    .unwrap_or_default();
                let ordered = preferred
                    .iter()
                    .filter_map(|id| model.choices.iter().find(|(value, _)| value == id))
                    .chain(
                        model
                            .choices
                            .iter()
                            .filter(|(id, _)| !preferred.contains(id)),
                    );
                for (id, name) in ordered {
                    let label = if preferred.contains(id) {
                        format!("{name} · Workspace")
                    } else {
                        name.clone()
                    };
                    let item = ui
                        .add(egui::Button::selectable(id == &model.current, label).truncate())
                        .on_hover_text(name);
                    crate::shell::smoke::publish_button(
                        ui.ctx(),
                        &format!("Session model: {id}"),
                        item.rect,
                    );
                    if item.clicked() && id != &model.current {
                        selected = Some(id.clone());
                        ui.close();
                    }
                }
            });
        });
    });
    selected
}
