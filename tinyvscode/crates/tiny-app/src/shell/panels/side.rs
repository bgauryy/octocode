//! The rail of view icons at the far left and the side bar beside it: its title row with the
//! view's actions, the restricted-mode banner, and the view on show.

use eframe::egui::{
    self, Align2, CornerRadius, FontId, Frame, Margin, Popup, RichText, Sense, Stroke, Ui, Vec2,
};

use super::{COLLAPSE_TREE, menu_command, note, with_shortcut};
use crate::app::{Action, App, SideView, Tab};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::look::theme::mix;

impl App {
    /// The narrow strip of view icons at the far left.
    pub(super) fn rail(&mut self, ui: &mut Ui) {
        let changes = self.status.changes.len();
        ui.spacing_mut().item_spacing.y = 0.0;
        for view in SideView::ALL {
            let (icon, badge) = match view {
                SideView::SourceControl => (icons::BRANCH, changes),
                SideView::Files => (icons::FILES, 0),
                SideView::Search => (icons::SEARCH, 0),
                SideView::Plugins => (icons::PLUGINS, 0),
            };
            let active =
                self.show_sidebar && self.active_rail_plugin.is_none() && self.side_view == view;
            let (rect, response) =
                ui.allocate_exact_size(Vec2::splat(design::RAIL), Sense::click());
            let color = if active || response.hovered() {
                self.theme.text
            } else {
                self.theme.weak_text
            };
            if active {
                // The marker VS Code draws beside the active view.
                let marker =
                    egui::Rect::from_min_size(rect.min, Vec2::new(design::MARK, rect.height()));
                ui.painter().rect_filled(marker, 0.0, self.theme.accent);
            }
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                icon,
                FontId::proportional(design::RAIL_ICON),
                color,
            );
            if badge > 0 {
                let text = if badge > 99 {
                    "99+".to_owned()
                } else {
                    badge.to_string()
                };
                let galley = design::label_galley(
                    ui,
                    &text,
                    design::BADGE,
                    self.theme.on_accent(),
                    f32::INFINITY,
                );
                let center = rect.center() + Vec2::splat(design::RAIL_ICON / 2.0);
                let width = (galley.size().x + 1.5 * design::UNIT).max(design::BADGE_HEIGHT);
                let pill =
                    egui::Rect::from_center_size(center, Vec2::new(width, design::BADGE_HEIGHT));
                ui.painter()
                    .rect_filled(pill, CornerRadius::same(design::PILL), self.theme.accent);
                ui.painter().galley(
                    pill.center() - galley.size() / 2.0,
                    galley,
                    self.theme.on_accent(),
                );
            }
            let shortcut_title = match view {
                SideView::SourceControl => "View: Show Source Control",
                SideView::Files => "View: Show Files",
                SideView::Search => "Search: Find in Files",
                SideView::Plugins => "View: Show Plugins",
            };
            if response
                .on_hover_text(with_shortcut(view.title(), shortcut_title))
                .clicked()
            {
                self.actions.push(Action::ShowView(view));
            }
        }
        self.plugin_rail_items(ui);
    }

    pub(super) fn side_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = design::UNIT;
        if let Some((plugin_id, view_id)) = self.active_rail_plugin.clone() {
            if self.restricted {
                design::padded(ui, |ui| self.trust_banner(ui));
            }
            return self.plugin_rail_panel(ui, &plugin_id, &view_id);
        }
        let title = self.side_view.title();
        let mut actions = Vec::new();
        design::title_bar(ui, title, |ui| self.view_toolbar(ui, &mut actions));
        self.actions.extend(actions);
        if self.restricted {
            design::padded(ui, |ui| self.trust_banner(ui));
        }
        match self.side_view {
            SideView::SourceControl => self.scm_panel(ui),
            SideView::Files => self.files_panel(ui),
            SideView::Search => self.search_view(ui),
            SideView::Plugins => self.plugins_view(ui),
        }
    }

    fn files_panel(&mut self, ui: &mut Ui) {
        if self.workspace_spec.is_empty() {
            design::padded(ui, |ui| {
                note(ui, "No folder is open in this window.");
                ui.add_space(design::UNIT);
                let w = ui.available_width();
                if design::primary_button(ui, "Open Folder…", self.theme.on_accent(), w).clicked()
                {
                    self.actions.push(Action::PromptOpenFolder);
                }
            });
            return;
        }
        let shown = self
            .tabs
            .get(self.active_tab)
            .and_then(Tab::path)
            .map(std::path::Path::to_owned);
        if self.extra_roots.is_empty() {
            self.tree.follow(ui.ctx(), &self.root, shown.as_deref());
            let ask = self.tree.show(ui);
            self.take_tree_ask(ask);
            return;
        }
        let mut multi_ask = None;
        egui::ScrollArea::vertical()
            .id_salt("multi-root-files")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let primary_name = self.workspace_spec.roots().first().map_or_else(
                    || "Folder 1".to_owned(),
                    tiny_config::WorkspaceFolderSpec::display_name,
                );
                let p_resp = super::heading_row(ui, &primary_name);
                crate::shell::menu::attach(
                    ui,
                    &p_resp,
                    crate::shell::menu::key::workspace_root(&self.root),
                    {
                        let path = self.root.clone();
                        move || crate::shell::menu::Target::WorkspaceRoot {
                            path,
                            can_remove: true,
                        }
                    },
                );
                self.tree.follow(ui.ctx(), &self.root, shown.as_deref());
                let mut ask = self.tree.show_inline(ui);
                for extra in &mut self.extra_roots {
                    ui.add_space(design::UNIT);
                    let r_resp = super::heading_row(ui, &extra.name);
                    crate::shell::menu::attach(
                        ui,
                        &r_resp,
                        crate::shell::menu::key::workspace_root(&extra.path),
                        {
                            let path = extra.path.clone();
                            move || crate::shell::menu::Target::WorkspaceRoot {
                                path,
                                can_remove: true,
                            }
                        },
                    );
                    extra.tree.follow(ui.ctx(), &extra.path, shown.as_deref());
                    ask = ask.or_else(|| extra.tree.show_inline(ui));
                }
                multi_ask = ask;
            });
        self.take_tree_ask(multi_ask);
    }

    fn take_tree_ask(&mut self, ask: Option<crate::editor::files::TreeAsk>) {
        match ask {
            Some(crate::editor::files::TreeAsk::Open(path)) => {
                self.actions.push(Action::OpenFile(path));
            }
            Some(crate::editor::files::TreeAsk::Rename(path)) => {
                self.actions.push(Action::Rename(path));
            }
            None => {}
        }
    }

    /// The actions in the title row of the side bar, for the view on show. Laid out right to
    /// left: the menu of more actions is last, at the far right.
    fn view_toolbar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        match self.side_view {
            SideView::SourceControl if self.repo.is_some() => self.scm_toolbar(ui, actions),
            SideView::Files => {
                if ui
                    .add(IconButton::new(icons::COLLAPSE_ALL, "Collapse folders"))
                    .clicked()
                {
                    ui.data_mut(|data| data.insert_temp(egui::Id::unique(COLLAPSE_TREE), true));
                }
                if ui.add(IconButton::new(icons::RELOAD, "Refresh")).clicked() {
                    actions.push(Action::Refresh);
                }
                if ui
                    .add(IconButton::new(icons::NEW, "Add Folder to Workspace…"))
                    .clicked()
                {
                    actions.push(Action::PromptAddFolderToWorkspace);
                }
            }
            SideView::Search => {
                let has_text = !self.search.query.text.is_empty();
                if ui
                    .add_enabled(
                        has_text,
                        IconButton::new(icons::CLOSE, "Clear search results").size(design::TEXT),
                    )
                    .clicked()
                {
                    self.search.query.text.clear();
                    self.search.focus = true;
                    actions.push(Action::Search);
                }
                if ui
                    .add_enabled(has_text, IconButton::new(icons::RELOAD, "Search again"))
                    .clicked()
                {
                    actions.push(Action::Search);
                }
            }
            SideView::Plugins => {
                if ui
                    .add(IconButton::new(icons::RELOAD, "Reload plugins"))
                    .clicked()
                {
                    self.load_plugins();
                }
            }
            SideView::SourceControl => {}
        }
    }

    /// The Source Control title row: more actions, refresh and commit.
    fn scm_toolbar(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let trusted = !self.restricted;
        let more = ui.add(IconButton::new(icons::MORE, "More actions"));
        Popup::menu(&more).show(|ui| {
            ui.set_min_width(design::MENU_WIDTH);
            menu_command(ui, "Git: Fetch", "Fetch", trusted, actions);
            menu_command(ui, "Git: Pull", "Pull", trusted, actions);
            menu_command(ui, "Git: Push", "Push", trusted, actions);
            ui.separator();
            menu_command(ui, "Git: Switch Branch…", "Switch Branch…", true, actions);
            ui.separator();
            menu_command(
                ui,
                "Git: Stage All Changes",
                "Stage All Changes",
                true,
                actions,
            );
            menu_command(
                ui,
                "Git: Unstage All Changes",
                "Unstage All Changes",
                true,
                actions,
            );
            let unstaged: Vec<_> = self.status.unstaged().cloned().collect();
            if ui
                .add_enabled(
                    !unstaged.is_empty(),
                    egui::Button::new("Discard All Changes…"),
                )
                .clicked()
            {
                actions.push(Action::ConfirmDiscard(unstaged));
            }
            if crate::shell::commands::find("Git: Stash Changes").is_some() {
                ui.separator();
                menu_command(ui, "Git: Stash Changes", "Stash Changes", trusted, actions);
                menu_command(
                    ui,
                    "Git: Pop Latest Stash",
                    "Pop Latest Stash",
                    trusted,
                    actions,
                );
            }
        });
        if ui.add(IconButton::new(icons::RELOAD, "Refresh")).clicked() {
            actions.push(Action::Refresh);
        }
        let commit = ui.add_enabled(
            trusted,
            IconButton::new(
                icons::CHECK,
                if trusted {
                    "Commit"
                } else {
                    "Commit is off in restricted mode"
                },
            ),
        );
        if commit.clicked() {
            actions.push(Action::Commit);
        }
    }

    /// Says what restricted mode is and offers to leave it.
    fn trust_banner(&mut self, ui: &mut Ui) {
        let warn = ui.visuals().warn_fg_color;
        Frame::NONE
            .fill(mix(self.theme.panel, warn, 0.10))
            .stroke(Stroke::new(1.0, mix(self.theme.panel, warn, 0.45)))
            .corner_radius(CornerRadius::same(design::RADIUS))
            .inner_margin(Margin::same(design::PAD))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = design::UNIT;
                ui.label(
                    RichText::new(format!("{}  Restricted mode", icons::RESTRICTED))
                        .color(self.theme.text)
                        .strong(),
                );
                note(
                    ui,
                    "You can read files and changes. Nothing this folder configures runs: no git \
                     hooks or helper programs, no shell. Commit, fetch, pull and push are off.",
                );
                ui.add_space(design::UNIT / 2.0);
                let width = ui.available_width();
                if design::primary_button(ui, "Trust this folder", self.theme.on_accent(), width)
                    .clicked()
                {
                    self.actions.push(Action::Trust(self.root.clone()));
                }
                if let Some(parent) = self.root.parent()
                    && parent.parent().is_some()
                {
                    let name = parent.file_name().unwrap_or_default().to_string_lossy();
                    let link = egui::Button::new(
                        RichText::new(format!("Trust everything in {name}"))
                            .size(design::SMALL)
                            .color(self.theme.accent),
                    )
                    .frame(false);
                    if ui
                        .add(link)
                        .on_hover_text(parent.display().to_string())
                        .clicked()
                    {
                        self.actions.push(Action::Trust(parent.to_owned()));
                    }
                }
            });
        ui.add_space(design::UNIT);
    }

    fn search_view(&mut self, ui: &mut Ui) {
        let asked = self.search.show(ui, &self.theme);
        if asked.search {
            self.actions.push(Action::Search);
        }
        if asked.replace_all {
            self.actions.push(Action::ReplaceInFiles);
        }
        if let Some((path, line)) = asked.open {
            self.actions.push(Action::OpenFileAt(path, line));
        }
    }
}
