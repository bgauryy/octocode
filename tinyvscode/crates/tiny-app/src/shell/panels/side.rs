//! The rail of view icons at the far left and the side bar beside it: its title row with the
//! view's actions, the restricted-mode banner, and the view on show.

use eframe::egui::{
    self, Align2, CornerRadius, FontId, Frame, Margin, Popup, RichText, Sense, Stroke, Ui, Vec2,
};

use super::{COLLAPSE_TREE, menu_command, note, with_shortcut};
use crate::app::{Action, App, SideView, Tab};
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;
use tiny_ui::theme::mix;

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
                SideView::Debug => (icons::FORWARD, 0),
                SideView::Plugins => (icons::PLUGINS, 0),
            };
            let active =
                self.show_sidebar && self.active_rail_plugin.is_none() && self.side_view == view;
            let (rect, response) =
                ui.allocate_exact_size(Vec2::splat(design::RAIL), Sense::click());
            design::focus_ring(ui, &response);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, active, view.title())
            });
            // The active view sits on a rounded wash of the accent, its icon in the accent.
            let inks = (self.theme.link, self.theme.text, self.theme.weak_text);
            let color = design::rail_item(ui, rect, &response, active, inks);
            if view == SideView::Debug {
                design::glyphs::run(ui.painter(), rect, color);
            } else {
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(design::RAIL_ICON),
                    color,
                );
            }
            if badge > 0 {
                let text = if badge > 99 {
                    "99+".to_owned()
                } else {
                    badge.to_string()
                };
                // Three characters (`99+`) go a little smaller, so the badge stays compact.
                let size = if text.len() > 2 {
                    design::BADGE - 1.0
                } else {
                    design::BADGE
                };
                // On the lower right corner of the item's highlight, as VS Code places it,
                // half out of it on both sides; a wider count grows to the left. A ring in
                // the rail's color sets it apart from the highlight under it.
                let frame = rect.shrink(1.5 * design::UNIT);
                let out = 0.5 * design::UNIT;
                design::count_badge(
                    ui,
                    frame.right() + out,
                    frame.bottom() + out - design::BADGE_HEIGHT / 2.0,
                    (&text, size),
                    (self.theme.accent, self.theme.on_accent()),
                    Some(self.theme.panel),
                );
            }
            let shortcut_title = match view {
                SideView::SourceControl => "View: Show Source Control",
                SideView::Files => "View: Show Files",
                SideView::Search => "Search: Find in Files",
                SideView::Debug => "Debug: Open Debugger",
                SideView::Plugins => "View: Show Plugins",
            };
            if response
                .on_hover_text(with_shortcut(ui.ctx(), view.title(), shortcut_title))
                .clicked()
            {
                self.actions.push(Action::ShowView(view));
            }
        }
        self.plugin_rail_items(ui);
        self.rail_settings(ui);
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
            SideView::Debug => self.debug_sidebar(ui),
            SideView::Plugins => self.plugins_view(ui),
        }
    }

    fn files_panel(&mut self, ui: &mut Ui) {
        let panel_rect = ui.available_rect_before_wrap();
        crate::shell::dnd::update_zones(ui.ctx(), |z| z.files_rect = Some(panel_rect));
        if self.workspace_spec.is_empty() {
            self.files_add_folder_drop_bar(ui);
            design::padded(ui, |ui| {
                note(ui, "No folder is open in this window.");
                ui.add_space(design::UNIT);
                let w = ui.available_width();
                if design::primary_button(ui, "Open Folder…", self.theme.on_accent(), w).clicked()
                {
                    self.actions.push(Action::PromptOpenFolder);
                }
            });
            self.empty_files_drop_zone(ui, panel_rect);
            return;
        }
        self.files_add_folder_drop_bar(ui);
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
        let multi_ask = self.multi_root_files_view(ui, shown.as_deref());
        self.take_tree_ask(multi_ask);
    }

    fn take_tree_ask(&mut self, ask: Option<crate::editor::files::TreeAsk>) {
        use crate::editor::files::TreeAsk;
        match ask {
            Some(TreeAsk::Open(path)) => self.actions.push(Action::OpenFile(path)),
            Some(TreeAsk::Rename(path)) => self.actions.push(Action::Rename(path)),
            Some(TreeAsk::Move { from, dest_dir }) => {
                self.actions.push(Action::MoveEntry { from, dest_dir });
            }
            Some(TreeAsk::Copy { from, dest_dir }) => {
                self.actions.push(Action::CopyEntry { from, dest_dir });
            }
            Some(TreeAsk::ImportExternal { sources, dest_dir }) => {
                self.actions
                    .push(Action::ImportExternal { sources, dest_dir });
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
                    self.tree.collapse_all();
                    for extra in &mut self.extra_roots {
                        extra.tree.collapse_all();
                    }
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
            SideView::Debug => {
                if ui
                    .add(IconButton::new(icons::SETTINGS, "Debug launch settings"))
                    .clicked()
                {
                    self.ui_state.debugger.configure = !self.ui_state.debugger.configure;
                }
                if ui
                    .add(IconButton::new(
                        icons::INFO,
                        "Debugger help and optional adapters",
                    ))
                    .clicked()
                {
                    self.ui_state.debugger.help = !self.ui_state.debugger.help;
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
            design::menu_separator(ui);
            menu_command(ui, "Git: Switch Branch…", "Switch Branch…", true, actions);
            design::menu_separator(ui);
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
            if design::menu_item(
                ui,
                "Discard All Changes…",
                String::new(),
                !unstaged.is_empty(),
            )
            .on_disabled_hover_text("No unstaged changes to discard")
            .clicked()
            {
                actions.push(Action::ConfirmDiscard(unstaged));
            }
            if crate::shell::commands::find("Git: Stash Changes").is_some() {
                design::menu_separator(ui);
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
    pub(super) fn trust_banner(&mut self, ui: &mut Ui) {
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
                            .color(self.theme.link),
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
        if let Some(run) = &self.ui_state.replacement {
            ui.label("Replacing across the workspace…");
            if ui.button("Cancel Replace All").clicked() {
                run.cancel();
            }
        }
        if ui.button("Edit result excerpts").clicked() {
            self.edit_excerpts(
                self.search
                    .excerpts(|path| self.resolve_workspace_path(path)),
            );
        }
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
