use super::acp::AcpPhase;
use crate::app::App;

pub(super) enum Action {
    Connect,
    SelectModel(String),
    SelectMode(String),
    SelectCache(String),
}

pub(super) struct Menu<'a> {
    pub model: Option<&'a tiny_core::agent::acp::ModelOptions>,
    pub mode: Option<&'a tiny_core::agent::acp::ModeOptions>,
    pub cache: Option<&'a tiny_core::agent::acp::ModeOptions>,
    pub offline: bool,
    pub caption: Option<&'a str>,
    pub workspace: Option<(&'a std::path::Path, &'a str)>,
    pub open_on_arrival: bool,
}

impl Menu<'_> {
    pub(super) fn show(&self, ui: &mut egui::Ui, enabled: bool) -> Option<Action> {
        if self.offline {
            let caption = self.caption?;
            return disconnected(ui, caption, enabled).then_some(Action::Connect);
        }
        let mut chosen = None;
        if let (Some(model), Some(workspace)) = (self.model, self.workspace) {
            chosen = picker(
                ui,
                model,
                self.mode,
                self.cache,
                enabled,
                self.open_on_arrival,
                workspace,
            );
        }
        if chosen.is_none()
            && let Some(mode) = self.mode
            && (self.model.is_none() || ui.available_width() >= 96.0)
        {
            chosen = mode_picker(ui, mode, enabled).map(Action::SelectMode);
        }
        chosen
    }
}

impl App {
    pub(super) fn apply_model_action(&mut self, slot: usize, action: Action) {
        match action {
            Action::Connect => self.connect_for_model_menu(),
            Action::SelectModel(value) => self.choose_chat_model(slot, &value),
            Action::SelectMode(value) => self.choose_chat_mode(slot, &value),
            Action::SelectCache(value) => self.choose_chat_cache_policy(slot, &value),
        }
    }

    pub(in crate::agent) fn on_slot_models(
        &mut self,
        slot: usize,
        options: Option<tiny_core::agent::acp::ModelOptions>,
        ack: bool,
    ) {
        if let Some(s) = self.agent.acp.slot_mut(slot) {
            *s.models = options;
            if ack && *s.phase == AcpPhase::Configuring {
                *s.phase = AcpPhase::Idle;
            }
        }
    }

    pub(in crate::agent) fn on_slot_modes(
        &mut self,
        slot: usize,
        options: Option<tiny_core::agent::acp::ModeOptions>,
        ack: bool,
    ) {
        if let Some(s) = self.agent.acp.slot_mut(slot) {
            *s.modes = options;
            if ack && *s.phase == AcpPhase::Configuring {
                *s.phase = AcpPhase::Idle;
            }
        }
    }

    pub(in crate::agent) fn on_slot_cache_policies(
        &mut self,
        slot: usize,
        options: Option<tiny_core::agent::acp::ModeOptions>,
        ack: bool,
    ) {
        if let Some(s) = self.agent.acp.slot_mut(slot) {
            *s.cache_policies = options;
            if ack && *s.phase == AcpPhase::Configuring {
                *s.phase = AcpPhase::Idle;
            }
        }
    }

    /// Establish the selected connection without submitting the user's draft.
    pub(super) fn connect_for_model_menu(&mut self) {
        self.connect_chat_in_place();
        self.agent.acp.open_model_menu_when_ready = self.agent.acp.client.is_some();
    }

    pub(super) fn take_model_menu_request(&mut self, slot: usize) -> bool {
        let state = &mut self.agent.acp;
        slot == 0
            && state.phase == AcpPhase::Idle
            && state.session_id.is_some()
            && state.models.is_some()
            && std::mem::take(&mut state.open_model_menu_when_ready)
    }

    pub(super) fn choose_chat_model(&mut self, slot: usize, value: &str) {
        self.configure_slot(slot, |client, sid, s| {
            client.set_model(sid, s.models.as_ref()?, value).into()
        });
    }

    pub(super) fn choose_chat_mode(&mut self, slot: usize, value: &str) {
        self.configure_slot(slot, |client, sid, s| {
            client.set_mode(sid, s.modes.as_ref()?, value).into()
        });
    }

    pub(super) fn choose_chat_cache_policy(&mut self, slot: usize, value: &str) {
        self.configure_slot(slot, |client, sid, s| {
            client
                .set_cache_policy(sid, s.cache_policies.as_ref()?, value)
                .into()
        });
    }

    fn configure_slot(
        &mut self,
        slot: usize,
        send: impl FnOnce(
            &tiny_core::agent::acp::AcpClient,
            &str,
            &super::acp::SlotMut<'_>,
        ) -> Option<anyhow::Result<()>>,
    ) {
        if self.restricted {
            return;
        }
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if *s.phase != AcpPhase::Idle {
            return;
        }
        let (Some(client), Some(sid)) = (s.client.as_ref(), s.session_id.as_deref()) else {
            return;
        };
        if let Some(res) = send(client, sid, &s) {
            match res {
                Ok(()) => *s.phase = AcpPhase::Configuring,
                Err(err) => self.fail(err),
            }
        }
    }
}

