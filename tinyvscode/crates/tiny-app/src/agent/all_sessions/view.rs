//! Draws the Sessions list: its heading with New session, a filter, then the groups. A row
//! shows its provider's mark, title, kind, CLI or profile, status and age; its arrow
//! archives or restores, its menu holds the rest.
use egui::{Align, Layout, Popup, Rect, Response, Role, Sense, Ui, WidgetInfo, vec2};
use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::AgentKind;
use tiny_ui::design::{self, IconButton, toolbar};
use tiny_ui::icons;

use super::model::{self, Group, Row, Status, Target};
use super::{Action, AllSessions};
use crate::app::App;
use crate::shell::smoke::publish_button;

const ROW_HEIGHT: f32 = 10.0 * design::UNIT;

/// What New session offers: the CLIs found on this machine, and the chat profiles.
struct Choices {
    catalog: Vec<(Provider, Option<std::path::PathBuf>)>,
    discovering: bool,
    profiles: Vec<(String, String)>,
}

impl App {
    /// The mode row's Sessions button: opens the list over the side on show.
    pub(crate) fn sessions_toggle(&mut self, ui: &mut Ui) {
        let open = self.agent.all_sessions.open;
        let button = toolbar::control(ui, icons::MENU, "Sessions", open, toolbar::TARGET);
        publish_button(ui.ctx(), "Sessions", button.rect);
        if button.clicked() {
            self.agent.all_sessions.open = !open;
            if !open {
                self.attach_cli_history();
                self.agent.cli_chat.discover(ui.ctx());
            }
        }
    }

    /// Draws the list in place of the side's conversation. Returns false while it is closed.
    pub(crate) fn all_sessions_panel(&mut self, ui: &mut Ui) -> bool {
        if !self.agent.all_sessions.open {
            return false;
        }
        self.attach_cli_history();
        let rows = self.session_rows();
        let choices = Choices {
            catalog: self.agent.cli_chat.shown(&self.config.cli_chat.disabled),
            discovering: self.agent.cli_chat.discovering(),
            profiles: self
                .config
                .agent
                .profiles
                .iter()
                .filter(|(_, p)| p.kind != AgentKind::Terminal)
                .map(|(name, p)| {
                    let label = super::super::provider_icons::profile_label(name, Some(p));
                    (name.clone(), label.into_owned())
                })
                .collect(),
        };
        let error = self
            .agent
            .cli_chat
            .history
            .as_ref()
            .and_then(|h| h.error.clone());
        let state = &mut self.agent.all_sessions;
        let action = design::padded(ui, |ui| state.draw(ui, rows, &choices, error.as_deref()));
        if let Some(action) = action {
            self.apply_session_action(action);
        }
        true
    }
}

impl AllSessions {
    fn draw(
        &mut self,
        ui: &mut Ui,
        rows: Vec<Row>,
        choices: &Choices,
        error: Option<&str>,
    ) -> Option<Action> {
        ui.spacing_mut().item_spacing.y = design::UNIT;
        let action = self.heading(ui, choices);
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Filter sessions")
                .desired_width(f32::INFINITY),
        );
        if let Some(error) = error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("History not saved: {error}"),
            );
        }
        let groups = model::grouped(rows, &self.query);
        if groups.is_empty() {
            ui.weak(if self.query.trim().is_empty() {
                "No sessions yet. Start one with +."
            } else {
                "No session matches."
            });
            return action;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let picked = tiny_ui::scroll::vertical()
            .id_salt("all-sessions")
            .auto_shrink(false)
            .show(ui, |ui| {
                let mut picked = None;
                for (group, rows) in groups {
                    if group == Group::Archived {
                        let count = rows.len().to_string();
                        let fold = design::disclosure_row(
                            ui,
                            "",
                            ("Archived", &count),
                            self.show_archived,
                        );
                        publish_button(ui.ctx(), "Archived sessions", fold.rect);
                        if fold.clicked() {
                            self.show_archived = !self.show_archived;
                        }
                        if !self.show_archived {
                            continue;
                        }
                    } else {
                        ui.weak(format!("{} · {}", group.label(), rows.len()));
                    }
                    for row in &rows {
                        picked = session_row(ui, row, now).or(picked);
                    }
                }
                picked
            })
            .inner;
        picked.or(action)
    }

    fn heading(&mut self, ui: &mut Ui, choices: &Choices) -> Option<Action> {
        let mut action = None;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), design::ROW),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                let close = ui.add(IconButton::new(icons::CLOSE, "Close sessions"));
                publish_button(ui.ctx(), "Close all sessions", close.rect);
                if close.clicked() {
                    self.open = false;
                }
                let new = ui.add(IconButton::new(icons::NEW, "New session"));
                publish_button(ui.ctx(), "New session", new.rect);
                Popup::menu(&new).show(|ui| {
                    action = new_menu(ui, choices);
                    if action.is_some() {
                        ui.close();
                    }
                });
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.strong("Sessions");
                });
            },
        );
        action
    }
}

/// Every installed CLI, then every chat profile.
fn new_menu(ui: &mut Ui, choices: &Choices) -> Option<Action> {
    ui.weak("CLI");
    let cli = super::super::cli_chat::strip::provider_choices(
        ui,
        &choices.catalog,
        choices.discovering,
        None,
    )
    .map(Action::NewCli);
    if choices.profiles.is_empty() {
        return cli;
    }
    ui.separator();
    ui.weak("Tiny Agent");
    let mut picked = cli;
    for (name, label) in &choices.profiles {
        let row = ui.button(label);
        publish_button(ui.ctx(), &format!("new-profile:{name}"), row.rect);
        if row.clicked() {
            picked = Some(Action::NewAgent(name.clone()));
        }
    }
    picked
}

