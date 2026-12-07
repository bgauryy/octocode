//! Row construction, drawing, and action dispatch for [`super`] (`OverlayKind::Recent`).

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Color32, CornerRadius, FontId, Sense, Ui};
use tiny_config::{RecentEntry, RecentKind, WorkspaceSpec};

use crate::app::{Action, App};
use crate::look::design::{self, IconButton};
use crate::look::icons;

pub(super) enum RowAction {
    Switch {
        spec: WorkspaceSpec,
        new_window: bool,
    },
    TogglePin {
        key: String,
        pinned: bool,
    },
    Remove {
        key: String,
    },
    OpenFolder,
    OpenWorkspaceFile,
    ClearRecent,
}

#[derive(Clone)]
pub(super) enum RecentRow {
    Entry {
        key: String,
        spec: WorkspaceSpec,
        label: String,
        subtitle: String,
        kind: RecentKind,
        pinned: bool,
        is_active: bool,
        warm_badge: Option<String>,
    },
    Command {
        label: &'static str,
        detail: &'static str,
        which: StaticCmd,
    },
}

#[derive(Clone, Copy)]
pub(super) enum StaticCmd {
    OpenFolder,
    OpenWorkspaceFile,
    ClearRecent,
}

impl RecentRow {
    pub(super) fn match_text(&self) -> String {
        match self {
            Self::Entry {
                label, subtitle, ..
            } => format!("{label} {subtitle}"),
            Self::Command { label, .. } => (*label).to_owned(),
        }
    }
}

pub(super) fn build_recent_rows(app: &App) -> Vec<RecentRow> {
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let stored: Vec<RecentEntry> = app
        .store
        .as_ref()
        .and_then(|s| s.recent_entries().ok())
        .unwrap_or_default();

    if !app.workspace_spec.is_empty() {
        let key = app.workspace_spec.storage_key();
        let pinned = stored.iter().any(|e| e.key == key && e.pinned);
        seen.insert(key.clone());
        rows.push(RecentRow::Entry {
            key,
            spec: app.workspace_spec.clone(),
            label: app.workspace_spec.display_name(),
            subtitle: app.workspace_spec.subtitle(),
            kind: kind_for(&app.workspace_spec),
            pinned,
            is_active: true,
            warm_badge: Some("active".to_owned()),
        });
    }

    for parked in app.parked_summaries() {
        if seen.insert(parked.key.clone()) {
            let pinned = stored.iter().any(|e| e.key == parked.key && e.pinned);
            let pill = parked.status_pill();
            rows.push(RecentRow::Entry {
                key: parked.key,
                kind: kind_for(&parked.spec),
                spec: parked.spec,
                label: parked.name,
                subtitle: parked.subtitle,
                pinned,
                is_active: false,
                warm_badge: Some(if pill.is_empty() {
                    "warm".to_owned()
                } else {
                    pill
                }),
            });
        }
    }

    for entry in stored {
        if seen.insert(entry.key.clone()) {
            rows.push(RecentRow::Entry {
                key: entry.key,
                spec: entry.spec,
                label: entry.label,
                subtitle: entry.subtitle,
                kind: entry.kind,
                pinned: entry.pinned,
                is_active: false,
                warm_badge: None,
            });
        }
    }

    rows.push(RecentRow::Command {
        label: "Open Folder…",
        detail: "Browse",
        which: StaticCmd::OpenFolder,
    });
    rows.push(RecentRow::Command {
        label: "Open Workspace from File…",
        detail: ".code-workspace",
        which: StaticCmd::OpenWorkspaceFile,
    });
    if rows.len() > 2 {
        rows.push(RecentRow::Command {
            label: "Clear Recently Opened",
            detail: "keeps pinned",
            which: StaticCmd::ClearRecent,
        });
    }
    rows
}

fn kind_for(spec: &WorkspaceSpec) -> RecentKind {
    match spec {
        WorkspaceSpec::MultiRoot { file: Some(_), .. } => RecentKind::WorkspaceFile,
        WorkspaceSpec::MultiRoot { file: None, .. } => RecentKind::MultiRoot,
        WorkspaceSpec::NoWorkspace | WorkspaceSpec::SingleFolder(_) => RecentKind::Folder,
    }
}

pub(super) fn row_to_default_action(row: &RecentRow, new_window: bool) -> RowAction {
    match row {
        RecentRow::Entry { spec, .. } => RowAction::Switch {
            spec: spec.clone(),
            new_window,
        },
        RecentRow::Command { which, .. } => match which {
            StaticCmd::OpenFolder => RowAction::OpenFolder,
            StaticCmd::OpenWorkspaceFile => RowAction::OpenWorkspaceFile,
            StaticCmd::ClearRecent => RowAction::ClearRecent,
        },
    }
}

pub(super) fn apply_row_action(app: &mut App, action: RowAction) -> bool {
    match action {
        RowAction::Switch {
            spec,
            new_window: true,
        } => {
            app.actions.push(Action::OpenWorkspaceNewWindow(spec));
            false
        }
        RowAction::Switch {
            spec,
            new_window: false,
        } => {
            app.actions.push(Action::SwitchWorkspace(spec));
            false
        }
        RowAction::TogglePin { key, pinned } => {
            app.actions.push(Action::SetRecentPinned { key, pinned });
            true
        }
        RowAction::Remove { key } => {
            app.actions.push(Action::RemoveRecent(key));
            true
        }
        RowAction::OpenFolder => {
            app.actions.push(Action::PromptOpenFolder);
            false
        }
        RowAction::OpenWorkspaceFile => {
            app.actions.push(Action::PromptOpenWorkspaceFile);
            false
        }
        RowAction::ClearRecent => {
            app.actions.push(Action::ClearRecent);
            true
        }
    }
}

