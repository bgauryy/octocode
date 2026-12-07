//! The lists: quick open, commands, branches, themes and deleted items. Each frame ranks
//! the candidates (when the query or their count changed), reads the keys, draws the box
//! and the rows, and turns a chosen row into an action.

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Align2, Color32, Context, CornerRadius, FontId, Frame, Key, Margin, ScrollArea, Ui,
};

use super::{Overlay, OverlayKind, TASK_PREFIX, TRUST, VISIBLE_ROWS, dim_behind, pressed_outside};
use crate::app::{Action, App};
use crate::editor::files::{best_matches, split_line};
use crate::look::design;
use crate::shell::commands::{COMMANDS, find};

/// A plugin's command in the palette: the plugin, the command's id and the title shown.
type PluginTitle = (usize, String, String);

fn plugin_titles(app: &App) -> Vec<PluginTitle> {
    app.plugins
        .iter()
        .enumerate()
        .flat_map(|(index, plugin)| {
            let name = plugin.name().to_owned();
            plugin.commands().iter().map(move |command| {
                (
                    index,
                    command.id.clone(),
                    format!("{name}: {}", command.title),
                )
            })
        })
        .collect()
}

/// What the settings and the folder's state add to the built-in commands.
fn extra_commands(app: &App) -> Vec<String> {
    let mut extra: Vec<String> = app
        .config
        .tasks
        .keys()
        .map(|name| format!("{TASK_PREFIX}{name}"))
        .collect();
    if app.restricted {
        extra.push(TRUST.to_owned());
    }
    extra
}

fn hint(kind: &OverlayKind) -> &'static str {
    match kind {
        OverlayKind::Files => "Go to file (add :120 for a line, or type > for commands)",
        OverlayKind::Commands => "Run a command",
        OverlayKind::Branches => "Switch to a branch, or type a new name",
        OverlayKind::Themes => "Pick a color theme (arrow keys preview it)",
        OverlayKind::Deleted => "Restore a file or folder deleted here in the last week",
        _ => "",
    }
}

fn empty(kind: &OverlayKind) -> &'static str {
    match kind {
        OverlayKind::Files => "No matching files",
        OverlayKind::Commands => "No matching commands",
        OverlayKind::Branches => "No matching branches",
        OverlayKind::Themes => "No matching themes",
        OverlayKind::Deleted => "Nothing deleted to restore",
        _ => "",
    }
}

/// How the rows are drawn on this frame.
struct RowLook<'a> {
    kind: &'a OverlayKind,
    /// The current branch or theme, marked at the right of its row.
    current: Option<&'a str>,
    text: Color32,
    weak: Color32,
    body: FontId,
    small: FontId,
    /// Scroll the cursor's row into view.
    follow: bool,
}

/// One row: its fill, the detail at the right and the label. Returns whether it was clicked.
fn draw_row(ui: &mut Ui, look: &RowLook, row: &str, name_at: usize, selected: bool) -> bool {
    let pad = f32::from(design::PAD);
    let size = egui::vec2(ui.available_width(), design::ROW);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let radius = CornerRadius::same(design::RADIUS);
    if selected {
        ui.painter()
            .rect_filled(rect, radius, design::selected_fill(ui));
        if look.follow {
            response.scroll_to_me(None);
        }
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius, design::hover_fill(ui));
    }
    // At the right: a command's shortcut, or which branch or theme is the current one.
    let detail = match look.kind {
        OverlayKind::Commands => find(row)
            .and_then(|command| command.keys)
            .map(crate::shell::commands::Keys::label),
        _ if look.current == Some(row) => Some("current".to_owned()),
        _ => None,
    };
    let mut right = rect.right() - pad;
    if let Some(detail) = detail {
        let galley =
            design::label_galley(ui, &detail, design::SMALL, look.weak, rect.width() / 3.0);
        right -= galley.size().x;
        design::paint_left(ui, rect, right, galley);
        right -= 2.0 * design::UNIT;
    }
    let mut job = LayoutJob::default();
    if *look.kind == OverlayKind::Files {
        let (folder, name) = row.split_at(name_at.min(row.len()));
        job.append(name, 0.0, TextFormat::simple(look.body.clone(), look.text));
        job.append(
            folder.trim_end_matches(['/', '\\']),
            2.0 * design::UNIT,
            TextFormat::simple(look.small.clone(), look.weak),
        );
    } else {
        job.append(row, 0.0, TextFormat::simple(look.body.clone(), look.text));
    }
    let left = rect.left() + pad;
    let galley = design::one_line(ui, job, right - left);
    design::paint_left(ui, rect, left, galley);
    response.clicked()
}

