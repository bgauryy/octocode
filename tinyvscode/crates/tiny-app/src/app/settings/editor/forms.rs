//! Editable drafts. Selecting a row only copies metadata into memory.
use egui::Ui;
use tiny_core::config::{AgentKind, AgentProfile, ApiWire, AuthKind, McpServerSpec};

use super::fields::{api, cli, server_form};
use super::layout::button_if;
use super::operations::Change;
use tiny_ui::design;

pub(super) enum Form {
    Linked(String),
    /// A provider of tinyeditor's own `models.json`.
    Catalog(Box<super::catalog_editor::CatalogForm>),
    Profile {
        id: String,
        existing: bool,
        spec: AgentProfile,
        default: bool,
        args: String,
        models: String,
        reveal_host: bool,
        remove: bool,
    },
    Server {
        id: String,
        existing: bool,
        spec: McpServerSpec,
        args: String,
        remove: bool,
    },
    ServerEnv {
        id: String,
        destination: String,
        variable: String,
        existing: bool,
        secret: Option<String>,
        remove: bool,
    },
    Credential {
        id: String,
        server: bool,
        auth: AuthKind,
        destination: String,
        binding: String,
        secret: Option<String>,
        remove: bool,
    },
}

pub(super) fn new_profile(api: bool) -> AgentProfile {
    AgentProfile {
        kind: if api {
            AgentKind::Api
        } else {
            AgentKind::Terminal
        },
        wire: api.then_some(ApiWire::OpenAiChat),
        auth: if api {
            AuthKind::Keychain
        } else {
            AuthKind::External
        },
        ..Default::default()
    }
}

impl Form {
    pub(super) fn saved_profile(
        settings: &tiny_core::config::PersonalSettings,
        id: &str,
        profile: &AgentProfile,
    ) -> Self {
        if let Some(form) = super::catalog_editor::CatalogForm::of_profile(settings, profile) {
            Self::Catalog(Box::new(form))
        } else if settings.is_pi_profile(id) {
            Self::Linked(id.to_owned())
        } else {
            Self::profile(
                id.to_owned(),
                profile.clone(),
                true,
                settings.config.agent.default_profile.as_deref() == Some(id),
            )
        }
    }

    pub(super) fn profile(id: String, spec: AgentProfile, existing: bool, default: bool) -> Self {
        let args = spec.args.join("\n");
        let models = spec.models.join("\n");
        Self::Profile {
            id,
            existing,
            spec,
            default,
            args,
            models,
            // A new endpoint is typed, so it shows; a saved one stays hidden until asked.
            reveal_host: !existing,
            remove: false,
        }
    }

    pub(super) fn server(id: String, spec: McpServerSpec, existing: bool) -> Self {
        let args = spec.args.join("\n");
        Self::Server {
            id,
            existing,
            spec,
            args,
            remove: false,
        }
    }

    pub(super) fn credential(
        id: &str,
        server: bool,
        auth: AuthKind,
        destination: &str,
        binding: Option<&str>,
    ) -> Self {
        Self::Credential {
            id: id.into(),
            server,
            auth,
            destination: destination.into(),
            binding: binding.unwrap_or("Unbound").into(),
            secret: (binding.is_none() && auth == AuthKind::Keychain).then(String::new),
            remove: false,
        }
    }

    pub(super) fn new_api_credential(&self) -> Option<Self> {
        let Self::Profile {
            existing: false,
            id,
            spec,
            ..
        } = self
        else {
            return None;
        };
        (spec.kind == AgentKind::Api && spec.auth == AuthKind::Keychain).then(|| {
            Self::credential(
                id,
                false,
                spec.auth,
                spec.base_url.as_deref().unwrap_or_default(),
                None,
            )
        })
    }