pub(super) fn draw_recent_row(
    ui: &mut Ui,
    row: &RecentRow,
    selected: bool,
    follow: bool,
    colors: (Color32, Color32, Color32),
) -> Option<RowAction> {
    let pad = f32::from(design::PAD);
    let size = egui::vec2(ui.available_width(), design::ROW + 2.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let radius = CornerRadius::same(design::RADIUS);
    if selected {
        ui.painter()
            .rect_filled(rect, radius, design::selected_fill(ui));
        if follow {
            response.scroll_to_me(None);
        }
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius, design::hover_fill(ui));
    }

    match row {
        RecentRow::Command {
            label,
            detail,
            which,
        } => {
            let det = design::label_galley(ui, detail, design::SMALL, colors.1, rect.width() / 3.0);
            let right = rect.right() - pad - det.size().x;
            design::paint_left(ui, rect, right, det);
            let gal = design::label_galley(
                ui,
                label,
                design::TEXT,
                colors.2,
                right - rect.left() - 2.0 * pad,
            );
            design::paint_left(ui, rect, rect.left() + pad, gal);
            response.clicked().then_some(match which {
                StaticCmd::OpenFolder => RowAction::OpenFolder,
                StaticCmd::OpenWorkspaceFile => RowAction::OpenWorkspaceFile,
                StaticCmd::ClearRecent => RowAction::ClearRecent,
            })
        }
        RecentRow::Entry { .. } => draw_entry_row(ui, row, rect, &response, colors),
    }
}

fn draw_entry_row(
    ui: &mut Ui,
    row: &RecentRow,
    rect: egui::Rect,
    response: &egui::Response,
    (text_col, weak_col, accent_col): (Color32, Color32, Color32),
) -> Option<RowAction> {
    let RecentRow::Entry {
        key,
        spec,
        label,
        subtitle,
        kind,
        pinned,
        is_active,
        warm_badge,
    } = row
    else {
        return None;
    };
    let pad = f32::from(design::PAD);
    let mut right = rect.right() - pad;
    let mut inline_act = None;
    if !*is_active {
        let rm_rect = egui::Rect::from_min_size(
            egui::pos2(
                right - design::ICON_BUTTON,
                rect.center().y - design::ICON_BUTTON / 2.0,
            ),
            egui::vec2(design::ICON_BUTTON, design::ICON_BUTTON),
        );
        if ui
            .put(rm_rect, IconButton::new(icons::CLOSE, "Remove from Recent"))
            .clicked()
        {
            inline_act = Some(RowAction::Remove { key: key.clone() });
        }
        right -= design::ICON_BUTTON + 2.0;
    }
    let pin_glyph = if *pinned { icons::PIN } else { icons::PIN_OFF };
    let pin_tip = if *pinned { "Unpin" } else { "Pin to top" };
    let pin_rect = egui::Rect::from_min_size(
        egui::pos2(
            right - design::ICON_BUTTON,
            rect.center().y - design::ICON_BUTTON / 2.0,
        ),
        egui::vec2(design::ICON_BUTTON, design::ICON_BUTTON),
    );
    if ui
        .put(pin_rect, IconButton::new(pin_glyph, pin_tip))
        .clicked()
    {
        inline_act = Some(RowAction::TogglePin {
            key: key.clone(),
            pinned: !*pinned,
        });
    }
    right -= design::ICON_BUTTON + design::UNIT;

    if let Some(badge) = warm_badge {
        let col = if *is_active { accent_col } else { weak_col };
        let gal = design::label_galley(
            ui,
            &format!("{} {badge}", icons::ACTIVE_DOT),
            design::SMALL,
            col,
            rect.width() * 0.35,
        );
        right -= gal.size().x;
        design::paint_left(ui, rect, right, gal);
        right -= 2.0 * design::UNIT;
    }

    let icon = match kind {
        RecentKind::Folder => icons::FOLDER,
        RecentKind::WorkspaceFile | RecentKind::MultiRoot => icons::WORKSPACE,
    };
    let body = egui::TextStyle::Body.resolve(ui.style());
    let small = FontId::proportional(design::SMALL);
    let mut job = LayoutJob::default();
    job.append(
        &format!("{icon} {label}"),
        0.0,
        TextFormat::simple(body, text_col),
    );
    if !subtitle.is_empty() {
        job.append(
            subtitle,
            2.0 * design::UNIT,
            TextFormat::simple(small, weak_col),
        );
    }
    let left = rect.left() + pad;
    let gal = design::one_line(ui, job, (right - left).max(40.0));
    design::paint_left(ui, rect, left, gal);

    if inline_act.is_some() {
        return inline_act;
    }
    if response.clicked() {
        let cmd_held = ui.input(|i| i.modifiers.command);
        return Some(RowAction::Switch {
            spec: spec.clone(),
            new_window: cmd_held,
        });
    }
    None
}
