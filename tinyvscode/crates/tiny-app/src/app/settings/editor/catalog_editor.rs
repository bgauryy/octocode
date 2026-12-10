//! tinyeditor's own `models.json` on API Providers & Models: what it linked, the form that adds,
//! changes or removes one of its providers (endpoint, dialect, key, models), and the move of
//! `config.toml`'s API profiles into it. The key goes to the OS keychain; the file gets only a
//! reference to it.
use egui::Ui;
use tiny_core::config::{
    AgentKind, AgentProfile, ApiPreset, ApiWire, AuthKind, CatalogKey, CatalogMove,
    CatalogProvider, CatalogSource, Config, PersonalSettings,
};
use tiny_ui::design;

use super::forms::{Form, removal};
use super::layout::{self, button_if};
use super::operations::Change;

/// The button that moves `config.toml`'s API profiles into tinyeditor's file.
pub(super) const MOVE_ALL: &str = "Move all to models.json";

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyMode {
    Keychain,
    Env,
    None,
}

pub(super) struct CatalogForm {
    id: String,
    existing: bool,
    /// The endpoint and dialect, held as an API profile so the provider row fills them.
    spec: AgentProfile,
    models: String,
    key: KeyMode,
    env: String,
    secret: String,
    remove: bool,
}

impl Default for CatalogForm {
    fn default() -> Self {
        Self {
            id: String::new(),
            existing: false,
            spec: super::forms::new_profile(true),
            models: String::new(),
            key: KeyMode::Keychain,
            env: String::new(),
            secret: String::new(),
            remove: false,
        }
    }
}

/// Opens an existing provider on this host, or a new catalog entry with its protocol selected.
pub(super) fn for_preset(settings: &PersonalSettings, preset: ApiPreset) -> Form {
    if let Some((id, profile)) = settings
        .config
        .agent
        .profiles
        .iter()
        .find(|(_, profile)| ApiPreset::of(profile) == Some(preset))
    {
        return Form::saved_profile(settings, id, profile);
    }
    let mut entry = CatalogForm::default();
    preset.apply(&mut entry.spec);
    if !settings.config.agent.profiles.contains_key(preset.id)
        && settings.catalog_provider(preset.id).is_none()
    {
        preset.id.clone_into(&mut entry.id);
    }
    Form::Catalog(Box::new(entry))
}

impl CatalogForm {
    /// The form of the tinyeditor provider that linked `profile`; `None` for any other profile.
    pub(super) fn of_profile(settings: &PersonalSettings, profile: &AgentProfile) -> Option<Self> {
        let link = profile.catalog.as_ref()?;
        if link.source != CatalogSource::Tinyeditor {
            return None;
        }
        let provider = settings.catalog_provider(&link.provider)?;
        let (key, env) = match provider.key {
            CatalogKey::Keychain => (KeyMode::Keychain, String::new()),
            CatalogKey::Env(name) => (KeyMode::Env, name),
            CatalogKey::None => (KeyMode::None, String::new()),
        };
        Some(Self {
            id: link.provider.clone(),
            existing: true,
            spec: AgentProfile {
                kind: AgentKind::Api,
                wire: Some(provider.wire),
                base_url: Some(provider.base_url),
                ..AgentProfile::default()
            },
            models: provider.models.join("\n"),
            key,
            env,
            secret: String::new(),
            remove: false,
        })
    }

    pub(super) fn models_mut(&mut self) -> &mut String {
        &mut self.models
    }

    pub(super) fn show(&mut self, ui: &mut Ui, config: &Config) -> Option<Change> {
        if !self.existing {
            super::presets::row(ui, &mut self.id, &mut self.spec);
        }
        layout::caption(ui, "Provider ID");
        ui.add_enabled(!self.existing, egui::TextEdit::singleline(&mut self.id));
        layout::caption(ui, "Protocol");
        ui.horizontal_wrapped(|ui| {
            for wire in ApiWire::ALL {
                ui.selectable_value(&mut self.spec.wire, Some(wire), wire.label());
            }
        });
        layout::caption(ui, "Host / base URL");
        let url = self.spec.base_url.get_or_insert_default();
        ui.add(egui::TextEdit::singleline(url).hint_text("https://…"));
        self.key_fields(ui);
        layout::caption(ui, "Model IDs (one per line)");
        ui.text_edit_multiline(&mut self.models);
        if self.existing
            && let Some(change) = self.saved_actions(ui, config)
        {
            return Some(change);
        }
        ui.add_space(2.0 * design::UNIT);
        let on_accent = tiny_ui::theme::readable_on(ui.visuals().hyperlink_color);
        if design::primary_button(ui, "Save to models.json", on_accent, 0.0).clicked() {
            return Some(self.save());
        }
        removal(ui, self.existing, &mut self.remove)
            .then(|| Change::RemoveCatalogProvider(self.id.clone()))
    }

