//! Human-only credential provisioning for a selected provider or connector.
use super::{
    forms::{Form, removal},
    layout::button_if,
    operations::Change,
};
use egui::Ui;
use tiny_core::config::AuthKind;
use tiny_ui::design;

/// A credential source as the provider form names it.
fn source_label(auth: AuthKind) -> &'static str {
    match auth {
        AuthKind::None => "Unauthenticated loopback",
        AuthKind::External => "Vendor CLI sign-in",
        AuthKind::Env => "Environment variable",
        AuthKind::Keychain => "System keychain",
        AuthKind::PiFile => "Pi models.json",
        AuthKind::Oauth => "OAuth",
    }
}

impl Form {
    pub(super) fn show_credential(&mut self, ui: &mut Ui) -> Option<Change> {
        match self {
            Self::ServerEnv {
                id,
                destination,
                variable,
                existing,
                secret,
                remove,
            } => {
                ui.label(format!("MCP server · {id}"));
                ui.label(format!("Executable · {destination}"));
                super::layout::caption(ui, "Environment variable supplied only to this executable");
                ui.add_enabled(!*existing, egui::TextEdit::singleline(variable));
                if let Some(input) = secret {
                    super::layout::caption(ui, "New credential");
                    ui.add(egui::TextEdit::singleline(input).password(true));
                    if button_if(
                        ui,
                        !input.is_empty() && !variable.is_empty(),
                        "Store credential",
                    )
                    .clicked()
                    {
                        return Some(Change::ServerEnv(
                            id.clone(),
                            variable.clone(),
                            secret.take(),
                        ));
                    }
                } else if design::button(ui, "Replace credential").clicked() {
                    *secret = Some(String::new());
                }
                if *remove {
                    ui.label(format!("Removing this credential affects {id}."));
                }
                removal(ui, *existing, remove)
                    .then(|| Change::ServerEnv(id.clone(), variable.clone(), None))
            }
            Self::Credential {
                id,
                server,
                auth,
                destination,
                binding,
                secret,
                remove,
            } => {
                ui.label(format!(
                    "Used by {} {id}",
                    if *server {
                        "MCP server"
                    } else {
                        "agent profile"
                    }
                ));
                if destination.starts_with("https://") || destination.starts_with("http://") {
                    ui.push_id(id.as_str(), |ui| {
                        ui.collapsing("Show host", |ui| ui.label(destination.as_str()))
                    });
                } else {
                    ui.label(format!("Destination · {destination}"));
                }
                ui.label(format!("Source · {}", source_label(*auth)));
                ui.label(format!("Binding · {binding}"));
                if design::button(ui, "Check credential state").clicked() {
                    return Some(Change::State(id.clone(), *server));
                }
                if *auth == AuthKind::External {
                    ui.label("Sign in using the vendor CLI.");
                }
                if *auth != AuthKind::Keychain {
                    return None;
                }
                if let Some(input) = secret {
                    super::layout::caption(ui, "New credential");
                    ui.add(egui::TextEdit::singleline(input).password(true));
                    let label = if binding == "Unbound" {
                        "Store API key"
                    } else {
                        "Store replacement"
                    };
                    if button_if(ui, !input.is_empty(), label).clicked() {
                        return Some(Change::Secret(id.clone(), *server, secret.take()));
                    }
                } else if design::button(ui, "Replace credential").clicked() {
                    *secret = Some(String::new());
                }
                if *remove {
                    ui.label(format!("Removing this credential disconnects {id}."));
                }
                removal(ui, true, remove).then(|| Change::Secret(id.clone(), *server, None))
            }
            Self::Linked(_) | Self::Catalog(_) | Self::Profile { .. } | Self::Server { .. } => None,
        }
    }
}
