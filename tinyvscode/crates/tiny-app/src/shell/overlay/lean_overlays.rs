//! Overlays for `OverlayKind::{Symbols, Tasks, Timeline, Profiles}`:
//! - `Cmd+T` Go to Symbol in Workspace
//! - `Cmd+Shift+B` Tasks: Run Task (`config.toml` + `.vscode/tasks.json` + auto-detected CLI)
//! - `View: Show File Timeline` (Git commits + local file-save snapshots)
//! - `Profiles: Switch Profile…` (isolated stack profiles)
//!
//! All filesystem, Git, and workspace scans execute off-thread via [`Msg`] so `App::ui` never blocks.

use std::path::Path;

use eframe::egui::{self, Align2, Context, FontId, Frame, Key, Margin, ScrollArea, TextFormat};

use super::{NameFor, Overlay, OverlayKind, VISIBLE_ROWS, dim_behind, pressed_outside};
use crate::app::symbols::{WorkspaceSymbol, scan_workspace_symbols_with_meta};
use crate::app::tasks_runner::discover_tasks;
use crate::app::{Action, App, Msg, Tab};
use crate::editor::files::best_matches;
use crate::editor::timeline::{TimelineSource, collect_timeline};
use crate::look::design;

pub(super) struct ModalRow {
    pub(super) key: String,
    pub(super) primary: String,
    pub(super) secondary: String,
    pub(super) badge: String,
}

impl Overlay {
    pub(super) fn show_symbols(&mut self, ctx: &Context, app: &mut App) -> bool {
        let roots: Vec<_> = app
            .all_workspace_roots()
            .into_iter()
            .map(|(p, n, _)| (p, n))
            .collect();
        app.symbol_index.ensure_workspace(&roots);
        if !app.symbol_index.is_seeded() && !app.symbol_index.is_loading() {
            let generation = app.symbol_index.begin_load();
            let exclude = app.config.exclude_globs.clone();
            app.spawn(move || {
                let (symbols, meta) = scan_workspace_symbols_with_meta(&roots, &exclude);
                Msg::SymbolsLoaded {
                    generation,
                    symbols,
                    meta,
                }
            });
        }
        let symbols: &[WorkspaceSymbol] = app.symbol_index.symbols();
        let meta = app.symbol_index.meta();
        let rows: Vec<ModalRow> = symbols
            .iter()
            .map(|s| ModalRow {
                key: s.match_key(),
                primary: s.name.clone(),
                secondary: format!("{}:{}", s.rel_path, s.line),
                badge: s.kind.to_owned(),
            })
            .collect();
        let placeholder = if meta.truncated() {
            format!(
                "Go to symbol in workspace (indexed {} files, {} unread — refine query…)",
                meta.scanned_files, meta.unread_files
            )
        } else {
            "Go to symbol in workspace (fn, struct, class, interface, def, # heading…)".to_owned()
        };
        let empty_msg = if app.symbol_index.is_loading() {
            "Indexing workspace symbols…"
        } else {
            "No symbols found in workspace"
        };
        let (open, chosen) =
            self.draw_modal_picker(ctx, app, "overlay-symbols", &placeholder, empty_msg, &rows);
        if let Some(idx) = chosen
            && let Some(sym) = symbols.get(idx)
        {
            app.actions
                .push(Action::OpenFileAt(sym.full_path.clone(), sym.line));
            return false;
        }
        open
    }