fn session_row(ui: &mut Ui, row: &Row, now: u64) -> Option<Action> {
    ui.push_id(&row.target, |ui| {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), ROW_HEIGHT),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                let mut action = None;
                let stoppable = row.status == Status::Running
                    && matches!(
                        row.target,
                        Target::Cli(_)
                            | Target::Agent {
                                profile: None,
                                generation: None
                            }
                    );
                if stoppable {
                    let stop = ui.add(IconButton::new(icons::KILL, "Stop"));
                    publish_button(ui.ctx(), &format!("stop:{}", row.title), stop.rect);
                    if stop.clicked() {
                        action = Some(Action::Stop(row.target.clone()));
                    }
                }
                if archivable(row) {
                    let verb = if row.archived { "Restore" } else { "Archive" };
                    let label = format!("{verb} session");
                    let arrow = crate::agent::sessions_view::row::archive_button(
                        ui,
                        &label,
                        &row.title,
                        row.archived,
                    );
                    publish_button(ui.ctx(), &format!("{verb}:{}", row.title), arrow.rect);
                    if arrow.clicked() {
                        action = Some(Action::Archive(row.target.clone(), !row.archived));
                    }
                }
                let face = row_face(ui, row, now);
                publish_button(ui.ctx(), &row.button(), face.rect);
                let face = face.on_hover_text(row_details(row));
                face.context_menu(|ui| {
                    if let Some(chosen) = row_menu(ui, row) {
                        action = Some(chosen);
                        ui.close();
                    }
                });
                if face.clicked() {
                    action = Some(Action::Open(row.target.clone()));
                }
                action
            },
        )
        .inner
    })
    .inner
}

/// Open CLI tabs that are not running and saved conversations can be archived.
fn archivable(row: &Row) -> bool {
    match row.target {
        Target::Cli(_) => row.status != Status::Running,
        Target::Saved(_) => true,
        Target::Agent { .. } | Target::AgentHistory => false,
    }
}

/// The row's kind, CLI or profile, and details: its tooltip and what Copy details copies.
fn row_details(row: &Row) -> String {
    format!("{} · {} · {}", row.kind, row.source, row.detail)
}

fn row_menu(ui: &mut Ui, row: &Row) -> Option<Action> {
    let mut chosen = None;
    if ui.button("Open").clicked() {
        chosen = Some(Action::Open(row.target.clone()));
    }
    if ui.button("Copy title").clicked() {
        ui.ctx().copy_text(row.title.clone());
        ui.close();
    }
    if ui.button("Copy details").clicked() {
        ui.ctx().copy_text(row_details(row));
        ui.close();
    }
    if let Target::Cli(id) = row.target
        && row.status != Status::Running
        && ui.button("Close tab").clicked()
    {
        chosen = Some(Action::Close(id));
    }
    if archivable(row) {
        let verb = if row.archived { "Restore" } else { "Archive" };
        if ui.button(verb).clicked() {
            chosen = Some(Action::Archive(row.target.clone(), !row.archived));
        }
    }
    if let Target::Saved(id) = &row.target
        && row.archived
        && ui.button("Delete permanently").clicked()
    {
        chosen = Some(Action::Delete(id.clone()));
    }
    chosen
}

/// The row's face: a status dot, the mark and title, then the kind tag and the details.
fn row_face(ui: &mut Ui, row: &Row, now: u64) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &row.title));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let visuals = ui.visuals().clone();
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, design::RADIUS, design::hover_fill(ui));
    }
    let inset = rect.shrink2(vec2(2.0 * design::UNIT, 0.0));
    let dot = match row.status {
        Status::NeedsDecision => Some(visuals.warn_fg_color),
        Status::Running => Some(visuals.hyperlink_color),
        Status::Failed => Some(visuals.error_fg_color),
        Status::Idle | Status::Saved => None,
    };
    let top = inset.translate(vec2(0.0, -1.7 * design::UNIT));
    let mut left = inset.left();
    if let Some(color) = dot {
        let center = egui::pos2(left + design::UNIT, top.center().y);
        ui.painter()
            .circle_filled(center, design::UNIT * 0.75, color);
    }
    left += 3.0 * design::UNIT;
    let title = if row.icon.is_empty() {
        row.title.clone()
    } else {
        format!("{}  {}", row.icon, row.title)
    };
    let width = (inset.right() - left).max(0.0);
    let text = design::label_galley(ui, &title, design::TEXT, visuals.text_color(), width);
    design::paint_left(ui, top, left, text);
    let line = inset.translate(vec2(0.0, 2.0 * design::UNIT));
    let tone = design::tag_fill(ui, visuals.hyperlink_color);
    let tag = design::tag(
        ui,
        left,
        line.center().y,
        row.kind,
        (tone, visuals.text_color()),
        width,
    );
    let mut details = vec![row.source.clone()];
    if !row.detail.is_empty() {
        details.push(row.detail.clone());
    }
    if row.updated > 0 {
        let age = u128::from(now.saturating_sub(row.updated));
        details.push(tiny_core::codec::age_label(age));
    }
    let after = tag.right() + design::UNIT;
    let room = (inset.right() - after).max(0.0);
    let ink = status_ink(&visuals, row.status);
    let text = design::label_galley(ui, &details.join(" · "), design::SMALL, ink, room);
    design::paint_left(
        ui,
        Rect::from_min_max(egui::pos2(after, line.top()), line.max),
        after,
        text,
    );
    design::focus_ring(ui, &response);
    response
}

fn status_ink(visuals: &egui::Visuals, status: Status) -> egui::Color32 {
    match status {
        Status::NeedsDecision => visuals.warn_fg_color,
        Status::Failed => visuals.error_fg_color,
        _ => visuals.weak_text_color(),
    }
}
