//! The pages of Settings and their shared navigation.

use super::{SettingsEditor, layout};
use crate::look::design;
use egui::Ui;

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Section {
    #[default]
    Cli,
    Api,
    Mcp,
    Credentials,
    Keys,
}

impl Section {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Cli => "Installed CLIs",
            Self::Api => "API Providers & Models",
            Self::Mcp => "MCP Servers",
            Self::Credentials => "Credentials",
            Self::Keys => "Keyboard Shortcuts",
        }
    }

    /// One line under the section's title saying what it holds.
    pub(super) fn about(self) -> &'static str {
        match self {
            Self::Cli => "Coding-agent command-line tools, each as a named profile.",
            Self::Api => "Model providers reached over an API, and the models each offers.",
            Self::Mcp => "Tool servers that agent profiles may use.",
            Self::Credentials => "Keys and sign-ins used by agent profiles and MCP servers.",
            Self::Keys => {
                "Click a command, then press its new keys. Saved in [keys] of config.toml."
            }
        }
    }
}

impl SettingsEditor {
    pub(super) fn select_section(&mut self, section: Section) {
        if section == self.section {
            return;
        }
        if self.form.is_some() || self.pi_import.is_some() {
            self.drafts
                .insert(self.section, (self.form.take(), self.pi_import.take()));
        }
        (self.form, self.pi_import) = self.drafts.remove(&section).unwrap_or_default();
        self.section = section;
        self.status.clear();
    }

    pub(super) fn nav(&mut self, ui: &mut Ui, popup: bool) {
        if !popup {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::Role::TabList);
                node.set_label("Settings sections");
            });
        }
        design::tight(ui, |ui| {
            for (at, (group, sections)) in [
                ("General", &[Section::Keys][..]),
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
                    if layout::nav_row(ui, section.name(), self.section == section, popup).clicked()
                    {
                        if popup {
                            ui.close();
                        }
                        self.select_section(section);
                    }
                }
            }
        });
    }
}