    pub(super) fn show_tasks(&mut self, ctx: &Context, app: &mut App) -> bool {
        if matches!(self.tasks_cache, super::LoadState::Idle) {
            self.tasks_cache = super::LoadState::Loading;
            let root = app.root.clone();
            let cfg_tasks = app.config.tasks.clone();
            app.spawn(move || Msg::TasksLoaded(discover_tasks(&root, &cfg_tasks)));
        }
        let loading = matches!(self.tasks_cache, super::LoadState::Loading);
        let rows: Vec<ModalRow> = match &self.tasks_cache {
            super::LoadState::Ready(list) => list.as_slice(),
            super::LoadState::Idle | super::LoadState::Loading => &[],
        }
        .iter()
        .map(|t| ModalRow {
            key: format!("{} {} {}", t.name, t.command, t.source),
            primary: t.name.clone(),
            secondary: t.command.clone(),
            badge: t.source.to_owned(),
        })
        .collect();
        let empty_msg = if loading {
            "Discovering workspace tasks…"
        } else {
            "No tasks configured or detected in this folder"
        };
        let (open, chosen) = self.draw_modal_picker(
            ctx,
            app,
            "overlay-tasks",
            "Run task in integrated terminal (config.toml, .vscode/tasks.json, Cargo/npm/pytest/go)…",
            empty_msg,
            &rows,
        );
        if let Some(idx) = chosen
            && let super::LoadState::Ready(list) = &self.tasks_cache
            && let Some(task) = list.get(idx)
        {
            app.actions.push(Action::RunTaskCommand {
                name: task.name.clone(),
                command: task.command.clone(),
            });
            return false;
        }
        open
    }

    pub(super) fn show_timeline(&mut self, ctx: &Context, app: &mut App) -> bool {
        let active_path = app
            .tabs
            .get(app.active_tab)
            .and_then(Tab::path)
            .map(Path::to_path_buf);
        let Some(file_path) = active_path else {
            app.notify("Open a file tab first to inspect its Timeline", true);
            return false;
        };
        let needs_load = self
            .timeline_cache
            .as_ref()
            .is_none_or(|(cached_path, _)| cached_path != &file_path);
        if needs_load {
            self.timeline_cache = Some((file_path.clone(), super::LoadState::Loading));
            let home = app.home.clone();
            let repo = app.repo.clone();
            let target = file_path.clone();
            app.spawn(move || Msg::TimelineLoaded {
                entries: collect_timeline(&home, repo.as_ref(), &target),
                path: target,
            });
        }
        let loading = matches!(self.timeline_cache, Some((_, super::LoadState::Loading)));
        let rows: Vec<ModalRow> = match &self.timeline_cache {
            Some((_, super::LoadState::Ready(list))) => list.as_slice(),
            _ => &[],
        }
        .iter()
        .map(|e| ModalRow {
            key: format!("{} {}", e.label, e.detail),
            primary: e.label.clone(),
            secondary: e.detail.clone(),
            badge: match &e.source {
                TimelineSource::LocalSave { .. } => "save".into(),
                TimelineSource::GitCommit { .. } => "git".into(),
            },
        })
        .collect();
        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        let hint =
            format!("Timeline for {file_name} — Enter opens diff (local saves + Git commits)");
        let empty_msg = if loading {
            "Loading file timeline…"
        } else {
            "No local saves or Git commits recorded for this file yet"
        };
        let (open, chosen) =
            self.draw_modal_picker(ctx, app, "overlay-timeline", &hint, empty_msg, &rows);
        if let Some(idx) = chosen
            && let Some((_, super::LoadState::Ready(list))) = &self.timeline_cache
            && let Some(entry) = list.get(idx).cloned()
        {
            app.actions.push(Action::OpenTimelineEntry {
                path: file_path,
                entry,
            });
            return false;
        }
        open
    }

    pub(super) fn show_profiles(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut names = tiny_config::list_profiles(&app.base_home);
        for preset in ["rust", "python", "web", "go"] {
            if !names.iter().any(|n| n == preset) {
                names.push(preset.to_owned());
            }
        }
        let mut rows: Vec<ModalRow> = names
            .iter()
            .map(|name| {
                let is_active = *name == app.active_profile;
                let exists =
                    name == "default" || app.base_home.join("profiles").join(name).is_dir();
                ModalRow {
                    key: format!("profile {name}"),
                    primary: name.clone(),
                    secondary: if is_active {
                        "active in this window".into()
                    } else if exists {
                        "isolated stack profile".into()
                    } else {
                        "create & switch to lean stack preset".into()
                    },
                    badge: if is_active {
                        "active".into()
                    } else {
                        "profile".into()
                    },
                }
            })
            .collect();
        rows.push(ModalRow {
            key: "Create New Custom Stack Profile…".into(),
            primary: "+ Create New Stack Profile…".into(),
            secondary: "enter a custom profile name".into(),
            badge: "new".into(),
        });

        let (open, chosen) = self.draw_modal_picker(
            ctx,
            app,
            "overlay-profiles",
            "Switch or create an isolated Stack Profile (loads only that stack's LSPs & plugins)",
            "No profiles",
            &rows,
        );
        if let Some(idx) = chosen {
            if idx < names.len() {
                app.actions.push(Action::SwitchProfile(names[idx].clone()));
            } else {
                app.replace_overlay(Overlay::new(OverlayKind::Prompt(NameFor::NewProfile)));
                return true;
            }
            return false;
        }
        open
    }