    pub(super) fn connect_button(
        &self,
        ui: &mut Ui,
        config: &tiny_core::config::Config,
        restricted: bool,
    ) -> Option<crate::app::Action> {
        let Self::Profile {
            id,
            existing: true,
            spec,
            args,
            models,
            ..
        } = self
        else {
            return None;
        };
        if spec.kind == AgentKind::Api {
            return None;
        }
        let saved = config.agent.profiles.get(id)?;
        let current = spec == saved
            && args.lines().eq(saved.args.iter().map(String::as_str))
            && models.lines().eq(saved.models.iter().map(String::as_str));
        let boot = if saved.kind == AgentKind::Terminal {
            "Open vendor terminal"
        } else {
            "Connect agent"
        };
        let connect = button_if(ui, current && !restricted, boot).clicked();
        let login = tiny_core::agent::login::arguments(saved).is_some_and(|argv| {
            let program = saved.program.as_deref().unwrap_or_default();
            button_if(ui, current && !restricted, "Sign in…")
                .on_hover_text(format!("{program} {}", argv.join(" ")))
                .clicked()
        });
        (login || connect).then(|| crate::app::Action::ConnectSavedProfile {
            id: id.clone(),
            revision: crate::agent::connections::revision(saved),
            login,
        })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        restricted: bool,
        config: &tiny_core::config::Config,
    ) -> Option<Change> {
        match self {
            Self::Linked(id) => linked_profile(ui, id, config),
            Self::Catalog(form) => form.show(ui, config),
            Self::Profile {
                id,
                existing,
                spec,
                default,
                args,
                models,
                reveal_host,
                remove,
            } => {
                if !*existing && spec.kind == AgentKind::Api {
                    super::presets::row(ui, id, spec);
                }
                name(ui, id, *existing);
                if spec.kind == AgentKind::Api {
                    api(ui, spec, models, reveal_host);
                    super::hooks::show(ui, spec);
                    spec.models = lines(models);
                    if *existing && let Some(change) = connection_actions(ui, id, spec) {
                        return Some(change);
                    }
                } else {
                    cli(ui, spec, args);
                    if spec.kind == AgentKind::Codex {
                        super::layout::caption(ui, "Model IDs (one per line)");
                        ui.text_edit_multiline(models);
                        optional(ui, "Default model ID", &mut spec.default_model);
                    } else {
                        models.clear();
                        spec.default_model = None;
                    }
                    if button_if(
                        ui,
                        !restricted && spec.program.is_some(),
                        "Check installation",
                    )
                    .on_hover_text("Run the displayed executable with --version")
                    .clicked()
                    {
                        return Some(Change::Version(spec.program.clone().unwrap_or_default()));
                    }
                }
                if spec.kind == AgentKind::Terminal {
                    spec.mcp_servers.clear();
                } else {
                    super::fields::server_grants(ui, spec, config);
                }
                ui.checkbox(default, "Use as default profile");
                if save(ui) {
                    spec.args = lines(args);
                    spec.models = lines(models);
                    return Some(Change::Profile(
                        id.clone(),
                        spec.clone(),
                        *default,
                        !*existing,
                    ));
                }
                removal(ui, *existing, remove).then(|| Change::RemoveProfile(id.clone()))
            }
            Self::Server {
                id,
                existing,
                spec,
                args,
                remove,
            } => {
                name(ui, id, *existing);
                server_form(ui, spec, args);
                spec.args = lines(args);
                if *existing
                    && button_if(ui, !restricted, "Test displayed server")
                        .on_hover_text("Initialize this saved server and inspect its capabilities")
                        .clicked()
                {
                    return Some(Change::TestServer(id.clone(), spec.clone()));
                }
                if save(ui) {
                    return Some(Change::Server(id.clone(), spec.clone(), !*existing));
                }
                removal(ui, *existing, remove).then(|| Change::RemoveServer(id.clone()))
            }
            Self::Credential { .. } | Self::ServerEnv { .. } => self.show_credential(ui),
        }
    }
}

/// The form's one primary action, set a little apart from its fields.
fn save(ui: &mut Ui) -> bool {
    ui.add_space(2.0 * design::UNIT);
    let on_accent = tiny_ui::theme::readable_on(ui.visuals().hyperlink_color);
    design::primary_button(ui, "Save", on_accent, 0.0).clicked()
}

pub(super) fn removal(ui: &mut Ui, existing: bool, confirm: &mut bool) -> bool {
    if !existing {
        return false;
    }
    if *confirm {
        return design::danger_button(ui, "Confirm Removal", 0.0).clicked();
    }
    if design::button(ui, "Remove…").clicked() {
        *confirm = true;
    }
    false
}

fn name(ui: &mut Ui, id: &mut String, existing: bool) {
    super::layout::caption(ui, "Name");
    ui.add_enabled(!existing, egui::TextEdit::singleline(id));
}

pub(super) fn optional(ui: &mut Ui, label: &str, text: &mut Option<String>) {
    super::layout::caption(ui, label);
    let current = text.get_or_insert_default();
    ui.text_edit_singleline(current);
    if current.is_empty() {
        *text = None;
    }
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_owned).collect()
}

fn linked_profile(ui: &mut Ui, id: &str, config: &tiny_core::config::Config) -> Option<Change> {
    let spec = config.agent.profiles.get(id)?;
    ui.label(format!("Pi profile · {id}"));
    ui.push_id(id, |ui| {
        ui.collapsing("Show host", |ui| {
            ui.label(spec.base_url.as_deref().unwrap_or_default())
        })
    });
    ui.label(spec.models.join(", "));
    ui.label("Edit these models in the linked Pi file.");
    if let Some(change) = connection_actions(ui, id, spec) {
        return Some(change);
    }
    button_if(
        ui,
        config.agent.default_profile.as_deref() != Some(id),
        "Use as default profile",
    )
    .clicked()
    .then(|| Change::DefaultProfile(id.to_owned()))
}

fn connection_actions(ui: &mut Ui, id: &str, spec: &AgentProfile) -> Option<Change> {
    if design::button(ui, "Test connection / discover models")
        .on_hover_text("Read the saved endpoint’s model catalog")
        .clicked()
    {
        return Some(Change::Discover(id.to_owned(), spec.clone()));
    }
    if let Some(model) = &spec.default_model {
        ui.label(format!("Test inference sends “Reply with OK.” to {model} using this API account. Provider charges may apply."));
        if design::button(ui, "Send test prompt").clicked() {
            return Some(Change::TestPrompt(id.to_owned(), spec.clone()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_arguments_keep_spaces_and_literal_shell_syntax() {
        assert_eq!(lines("two words\n$(echo)\n"), ["two words", "$(echo)"]);
    }
    #[test]
    fn new_api_profile_requires_a_deliberate_connection() {
        let spec = new_profile(true);
        assert_eq!(spec.auth, AuthKind::Keychain);
        assert!(spec.base_url.is_none());
        assert!(spec.models.is_empty());
    }
}
