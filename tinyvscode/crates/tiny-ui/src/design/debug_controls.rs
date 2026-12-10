//! Compact vector debugger controls, using the shared button surfaces and focus treatment.
use egui::{Color32, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, vec2};

/// Controls that share the editor's DAP execution flow.
#[derive(Clone, Copy)]
pub enum Control {
    Continue,
    Over,
    Into,
    Out,
    Stop,
}

pub fn button(ui: &mut Ui, control: Control, tip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(super::ICON_BUTTON), Sense::click());
    super::control_backdrop(ui, rect, &response, false);
    super::focus_ring(ui, &response);
    let color = if ui.is_enabled() {
        ui.visuals().hyperlink_color
    } else {
        ui.visuals().weak_text_color()
    };
    paint(ui, rect, control, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tip));
    response.on_hover_text(tip)
}
fn paint(ui: &Ui, rect: Rect, control: Control, color: Color32) {
    let p = ui.painter();
    let c = rect.center();
    let stroke = Stroke::new(super::GLYPH_STROKE, color);
    match control {
        Control::Continue => super::glyphs::run(p, rect, color),
        Control::Stop => super::glyphs::stop_square(p, rect, ui.visuals().error_fg_color),
        Control::Into | Control::Out => {
            let sign = if matches!(control, Control::Out) {
                -1.0
            } else {
                1.0
            };
            let tip = c + vec2(0.0, sign * 3.0);
            p.line_segment([c - vec2(0.0, sign * 6.0), tip], stroke);
            p.add(Shape::line(
                vec![
                    tip + vec2(-3.0, -sign * 3.0),
                    tip,
                    tip + vec2(3.0, -sign * 3.0),
                ],
                stroke,
            ));
            p.circle_filled(c + vec2(0.0, sign * 7.0), 1.5, color);
        }
        Control::Over => {
            p.add(Shape::line(
                vec![
                    c + vec2(-6.0, 0.0),
                    c + vec2(-5.0, -4.0),
                    c + vec2(0.0, -6.0),
                    c + vec2(5.0, -4.0),
                    c + vec2(6.0, 0.0),
                ],
                stroke,
            ));
            p.add(Shape::line(
                vec![c + vec2(2.0, -2.0), c + vec2(6.0, 0.0), c + vec2(8.0, -4.0)],
                stroke,
            ));
            p.circle_filled(c + vec2(0.0, 5.0), 1.5, color);
        }
    }
}
#[cfg(any(test, feature = "gallery"))]
pub(super) fn gallery(ui: &mut Ui) {
    ui.horizontal(|ui| {
        for (control, tip) in [
            (Control::Continue, "Continue"),
            (Control::Over, "Step over"),
            (Control::Into, "Step into"),
            (Control::Out, "Step out"),
            (Control::Stop, "Stop"),
        ] {
            let _ = button(ui, control, tip);
        }
    });
}

/// Semantic tint for the next instruction, shared by both editor renderers.
pub fn execution_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(230, 181, 30, 65)
}
