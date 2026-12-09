//! The status bar: the workspace (trust, branch, sync, problems, left plugin items) at the
//! left; the notifications, the focused editor (language, line endings, encoding, caret) and
//! the panel toggles at the right.

use std::sync::Arc;

use eframe::egui::{
    Align, Color32, Id, Layout, Popup, RectAlign, Role, Sense, Ui, Vec2, WidgetInfo,
};
use tiny_core::git::SyncVerb;
use tiny_core::plugin::manifest::{StatusAlign, StatusClick};
use tiny_core::plugin::{MenuPlace, ViewItem, ViewNode};

use super::{facts, status_item, with_shortcut};
use crate::app::{Action, App, Tab};
use crate::shell::menu;
use crate::shell::overlay::OverlayKind;
use tiny_ui::design;
use tiny_ui::icons;
use tiny_ui::theme::mix;

impl App {
    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        // The line above the bar is the panel's own separator: a second one here doubled it.
        let (text, weak) = (self.theme.text, self.theme.weak_text);
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal_centered(|ui| {
            if self.restricted {
                self.restricted_item(ui, text);
            }
            if self.repo.is_some() {
                self.git_items(ui, text);
            } else {
                status_item(
                    ui,
                    "Not a git repository",
                    weak,
                    "Git features are off here",
                );
            }
            self.problems_item(ui, text);
            self.workspace_items(ui, text);
            self.plugin_status_items(ui, StatusAlign::Left, text);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.right_items(ui, text);
            });
        });
    }

    fn restricted_item(&mut self, ui: &mut Ui, text: Color32) {
        let warn = ui.visuals().warn_fg_color;
        let label = format!("{} Restricted", icons::RESTRICTED);
        let galley = design::label_galley(ui, &label, design::STATUS_TEXT, text, f32::INFINITY);
        let width = galley.size().x + 2.0 * f32::from(design::PAD);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, design::ROW), Sense::click());
        let amount = if response.hovered() { 0.45 } else { 0.3 };
        ui.painter()
            .rect_filled(rect, 0.0, mix(self.theme.panel, warn, amount));
        design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), galley);
        design::focus_ring(ui, &response);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Restricted mode"));
        let response = response.on_hover_text("Review workspace trust");
        Popup::menu(&response).show(|ui| {
            ui.set_width(design::PLUGIN_PANEL_WIDTH);
            self.trust_banner(ui);
        });
    }

    fn git_items(&mut self, ui: &mut Ui, text: Color32) {
        let branch = self
            .status
            .branch
            .clone()
            .or_else(|| {
                self.status
                    .head
                    .clone()
                    .map(|head| format!("detached {head}"))
            })
            .unwrap_or_else(|| "no commits yet".to_owned());
        if status_item(
            ui,
            &format!("{} {branch}", icons::BRANCH),
            text,
            &with_shortcut(ui.ctx(), "Switch or create branch", "Git: Switch Branch…"),
        )
        .clicked()
        {
            self.actions.push(Action::Open(OverlayKind::Branches));
        }
        let (label, tip) = if self.status.upstream.is_some() {
            (
                format!(
                    "{}{} {}{}",
                    icons::BEHIND,
                    self.status.behind,
                    icons::AHEAD,
                    self.status.ahead
                ),
                format!(
                    "{} to pull, {} to push. Click to fetch, pull or push.",
                    self.status.behind, self.status.ahead
                ),
            )
        } else {
            (
                icons::SYNC.to_owned(),
                "No upstream branch. Click to fetch, pull or push.".to_owned(),
            )
        };
        let sync = status_item(ui, &label, text, &tip);
        let trusted = !self.restricted;
        let mut actions = Vec::new();
        Popup::menu(&sync).align(RectAlign::TOP_START).show(|ui| {
            ui.set_min_width(design::MENU_WIDTH);
            for (label, verb) in [
                ("Fetch", SyncVerb::Fetch),
                ("Pull", SyncVerb::Pull),
                ("Push", SyncVerb::Push),
            ] {
                let item = design::menu_item(ui, label, String::new(), trusted)
                    .on_disabled_hover_text("Off in restricted mode");
                if item.clicked() {
                    actions.push(Action::Sync(verb));
                }
            }
        });
        self.actions.extend(actions);
    }

    fn right_items(&mut self, ui: &mut Ui, text: Color32) {
        let tip = self.notifications.bell_tip();
        let bell = status_item(ui, self.notifications.bell_label(), text, tip);
        self.notifications.history(&bell, &self.theme);
        self.editor_items(ui, text);
        self.plugin_status_items(ui, StatusAlign::Right, text);
    }

    /// The window's own items (commands, terminal, agent): at the left with the other
    /// workspace items, so the right keeps to the file on show, as VS Code scopes its bar.
    fn workspace_items(&mut self, ui: &mut Ui, text: Color32) {
        if status_item(
            ui,
            "Commands",
            text,
            &with_shortcut(ui.ctx(), "Show all commands", "Show All Commands"),
        )
        .clicked()
        {
            self.actions.push(Action::Open(OverlayKind::Commands));
        }
        if status_item(
            ui,
            "Terminal",
            text,
            &with_shortcut(
                ui.ctx(),
                "Show or hide the terminal",
                "View: Toggle Terminal",
            ),
        )
        .clicked()
        {
            self.actions.push(Action::ToggleTerminal);
        }
        if status_item(
            ui,
            "Agent",
            text,
            &with_shortcut(ui.ctx(), "Open the coding agent", "Agent: Open"),
        )
        .clicked()
        {
            self.actions.push(Action::OpenAgent);
        }
    }

    /// The errors and warnings language servers and plugins report, always shown as VS Code
    /// does; the label is made again only when a count changes.
    fn problems_item(&mut self, ui: &mut Ui, text: Color32) {
        let counts = self.problem_counts();
        let label = facts::memo(ui.ctx(), Id::unique("status-problems"), counts, || {
            let (errors, warnings) = counts;
            Arc::<str>::from(format!(
                "{} {errors}  {} {warnings}",
                icons::ERROR,
                icons::WARNING
            ))
        });
        let tip = "Errors and warnings from language servers and plugins. Click to list them.";
        if status_item(ui, &label, text, tip).clicked() {
            self.actions.push(Action::ShowProblems);
        }
    }

    /// What VS Code shows of the focused editor, right to left: its language & LSP status,
    /// line endings, encoding and the caret's line and column (click to go to a line).
    fn editor_items(&mut self, ui: &mut Ui, text: Color32) {
        let mut blame_of = None;
        let (path, language, caret) = match self.tabs.get(self.focused_tab_index()) {
            Some(Tab::Editor(editor)) => {
                let line = editor.buf.char_to_line(editor.cursor.unwrap_or(0));
                blame_of = Some((line, editor.revision, editor.dirty));
                (
                    editor.path.clone(),
                    facts::language(ui.ctx(), &editor.path),
                    Some(facts::caret(ui.ctx(), editor)),
                )
            }
            Some(Tab::Viewer(viewer)) => (
                viewer.path.clone(),
                facts::language(ui.ctx(), &viewer.path),
                None,
            ),
            _ => return,
        };
        if let Some(language) = language {
            self.language_status_item(ui, &path, &language, text);
        }
        let Some(caret) = caret else {
            return;
        };
        status_item(ui, caret.eol, text, "How the file ends its lines");
        status_item(ui, "UTF-8", text, "Edited files are UTF-8");
        let tip = with_shortcut(ui.ctx(), "Go to Line/Column", "Go to Line…");
        if status_item(ui, &caret.position, text, &tip).clicked() {
            self.actions.push(Action::Open(OverlayKind::GotoLine));
        }
        if let Some((line, revision, dirty)) = blame_of
            && let Some((who, commit)) = self.blame_status(path, line, revision, dirty)
        {
            status_item(ui, &who, text, &commit);
        }
    }

    fn plugin_status_items(&mut self, ui: &mut Ui, align: StatusAlign, text: Color32) {
        let mut entries: Vec<(i32, usize, usize)> = Vec::new();
        for (p_idx, plugin) in self.plugins.iter().enumerate() {
            if !plugin.is_enabled() {
                continue;
            }
            for (s_idx, decl) in plugin.manifest.status.iter().enumerate() {
                if decl.align == align {
                    entries.push((decl.priority, p_idx, s_idx));
                }
            }
        }
        entries.sort_by_key(|(prio, p, s)| (std::cmp::Reverse(*prio), *p, *s));

        let mut actions = Vec::new();
        let mut toggle_view: Option<(String, String)> = None;
        for (_, p_idx, s_idx) in entries {
            let plugin = &self.plugins[p_idx];
            let decl = &plugin.manifest.status[s_idx];
            let Some(label) = resolve_status_label(plugin, &decl.id, &decl.title) else {
                continue;
            };
            let tip = decl.tooltip.as_deref().unwrap_or(plugin.name());
            let response = status_item(ui, &label, text, tip);
            menu::attach(
                ui,
                &response,
                menu::key::plugin_status(p_idx, s_idx),
                move || menu::Target::PluginStatus { plugin: p_idx },
            );

            let status_menus: Vec<(String, String)> = plugin
                .active_menus()
                .iter()
                .filter(|m| m.place == MenuPlace::Status)
                .filter_map(|m| {
                    let cmd = plugin.commands().iter().find(|c| c.id == m.command)?;
                    Some((cmd.id.clone(), cmd.title.clone()))
                })
                .collect();

            let wants_popup = matches!(decl.click, Some(StatusClick::Menu { .. }))
                || (decl.click.is_none() && !status_menus.is_empty());
            if wants_popup && !status_menus.is_empty() {
                let plugin_name = plugin.name().to_owned();
                Popup::menu(&response)
                    .align(RectAlign::TOP_START)
                    .show(|ui| {
                        ui.set_min_width(design::MENU_WIDTH);
                        for (cid, ctitle) in &status_menus {
                            if design::menu_item(ui, ctitle, String::new(), true).clicked() {
                                actions.push(Action::RunPlugin {
                                    plugin: p_idx,
                                    command: cid.clone(),
                                    title: format!("{plugin_name}: {ctitle}"),
                                });
                            }
                        }
                    });
            } else if response.clicked()
                && let Some(click) = &decl.click
            {
                match click {
                    StatusClick::Command { command } => {
                        let cmd_title = plugin
                            .commands()
                            .iter()
                            .find(|c| c.id == *command)
                            .map_or(command.as_str(), |c| c.title.as_str());
                        actions.push(Action::RunPlugin {
                            plugin: p_idx,
                            command: command.clone(),
                            title: format!("{}: {cmd_title}", plugin.name()),
                        });
                    }
                    StatusClick::ToggleView { view } => {
                        toggle_view = Some((plugin.id.clone(), view.clone()));
                    }
                    StatusClick::OpenForm { form } => {
                        actions.push(Action::PluginOpenForm {
                            plugin_id: plugin.id.clone(),
                            form: form.clone(),
                        });
                    }
                    StatusClick::Menu { .. } => {}
                }
            }
        }
        self.actions.extend(actions);
        if let Some((pid, vid)) = toggle_view {
            self.toggle_plugin_status_view(&pid, &vid);
        }
    }
}

fn resolve_status_label(
    plugin: &crate::app::LoadedPlugin,
    status_id: &str,
    fallback_title: &str,
) -> Option<String> {
    if plugin.is_v1() {
        if let Some(first) = plugin.view_nodes.get(status_id).and_then(|n| n.first()) {
            let text = match first {
                ViewNode::Badge { label, .. }
                | ViewNode::Button { label, .. }
                | ViewNode::Row { label, .. } => label.as_str(),
                ViewNode::Heading { text } | ViewNode::Markdown { text } => text.as_str(),
                _ => "",
            };
            if !text.trim().is_empty() {
                return Some(text.to_owned());
            }
        }
    } else if let Some(ViewItem::Text(label) | ViewItem::Row { label, .. }) = plugin
        .content
        .get(status_id)
        .and_then(|items| items.first())
        && !label.trim().is_empty()
    {
        return Some(label.clone());
    }
    (!fallback_title.trim().is_empty()).then(|| fallback_title.to_owned())
}
