//! Local profile, connector and credential metadata lists.
use super::{
    Section, SettingsEditor, catalog_editor, cli_chat,
    forms::{self, Form},
    layout::entry_row,
    operations::Change,
    pi_import,
};
use egui::Ui;
use tiny_core::config::{AgentKind, AuthKind, Config, McpServerSpec};

impl SettingsEditor {
    pub(super) fn overview(
        &mut self,
        ui: &mut Ui,
        root: &std::path::Path,
        restricted: bool,
        room_for_intro: bool,
    ) {
        let Some(settings) = &self.settings else {
            return;
        };
        // With no API provider yet, Tiny Agent has nothing to run: the two ways to get one
        // come first.
        let no_api = self.section == Section::Api
            && !settings
                .config
                .agent
                .profiles
                .values()
                .any(|profile| profile.kind == AgentKind::Api);
        if no_api {
            tiny_ui::design::panel::note(
                ui,
                "No API provider yet. Tiny Agent needs one: add a provider, or link Pi's models.json.",
            );
        }
        if (!room_for_intro || no_api)
            && let Some(form) = add(ui, self.section, &settings.config)
        {
            self.form = Some(form);
            return;
        }
        // How an agent reaches the person while the window is behind others: with the CLIs,
        // the first page of the agent settings.
        if self.section == Section::Cli {
            // A field left and a choice clicked on one frame are saved together.
            let cli = &settings.config.cli_chat;
            let edit = self.clis.show(ui, cli);
            if let Some(super::detected::CliEdit::Api(preset)) = edit {
                self.form = Some(catalog_editor::for_preset(settings, preset));
                return;
            }
            if let Some(super::detected::CliEdit::Key(executable, key)) = edit {
                self.work(ui.ctx(), Change::CliKey(executable.to_owned(), key));
                return;
            }
            let shown = match edit {
                Some(super::detected::CliEdit::Config(next)) => Some(next),
                _ => None,
            };
            let chosen = cli_chat::controls(ui, shown.as_ref().unwrap_or(cli)).or(shown);
            if let Some(next) = chosen {
                self.work(ui.ctx(), Change::CliChat(next));
                return;
            }
            ui.add_space(2.0 * tiny_ui::design::UNIT);
            let mut on = settings.config.agent.notify_when_unfocused;
            let toggle = ui.checkbox(&mut on, "Notify when the window is in the background");
            let toggle = toggle.on_hover_text(
                "A chat that finishes, fails or needs an approval while the window is behind \
                 others tells the system's notifications ([agent] notify_when_unfocused).",
            );
            if toggle.changed() {
                self.work(ui.ctx(), Change::NotifyWhenUnfocused(on));
                return;
            }
            ui.add_space(tiny_ui::design::UNIT);
        }
        if self.section == Section::Api && tiny_ui::design::button(ui, "Pi models.json…").clicked()
        {
            self.status.clear();
            self.pi_import = Some(pi_import::ImportView::new(&settings.config.agent.pi_models));
            return;
        }
        if self.section == Section::Api {
            pi_import::source_status(ui, settings);
            if let Some(change) = catalog_editor::overview(ui, settings) {
                self.work(ui.ctx(), change);
                return;
            }
        }
        if self.section == Section::Api
            && !restricted
            && tiny_ui::design::button(ui, "Review workspace providers…").clicked()
        {
            self.pi_import = Some(pi_import::ImportView::workspace(root));
            self.work(ui.ctx(), Change::PreviewWorkspace(root.to_owned()));
            return;
        }
        if self.section == Section::Mcp
            && !restricted
            && tiny_ui::design::button(ui, "Inspect workspace servers").clicked()
        {
            self.work(ui.ctx(), Change::WorkspaceMcp(root.to_owned()));
            return;
        }
        if room_for_intro
            && !no_api
            && let Some(form) = add(ui, self.section, &settings.config)
        {
            self.form = Some(form);
            return;
        }
        self.form = list(ui, self.section, settings);
    }
}

fn add(ui: &mut Ui, section: Section, cfg: &Config) -> Option<Form> {
    let label = match section {
        Section::Cli => "Add CLI Profile",
        Section::Api => "Add API Provider",
        Section::Mcp => "Add MCP Server",
        Section::Credentials | Section::Keys => return None,
    };
    let button = tiny_ui::design::button(ui, label);
    crate::shell::smoke::publish_button(ui.ctx(), label, button.rect);
    if !button.clicked() {
        return None;
    }
    Some(match section {
        Section::Mcp => Form::server(
            String::new(),
            McpServerSpec {
                enabled: Some(false),
                ..Default::default()
            },
            false,
        ),
        // New API providers go to tinyeditor's models.json.
        Section::Api => Form::Catalog(Box::default()),
        _ => Form::profile(
            String::new(),
            forms::new_profile(section == Section::Api),
            false,
            cfg.agent.default_profile.is_none(),
        ),
    })
}

