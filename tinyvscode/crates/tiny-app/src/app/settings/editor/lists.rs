//! Local profile, connector and credential metadata lists.
use super::{
    Section,
    forms::{self, Form},
    layout::entry_row,
};
use egui::Ui;
use tiny_config::{AgentKind, AuthKind, Config, McpServerSpec};

pub(super) fn list(ui: &mut Ui, section: Section, cfg: &Config) -> Option<Form> {
    let new_button = match section {
        Section::Cli => "Add CLI Profile",
        Section::Api => "Add API Provider",
        Section::Mcp => "Add MCP Server",
        Section::Credentials => "",
    };
    let add = !new_button.is_empty() && crate::look::design::button(ui, new_button).clicked();
    if !new_button.is_empty() {
        ui.add_space(2.0 * crate::look::design::UNIT);
    }
    // The entries are rows that meet, as every list of the app.
    ui.spacing_mut().item_spacing.y = 0.0;
    if add {
        return Some(match section {
            Section::Mcp => Form::server(
                String::new(),
                McpServerSpec {
                    enabled: Some(false),
                    ..Default::default()
                },
                false,
            ),
            _ => Form::profile(
                String::new(),
                forms::new_profile(section == Section::Api),
                false,
                cfg.agent.default_profile.is_none(),
            ),
        });
    }
    if let Some(form) = servers(ui, section, cfg) {
        return Some(form);
    }
    for (id, profile) in &cfg.agent.profiles {
        if section == Section::Credentials {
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
            if entry_row(ui, id, if default { "default" } else { "" }) {
                return Some(Form::profile(id.clone(), profile.clone(), true, default));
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
                if server.transport == tiny_config::McpTransport::Stdio {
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