    fn key_fields(&mut self, ui: &mut Ui) {
        layout::caption(ui, "Key");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.key, KeyMode::Keychain, "System keychain");
            ui.selectable_value(&mut self.key, KeyMode::Env, "Environment variable");
            ui.selectable_value(&mut self.key, KeyMode::None, "None (this machine)");
        });
        match self.key {
            KeyMode::Keychain => {
                let hint = if self.existing {
                    "Type a new key to replace the stored one"
                } else {
                    "API key"
                };
                ui.add(
                    egui::TextEdit::singleline(&mut self.secret)
                        .password(true)
                        .hint_text(hint),
                );
                layout::note(
                    ui,
                    "Stored in the OS keychain; models.json keeps only a reference.",
                );
            }
            KeyMode::Env => {
                ui.add(egui::TextEdit::singleline(&mut self.env).hint_text("OPENAI_API_KEY"));
            }
            KeyMode::None => layout::note(
                ui,
                "Only a server on this machine (127.0.0.1) runs without a key.",
            ),
        }
    }

    /// Discover and the default choice, for a saved provider's first linked profile.
    fn saved_actions(&self, ui: &mut Ui, config: &Config) -> Option<Change> {
        let (name, profile) = config.agent.profiles.iter().find(|(_, profile)| {
            profile.catalog.as_ref().is_some_and(|link| {
                link.source == CatalogSource::Tinyeditor && link.provider == self.id
            })
        })?;
        if design::button(ui, "Discover models")
            .on_hover_text("Read the saved endpoint’s model catalog into the list above")
            .clicked()
        {
            return Some(Change::Discover(name.clone(), profile.clone()));
        }
        button_if(
            ui,
            config.agent.default_profile.as_deref() != Some(name),
            "Use as default profile",
        )
        .clicked()
        .then(|| Change::DefaultProfile(name.clone()))
    }

    fn save(&mut self) -> Change {
        let key = match self.key {
            KeyMode::Keychain => CatalogKey::Keychain,
            KeyMode::Env => CatalogKey::Env(self.env.trim().to_owned()),
            KeyMode::None => CatalogKey::None,
        };
        let secret = std::mem::take(&mut self.secret);
        let secret = (self.key == KeyMode::Keychain && !secret.trim().is_empty()).then_some(secret);
        Change::CatalogProvider(
            self.id.trim().to_owned(),
            CatalogProvider {
                base_url: self
                    .spec
                    .base_url
                    .clone()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                wire: self.spec.wire.unwrap_or(ApiWire::OpenAiChat),
                models: self
                    .models
                    .lines()
                    .map(str::trim)
                    .filter(|model| !model.is_empty())
                    .map(str::to_owned)
                    .collect(),
                key,
            },
            secret,
        )
    }
}

impl Form {
    /// The model list a Discover reply adds to.
    pub(super) fn models_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Profile { models, .. } => Some(models),
            Self::Catalog(form) => Some(form.models_mut()),
            _ => None,
        }
    }
}

/// tinyeditor's file on API Providers & Models: what it linked, and the move of `config.toml`'s
/// API profiles into it.
pub(super) fn overview(ui: &mut Ui, settings: &PersonalSettings) -> Option<Change> {
    layout::caption(ui, "tinyeditor models.json");
    let status = &settings.catalog;
    let path = super::pi_import::home_relative(&settings.catalog_path());
    if let Some(error) = &settings.catalog_error {
        design::panel::error(ui, error);
    } else if status.path.is_none() {
        // Unlinked only while the Pi source reads this same file as a Pi file.
        layout::note(
            ui,
            &format!("The Pi source reads {path}; it is not edited here."),
        );
    } else if status.found {
        let skipped = if status.skipped > 0 {
            format!(" · {} left out", status.skipped)
        } else {
            String::new()
        };
        layout::note(
            ui,
            &format!(
                "Found {path} · {}, {}{skipped}",
                super::pi_import::count(status.providers, "provider"),
                super::pi_import::count(status.models, "model")
            ),
        );
    } else {
        layout::note(ui, &format!("No {path} yet. Add API Provider writes it."));
    }
    let movable = settings
        .config
        .agent
        .profiles
        .values()
        .filter(|profile| profile.kind == AgentKind::Api && profile.catalog.is_none())
        .count();
    if movable == 0 {
        return None;
    }
    let button = design::button(ui, MOVE_ALL).on_hover_text(format!(
        "Moves {movable} API profiles of config.toml into models.json under the same names; \
         their keys stay in the keychain. A profile with hooks, MCP servers, limits or \
         reasoning stays in config.toml."
    ));
    crate::shell::smoke::publish_button(ui.ctx(), MOVE_ALL, button.rect);
    button.clicked().then_some(Change::MoveToCatalog)
}

/// Runs a change of tinyeditor's file and says what it did.
pub(super) fn apply(change: Change, settings: &mut PersonalSettings) -> anyhow::Result<String> {
    match change {
        Change::CatalogProvider(id, provider, secret) => {
            settings.save_catalog_provider(&id, &provider, secret.as_deref())?;
            Ok(format!("Saved {id} to models.json"))
        }
        Change::RemoveCatalogProvider(id) => {
            settings.remove_catalog_provider(&id)?;
            Ok(format!("Removed {id} from models.json"))
        }
        Change::MoveToCatalog => Ok(moved(&settings.move_profiles_to_catalog()?)),
        _ => anyhow::bail!("Not a models.json change"),
    }
}

/// What a move did, for the status line.
fn moved(report: &CatalogMove) -> String {
    let mut text = format!("Moved {} profiles to models.json", report.moved.len());
    for (id, reason) in &report.kept {
        text = format!("{text}\nKept {id} in config.toml: {reason}");
    }
    text
}

/// A profile's source on a list row: the catalog it came from, or none for `config.toml`.
pub(super) fn source_detail(profile: &AgentProfile, default: bool) -> String {
    let source = profile.catalog.as_ref().map(|link| link.source.label());
    match (source, default) {
        (Some(source), true) => format!("{source} · default"),
        (Some(source), false) => source.to_owned(),
        (None, true) => "default".to_owned(),
        (None, false) => String::new(),
    }
}

/// Whether `profile` is a tinyeditor provider whose key is managed on its form.
pub(super) fn own_key(profile: &AgentProfile) -> bool {
    profile
        .catalog
        .as_ref()
        .is_some_and(|link| link.source == CatalogSource::Tinyeditor)
        && matches!(profile.auth, AuthKind::Keychain | AuthKind::Env)
}