impl Overlay {
    /// A list overlay. Returns `false` once it should close.
    pub(super) fn show_list(&mut self, ctx: &Context, app: &mut App) -> bool {
        if self.kind == OverlayKind::Files
            && let Some(rest) = self.query.strip_prefix('>')
        {
            app.replace_overlay(Self::with_query(
                OverlayKind::Commands,
                rest.trim_start().to_owned(),
            ));
            return true;
        }
        let plugin_titles = plugin_titles(app);
        let extra = extra_commands(app);
        let query = self.query.trim().to_owned();
        let create_label = format!("Create branch “{query}”");
        let can_create = self.kind == OverlayKind::Branches
            && !query.is_empty()
            && !app.branches.contains(&query);
        let create = can_create.then_some(create_label.as_str());
        self.rank(app, query, &extra, &plugin_titles, create);
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
        let mut cursor = self.cursor;
        let (mut chosen, mut open) = self.keys(ctx, &mut cursor);

        let current = match self.kind {
            OverlayKind::Branches => app.status.branch.clone(),
            OverlayKind::Themes => Some(app.theme.name.clone()),
            _ => None,
        };
        // The theme picker opens on the theme in use, scrolled into view.
        if self.fresh
            && self.kind == OverlayKind::Themes
            && let Some(at) = self
                .rows
                .iter()
                .position(|row| current.as_ref() == Some(row))
        {
            cursor = at;
            self.follow = true;
        }
        let follow = std::mem::take(&mut self.follow);
        dim_behind(ctx, app);
        let colors = (app.theme.text, app.theme.weak_text);
        let window = self.draw(
            ctx,
            colors,
            current.as_deref(),
            follow,
            &mut cursor,
            &mut chosen,
        );
        if pressed_outside(ctx, window) {
            open = false;
        }

        self.cursor = cursor;
        if self.kind == OverlayKind::Themes {
            let on = self.rows.get(cursor);
            if self.previewed.as_ref() != on {
                if let Some(name) = on {
                    app.preview_theme(name);
                }
                self.previewed = on.cloned();
            }
        }
        let Some(chosen) = chosen.and_then(|at| self.rows.get(at)) else {
            if !open && self.kind == OverlayKind::Themes {
                // Closed without choosing: back to the theme in effect before.
                app.actions.push(Action::ChooseTheme(None));
            }
            return open;
        };
        let action = self.action(app, chosen, &plugin_titles, create);
        app.actions.extend(action);
        false
    }

    /// Ranks the candidates for `query`, unless the rows on show are already for it and for
    /// as many candidates. `create` is the extra row that creates a branch.
    fn rank(
        &mut self,
        app: &App,
        query: String,
        extra: &[String],
        plugin_titles: &[PluginTitle],
        create: Option<&str>,
    ) {
        let total = match self.kind {
            OverlayKind::Files => app.files.len(),
            OverlayKind::Branches => app.branches.len(),
            OverlayKind::Themes => app.theme_list.len(),
            OverlayKind::Deleted => app.trash_labels.len(),
            OverlayKind::Commands => COMMANDS.len() + extra.len() + plugin_titles.len(),
            _ => 0,
        };
        let key = (query, total);
        if self.rows_for.as_ref() == Some(&key) {
            return;
        }
        let candidates: Vec<&str> = match self.kind {
            OverlayKind::Files => app.files.iter().map(String::as_str).collect(),
            OverlayKind::Branches => app.branches.iter().map(String::as_str).collect(),
            OverlayKind::Themes => app.theme_list.iter().map(String::as_str).collect(),
            OverlayKind::Deleted => app.trash_labels.iter().map(String::as_str).collect(),
            OverlayKind::Commands => COMMANDS
                .iter()
                .map(|command| command.title)
                .chain(extra.iter().map(String::as_str))
                .chain(plugin_titles.iter().map(|(_, _, title)| title.as_str()))
                .collect(),
            _ => Vec::new(),
        };
        // "app.rs:120" looks for app.rs; the line is used when the file is chosen.
        let wanted = match self.kind {
            OverlayKind::Files => split_line(&key.0).0,
            _ => key.0.as_str(),
        };
        self.rows = best_matches(wanted, candidates.into_iter(), VISIBLE_ROWS)
            .into_iter()
            .map(str::to_owned)
            .collect();
        if let Some(label) = create {
            self.rows.push(label.to_owned());
        }
        self.name_at = self
            .rows
            .iter()
            .map(|row| row.rfind(['/', '\\']).map_or(0, |at| at + 1))
            .collect();
        self.rows_for = Some(key);
    }

