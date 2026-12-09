//! Right-hand Agent panel: header bar, inline `MultiBufferReview` toggle, and the **Activity**
//! view (`F15`, tool calls across `MCP` and `ACP`). Chat rendering lives in [`super::panel_chat`].

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Color32, Layout, RichText, ScrollArea, Sense, Ui, UiBuilder, Vec2,
};
use tiny_core::agent::event::{AgentEvent, Outcome};
use tiny_core::git::DiffKind;

use super::acp::AgentTab;
use crate::app::{Action, App, Msg, Selected};
use crate::scm::diff::multi_buffer::MultiReviewAction;
use crate::shell::smoke::publish_button;
use tiny_ui::design;
use tiny_ui::{file_icons, icons};

impl App {
    pub(crate) fn agent_panel_toolbar_buttons(&mut self, ui: &mut Ui, tab: AgentTab, width: f32) {
        use design::toolbar::{self, GAP, TARGET};
        let available = ui.available_width();
        let compact = available < 10.0 * TARGET;
        if tab == AgentTab::Chat && available < 5.0 * TARGET + 4.0 * GAP {
            self.profile_picker(ui, (available - TARGET - GAP).max(TARGET));
            let more = toolbar::icon(ui, icons::MORE, "Chat actions");
            publish_button(ui.ctx(), "Chat actions", more.rect);
            egui::Popup::menu(&more).show(|ui| {
                ui.horizontal(|ui| self.session_controls(ui, width, false));
                if ui.button("Agent settings").clicked() {
                    self.actions.push(
                        self.current_profile_name()
                            .map(str::to_owned)
                            .map_or(Action::OpenSettings, Action::ProfileSettings),
                    );
                    ui.close();
                }
            });
            return;
        }
        // Reserve each trailing action and its gap before measuring the profile.
        let reserve = if tab == AgentTab::Chat {
            let slot = self.agent.acp.clamp_active_slot();
            let connect = self
                .agent
                .acp
                .slot_mut(slot)
                .is_some_and(|s| s.client.is_none());
            let connect_width = if compact || !connect {
                TARGET
            } else {
                toolbar::label_width(ui, "Connect")
            };
            let sessions = if compact {
                TARGET
            } else {
                toolbar::label_width(ui, super::sessions_view::SESSIONS_LABEL)
            };
            connect_width + sessions + 2.0 * TARGET + 4.0 * GAP
        } else {
            2.0 * (TARGET + GAP)
        };
        self.profile_picker(ui, (available - reserve).max(TARGET));
        if tab == AgentTab::Chat {
            self.session_controls(ui, width, compact);
        } else if !self.agent.activity.is_empty()
            && toolbar::icon(ui, icons::DISCARD, "Clear activity").clicked()
        {
            self.agent.activity.clear();
        }
        let mut open_settings = false;
        toolbar::remaining(ui, |ui| {
            let settings = toolbar::icon(ui, file_icons::CONFIG, "Agent settings");
            publish_button(ui.ctx(), "Agent settings", settings.rect);
            open_settings = settings.clicked();
        });
        if open_settings {
            self.actions.push(
                self.current_profile_name()
                    .map(str::to_owned)
                    .map_or(Action::OpenSettings, Action::ProfileSettings),
            );
        }
    }

