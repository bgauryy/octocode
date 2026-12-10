//! Personal configuration is loaded once per edit session. Its writer rejects stale revisions.
mod catalog_editor;
#[cfg(test)]
mod catalog_tests;
mod cli_account;
mod cli_chat;
#[cfg(test)]
mod cli_chat_tests;
#[cfg(test)]
mod cli_tests;
mod credentials;
mod detected;
mod fields;
mod forms;
mod hooks;
mod keys;
mod layout;
mod lists;
mod operations;
mod pi_import;
#[cfg(test)]
mod pi_tests;
mod presets;
#[cfg(test)]
mod presets_tests;
mod probe;
mod reasoning;
#[cfg(test)]
mod reasoning_tests;
mod section;
#[cfg(test)]
mod spacing_tests;
#[cfg(test)]
mod test_home;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use egui::{Context, Ui};
use tiny_core::config::{AgentKind, PersonalSettings};

use crate::app::{Action, App, Tab};
use forms::Form;
use operations::{Change, Reply};
use section::Section;
use tiny_ui::design;

pub struct SettingsEditor {
    home: PathBuf,
    section: Section,
    settings: Option<PersonalSettings>,
    pending: Option<Receiver<Reply>>,
    target: Option<String>,
    form: Option<Form>,
    pi_import: Option<pi_import::ImportView>,
    drafts: BTreeMap<Section, (Option<Form>, Option<pi_import::ImportView>)>,
    keys: keys::KeysView,
    clis: detected::DetectedClis,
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
                editor.clis.wanted = true;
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
            pi_import: None,
            drafts: BTreeMap::new(),
            keys: keys::KeysView::default(),
            clis: detected::DetectedClis::opened(),
            status: String::new(),
            trust_review: false,
            refresh_config: false,
            return_focus_to_chat,
        };
        editor.work(&self.ctx, Change::Reload);
        self.open_tab(Tab::Settings(Box::new(editor)));
    }

    /// Settings on API Providers & Models, where Tiny Agent gets a provider.
    pub(in crate::app) fn open_api_settings(&mut self) {
        self.open_settings(None);
        if let Some(Tab::Settings(editor)) = self.tabs.get_mut(self.active_tab) {
            editor.select_section(Section::Api);
        }
    }

    pub(crate) fn settings_pane(&mut self, ui: &mut Ui, index: usize) {
        let plugin_keys = self.plugin_key_rows();
        let Some(Tab::Settings(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        editor.keys.plugins = plugin_keys;
        // The lookup runs on its own thread; the page draws the catalog it fills.
        let cli = &mut self.agent.cli_chat;
        if std::mem::take(&mut editor.clis.wanted) {
            cli.discover(ui.ctx());
        }
        editor.clis.found.clone_from(&cli.available);
        editor.clis.searching = cli.discovering();
        let action = editor.show(ui, self.restricted, &self.root);
        let login = editor.clis.login.take();
        if std::mem::take(&mut editor.refresh_config) {
            self.check_config();
        }
        if let Some((provider, program, login)) = login {
            // The vendor's own sign-in or sign-out, in a terminal tab the person finishes it in.
            let mut words = vec![program.to_string_lossy().into_owned()];
            words.extend(login.words(provider).iter().map(|word| (*word).to_owned()));
            self.run_in_terminal(login.title(provider), tiny_core::lsp::join_command(&words));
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
                    if let Some(outcome) = reply.pi_import
                        && let Some(view) = &mut self.pi_import
                    {
                        view.apply(outcome);
                    }
                    if !reply.models.is_empty()
                        && let Some(models) = self.form.as_mut().and_then(Form::models_mut)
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
                        let credential =
                            self.form.take().and_then(|form| form.new_api_credential());
                        if let Some(credential) = credential
                            && !self.drafts.contains_key(&Section::Credentials)
                        {
                            self.select_section(Section::Credentials);
                            self.form = Some(credential);
                        }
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
                let section = if profile.kind == AgentKind::Api {
                    Section::Api
                } else {
                    Section::Cli
                };
                let form = Form::saved_profile(settings, &id, profile);
                self.select_section(section);
                if self.form.is_none() && self.pi_import.is_none() {
                    self.form = Some(form);
                } else if !matches!(&self.form, Some(Form::Profile { id: current, .. } | Form::Linked(current)) if current == &id)
                    && !matches!(&self.form, Some(Form::Catalog(_)))
                {
                    self.status = format!("Finish the open form before editing {id}.");
                }
            } else {
                self.status = format!("No named profile “{id}” in personal settings");
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, restricted: bool, root: &Path) -> Option<Action> {
        self.update();
        let mut action = None;
        let inset = if ui.available_height() < 12.0 * design::ROW {
            design::PAD
        } else {
            layout::PAGE_MARGIN
        };
        egui::Frame::NONE
            .inner_margin(egui::Margin::same(inset))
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
                    .on_hover_text("Discard open drafts and read the current personal settings")
                    .clicked()
            {
                self.pi_import = None;
                self.drafts.clear();
                self.clis.args.clear();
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
            design::loader::wait_arc(ui, design::ICON, ui.visuals().weak_text_color());
            return;
        }
        if self.settings.is_none() {
            return;
        }
        if ui.available_width() < design::DIALOG_WIDTH {
            egui::ComboBox::from_id_salt("settings-section")
                .width(design::MENU_WIDTH.min(ui.available_width()))
                .selected_text(self.section.name())
                .show_ui(ui, |ui| self.nav(ui, true));
            ui.add_space(2.0 * unit);
            let show_intro = ui.available_height() >= 8.0 * design::ROW;
            self.body(ui, restricted, root, action, show_intro);
            return;
        }
        let show_intro = ui.available_height() >= 8.0 * design::ROW;
        ui.horizontal_top(|ui| {
            let top = ui.cursor().top();
            ui.vertical(|ui| {
                ui.set_width(design::MENU_WIDTH);
                self.nav(ui, false);
            });
            ui.add_space(3.0 * unit);
            layout::divider(ui, ui.cursor().left(), top);
            ui.add_space(5.0 * unit);
            ui.vertical(|ui| self.body(ui, restricted, root, action, show_intro));
        });
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        restricted: bool,
        root: &Path,
        action: &mut Option<Action>,
        show_intro: bool,
    ) {
        tiny_ui::scroll::vertical()
            .id_salt("settings-detail")
            .show(ui, |ui| {
                // A workbench tab may inherit gapless chrome. Define controls inside the page.
                ui.spacing_mut().item_spacing.y = 1.5 * design::UNIT;
                if show_intro {
                    ui.label(
                        egui::RichText::new(self.section.name())
                            .size(design::TITLE)
                            .strong(),
                    );
                    layout::note(ui, self.section.about());
                    ui.add_space(3.0 * design::UNIT);
                }
                if self.section == Section::Keys {
                    if let Some(settings) = &self.settings
                        && let Some(change) = self.keys.show(ui, &settings.config.keys)
                    {
                        self.work(ui.ctx(), change);
                    }
                    return;
                }
                if let Some(view) = &mut self.pi_import {
                    layout::form_style(ui);
                    if design::button(ui, "Back").clicked() {
                        self.pi_import = None;
                        self.status.clear();
                    } else if let Some(settings) = &self.settings
                        && let Some(next) = view.show(ui, settings, (!restricted).then_some(root))
                    {
                        match next {
                            pi_import::Next::Work(change) => self.work(ui.ctx(), *change),
                            pi_import::Next::AddProvider => {
                                self.pi_import = None;
                                self.status.clear();
                                self.form = Some(Form::Catalog(Box::default()));
                            }
                        }
                    }
                    return;
                }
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
                } else {
                    self.overview(ui, root, restricted, show_intro);
                }
            });
    }
}
