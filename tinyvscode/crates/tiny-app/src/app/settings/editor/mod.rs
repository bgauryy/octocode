//! Personal configuration is loaded once per edit session. Its writer rejects stale revisions.
mod credentials;
mod fields;
mod forms;
mod layout;
mod lists;
mod operations;
mod probe;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use egui::{Context, ScrollArea, Ui};
use tiny_config::{AgentKind, PersonalSettings};

use crate::app::{Action, App, Tab};
use crate::look::design;
use forms::Form;
use operations::{Change, Reply};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Section {
    #[default]
    Cli,
    Api,
    Mcp,
    Credentials,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Cli => "Installed CLIs",
            Self::Api => "API Providers & Models",
            Self::Mcp => "MCP Servers",
            Self::Credentials => "Credentials",
        }
    }

    /// One line under the section's title saying what it holds.
    fn about(self) -> &'static str {
        match self {
            Self::Cli => "Coding-agent command-line tools, each as a named profile.",
            Self::Api => "Model providers reached over an API, and the models each offers.",
            Self::Mcp => "Tool servers that agent profiles may use.",
            Self::Credentials => "Keys and sign-ins used by agent profiles and MCP servers.",
        }
    }
}

pub struct SettingsEditor {
    home: PathBuf,
    section: Section,
    settings: Option<PersonalSettings>,
    pending: Option<Receiver<Reply>>,
    target: Option<String>,
    form: Option<Form>,
    status: String,
    trust_review: bool,
    refresh_config: bool,
    pub(in crate::app) return_focus_to_chat: bool,
}

impl App {
    pub(in crate::app) fn open_settings(&mut self, target: Option<String>) {
        let return_focus_to_chat =
            target.is_some() || matches!(self.tabs.get(self.active_tab), Some(Tab::Chat));
        if let Some(index) = self.tabs.iter().position(|t| matches!(t, Tab::Settings(_))) {
            self.active_tab = index;
            self.ui_state.record_active(index, self.tabs.len());
            if let Tab::Settings(editor) = &mut self.tabs[index] {
                editor.target = target;
                editor.return_focus_to_chat |= return_focus_to_chat;
            }
            return;
        }
        let mut editor = SettingsEditor {
            home: self.home.clone(),
            section: Section::Cli,
            settings: None,
            pending: None,
            target,
            form: None,
            status: String::new(),
            trust_review: false,
            refresh_config: false,
            return_focus_to_chat,
        };
        editor.work(&self.ctx, Change::Reload);
        self.open_tab(Tab::Settings(Box::new(editor)));
    }

    pub(crate) fn settings_pane(&mut self, ui: &mut Ui, index: usize) {
        let Some(Tab::Settings(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        let action = editor.show(ui, self.restricted, &self.root);
        if std::mem::take(&mut editor.refresh_config) {
            self.check_config();
        }
        if let Some(action) = action {
            self.actions.push(action);
        }
    }
}

impl SettingsEditor {
    fn work(&mut self, ctx: &Context, change: Change) {
        let home = self.home.clone();
        let settings = self.settings.take();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(change.run(&home, settings));
            ctx.request_repaint();
        });
    }