fn list(
    ui: &mut Ui,
    section: Section,
    settings: &tiny_core::config::PersonalSettings,
) -> Option<Form> {
    if matches!(section, Section::Cli | Section::Api | Section::Mcp) {
        ui.add_space(2.0 * tiny_ui::design::UNIT);
    }
    tiny_ui::design::tight(ui, |ui| entries(ui, section, settings))
}

fn entries(
    ui: &mut Ui,
    section: Section,
    settings: &tiny_core::config::PersonalSettings,
) -> Option<Form> {
    let cfg = &settings.config;
    if let Some(form) = servers(ui, section, cfg) {
        return Some(form);
    }
    for (id, profile) in &cfg.agent.profiles {
        if section == Section::Credentials {
            if catalog_editor::own_key(profile) {
                if entry_row(ui, id, "tinyeditor models.json") {
                    return Some(Form::saved_profile(settings, id, profile));
                }
                continue;
            }
            if settings.is_pi_profile(id)
                && matches!(profile.auth, AuthKind::PiFile | AuthKind::Env)
            {
                if entry_row(ui, id, "Linked Pi credential") {
                    return Some(Form::Linked(id.clone()));
                }
                continue;
            }
            if let Some(form) = credential_row(
                ui,
                id,
                false,
                profile.auth,
                profile
                    .base_url
                    .as_deref()
                    .or(profile.program.as_deref())
                    .unwrap_or(""),
                profile
                    .credential_ref
                    .as_deref()
                    .or(profile.api_key_env.as_deref()),
            ) {
                return Some(form);
            }
        } else if (section == Section::Api && profile.kind == AgentKind::Api)
            || (section == Section::Cli && profile.kind != AgentKind::Api)
        {
            let default = cfg.agent.default_profile.as_ref() == Some(id);
            if entry_row(
                ui,
                &crate::agent::provider_icons::profile_label(id, Some(profile)),
                &catalog_editor::source_detail(profile, default),
            ) {
                return Some(Form::saved_profile(settings, id, profile));
            }
        }
    }
    if section == Section::Cli
        && cfg.agent.profiles.is_empty()
        && let Some(command) = &cfg.agent.command
    {
        ui.label(format!("Legacy agent · {command}"));
        ui.label("Edit this command in Open Settings (TOML) or add a named profile.");
    }
    None
}

fn credential_row(
    ui: &mut Ui,
    id: &str,
    server: bool,
    auth: AuthKind,
    destination: &str,
    binding: Option<&str>,
) -> Option<Form> {
    if auth == AuthKind::None {
        return None;
    }
    let owner = if server {
        "MCP server"
    } else {
        "Agent profile"
    };
    entry_row(ui, id, owner).then(|| Form::credential(id, server, auth, destination, binding))
}

fn servers(ui: &mut Ui, section: Section, cfg: &Config) -> Option<Form> {
    if matches!(section, Section::Mcp | Section::Credentials) {
        for (id, server) in &cfg.mcp.servers {
            if section == Section::Credentials {
                if server.transport == tiny_core::config::McpTransport::Stdio {
                    for var in server.env.keys() {
                        if entry_row(ui, &format!("Migrate {var}…"), id) {
                            return Some(Form::ServerEnv {
                                id: id.clone(),
                                destination: server.command.clone(),
                                variable: var.clone(),
                                existing: false,
                                secret: Some(String::new()),
                                remove: false,
                            });
                        }
                    }
                    for var in server.env_refs.keys() {
                        if entry_row(ui, var, id) {
                            return Some(Form::ServerEnv {
                                id: id.clone(),
                                destination: server.command.clone(),
                                variable: var.clone(),
                                existing: true,
                                secret: None,
                                remove: false,
                            });
                        }
                    }
                    if entry_row(ui, "Add credential…", id) {
                        return Some(Form::ServerEnv {
                            id: id.clone(),
                            destination: server.command.clone(),
                            variable: String::new(),
                            existing: false,
                            secret: Some(String::new()),
                            remove: false,
                        });
                    }
                }
                if let Some(form) = credential_row(
                    ui,
                    id,
                    true,
                    server.auth,
                    server.url.as_deref().unwrap_or(&server.command),
                    server
                        .credential_ref
                        .as_deref()
                        .or(server.api_key_env.as_deref()),
                ) {
                    return Some(form);
                }
            } else if entry_row(
                ui,
                id,
                if server.enabled == Some(true) {
                    "on"
                } else {
                    "off"
                },
            ) {
                return Some(Form::server(id.clone(), server.clone(), true));
            }
        }
    }
    None
}
