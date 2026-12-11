use super::Source;
use crate::shell::smoke::publish_button;
use egui::{Align, Layout, Rect, Response, Role, Sense, Ui, WidgetInfo, vec2};
use tiny_ui::design;

pub(super) fn age_group(seconds: u64) -> &'static str {
    match seconds / 86_400 {
        0 => "Last 24 hours",
        1..7 => "Last 7 days",
        7..30 => "Last 30 days",
        _ => "Older",
    }
}

/// What a click on a row asked for.
#[derive(Default)]
pub(super) struct RowAction {
    pub open: bool,
    pub toggle: bool,
    /// From the row's menu.
    pub menu: Option<super::Selection>,
}

pub(super) fn session_row(
    ui: &mut Ui,
    source: &Source<'_>,
    row: &tiny_core::agent::acp::SessionSummary,
    (archived, age): (bool, Option<u64>),
    height: f32,
) -> RowAction {
    let active = source.current == Some(&row.id);
    let age = age.map(|seconds| tiny_core::codec::age_label(u128::from(seconds)));
    let parked = (!active).then(|| source.parked_session(&row.id)).flatten();
    let badge = source
        .badges
        .get(&row.id)
        .map(String::as_str)
        .or_else(|| parked.map(|chat| chat.status));
    let subtitle = match (age.as_deref(), badge) {
        (Some(age), Some(badge)) => Some(format!("{age} · {badge}")),
        (None, Some(badge)) => Some(badge.to_owned()),
        _ => age,
    };
    let subtitle = match (subtitle, &row.plan_progress) {
        (Some(text), Some(plan)) => Some(format!("{text} · {plan}")),
        (None, Some(plan)) => Some(plan.clone()),
        (text, None) => text,
    };
    ui.push_id(&row.id, |ui| {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), height),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                let action = if archived {
                    "Restore session"
                } else {
                    "Archive session"
                };
                let toggle = ui
                    .add_enabled_ui(source.store.is_some(), |ui| {
                        archive_button(ui, action, &row.title, archived)
                    })
                    .inner;
                publish_button(ui.ctx(), action, toggle.rect);
                let enabled = active || parked.is_some() || source.can_open();
                let text_opacity = ui.opacity();
                let response = ui
                    .add_enabled_ui(enabled, |ui| {
                        row_button(ui, row, (active, subtitle.as_deref()), height, text_opacity)
                    })
                    .inner;
                publish_button(ui.ctx(), &format!("session:{}", row.title), response.rect);
                let detail = row
                    .updated_at
                    .as_ref()
                    .map_or_else(|| row.title.clone(), |at| format!("{} · {at}", row.title));
                let detail = badge.map_or(detail.clone(), |badge| format!("{detail} · {badge}"));
                let response = response
                    .on_hover_text(detail)
                    .on_disabled_hover_text(source.unavailable_reason());
                let mut menu = None;
                response.context_menu(|ui| menu = row_menu(ui, &row.id, &row.title, active));
                RowAction {
                    open: response.clicked(),
                    toggle: toggle.clicked(),
                    menu: menu.or_else(|| {
                        parked
                            .filter(|_| response.clicked())
                            .map(|chat| super::Selection::Restore(chat.generation))
                    }),
                }
            },
        )
        .inner
    })
    .inner
}

/// Copy or rename any session; export the open one.
fn row_menu(ui: &mut Ui, id: &str, title: &str, active: bool) -> Option<super::Selection> {
    use super::{Selection, export::Format};
    let mut chosen = None;
    if ui.button("Copy title").clicked() {
        ui.ctx().copy_text(title.to_owned());
        ui.close();
    }
    if ui.button("Rename…").clicked() {
        chosen = Some(Selection::Rename(id.to_owned(), title.to_owned()));
    }
    if active {
        if ui.button("Export as Markdown…").clicked() {
            chosen = Some(Selection::Export(Format::Markdown));
        }
        if ui.button("Export as JSON…").clicked() {
            chosen = Some(Selection::Export(Format::Json));
        }
    }
    if chosen.is_some() {
        ui.close();
    }
    chosen
}

/// The row's face: its title, its age and the mark of the open session.
fn row_button(
    ui: &mut Ui,
    row: &tiny_core::agent::acp::SessionSummary,
    (active, age): (bool, Option<&str>),
    height: f32,
    text_opacity: f32,
) -> Response {
    let enabled = ui.is_enabled();
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, active, &row.title));
    // A row scrolled out of the list keeps its place and its click; its
    // text is not laid out.
    if !ui.is_rect_visible(rect) {
        return response;
    }
    // History remains readable while navigation is temporarily locked.
    ui.set_opacity(text_opacity);
    let visuals = ui.visuals();
    if active || response.hovered() {
        let fill = if active {
            tiny_ui::theme::mix(visuals.panel_fill, visuals.hyperlink_color, 0.14)
        } else {
            design::hover_fill(ui)
        };
        ui.painter().rect_filled(rect, design::RADIUS, fill);
    }
    if active {
        let rail = Rect::from_min_max(
            rect.left_top() + vec2(0.0, design::UNIT),
            rect.left_bottom() + vec2(design::MARK, -design::UNIT),
        );
        ui.painter().rect_filled(rail, 1, visuals.hyperlink_color);
    }
    let inset = rect.shrink2(vec2(2.0 * design::UNIT, 0.0));
    let text = design::label_galley(
        ui,
        &row.title,
        design::TEXT,
        visuals.text_color(),
        inset.width(),
    );
    let title = if age.is_some() {
        inset.translate(vec2(0.0, -1.7 * design::UNIT))
    } else {
        inset
    };
    design::paint_left(ui, title, inset.left(), text);
    if let Some(age) = age {
        let stamp = design::label_galley(
            ui,
            age,
            design::SMALL,
            visuals.weak_text_color(),
            inset.width(),
        );
        design::paint_left(
            ui,
            inset.translate(vec2(0.0, 2.0 * design::UNIT)),
            inset.left(),
            stamp,
        );
    }
    design::focus_ring(ui, &response);
    response
}

pub(in crate::agent) fn archive_button(
    ui: &mut Ui,
    action: &str,
    title: &str,
    restore: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(7.0, 7.0) * design::UNIT, Sense::click());
    let label = format!("{action}: {title}");
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, design::RADIUS, design::hover_fill(ui));
    }
    let ink = if response.hovered() || response.has_focus() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    design::glyphs::archive_arrow(ui.painter(), rect, ink, restore);
    design::focus_ring(ui, &response);
    response.on_hover_text(label)
}