    fn update(&mut self) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(reply) => {
                    self.settings = reply.settings;
                    if !reply.models.is_empty()
                        && let Some(Form::Profile { models, .. }) = &mut self.form
                    {
                        let existing: std::collections::HashSet<_> = models.lines().collect();
                        let additions = reply
                            .models
                            .into_iter()
                            .filter(|id| !existing.contains(id.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !additions.is_empty() {
                            if !models.is_empty() && !models.ends_with('\n') {
                                models.push('\n');
                            }
                            models.push_str(&additions);
                        }
                    }
                    self.status = reply.status;
                    if reply.close_form {
                        self.refresh_config = true;
                        self.form = None;
                    }
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.status = "Settings worker stopped. Reload to continue.".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(settings) = &self.settings
            && let Some(id) = self.target.take()
        {
            if let Some(profile) = settings.config.agent.profiles.get(&id) {
                self.section = if profile.kind == AgentKind::Api {
                    Section::Api
                } else {
                    Section::Cli
                };
                self.form = Some(Form::profile(
                    id.clone(),
                    profile.clone(),
                    true,
                    settings.config.agent.default_profile.as_ref() == Some(&id),
                ));
            } else {
                self.status = format!("No named profile “{id}” in personal settings");
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, restricted: bool, root: &Path) -> Option<Action> {
        self.update();
        let mut action = None;
        egui::Frame::NONE
            .inner_margin(egui::Margin::same(layout::PAGE_MARGIN))
            .show(ui, |ui| self.page(ui, restricted, root, &mut action));
        action
    }

    fn page(&mut self, ui: &mut Ui, restricted: bool, root: &Path, action: &mut Option<Action>) {
        let unit = design::UNIT;
        layout::header(ui, |ui| {
            // Right to left: the rightmost first.
            if restricted && design::button(ui, "Review Workspace Trust").clicked() {
                self.trust_review = !self.trust_review;
            }
            if self.pending.is_none()
                && design::button(ui, "Reload")
                    .on_hover_text("Discard form changes and read the current personal settings")
                    .clicked()
            {
                self.work(ui.ctx(), Change::Reload);
            }
            if design::button(ui, "Open Settings (TOML)").clicked() {
                *action = Some(Action::OpenSettingsToml);
            }
        });
        if !self.status.is_empty() {
            layout::note(ui, &self.status);
        }
        if restricted && self.trust_review {
            ui.add_space(unit);
            layout::note(
                ui,
                &format!(
                    "Trust {} to allow workspace commands and language servers.",
                    root.display()
                ),
            );
            if design::button(ui, "Trust This Folder").clicked() {
                *action = Some(Action::Trust(root.to_owned()));
            }
        }
        ui.add_space(2.0 * unit);
        layout::rule(ui);
        ui.add_space(3.0 * unit);
        if self.pending.is_some() {
            ui.spinner();
            return;
        }
        if self.settings.is_none() {
            return;
        }
        if ui.available_width() < design::DIALOG_WIDTH {
            if self.form.is_none() {
                self.nav(ui);
                ui.add_space(3.0 * unit);
            }
            self.body(ui, restricted, action);
            return;
        }
        ui.horizontal_top(|ui| {
            let top = ui.cursor().top();
            ui.vertical(|ui| {
                ui.set_width(design::MENU_WIDTH);
                self.nav(ui);
            });
            ui.add_space(3.0 * unit);
            layout::divider(ui, ui.cursor().left(), top);
            ui.add_space(5.0 * unit);
            ui.vertical(|ui| self.body(ui, restricted, action));
        });
    }

    fn nav(&mut self, ui: &mut Ui) {
        design::tight(ui, |ui| {
            for (at, (group, sections)) in [
                ("Agents", &[Section::Cli, Section::Api][..]),
                ("Integrations", &[Section::Mcp][..]),
                ("Security", &[Section::Credentials][..]),
            ]
            .into_iter()
            .enumerate()
            {
                if at > 0 {
                    ui.add_space(3.0 * design::UNIT);
                }
                layout::group(ui, group);
                for &section in sections {
                    if layout::nav_row(ui, section.name(), self.section == section).clicked() {
                        self.section = section;
                        self.form = None;
                        self.status.clear();
                    }
                }
            }
        });
    }

    fn body(&mut self, ui: &mut Ui, restricted: bool, action: &mut Option<Action>) {
        ScrollArea::vertical()
            .id_salt("settings-detail")
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(self.section.name())
                        .size(design::TITLE)
                        .strong(),
                );
                layout::note(ui, self.section.about());
                ui.add_space(3.0 * design::UNIT);
                if let Some(form) = &mut self.form {
                    layout::form_style(ui);
                    if design::button(ui, "Back").clicked() {
                        self.form = None;
                        self.status.clear();
                        return;
                    }
                    if let Some(settings) = &self.settings
                        && let Some(change) = form.show(ui, restricted, &settings.config)
                    {
                        self.work(ui.ctx(), change);
                    }
                    if let Some(settings) = &self.settings
                        && let Some(form) = &self.form
                        && let Some(next) = form.connect_button(ui, &settings.config, restricted)
                    {
                        *action = Some(next);
                    }
                } else if let Some(settings) = &self.settings {
                    self.form = lists::list(ui, self.section, &settings.config);
                }
            });
    }
}