    /// Escape, the arrow keys and Enter. Returns the row Enter chose and whether the list
    /// stays open.
    fn keys(&mut self, ctx: &Context, cursor: &mut usize) -> (Option<usize>, bool) {
        let len = self.rows.len();
        let (mut chosen, mut open) = (None, true);
        ctx.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, Key::Escape) {
                open = false;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::ArrowDown) && len > 0 {
                *cursor = (*cursor + 1) % len;
                self.follow = true;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::ArrowUp) && len > 0 {
                *cursor = (*cursor + len - 1) % len;
                self.follow = true;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::Enter) {
                chosen = (*cursor < len).then_some(*cursor);
            }
        });
        (chosen, open)
    }

    /// The window: the box and the rows. A clicked row becomes `chosen`; typing moves the
    /// cursor to the top. Returns where the window is.
    fn draw(
        &mut self,
        ctx: &Context,
        (text, weak): (Color32, Color32),
        current: Option<&str>,
        follow: bool,
        cursor: &mut usize,
        chosen: &mut Option<usize>,
    ) -> Option<egui::Rect> {
        let (hint, empty) = (hint(&self.kind), empty(&self.kind));
        let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::same(design::PAD));
        let (rows, name_at, kind) = (&self.rows, &self.name_at, &self.kind);
        let window = egui::Window::new("overlay")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .anchor(Align2::CENTER_TOP, [0.0, design::OVERLAY_TOP])
            .show(ctx, |ui| {
                ui.set_width(design::OVERLAY_WIDTH);
                ui.spacing_mut().item_spacing.y = design::UNIT;
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(hint)
                        .margin(Margin::symmetric(design::PAD, design::PAD / 2))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.fresh) {
                    edit.request_focus();
                }
                if edit.changed() {
                    *cursor = 0;
                }
                if rows.is_empty() {
                    ui.add_space(design::UNIT);
                    ui.label(egui::RichText::new(empty).size(design::SMALL).color(weak));
                    ui.add_space(design::UNIT);
                    return;
                }
                let look = RowLook {
                    kind,
                    current,
                    text,
                    weak,
                    body: egui::TextStyle::Body.resolve(ui.style()),
                    small: FontId::proportional(design::SMALL),
                    follow,
                };
                design::tight(ui, |ui| {
                    ScrollArea::vertical()
                        .max_height(design::OVERLAY_ROWS * design::ROW)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (index, row) in rows.iter().enumerate() {
                                let at = name_at.get(index).copied().unwrap_or(0);
                                if draw_row(ui, &look, row, at, index == *cursor) {
                                    *chosen = Some(index);
                                }
                            }
                        });
                });
            });
        window.map(|window| window.response.rect)
    }

    /// What choosing `chosen` does in this list.
    fn action(
        &self,
        app: &App,
        chosen: &str,
        plugin_titles: &[PluginTitle],
        create: Option<&str>,
    ) -> Option<Action> {
        match &self.kind {
            OverlayKind::Files => Some(match split_line(self.query.trim()).1 {
                Some(line) => Action::OpenFileAt(chosen.into(), line),
                None => Action::OpenFile(chosen.into()),
            }),
            OverlayKind::Branches if create == Some(chosen) => {
                Some(Action::CreateBranch(self.query.trim().to_owned()))
            }
            OverlayKind::Branches => Some(Action::Checkout(chosen.to_owned())),
            OverlayKind::Themes => Some(Action::ChooseTheme(Some(chosen.to_owned()))),
            OverlayKind::Deleted => app
                .trash_labels
                .iter()
                .position(|label| label == chosen)
                .and_then(|at| app.trash_items.get(at))
                .map(|item| Action::RestoreDeleted(item.clone())),
            OverlayKind::Commands if chosen == TRUST => Some(Action::Trust(app.root.clone())),
            OverlayKind::Commands if chosen.starts_with(TASK_PREFIX) => {
                Some(Action::RunTask(chosen[TASK_PREFIX.len()..].to_owned()))
            }
            OverlayKind::Commands => find(chosen).map(|command| (command.action)()).or_else(|| {
                plugin_titles
                    .iter()
                    .find(|(_, _, title)| title == chosen)
                    .map(|(plugin, command, title)| Action::RunPlugin {
                        plugin: *plugin,
                        command: command.clone(),
                        title: title.clone(),
                    })
            }),
            _ => None,
        }
    }
}
