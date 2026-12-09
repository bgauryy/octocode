//! The primary action stays at the trailing edge as a draft or a turn changes state.
use egui::{Align, Align2, FontId, Layout, RichText, Ui, Vec2};

use super::{AcpPhase, design, publish_button, theme};
use tiny_ui::icons;

pub(super) fn row(
    ui: &mut Ui,
    colors: &theme::Theme,
    caption: impl FnOnce(&mut Ui),
    phase: AcpPhase,
    can_send: bool,
    allow_file: bool,
    compact_context: Option<&str>,
) -> (bool, Option<egui::Response>) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), design::BUTTON),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = design::UNIT;
            let narrow = ui.available_width() < 240.0;
            let primary = primary_button(ui, colors, phase, can_send, narrow);
            let context = ui
                .with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let control = if phase == AcpPhase::Cancelling {
                        let label = if ui.available_width() < 120.0 {
                            icons::CLOSE
                        } else {
                            "Disconnect"
                        };
                        let response = ui
                            .add(
                                egui::Button::new(RichText::new(label).size(design::STATUS_TEXT))
                                    .frame(false),
                            )
                            .on_hover_text("End the connection to this agent");
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, "Disconnect")
                        });
                        publish_button(ui.ctx(), "Disconnect", response.rect);
                        Some(response)
                    } else if allow_file {
                        let (icon, name) = if compact_context.is_some() {
                            (icons::CLOSE, "Remove attached context")
                        } else {
                            (icons::NEW, "Reference an open file")
                        };
                        let mut response = ui.add(design::IconButton::new(icon, name));
                        if let Some(label) = compact_context {
                            response = response.on_hover_text(label);
                        }
                        publish_button(ui.ctx(), name, response.rect);
                        Some(response)
                    } else {
                        None
                    };
                    caption(ui);
                    control
                })
                .inner;
            (primary.clicked(), context)
        },
    )
    .inner
}

fn primary_button(
    ui: &mut Ui,
    colors: &theme::Theme,
    phase: AcpPhase,
    can_send: bool,
    narrow: bool,
) -> egui::Response {
    let busy = matches!(phase, AcpPhase::Busy | AcpPhase::Cancelling);
    let enabled = can_send || phase == AcpPhase::Busy;
    let label = if busy { "Stop" } else { "Send" };
    let tip = match phase {
        AcpPhase::Busy => "Stop this response",
        AcpPhase::Cancelling => "Waiting for the agent to acknowledge Stop",
        _ => "Send (Cmd/Ctrl+Enter)",
    };
    let size = Vec2::new(if narrow { design::BUTTON } else { 58.0 }, design::BUTTON);
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            ui.allocate_exact_size(size, egui::Sense::click()).1
        })
        .inner;
    let rect = response.rect;
    let (fill, ink) = if enabled {
        let fill = if busy { colors.text } else { colors.accent };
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
    if busy {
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