    pub(super) fn draw_modal_picker(
        &mut self,
        ctx: &Context,
        app: &App,
        win_id: &'static str,
        hint: &str,
        empty_msg: &str,
        all_rows: &[ModalRow],
    ) -> (bool, Option<usize>) {
        let wanted = self.query.trim();
        let indices: Vec<usize> = if wanted.is_empty() {
            (0..all_rows.len().min(VISIBLE_ROWS)).collect()
        } else {
            let keys: Vec<&str> = all_rows.iter().map(|r| r.key.as_str()).collect();
            best_matches(wanted, keys.iter().copied(), VISIBLE_ROWS)
                .into_iter()
                .filter_map(|m| keys.iter().position(|&k| k == m))
                .collect()
        };

        let len = indices.len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
        let mut cursor = self.cursor;
        let mut open = true;
        let mut chosen: Option<usize> = None;

        ctx.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, Key::Escape) {
                open = false;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::ArrowDown) && len > 0 {
                cursor = (cursor + 1) % len;
                self.follow = true;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::ArrowUp) && len > 0 {
                cursor = (cursor + len - 1) % len;
                self.follow = true;
            }
            if input.consume_key(egui::Modifiers::NONE, Key::Enter) && cursor < len {
                chosen = Some(indices[cursor]);
            }
        });

        let follow = std::mem::take(&mut self.follow);
        dim_behind(ctx, app);
        let frame = Frame::window(&ctx.global_style()).inner_margin(Margin::same(design::PAD));
        let win = egui::Window::new(win_id)
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .anchor(Align2::CENTER_TOP, [0.0, design::OVERLAY_TOP])
            .show(ctx, |ui| {
                ui.set_width(super::overlay_width(ui.ctx()));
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
                    cursor = 0;
                }
                if indices.is_empty() {
                    ui.label(
                        egui::RichText::new(empty_msg)
                            .size(design::SMALL)
                            .color(app.theme.weak_text),
                    );
                    return;
                }
                design::tight(ui, |ui| {
                    ScrollArea::vertical()
                        .max_height(design::OVERLAY_ROWS * design::ROW)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (vis_idx, &orig_idx) in indices.iter().enumerate() {
                                if draw_modal_row(
                                    ui,
                                    app,
                                    &all_rows[orig_idx],
                                    vis_idx == cursor,
                                    follow,
                                ) {
                                    chosen = Some(orig_idx);
                                }
                            }
                        });
                });
            });
        self.cursor = cursor;
        if pressed_outside(ctx, win.map(|w| w.response.rect)) {
            open = false;
        }
        (open, chosen)
    }
}

fn draw_modal_row(
    ui: &mut egui::Ui,
    app: &App,
    row: &ModalRow,
    selected: bool,
    follow: bool,
) -> bool {
    let (rect, resp) = design::list_row(ui, selected);
    if selected && follow {
        resp.scroll_to_me(None);
    }
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &format!("[{}] ", row.badge),
        0.0,
        TextFormat::simple(FontId::monospace(design::SMALL), app.theme.accent),
    );
    job.append(
        &row.primary,
        0.0,
        TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), app.theme.text),
    );
    job.append(
        &row.secondary,
        2.0 * design::UNIT,
        TextFormat::simple(FontId::proportional(design::SMALL), app.theme.weak_text),
    );
    let left = rect.left() + f32::from(design::PAD);
    let galley = design::one_line(ui, job, rect.right() - f32::from(design::PAD) - left);
    design::paint_left(ui, rect, left, galley);
    resp.clicked()
}
