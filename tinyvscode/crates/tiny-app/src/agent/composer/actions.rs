//! Send stays at the trailing edge in every phase; Stop sits beside it while a turn runs.
use egui::{Align, Align2, FontId, Layout, RichText, Ui, Vec2};

use super::{AcpPhase, design, publish_button, theme};
use tiny_ui::{design::toolbar, icons};

/// Whether the draft can go now or into the queue.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Draft {
    Sendable,
    /// Empty, or the folder is not trusted.
    Blocked,
    /// The queue already holds its most messages.
    QueueFull,
}

/// What the footer row shows besides its caption.
pub(super) struct Row<'a> {
    pub phase: AcpPhase,
    pub draft: Draft,
    pub allow_file: bool,
    pub compact_context: Option<&'a str>,
    /// An idle, empty draft offers `/skills` and `@file` as words.
    pub starters: bool,
}

#[derive(Default)]
pub(super) struct Clicks {
    pub send: bool,
    pub stop: bool,
    pub skills: bool,
    pub context: Option<egui::Response>,
}

pub(super) fn row(
    ui: &mut Ui,
    colors: &theme::Theme,
    caption: impl FnOnce(&mut Ui),
    spec: &Row<'_>,
) -> Clicks {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), design::BUTTON),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = design::UNIT;
            let narrow = ui.available_width() < 240.0;
            let send = send_button(ui, colors, spec, narrow).clicked();
            let running = matches!(spec.phase, AcpPhase::Busy | AcpPhase::Cancelling);
            let stop = running && stop_button(ui, colors, spec.phase).clicked();
            let starters = spec.starters && ui.available_width() >= 300.0;
            let (context, skills) = ui
                .with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let context = context_control(ui, spec, starters);
                    let skills = starters
                        && word(ui, "/skills", "Choose a skill for this message").clicked();
                    caption(ui);
                    (context, skills)
                })
                .inner;
            Clicks {
                send,
                stop,
                skills,
                context,
            }
        },
    )
    .inner
}

fn context_control(ui: &mut Ui, spec: &Row<'_>, starters: bool) -> Option<egui::Response> {
    if spec.phase == AcpPhase::Cancelling {
        let label = if ui.available_width() < 120.0 {
            icons::CLOSE
        } else {
            "Disconnect"
        };
        let response = ui
            .add(egui::Button::new(RichText::new(label).size(design::STATUS_TEXT)).frame(false))
            .on_hover_text("End the connection to this agent");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Disconnect"));
        publish_button(ui.ctx(), "Disconnect", response.rect);
        return Some(response);
    }
    if !spec.allow_file {
        return None;
    }
    let (icon, name) = if spec.compact_context.is_some() {
        (icons::CLOSE, "Remove attached context")
    } else {
        (icons::NEW, "Reference an open file")
    };
    let mut response = if starters && spec.compact_context.is_none() {
        word(ui, "@file", name)
    } else {
        ui.add(design::IconButton::new(icon, name))
    };
    if let Some(label) = spec.compact_context {
        response = response.on_hover_text(label);
    }
    publish_button(ui.ctx(), name, response.rect);
    Some(response)
}

fn word(ui: &mut Ui, label: &str, tip: &str) -> egui::Response {
    let response = toolbar::control(ui, label, tip, false, toolbar::label_width(ui, label));
    publish_button(ui.ctx(), label, response.rect);
    response
}

fn send_button(ui: &mut Ui, colors: &theme::Theme, spec: &Row<'_>, narrow: bool) -> egui::Response {
    let tip = if spec.draft == Draft::QueueFull {
        "The queue is full. Send or remove a queued message first"
    } else if spec.phase == AcpPhase::Idle {
        "Send (Enter) · Shift+Enter for a new line"
    } else {
        "Queue (Enter): sends when the agent is ready"
    };
    let width = if narrow { design::BUTTON } else { 58.0 };
    let fill = (spec.draft == Draft::Sendable).then_some(colors.accent);
    round_button(ui, colors, ("Send", tip, width), fill, narrow, false)
}

fn stop_button(ui: &mut Ui, colors: &theme::Theme, phase: AcpPhase) -> egui::Response {
    let tip = if phase == AcpPhase::Busy {
        "Stop this response"
    } else {
        "Waiting for the agent to acknowledge Stop"
    };
    let fill = (phase == AcpPhase::Busy).then_some(colors.text);
    round_button(ui, colors, ("Stop", tip, design::BUTTON), fill, true, true)
}

/// A pill-shaped action: filled with `fill` when enabled, a glyph and (unless `narrow`) a word.
fn round_button(
    ui: &mut Ui,
    colors: &theme::Theme,
    (label, tip, width): (&str, &str, f32),
    fill: Option<egui::Color32>,
    narrow: bool,
    stop: bool,
) -> egui::Response {
    let enabled = fill.is_some();
    let size = Vec2::new(width, design::BUTTON);
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            ui.allocate_exact_size(size, egui::Sense::click()).1
        })
        .inner;
    let rect = response.rect;
    let (fill, ink) = if let Some(fill) = fill {
        let fill = if response.hovered() {
            theme::mix(fill, colors.panel, 0.15)
        } else {
            fill
        };
        (fill, theme::readable_on(fill))
    } else {
        (
            theme::mix(colors.panel, colors.text, 0.10),
            colors.weak_text,
        )
    };
    ui.painter().rect_filled(rect, design::BUTTON / 2.0, fill);
    let center = if narrow {
        rect.center()
    } else {
        rect.left_center() + egui::vec2(13.0, 0.0)
    };
    let icon_rect = egui::Rect::from_center_size(center, Vec2::splat(design::ICON));
    if stop {
        design::glyphs::stop_square(ui.painter(), icon_rect, ink);
    } else {
        design::glyphs::send_arrow(ui.painter(), icon_rect, ink);
    }
    if !narrow {
        ui.painter().text(
            center + egui::vec2(9.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(design::STATUS_TEXT),
            ink,
        );
    }
    design::focus_ring(ui, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    publish_button(ui.ctx(), label, rect);
    response.on_hover_text(tip).on_disabled_hover_text(tip)
}
