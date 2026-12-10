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
    /// The context window the agent last reported.
    pub meter: Option<crate::agent::acp::turn::ContextMeter>,
}

#[derive(Default)]
pub(super) struct Clicks {
    pub send: bool,
    pub stop: bool,
    /// A word or the meter asked to start the draft with a command.
    pub start: Option<&'static str>,
    pub context: Option<egui::Response>,
}

pub(super) fn row(
    ui: &mut Ui,
    colors: &theme::Theme,
    activity: Option<&crate::agent::activity_label::Activity<'_>>,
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
            let caption_width = activity.map_or(0.0, |a| a.width(ui));
            let context_width = if spec.phase == AcpPhase::Cancelling {
                design::label_galley(
                    ui,
                    "Disconnect",
                    design::STATUS_TEXT,
                    colors.text,
                    f32::INFINITY,
                )
                .size()
                .x + 2.0 * ui.spacing().button_padding.x
            } else if spec.allow_file {
                design::ICON_BUTTON
            } else {
                0.0
            };
            let meter_width =
                ui.available_width() - caption_width - context_width - 2.0 * design::UNIT;
            let compact = spec
                .meter
                .is_some_and(|meter| meter_control(ui, colors, meter, meter_width))
                .then_some("/compact ");
            let starters = spec.starters && ui.available_width() >= 300.0;
            let (context, skills) = ui
                .with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let context = context_control(
                        ui,
                        spec,
                        starters,
                        caption_width + context_width + design::UNIT,
                    );
                    let skills = starters
                        && word(ui, "/skills", "Choose a skill for this message").clicked();
                    if let Some(activity) = activity {
                        activity.show(ui, colors.weak_text, colors.text);
                    }
                    (context, skills)
                })
                .inner;
            Clicks {
                send,
                stop,
                start: compact.or(skills.then_some("/")),
                context,
            }
        },
    )
    .inner
}

/// The gauge beside Send: the last request's prompt against the window (`48.2k / 200k`). A
/// click offers `/compact`.
fn meter_control(
    ui: &mut Ui,
    colors: &theme::Theme,
    meter: crate::agent::acp::turn::ContextMeter,
    width: f32,
) -> bool {
    let tip = format!("{}\nClick to compact", meter.tooltip());
    let shown =
        crate::agent::context_meter::show(ui, colors, (meter.used, meter.size), width, &tip);
    let response = ui.interact(shown.rect, shown.id.with("compact"), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
    publish_button(ui.ctx(), "Context meter", response.rect);
    response.clicked()
}

fn context_control(
    ui: &mut Ui,
    spec: &Row<'_>,
    starters: bool,
    left_width: f32,
) -> Option<egui::Response> {
    if spec.phase == AcpPhase::Cancelling {
        let label = if ui.available_width() < left_width {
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
        ("@", "Add context (@)")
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
    let label = if spec.phase == AcpPhase::Idle {
        "Send"
    } else {
        "Queue"
    };
    let width = if narrow { design::BUTTON } else { 64.0 };
    let fill = (spec.draft == Draft::Sendable).then_some(colors.accent);
    send_face(ui, colors, (label, tip, width), fill, narrow)
}

/// Stop is a ghost: a hairline ring and the stop mark in the text color, washed red under the
/// pointer. Send is the composer's one accent.
fn stop_button(ui: &mut Ui, colors: &theme::Theme, phase: AcpPhase) -> egui::Response {
    let enabled = phase == AcpPhase::Busy;
    let tip = if enabled {
        "Stop this response (Esc)"
    } else {
        "Waiting for the agent to acknowledge Stop"
    };
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            ui.allocate_exact_size(Vec2::splat(design::BUTTON), egui::Sense::click())
                .1
        })
        .inner;
    let rect = response.rect;
    let radius = design::BUTTON / 2.0;
    if enabled && response.hovered() {
        let wash = theme::mix(colors.panel, colors.removed, 0.18);
        ui.painter().rect_filled(rect, radius, wash);
    }
    // A ring at a third of the text's tone reads as a button in light and dark themes.
    let ring = egui::Stroke::new(
        design::HAIRLINE,
        theme::mix(colors.panel, colors.text, 0.35),
    );
    ui.painter().rect_stroke(
        rect.shrink(ring.width / 2.0),
        radius,
        ring,
        egui::StrokeKind::Inside,
    );
    let ink = if enabled {
        colors.text
    } else {
        colors.weak_text
    };
    let icon = egui::Rect::from_center_size(rect.center(), Vec2::splat(design::ICON));
    design::glyphs::stop_square(ui.painter(), icon, ink);
    design::focus_ring(ui, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Stop"));
    publish_button(ui.ctx(), "Stop", rect);
    response.on_hover_text(tip).on_disabled_hover_text(tip)
}

/// Send's pill: filled with `fill` when enabled, the send mark and (unless `narrow`) a word.
fn send_face(
    ui: &mut Ui,
    colors: &theme::Theme,
    (label, tip, width): (&str, &str, f32),
    fill: Option<egui::Color32>,
    narrow: bool,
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
        // An empty draft's Send still reads: its word keeps the text contrast floor.
        let fill = theme::mix(colors.panel, colors.text, 0.10);
        (fill, theme::ink_on(colors.weak_text, colors.text, fill))
    };
    ui.painter().rect_filled(rect, design::RADIUS, fill);
    let center = if narrow {
        rect.center()
    } else {
        rect.left_center() + egui::vec2(13.0, 0.0)
    };
    let icon_rect = egui::Rect::from_center_size(center, Vec2::splat(design::ICON));
    design::glyphs::send_arrow(ui.painter(), icon_rect, ink);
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
    publish_button(ui.ctx(), "Send", rect);
    response.on_hover_text(tip).on_disabled_hover_text(tip)
}