    pub(crate) fn agent_activity_body(&mut self, ui: &mut Ui) {
        self.draw_changeset_bar(ui);
        if let Some(review) = self.active_inline_review() {
            let act = review.show(ui);
            self.handle_inline_review_action(act);
            return;
        }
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
        // Arrows move a cursor through the calls once the panel has the keys; Enter opens one.
        let cursor = &mut self.ui_state.activity_cursor;
        *cursor = (*cursor).min(rows.len().saturating_sub(1));
        let step = crate::shell::list_nav::panel_has_keys(ui, "activity")
            .then(|| crate::shell::list_nav::consume_vertical_nav(ui.ctx(), rows.len(), cursor))
            .flatten();
        let (cursor, moved) = (*cursor, step.as_ref().is_some_and(|s| s.moved));
        if step.is_some_and(|s| s.activated)
            && let Some(ev) = rows.get(cursor)
            && let Some(path) = &ev.path
        {
            clicked_target = Some((path.clone(), ev.line, ev.has_diff));
        }
        ScrollArea::vertical()
            .id_salt("agent-activity-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                for (idx, ev) in rows.iter().enumerate() {
                    if moved && idx == cursor {
                        design::motion::reveal_row(ui, idx, idx, design::ROW, false);
                    }
                    if let Some(target) = self.draw_activity_row(ui, idx, ev, idx == cursor) {
                        clicked_target = Some(target);
                    }
                }
            });
        if let Some((path, line, prefer_diff)) = clicked_target {
            self.open_agent_target(&path, line, prefer_diff);
        }
    }

    fn handle_inline_review_action(&mut self, act: Option<MultiReviewAction>) {
        match act {
            Some(MultiReviewAction::RejectHunk {
                file_idx,
                updated_text,
                ..
            }) => {
                let Some((root, rel, full)) = self
                    .active_inline_review()
                    .and_then(|review| review.files.get(file_idx))
                    .map(|f| (f.root.clone(), f.rel_path.clone(), f.full_path.clone()))
                else {
                    return;
                };
                match crate::editor::fileops::write_file(
                    &root,
                    Path::new(&rel),
                    updated_text.as_bytes(),
                ) {
                    Ok(_) => {
                        if let Some(ed) = crate::app::editor_mut(&mut self.tabs, &full) {
                            ed.reload_if_changed();
                        }
                        self.files_changed();
                    }
                    Err(err) => self.fail(err),
                }
            }
            Some(MultiReviewAction::StageFile { file_idx }) => {
                if self.restricted {
                    self.notify("Trust this folder before staging files", true);
                    return;
                }
                if let Some(f) = self
                    .active_inline_review()
                    .and_then(|review| review.files.get(file_idx))
                {
                    let root = f.root.clone();
                    let rel = PathBuf::from(&f.rel_path);
                    let shown = f.rel_path.clone();
                    self.spawn(move || {
                        let res = tiny_core::git::Repo::discover_as(&root, true)
                            .and_then(|repo| repo.stage(&[rel]))
                            .map(|()| format!("Staged {shown}"));
                        Msg::Done(res)
                    });
                }
            }
            Some(MultiReviewAction::OpenFile { full_path, line }) => {
                self.open_file_at(&full_path, Some(line), true);
            }
            Some(MultiReviewAction::AcceptHunk { .. }) | None => {}
        }
    }

    fn draw_activity_row(
        &self,
        ui: &mut Ui,
        idx: usize,
        ev: &AgentEvent,
        selected: bool,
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
        if selected {
            ui.painter()
                .rect_filled(rect, 0.0, design::selected_fill(ui));
        } else if response.hovered() && clickable {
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
            Outcome::Unconfirmed => "Outcome unknown".to_owned(),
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
        let active_inline = self.inline_client();
        let mut toggle_inline: Option<String> = None;
        let mut revert_client: Option<String> = None;
        let mut review_client: Option<String> = None;
        let on_accent = self.theme.on_accent();
        design::padded(ui, |ui| {
            // One inline diff card for each agent's changes: what changed, then the primary
            // review and the quieter hunk and revert actions.
            for (client, count) in summaries {
                let inline_on = active_inline.as_deref() == Some(client.as_str());
                design::card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let files = if count == 1 { "file" } else { "files" };
                    ui.label(
                        RichText::new(format!("{count} {files} changed"))
                            .size(design::TEXT)
                            .strong()
                            .color(self.theme.text),
                    );
                    ui.label(
                        RichText::new(client.as_str())
                            .size(design::SMALL)
                            .color(self.theme.weak_text),
                    );
                    ui.add_space(design::UNIT);
                    ui.horizontal_wrapped(|ui| {
                        let review = design::primary_button(ui, "View Changes", on_accent, 0.0)
                            .on_hover_text(
                                "Open unified multi-file hunk review (Accept / Reject / Stage)",
                            );
                        if review.clicked() {
                            review_client = Some(client.clone());
                        }
                        let hunks_label = if inline_on { "Hide Hunks" } else { "Hunks" };
                        let hunks_btn = design::button(ui, hunks_label)
                            .on_hover_text("Toggle inline multi-file hunk review inside the panel");
                        publish_button(
                            ui.ctx(),
                            &format!("inline-review:{client}"),
                            hunks_btn.rect,
                        );
                        if hunks_btn.clicked() {
                            toggle_inline = Some(client.clone());
                        }
                        if design::button(ui, "Revert")
                            .on_hover_text("Restore pre-edit snapshots for this agent changeset")
                            .clicked()
                        {
                            revert_client = Some(client.clone());
                        }
                    });
                });
                ui.add_space(design::UNIT);
            }
        });
        ui.separator();
        if let Some(client) = toggle_inline {
            self.toggle_inline_review(&client);
        }
        if let Some(client) = review_client {
            self.open_agent_multi_review(&client);
        }
        if let Some(client) = revert_client {
            let files = self
                .agent
                .changesets
                .peek_client(&client)
                .map_or(0, |cs| cs.files.len());
            self.confirm_revert = Some((client, files));
        }
    }
}

pub(super) fn outcome_mark(
    outcome: &Outcome,
    ui: &Ui,
    added: Color32,
    weak: Color32,
) -> (&'static str, Color32) {
    match outcome {
        Outcome::Running | Outcome::Unconfirmed => (icons::MORE, weak),
        Outcome::Ok(_) => (icons::CHECK, added),
        Outcome::Error(_) => (icons::CLOSE, ui.visuals().error_fg_color),
    }
}