fn picker(
    ui: &mut egui::Ui,
    model: &tiny_core::agent::acp::ModelOptions,
    mode: Option<&tiny_core::agent::acp::ModeOptions>,
    cache: Option<&tiny_core::agent::acp::ModeOptions>,
    enabled: bool,
    open_on_arrival: bool,
    workspace: (&std::path::Path, &str),
) -> Option<Action> {
    let current = model
        .choices
        .iter()
        .find(|(value, _)| value == &model.current)
        .map_or(model.current.as_str(), |(_, name)| name.as_str());
    let mut selected = None;
    ui.add_enabled_ui(enabled, |ui| {
        use tiny_ui::design::toolbar;
        let limit = ui.available_width().min(160.0);
        let label = if limit < 2.0 * toolbar::TARGET {
            tiny_ui::icons::EXPANDED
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
        if open_on_arrival {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&trigger));
        }
        let preferences = trigger.id.with(workspace);
        if trigger.clicked() || open_on_arrival {
            let (root, profile) = workspace;
            let ctx = ui.ctx().clone();
            let (root, profile) = (root.to_owned(), profile.to_owned());
            ctx.data_mut(|data| data.remove::<Vec<String>>(preferences));
            std::thread::spawn(move || {
                let ids = tiny_core::agent::workspace_mcp::model_preferences(&root)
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
                        selected = Some(Action::SelectModel(id.clone()));
                        ui.close();
                    }
                }
                if let Some(mode) = mode {
                    ui.separator();
                    ui.weak("Permissions");
                    if let Some(next_mode) = draw_option_items(ui, mode, "Session permission") {
                        selected = Some(Action::SelectMode(next_mode));
                        ui.close();
                    }
                }
                if let Some(cache) = cache {
                    ui.separator();
                    ui.weak("Prompt cache");
                    if let Some(next_cache) = draw_option_items(ui, cache, "Prompt cache") {
                        selected = Some(Action::SelectCache(next_cache));
                        ui.close();
                    }
                }
            });
        });
    });
    selected
}

fn mode_picker(
    ui: &mut egui::Ui,
    mode: &tiny_core::agent::acp::ModeOptions,
    enabled: bool,
) -> Option<String> {
    let current = mode
        .choices
        .iter()
        .find(|(value, _)| value == &mode.current)
        .map_or(mode.current.as_str(), |(_, name)| name.as_str());
    let short = match mode.current.as_str() {
        "auto_edit" => "Auto-edit",
        "read_only" => "Plan",
        _ => "Ask",
    };
    let mut selected = None;
    ui.add_enabled_ui(enabled, |ui| {
        use tiny_ui::design::toolbar;
        let limit = ui.available_width().min(110.0);
        let trigger = toolbar::control(
            ui,
            short,
            &format!("Session permissions · {current}"),
            false,
            limit,
        );
        crate::shell::smoke::publish_button(ui.ctx(), "Session permissions", trigger.rect);
        egui::Popup::menu(&trigger).show(|ui| {
            ui.set_max_width(ui.ctx().content_rect().width().min(280.0));
            if let Some(next) = draw_option_items(ui, mode, "Session permission") {
                selected = Some(next);
                ui.close();
            }
        });
    });
    selected
}

fn draw_option_items(
    ui: &mut egui::Ui,
    mode: &tiny_core::agent::acp::ModeOptions,
    prefix: &str,
) -> Option<String> {
    let mut selected = None;
    for (id, name) in &mode.choices {
        let item = ui
            .add(egui::Button::selectable(id == &mode.current, name).truncate())
            .on_hover_text(name);
        crate::shell::smoke::publish_button(ui.ctx(), &format!("{prefix}: {id}"), item.rect);
        if item.clicked() && id != &mode.current {
            selected = Some(id.clone());
        }
    }
    selected
}

fn disconnected(ui: &mut egui::Ui, caption: &str, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let limit = ui.available_width().min(160.0);
        let trigger = tiny_ui::design::toolbar::control(
            ui,
            caption,
            "Connect to choose a session model",
            false,
            limit,
        );
        crate::shell::smoke::publish_button(ui.ctx(), "Session model", trigger.rect);
        trigger.clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::smoke::button_rect;

    #[test]
    fn wide_composer_shows_session_permissions_and_question_card_exposes_custom_reply() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.agent.acp.session_id = Some("s1".into());
        app.agent.acp.modes = Some(tiny_core::agent::acp::ModeOptions {
            config_id: "permission_mode".into(),
            current: "read_only".into(),
            choices: vec![
                ("prompt".into(), "Ask before changes".into()),
                ("auto_edit".into(), "Auto-allow workspace edits".into()),
                ("read_only".into(), "Read-only (plan)".into()),
            ],
        });
        app.on_acp_event(tiny_core::agent::acp::AcpEvent::PermissionRequest {
            request_id: 7,
            session_id: "s1".into(),
            kind: tiny_core::agent::acp::PromptKind::Question,
            title: "Target\nPick strategy?".into(),
            options: vec![tiny_core::agent::acp::PermissionOption {
                option_id: "a".into(),
                name: "Option A".into(),
                kind: "allow_once".into(),
            }],
        });
        let ctx = tiny_ui::typeface::test_context();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(380.0, 320.0));
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| app.agent_chat_body(ui),
        )
        .textures_delta
        .clear();
        for name in [
            "Session permissions",
            "acp-perm:Option A",
            "acp-ask-custom-input",
            "acp-ask-custom-reply",
        ] {
            let rect = button_rect(&ctx, name).unwrap_or_else(|| panic!("missing {name}"));
            assert!(bounds.contains_rect(rect), "{name}: {rect:?}");
        }
    }
}
