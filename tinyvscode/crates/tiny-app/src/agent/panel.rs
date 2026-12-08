//! Right-hand Agent panel: header bar and the **Activity** view (`F15`, tool calls across
//! `MCP` and `ACP`). Chat rendering lives in [`super::panel_chat`].

use std::path::Path;

use eframe::egui::{
    self, Align, Color32, Layout, Popup, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
};
use tiny_agent::event::{AgentEvent, Outcome};
use tiny_config::AgentProtocol;
use tiny_git::DiffKind;

use super::acp::AgentTab;
use crate::app::{Action, App, Selected};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::shell::smoke::publish_button;

impl App {
    /// Draws the right-hand Agent & Activity panel.
    pub(crate) fn agent_panel(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        ui.painter().vline(
            rect.left() + 0.5,
            rect.y_range(),
            Stroke::new(1.0, design::line_color(ui)),
        );
        let acp_mode =
            self.config.agent.protocol == AgentProtocol::Acp || self.agent.acp.client.is_some();
        if !acp_mode {
            self.agent.tab = AgentTab::Activity;
        }
        self.agent_panel_header(ui, acp_mode);
        ui.painter().hline(
            rect.x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, design::line_color(ui)),
        );
        match self.agent.tab {
            AgentTab::Activity => self.agent_activity_body(ui),
            AgentTab::Chat => self.agent_chat_body(ui),
        }
    }

    fn agent_panel_header(&mut self, ui: &mut Ui, acp_mode: bool) {
        let bar_rect = ui
            .allocate_exact_size(Vec2::new(ui.available_width(), design::TAB), Sense::hover())
            .0;
        let mut new_session = false;
        let mut load_sid: Option<String> = None;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bar_rect.shrink2(Vec2::new(design::UNIT * 1.5, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                if acp_mode {
                    let chat_sel = self.agent.tab == AgentTab::Chat;
                    let chat_fg = if chat_sel {
                        self.theme.text
                    } else {
                        self.theme.weak_text
                    };
                    let chat_resp = ui.selectable_label(
                        chat_sel,
                        RichText::new("Agent").size(design::SMALL).color(chat_fg),
                    );
                    publish_button(ui.ctx(), "Agent tab", chat_resp.rect);
                    if chat_resp.clicked() {
                        self.agent.tab = AgentTab::Chat;
                    }
                }
                let act_sel = self.agent.tab == AgentTab::Activity;
                let act_fg = if act_sel {
                    self.theme.text
                } else {
                    self.theme.weak_text
                };
                let act_label = if self.agent.activity.is_empty() {
                    "Activity".to_owned()
                } else {
                    format!("Activity ({})", self.agent.activity.len())
                };
                let act_resp = ui.selectable_label(
                    act_sel,
                    RichText::new(act_label).size(design::SMALL).color(act_fg),
                );
                publish_button(ui.ctx(), "Activity tab", act_resp.rect);
                if act_resp.clicked() {
                    self.agent.tab = AgentTab::Activity;
                }

                self.agent_panel_header_actions(ui, &mut new_session, &mut load_sid);
            },
        );
        if new_session {
            self.start_new_acp_session();
        }
        if let Some(sid) = load_sid {
            self.switch_acp_session(&sid);
        }
    }

    fn agent_panel_header_actions(
        &mut self,
        ui: &mut Ui,
        new_session: &mut bool,
        load_sid: &mut Option<String>,
    ) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close = ui.add(IconButton::new(icons::CLOSE, "Hide agent panel"));
            publish_button(ui.ctx(), "Hide agent panel", close.rect);
            if close.clicked() {
                self.show_agent_panel = false;
            }
            if self.agent.tab == AgentTab::Activity && !self.agent.activity.is_empty() {
                let clear = ui.add(IconButton::new(icons::DISCARD, "Clear activity"));
                if clear.clicked() {
                    self.agent.activity.clear();
                }
            }
            if self.agent.tab == AgentTab::Chat && self.agent.acp.client.is_some() {
                let more = ui.add(IconButton::new(icons::MORE, "ACP sessions"));
                publish_button(ui.ctx(), "ACP sessions", more.rect);
                Popup::menu(&more).show(|ui| {
                    ui.set_min_width(design::MENU_WIDTH);
                    if ui.button("New Session").clicked() {
                        *new_session = true;
                    }
                    if !self.agent.acp.sessions.is_empty() {
                        ui.separator();
                        for summary in &self.agent.acp.sessions {
                            let active =
                                self.agent.acp.session_id.as_deref() == Some(summary.id.as_str());
                            let label = if active {
                                format!("{} {}", icons::CHECK, summary.title)
                            } else {
                                summary.title.clone()
                            };
                            if ui.button(label).clicked() {
                                *load_sid = Some(summary.id.clone());
                            }
                        }
                    }
                });
            }
        });
    }

    fn agent_activity_body(&mut self, ui: &mut Ui) {
        self.draw_changeset_bar(ui);
        if self.agent.activity.is_empty() {
            design::padded(ui, |ui| {
                ui.add_space(design::UNIT * 2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Agent tool calls (`read`, `edit`, `write`, `search`, `open`, `notify`) \
                             appear here as a coding agent works against this window.",
                        )
                        .size(design::SMALL)
                        .color(self.theme.weak_text),
                    )
                    .wrap(),
                );
            });
            return;
        }
        let rows: Vec<AgentEvent> = self.agent.activity.iter().cloned().collect();
        let mut clicked_target: Option<(String, Option<u32>, bool)> = None;
        ScrollArea::vertical()
            .id_salt("agent-activity-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                for (idx, ev) in rows.iter().enumerate() {
                    if let Some(target) = self.draw_activity_row(ui, idx, ev) {
                        clicked_target = Some(target);
                    }
                }
            });
        if let Some((path, line, prefer_diff)) = clicked_target {
            self.open_agent_target(&path, line, prefer_diff);
        }
    }

    fn draw_activity_row(
        &self,
        ui: &mut Ui,
        idx: usize,
        ev: &AgentEvent,
    ) -> Option<(String, Option<u32>, bool)> {
        let (glyph, tint) = outcome_mark(&ev.outcome, ui, self.theme.added, self.theme.weak_text);
        let clickable = ev.path.is_some();
        let sense = if clickable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), design::ROW), sense);
        if response.hovered() && clickable {
            ui.painter().rect_filled(rect, 0.0, design::hover_fill(ui));
        }
        publish_button(ui.ctx(), &format!("activity:{idx}"), rect);
        let summary = match (&ev.path, ev.line) {
            (Some(p), Some(line)) => format!("{}  {p}:{line}", ev.tool),
            (Some(p), None) => format!("{}  {p}", ev.tool),
            (None, _) => ev.tool.clone(),
        };
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(f32::from(design::PAD), 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.label(RichText::new(glyph).size(design::SMALL).color(tint));
                ui.add(
                    egui::Label::new(
                        RichText::new(&summary)
                            .size(design::SMALL)
                            .color(self.theme.text),
                    )
                    .truncate(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(&ev.time_hms)
                            .size(design::SMALL)
                            .color(self.theme.weak_text),
                    );
                });
            },
        );
        let tip = match &ev.outcome {
            Outcome::Running => format!("{} ({}) — running", ev.tool, ev.client),
            Outcome::Ok(s) if s.is_empty() => format!("{} ({})", ev.tool, ev.client),
            Outcome::Ok(s) => format!("{} ({}): {s}", ev.tool, ev.client),
            Outcome::Error(e) => format!("{} ({}) failed: {e}", ev.tool, ev.client),
        };
        let clicked = response.on_hover_text(tip).clicked();
        (clicked && clickable).then(|| (ev.path.clone().unwrap_or_default(), ev.line, ev.has_diff))
    }

    pub(super) fn open_agent_target(
        &mut self,
        relative: &str,
        line: Option<u32>,
        prefer_diff: bool,
    ) {
        let rel_path = Path::new(relative);
        if prefer_diff
            && let Some((kind, change)) = [DiffKind::Unstaged, DiffKind::Staged]
                .into_iter()
                .find_map(|k| self.status.find(rel_path, k).map(|c| (k, c.clone())))
        {
            self.actions.push(Action::Select(Selected { change, kind }));
            return;
        }
        let action = match line {
            Some(l) => Action::OpenFileAt(rel_path.to_owned(), l),
            None => Action::OpenFile(rel_path.to_owned()),
        };
        self.actions.push(action);
    }

    fn draw_changeset_bar(&mut self, ui: &mut Ui) {
        let summaries = self.agent.changesets.summaries();
        if summaries.is_empty() {
            return;
        }
        let mut revert_client: Option<String> = None;
        design::padded(ui, |ui| {
            for (client, count) in summaries {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{client}: {count} file(s)"))
                            .size(design::SMALL)
                            .color(self.theme.text),
                    );
                    if ui
                        .small_button(RichText::new("Revert").size(design::SMALL))
                        .on_hover_text("Restore pre-edit snapshots for this agent changeset")
                        .clicked()
                    {
                        revert_client = Some(client);
                    }
                });
            }
        });
        ui.separator();
        if let Some(client) = revert_client {
            self.revert_agent_changeset(&client);
        }
    }

    pub(crate) fn revert_agent_changeset(&mut self, client: &str) {
        let Some(cs) = self.agent.changesets.take_client(client) else {
            return;
        };
        let mut restored = 0usize;
        for entry in cs.files.into_iter().rev() {
            match entry.before {
                Some(original) => {
                    if crate::editor::fileops::write_file(
                        &entry.root,
                        &entry.root_rel,
                        original.as_bytes(),
                    )
                    .is_ok()
                    {
                        if let Some(idx) = self.tabs.iter().position(
                            |t| matches!(t, crate::app::Tab::Editor(ed) if ed.path == entry.full),
                        ) && let crate::app::Tab::Editor(ed) = &mut self.tabs[idx]
                        {
                            ed.text = original;
                            ed.changed(std::time::Instant::now());
                            let _ = self.save_tab(idx, false);
                        }
                        restored += 1;
                    }
                }
                None => {
                    if let Ok(full) = crate::editor::fileops::confined(&entry.root, &entry.root_rel)
                        && std::fs::remove_file(full).is_ok()
                    {
                        self.tabs.retain(
                            |t| !matches!(t, crate::app::Tab::Editor(ed) if ed.path == entry.full && !ed.dirty),
                        );
                        if self.active_tab >= self.tabs.len() && !self.tabs.is_empty() {
                            self.active_tab = self.tabs.len() - 1;
                        }
                        restored += 1;
                    }
                }
            }
        }
        self.files_changed();
        self.notify(
            format!("Reverted {restored} file(s) touched by {client}"),
            false,
        );
    }
}

pub(super) fn outcome_mark(
    outcome: &Outcome,
    ui: &Ui,
    added: Color32,
    weak: Color32,
) -> (&'static str, Color32) {
    match outcome {
        Outcome::Running => (icons::MORE, weak),
        Outcome::Ok(_) => (icons::CHECK, added),
        Outcome::Error(_) => (icons::CLOSE, ui.visuals().error_fg_color),
    }
}
